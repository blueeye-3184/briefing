//! 게시 블록 위치와 실제 생성 입력의 대응 기록. 내용 일치 판정은 별도 감사 대상이다.
use crate::{academic::Paper, notion::signature};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

static GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(논문|자료)\s*([0-9][^\]\n]*)\]").unwrap());
static NUMBERS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]+(?:\s*,\s*(?:(?:논문|자료)\s*)?[0-9]+)*$").unwrap());

pub fn record(blocks: &[Value], papers: &[Paper], wed: bool) -> Value {
    let label = if wed { "자료" } else { "논문" };
    let mut sources: Vec<_> = papers
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({
                "number":i+1, "doi":p.doi.to_lowercase(),
                "abstract_sha256":format!("{:x}",Sha256::digest(p.summary.as_bytes())),
                "body_blocks":[], "reference_block":null
            })
        })
        .collect();
    let mut pending = Vec::new();
    let mut markers = Vec::new();
    let mut refs = false;
    let mut count = 0;
    for (index, b) in blocks.iter().enumerate() {
        let (kind, nodes) = signature(b);
        let text: String = nodes.iter().map(|(s, _)| s.as_str()).collect();
        let pos = index + 1;
        if kind == "heading_2"
            && text.contains('📚')
            && (text.contains("참고문헌") || text.contains("기술 자료"))
        {
            refs = true;
            continue;
        }
        if refs {
            if kind == "divider" || kind.starts_with("heading") {
                break;
            }
            for (_, url) in &nodes {
                if let Some(url) = url
                    && let Some(i) = papers.iter().position(|p| p.doi.eq_ignore_ascii_case(url))
                    && sources[i]["reference_block"].is_null()
                {
                    sources[i]["reference_block"] = json!(pos);
                }
            }
            continue;
        }
        for (ordinal, group) in GROUP.captures_iter(&text).enumerate() {
            if &group[1] != label
                || !NUMBERS.is_match(&group[2])
                || group[2].contains(if wed { "논문" } else { "자료" })
            {
                pending.push(json!({"block":pos,"reason":"unsupported_label_or_group"}));
                continue;
            }
            for part in group[2].split(',') {
                let num = part
                    .trim()
                    .trim_start_matches(label)
                    .trim()
                    .parse::<usize>()
                    .ok();
                let Some(i) = num.filter(|n| *n > 0 && *n <= sources.len()) else {
                    pending.push(json!({"block":pos,"number":num,"reason":"unknown_number"}));
                    continue;
                };
                let list = sources[i - 1]["body_blocks"].as_array_mut().unwrap();
                if list.last() != Some(&json!(pos)) {
                    list.push(json!(pos));
                }
                markers.push(json!({"block":pos,"group":ordinal+1,"source_number":i}));
                count += 1;
            }
        }
    }
    for s in &sources {
        if s["reference_block"].is_null() || s["body_blocks"] == json!([]) {
            pending.push(json!({"number":s["number"],"reason":if s["reference_block"].is_null() {"missing_reference"} else {"no_body_marker"}}));
        }
    }
    json!({"input":if papers.is_empty() {"no_papers"} else {"metadata_and_abstract"},
        "claim_verification":"pending","markers":markers,
        "label":label,"marker_count":count,"sources":sources,"issues":pending})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_and_boundary() {
        let papers: Vec<Paper> =
            serde_json::from_str(include_str!("../resources/wednesday-materials.json")).unwrap();
        let md = format!(
            "[자료 1, 2] [자료 2, 자료 1]\n## 📚 기술 자료\n[자료 1] [원문]({})\n[자료 2] [원문]({})\n---\n[자료 3]",
            papers[0].doi, papers[1].doi
        );
        let result = record(&crate::notion::blocks(&md).unwrap(), &papers[..2], true);
        assert_eq!(result["marker_count"], 4);
        assert_eq!(result["issues"], json!([]));
        assert_eq!(result["sources"][1]["body_blocks"], json!([1]));
        assert!(!result.to_string().contains(&papers[0].summary));
    }
    #[test]
    fn never_guess_unresolved_citations() {
        let result = record(
            &crate::notion::blocks("[논문 0] [논문 1-3] [자료 2] [논문 5]").unwrap(),
            &[],
            false,
        );
        assert_eq!(result["marker_count"], 0);
        assert_eq!(result["issues"].as_array().unwrap().len(), 4);
    }
}
