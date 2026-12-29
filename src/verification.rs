//! 원문과 초안을 입력으로 받는 결정론적 검토. 네트워크와 게시를 수행하지 않는다.
pub(crate) mod command;
mod context;
mod derived;
pub(crate) use derived::arithmetic;
pub(crate) mod pdf;
mod quality;
mod quantity;
mod tables;
use crate::academic::Paper;
use quantity::{Quantity, compare, compatible, extract};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::LazyLock};

static CITE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(논문|자료)\s*([^\]\n]*)\]").unwrap());
static SENTENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?]\s+").unwrap());

pub fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
pub struct Evidence {
    pub sources: Vec<Vec<Quantity>>,
    pub index: Value,
}
impl Evidence {
    pub fn with_pdf(papers: &[Paper], records: Vec<Value>) -> Self {
        let mut e = Self::new(papers);
        for (i, r) in records.into_iter().enumerate() {
            if e.index[i]["doi"] == r["doi"] {
                e.index[i]["pdf"] = r;
            }
        }
        e
    }
    pub fn new(papers: &[Paper]) -> Self {
        let sources: Vec<_> = papers.iter().map(|p| extract(&p.summary)).collect();
        let index=json!(papers.iter().enumerate().map(|(i,p)|json!({"number":i+1,"doi":p.doi,"abstract_sha256":hash(&p.summary),"quantities":sources[i]})).collect::<Vec<_>>());
        Self { sources, index }
    }
}
fn citations(s: &str, wed: bool, count: usize) -> Result<Vec<usize>, &'static str> {
    let mut ids = BTreeSet::new();
    let label = if wed { "자료" } else { "논문" };
    for m in CITE.captures_iter(s) {
        if &m[1] != label {
            return Err("LABEL");
        }
        for part in m[2].split(',') {
            let n = part
                .trim()
                .trim_start_matches(label)
                .trim()
                .parse::<usize>()
                .map_err(|_| "CITATION_SYNTAX")?;
            if n == 0 || n > count {
                return Err("CITATION_NUMBER");
            }
            ids.insert(n);
        }
    }
    Ok(ids.into_iter().collect())
}
fn decide<'a>(
    q: &Quantity,
    ids: &[usize],
    e: &'a Evidence,
) -> (&'static str, &'static str, Option<(usize, &'a Quantity)>) {
    if ids.is_empty() {
        return ("PENDING", "NO_CITATION", None);
    }
    let mut candidates = Vec::new();
    for &n in ids {
        for v in &e.sources[n - 1] {
            if compatible(v, q)
                && (q.metric.is_empty() || v.metric.is_empty() || v.metric == q.metric)
            {
                candidates.push((n, v));
            }
        }
    }
    // 같은 수치가 다른 맥락에서도 등장하면 단일 지표의 오타로 단정하지 않는다.
    let possible_match = ids
        .iter()
        .flat_map(|n| &e.sources[n - 1])
        .any(|v| matches!(compare(v, q), "MATCH" | "ROUNDING"));
    if !q.metric.is_empty() && candidates.iter().any(|(_, v)| v.metric == q.metric) {
        candidates.retain(|(_, v)| v.metric == q.metric);
    }
    for wanted in ["MATCH", "ROUNDING"] {
        let hits: Vec<_> = candidates
            .iter()
            .filter(|(_, v)| compare(v, q) == wanted)
            .collect();
        if hits.len() > 1 && hits.iter().any(|h| h.0 != hits[0].0) {
            return ("PENDING", "MULTIPLE_SOURCES", None);
        }
        if let Some(hit) = hits.first() {
            if !q.statistic.is_empty() && hits.iter().all(|(_, v)| v.statistic.is_empty()) {
                return ("PENDING", "STATISTIC_UNCONFIRMED", Some(**hit));
            }
            return (
                if wanted == "MATCH" { "PASS" } else { "WARNING" },
                wanted,
                Some(**hit),
            );
        }
    }
    if let [(n, v)] = candidates.as_slice()
        && ids.len() == 1
    {
        let reason = compare(v, q);
        let identified = (!q.metric.is_empty() && v.metric == q.metric)
            || matches!(v.unit.as_str(), "buildings" | "papers" | "ratio")
            || (q.value == v.value && matches!(reason, "UNIT" | "STATISTIC" | "RANGE"));
        if reason != "UNKNOWN" && identified && !possible_match {
            return ("ERROR", reason, Some((*n, v)));
        }
    }
    ("PENDING", "UNRESOLVED", None)
}
fn spans(line: &str) -> Vec<(usize, &str)> {
    if line.trim_start().starts_with('|') {
        return vec![(0, line)];
    }
    let mut result = Vec::new();
    let mut start = 0;
    for m in SENTENCE.find_iter(line) {
        if line[m.end()..].starts_with('[') && !CITE.is_match(&line[start..m.start()]) {
            continue;
        }
        result.push((start, &line[start..m.end()]));
        start = m.end();
    }
    if start < line.len() {
        result.push((start, &line[start..]))
    }
    result
}
pub fn scan(body: &str, papers: &[Paper], wed: bool, e: &Evidence) -> Value {
    let mut rows = Vec::new();
    let mut entries = Vec::new();
    let mut heading = None;
    for (i, line) in body.lines().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let line_refs = citations(line, wed, papers.len());
        if !trimmed.is_empty()
            && !trimmed.starts_with('|')
            && trimmed.trim_end().ends_with(':')
            && ["* ", "- ", "+ "].iter().any(|x| trimmed.starts_with(x))
            && let Ok(ids) = &line_refs
            && ids.len() == 1
        {
            heading = Some((i + 1, indent, ids[0]));
        } else if !trimmed.is_empty()
            && (trimmed.starts_with('|')
                || heading.is_some_and(|(_, base, id)| {
                    indent <= base || !line_refs.as_ref().is_ok_and(|a| a.iter().all(|n| *n == id))
                }))
        {
            heading = None;
        }
        for (offset, s) in spans(line) {
            let mut ids = match citations(s, wed, papers.len()) {
                Ok(ids) => ids,
                Err(reason) => {
                    rows.push(json!({"line":i+1,"offset":offset,"status":"ERROR","reason":reason,"sources":[]}));
                    continue;
                }
            };
            let prior = rows.len();
            let scope = heading.filter(|(h, _, _)| *h < i + 1 && ids.is_empty());
            if let Some((_, _, n)) = scope {
                ids.push(n)
            }
            for mut finding in context::review(s, &ids, papers) {
                finding["line"] = json!(i + 1);
                finding["offset"] = json!(offset);
                rows.push(finding);
            }
            for q in extract(s) {
                let table = line.trim_start().starts_with('|');
                if let Some(mut item) = derived::compare(&q, s, &ids, papers) {
                    item["kind"] = json!("quantity");
                    item["table"] = json!(table);
                    item["claim"] = json!(q);
                    item["line"] = json!(i + 1);
                    item["offset"] = json!(offset + q.start);
                    rows.push(item);
                    entries.push(tables::Entry {
                        line: i + 1,
                        table,
                        source: ids[0],
                        q,
                        anchor: None,
                    });
                    continue;
                }
                let (status, reason, matched) = decide(&q, &ids, e);
                let source = matched.map(
                    |(n, v)| json!({"number":n,"doi":papers[n-1].doi,"start":v.start,"end":v.end}),
                );
                rows.push(json!({"kind":"quantity","table":table,"line":i+1,"offset":offset+q.start,"claim":q,"status":status,"reason":reason,"sources":ids,"evidence":source}));
                if let Some(n) = matched
                    .map(|(n, _)| n)
                    .or_else(|| if ids.len() == 1 { Some(ids[0]) } else { None })
                {
                    entries.push(tables::Entry {
                        line: i + 1,
                        source: n,
                        anchor: matched
                            .filter(|_| status == "PASS" || status == "WARNING")
                            .map(|(_, v)| v.start),
                        table,
                        q,
                    });
                }
            }
            if let Some((h, _, _)) = scope {
                for item in &mut rows[prior..] {
                    item["inherited_from"] = json!(h);
                    if item["status"] == "ERROR" {
                        item["status"] = json!("PENDING");
                    }
                }
            }
        }
    }
    let tables = tables::crosscheck(&entries, &mut rows);
    let mut report = summarize(body, rows);
    report["tables"] = tables;
    pdf::locate(&mut report, e);
    quality::grade(&mut report);
    report
}
fn summarize(body: &str, rows: Vec<Value>) -> Value {
    let count = |s: &str| rows.iter().filter(|r| r["status"] == s).count();
    let status = ["ERROR", "PENDING", "WARNING", "PASS"]
        .into_iter()
        .find(|s| count(s) > 0)
        .unwrap_or("NO_CLAIMS");
    json!({"body_sha256":hash(body),"status":status,"pass":count("PASS"),"errors":count("ERROR"),"pending":count("PENDING"),"warnings":count("WARNING"),"items":rows})
}
#[cfg(test)]
#[path = "../tests/regression/verification.rs"]
mod tests;
