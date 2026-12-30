//! 공개 합성 시험만 실행한다. 실제 브리핑이나 게시용 계정은 읽지 않는다.
use super::*;
use crate::verification::scan;
use anyhow::{Result, ensure};

type Case = [String; 5];
fn cases(validation: bool) -> (Vec<Case>, Vec<Paper>) {
    let cases: Vec<Case> = serde_json::from_str(if validation {
        include_str!("../../resources/verification-validation.json")
    } else {
        include_str!("../../resources/verification-cases.json")
    })
    .unwrap();
    let papers = cases
        .iter()
        .enumerate()
        .map(|(i, c)| Paper {
            title: format!("Synthetic evidence {}", i + 1),
            authors: vec![],
            journal: String::new(),
            year: None,
            doi: format!("fixture-{}", i + 1),
            oa_url: String::new(),
            pdf_url: None,
            summary: c[2].clone(),
            oa_license: String::new(),
            oa_version: String::new(),
        })
        .collect();
    (cases, papers)
}
fn batch(cases: &[Case], phase: usize) -> String {
    cases
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{} [논문 {}]", c[3 + (i + phase) % 2], i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}
fn judge(cases: &[Case], phase: usize, r: &Value, v: &Value) -> Vec<Value> {
    cases.iter().enumerate().map(|(i,c)|{
        let local=r["items"].as_array().unwrap().iter().filter(|x|x["line"]==i+1)
            .filter_map(|x|match x["status"].as_str()?{"ERROR"=>Some(2),"PENDING"=>Some(1),_=>None}).max().unwrap_or(0);
        let ai=v["findings"].as_array().into_iter().flatten().find(|x|x["line"]==i+1)
            .map_or(0,|x|if x["reason"]=="PENDING"{1}else{2});
        json!({"kind":c[1],"tier":c[0],"invalid":(i+phase).is_multiple_of(2),"rust":local,"model":ai,"combined":local.max(ai)})
    }).collect()
}
fn metrics(rows: &[Value], field: &str) -> Value {
    let mut summary = json!({});
    for group in ["critical", "general", "normal"] {
        let items: Vec<_> = rows
            .iter()
            .filter(|x| {
                if group == "normal" {
                    x["invalid"] == false
                } else {
                    x["invalid"] == true && x["tier"] == group
                }
            })
            .collect();
        let rejected = items.iter().filter(|x| x[field] == 2).count();
        let pending = items.iter().filter(|x| x[field] == 1).count();
        let alerts = pending + rejected;
        summary[group] = json!({"n":items.len(),"rejected":rejected,"pending":pending,"alerts":alerts,
        "alert_percent":(10000.*alerts as f64/items.len() as f64).round()/100.});
    }
    summary
}
pub fn run(validation: bool) -> Result<()> {
    let client = crate::run::http()?;
    let key = std::env::var("GEMINI_API_KEY")?;
    ensure!(!key.trim().is_empty(), "Gemini 키 누락");
    let reviewers_to_test = match std::env::var("EVALUATE_MODEL") {
        Ok(name) => vec![
            *MODELS
                .iter()
                .find(|m| **m == name)
                .ok_or_else(|| anyhow::anyhow!("Unknown evaluation model"))?,
        ],
        Err(_) => semantic::reviewers(""),
    };
    let dir = std::path::Path::new(if validation {
        "artifacts/validation"
    } else {
        "artifacts/benchmark"
    });
    let mut audit = Audit::in_dir(&crate::schedule::ReportDate::today(), dir)?;
    audit.stage = "SEMANTIC_REVIEW";
    let (cases, papers) = cases(validation);
    let evidence = Evidence::new(&papers);
    let mut rows = Vec::new();
    let mut reviewers = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(360);
    for phase in 0..2 {
        let body = batch(&cases, phase);
        let local = scan(&body, &papers, false, &evidence);
        let verdict = semantic::review(
            &body,
            &papers,
            &reviewers_to_test,
            deadline,
            &mut audit,
            &mut |model, prompt, end, a| call(&client, &key, model, prompt, end, a),
        )?;
        reviewers.push(verdict["reviewer_model"].clone());
        rows.extend(judge(&cases, phase, &local, &verdict));
    }
    let result = json!({"reviewers":reviewers,"rust":metrics(&rows,"rust"),"model":metrics(&rows,"model"),
        "combined":metrics(&rows,"combined"),"cases":rows});
    audit.write_review("evaluation.json", &result)?;
    audit.data["run"]["status"] = json!("BENCHMARK_COMPLETE");
    audit.save()?;
    println!("{}", result["combined"]);
    Ok(())
}
#[test]
fn benchmark_controls() {
    let (cases, papers) = cases(false);
    let e = Evidence::new(&papers);
    let mut rows = Vec::new();
    for phase in 0..2 {
        let r = scan(&batch(&cases, phase), &papers, false, &e);
        rows.extend(judge(&cases, phase, &r, &Value::Null));
    }
    let m = metrics(&rows, "rust");
    assert_eq!(m["normal"]["alerts"], 0, "{rows:?}");
    for item in rows.iter().filter(|x| x["invalid"] == true) {
        assert_ne!(item["rust"], 0, "{item}")
    }
    assert_eq!(m["critical"]["rejected"], 7);
}
#[test]
fn reviewer_never_authors() {
    for m in MODELS {
        let r = semantic::reviewers(m);
        assert_eq!(r.len(), MODELS.len() - 1);
        assert!(!r.contains(&m));
    }
}
