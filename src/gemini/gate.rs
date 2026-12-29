//! 한 초안에 대한 게시 판단을 담당한다. 재생성 예산은 모든 검사에서 공유한다.
use super::*;
use crate::verification::{Evidence, scan};
use std::collections::BTreeSet;

pub(super) struct Gate<'a> {
    papers: &'a [Paper],
    wed: bool,
    evidence: Evidence,
    rejected: bool,
}
impl<'a> Gate<'a> {
    pub fn new(
        papers: &'a [Paper],
        wed: bool,
        audit: &mut Audit,
        evidence: Evidence,
    ) -> anyhow::Result<Self> {
        audit.write_review("evidence.json", &evidence.index)?;
        audit.data["verification_attempts"] = json!([]);
        Ok(Self {
            papers,
            wed,
            evidence,
            rejected: false,
        })
    }

    pub fn check(
        &mut self,
        body: &str,
        model_index: usize,
        deadline: Instant,
        audit: &mut Audit,
        request: &mut impl FnMut(&str, &str, Instant, &mut Audit) -> Result<String, &'static str>,
    ) -> anyhow::Result<Option<String>> {
        audit.stage = "QUANTITATIVE_REVIEW";
        let report = scan(body, self.papers, self.wed, &self.evidence);
        audit.data["semantic_review"] = json!({"status":"NOT_RUN"});
        audit.data["quantitative_review"] = report;
        audit.record_review("CHECKING")?;
        let error = audit.data["quantitative_review"]["errors"] != 0;
        if !error {
            if self.papers.is_empty() {
                audit.data["semantic_review"] = json!({"status":"NO_SOURCES"});
            } else {
                audit.stage = "SEMANTIC_REVIEW";
                let reviewers = semantic::reviewers(MODELS[model_index]);
                audit.data["author_model"] = json!(MODELS[model_index]);
                if let Err(e) =
                    semantic::review(body, self.papers, &reviewers, deadline, audit, request)
                {
                    audit.record_review("BLOCKED")?;
                    return Err(e);
                }
            }
        }
        if error || audit.data["semantic_review"]["status"] == "REJECTED" {
            let blocked =
                self.rejected || model_index + 1 == MODELS.len() || Instant::now() >= deadline;
            self.rejected = true;
            audit.record_review(if blocked { "BLOCKED" } else { "ERROR" })?;
            anyhow::ensure!(!blocked, "검증 불일치로 게시 중단");
            return Ok(None);
        }
        let pending = pending_lines(&audit.data);
        let mut lines = body.lines().map(str::to_owned).collect::<Vec<_>>();
        for n in &pending {
            if let Some(line) = lines.get_mut(n - 1) {
                let tag = "〔원문 검증 대기〕";
                if line.trim_end().ends_with('|') && line.trim_start().starts_with('|') {
                    line.insert_str(line.rfind('|').unwrap(), tag);
                } else {
                    line.push_str(tag)
                }
            }
        }
        let annotated = lines.join("\n");
        if annotated.chars().count() > MAX_BODY_CHARS {
            audit.record_review("BLOCKED")?;
            anyhow::bail!("검증 표시 후 본문 길이 초과");
        }
        let status = if !pending.is_empty() {
            println!("::warning::원문 검증 대기 {}줄", pending.len());
            "PENDING"
        } else if audit.data["quantitative_review"]["warnings"] != 0 {
            "WARNING"
        } else if self.papers.is_empty() {
            "NO_SOURCES"
        } else if audit.data["quantitative_review"]["status"] == "NO_CLAIMS" {
            "NO_CLAIMS"
        } else {
            "PASS"
        };
        audit.record_review(status)?;
        Ok(Some(annotated))
    }
}
pub(crate) fn pending_lines(data: &Value) -> BTreeSet<usize> {
    let mut result = BTreeSet::new();
    for key in ["quantitative_review", "semantic_review"] {
        let items = if key == "quantitative_review" {
            "items"
        } else {
            "findings"
        };
        for r in data[key][items].as_array().into_iter().flatten() {
            if (r["status"] == "PENDING" || r["reason"] == "PENDING")
                && let Some(n) = r["line"].as_u64().filter(|n| *n > 0)
            {
                result.insert(n as usize);
            }
        }
    }
    result
}
