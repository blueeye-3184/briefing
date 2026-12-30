//! 원문과 초안을 입력으로 받는 결정론적 검토. 네트워크와 게시를 수행하지 않는다.
mod attribution;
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
#[derive(Clone, Copy)]
struct Heading {
    line: usize,
    indent: usize,
    source: usize,
}

fn scope(
    previous: Option<Heading>,
    line: &str,
    n: usize,
    refs: Result<Vec<usize>, &str>,
) -> Option<Heading> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return previous;
    }
    if trimmed.starts_with('|') {
        return None;
    }
    let ids = refs.ok()?;
    let indent = line.len() - trimmed.len();
    if trimmed.trim_end().ends_with(':')
        && ["* ", "- ", "+ "].iter().any(|x| trimmed.starts_with(x))
        && ids.len() == 1
    {
        return Some(Heading {
            line: n,
            indent,
            source: ids[0],
        });
    }
    previous.filter(|h| h.indent < indent && ids.iter().all(|id| *id == h.source))
}

struct Segment<'a> {
    text: &'a str,
    line: usize,
    offset: usize,
    table: bool,
    sources: Vec<usize>,
    inherited: Option<usize>,
}

impl Segment<'_> {
    fn locate(&self, mut item: Value, offset: usize) -> Value {
        item["line"] = json!(self.line);
        item["offset"] = json!(self.offset + offset);
        if let Some(h) = self.inherited {
            item["inherited_from"] = json!(h);
            if item["status"] == "ERROR" {
                item["status"] = json!("PENDING");
            }
        }
        item
    }

    fn check_quantity(
        &self,
        q: Quantity,
        papers: &[Paper],
        e: &Evidence,
        entries: &mut Vec<tables::Entry>,
    ) -> Value {
        let ids = &self.sources;
        if ids.is_empty()
            && let Some(item) = attribution::corpus(&q, self.text, papers)
        {
            return self.locate(item, q.start);
        }
        let mut item = derived::compare(&q, self.text, ids, papers).unwrap_or_else(|| {
            let (status, reason, matched) = decide(&q, ids, e);
            let source = matched.map(
                |(n, v)| json!({"number":n,"doi":papers[n-1].doi,"start":v.start,"end":v.end}),
            );
            json!({"status":status,"reason":reason,"sources":ids,"evidence":source})
        });
        item["kind"] = json!("quantity");
        item["table"] = json!(self.table);
        item["claim"] = json!(q);
        let row = self.locate(item, q.start);
        let source = row["evidence"]["number"]
            .as_u64()
            .map(|n| n as usize)
            .or_else(|| if ids.len() == 1 { Some(ids[0]) } else { None });
        if let Some(source) = source {
            let anchor = if (row["status"] == "PASS" || row["status"] == "WARNING")
                && row["evidence"]["computed"].is_null()
            {
                row["evidence"]["start"].as_u64().map(|n| n as usize)
            } else {
                None
            };
            entries.push(tables::Entry {
                line: self.line,
                table: self.table,
                source,
                anchor,
                q,
            });
        }
        row
    }
}

pub fn scan(body: &str, papers: &[Paper], wed: bool, e: &Evidence) -> Value {
    let mut rows = Vec::new();
    let mut entries = Vec::new();
    let mut heading = None;
    let anchors = attribution::Anchors::new(papers);
    if crate::schedule::research::active() && !papers.is_empty() && !CITE.is_match(body) {
        rows.push(json!({"kind":"citation","line":1,"offset":0,"status":"ERROR","reason":"MISSING_RESEARCH_CITATIONS","sources":[]}));
    }
    for (i, line) in body.lines().enumerate() {
        let n = i + 1;
        heading = scope(heading, line, n, citations(line, wed, papers.len()));
        for (offset, text) in spans(line) {
            let mut sources = match citations(text, wed, papers.len()) {
                Ok(ids) => ids,
                Err(reason) => {
                    rows.push(json!({"kind":"citation","line":n,"offset":offset,"status":"ERROR","reason":reason,"sources":[]}));
                    continue;
                }
            };
            let inherited = heading.filter(|h| h.line < n && sources.is_empty());
            if let Some(h) = inherited {
                sources.push(h.source)
            }
            let segment = Segment {
                text,
                line: n,
                offset,
                table: line.trim_start().starts_with('|'),
                sources,
                inherited: inherited.map(|h| h.line),
            };
            let context = context::review(text, &segment.sources, papers);
            let alternate = anchors.candidate(text, &segment.sources, papers);
            rows.extend(
                context
                    .into_iter()
                    .chain(alternate)
                    .map(|item| segment.locate(item, 0)),
            );
            rows.extend(
                extract(text)
                    .into_iter()
                    .map(|q| segment.check_quantity(q, papers, e, &mut entries)),
            );
        }
    }
    let tables = tables::crosscheck(&entries, &mut rows);
    if crate::schedule::research::active() {
        mark_unverified_conditions(body, papers, &mut rows);
    }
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
    json!({"body_sha256":hash(body),"status":status,"pass":rows.iter().filter(|x|x["kind"]=="quantity" && x["status"]=="PASS").count(),"errors":count("ERROR"),"pending":count("PENDING"),"warnings":count("WARNING"),"items":rows})
}

// 연구용 본문에서 원문을 확인해야 할 실험 조건을 검토 목록에 남긴다.
fn mark_unverified_conditions(body: &str, papers: &[Paper], rows: &mut Vec<Value>) {
    for (i, line) in body.lines().enumerate() {
        if line.starts_with('#') || line.contains("확인 불가") {
            continue;
        }
        let terms = [
            "하중비",
            "경계조건",
            "가열곡선",
            "가열 곡선",
            "내화시간",
            "내화 시간",
            "내화 판정",
            "파괴모드",
            "파괴 모드",
            "층간변위",
        ];
        if !terms.iter().any(|word| line.contains(word)) {
            continue;
        }
        let ids = citations(line, false, papers.len()).unwrap_or_default();
        if ids.is_empty()
            || !rows
                .iter()
                .any(|x| x["line"] == i + 1 && x["status"] == "PASS" && x["kind"] == "quantity")
        {
            rows.push(json!({"kind":"condition","line":i+1,"offset":0,"status":"PENDING","reason":"CHECK_TEST_CONDITIONS","sources":ids}));
        }
    }
}

#[test]
fn research_condition_without_citation_is_pending() {
    let mut rows = Vec::new();
    mark_unverified_conditions("가열곡선은 표준곡선이다.\n하중비 확인 불가", &[], &mut rows);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["status"], "PENDING");
}

#[cfg(test)]
#[path = "../tests/regression/verification.rs"]
mod tests;
