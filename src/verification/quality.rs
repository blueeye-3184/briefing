//! 등급은 개별 항목의 확인 근거에만 적용한다. 수치 검색만으로 A/B가 될 수 없다.
use super::*;
use anyhow::{Result, ensure};

pub(super) fn grade(report: &mut Value) {
    let body = report["body_sha256"].as_str().unwrap().to_owned();
    for (i, row) in report["items"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        row["id"] = json!(hash(&format!("{body}:{}:{i}", row)));
        row["grade"] = json!(if row["status"] == "ERROR" {
            "F"
        } else if row["kind"] == "corpus" {
            "INPUT"
        } else if row["status"] == "PASS" || row["status"] == "WARNING" {
            "C"
        } else if row["sources"].as_array().is_some_and(|s| !s.is_empty()) {
            "D"
        } else {
            "UNLINKED"
        });
    }
    summarize(report)
}

fn summarize(report: &mut Value) {
    let rows = report["items"].as_array().unwrap();
    let mut counts = json!({});
    for grade in ["A", "B", "C", "D", "F", "UNLINKED", "INPUT"] {
        counts[grade] = json!(rows.iter().filter(|r| r["grade"] == grade).count());
    }
    let numbers: Vec<_> = rows.iter().filter(|r| r["kind"] == "quantity").collect();
    let indexed = numbers
        .iter()
        .filter(|r| r["pdf_candidates"].is_object())
        .count();
    let cited = numbers
        .iter()
        .filter(|r| r["sources"].as_array().is_some_and(|s| !s.is_empty()))
        .count();
    let located = numbers
        .iter()
        .filter(|r| r["evidence"]["number"].is_number() || r["review"].is_object())
        .count();
    let rate = |n: usize| {
        if numbers.is_empty() {
            Value::Null
        } else {
            json!((10000. * n as f64 / numbers.len() as f64).round() / 100.)
        }
    };
    let inherited = numbers
        .iter()
        .filter(|r| r["inherited_from"].is_number())
        .count();
    report["quality"] = json!({"grades":counts,"quantities":numbers.len(),"linked":cited,"inherited":inherited,"located":located,
        "linked_pct":rate(cited),"located_pct":rate(located),"pdf_candidate_items":indexed});
}

// 별도 원문 검토 기록은 보고서 사본에만 반영한다. 자동 게시 판단은 수정하지 않는다.
pub fn apply_manual(mut report: Value, index: &Value, reviews: &Value) -> Result<Value> {
    let rows = report["items"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("검토 항목 없음"))?;
    for review in reviews
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("판정 배열 필요"))?
    {
        let nonempty = |k: &str| review[k].as_str().is_some_and(|s| !s.trim().is_empty());
        ensure!(
            ["id", "doi", "sha256", "reviewer", "basis"]
                .iter()
                .all(|k| nonempty(k)),
            "원문 확인 기록 누락"
        );
        let row = rows
            .iter_mut()
            .find(|r| r["id"] == review["id"])
            .ok_or_else(|| anyhow::anyhow!("대상 주장 불일치"))?;
        ensure!(
            row["grade"] != "F" && row["review"].is_null(),
            "오류·중복 판정은 승격 불가"
        );
        let pdf = index
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| {
                x["doi"] == review["doi"]
                    && x["sha256"] == review["sha256"]
                    && x["status"] == "INDEXED"
            })
            .ok_or_else(|| anyhow::anyhow!("PDF 버전 불일치"))?;
        let source = &row["pdf_candidates"];
        ensure!(
            source["sha256"] == pdf["sha256"]
                && source["positions"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|p| p["page"] == review["page"])),
            "주장의 PDF 위치 불일치"
        );
        ensure!(
            review["page"].as_u64().is_some_and(|n| n > 0)
                && pdf["pages"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|p| p["page"] == review["page"])),
            "확인할 페이지 없음"
        );
        let grade = match (nonempty("table"), nonempty("conditions")) {
            (true, true) => "A",
            _ => "B",
        };
        row["review"] = review.clone();
        row["grade"] = json!(grade);
    }
    summarize(&mut report);
    Ok(report)
}
