use super::*;
fn papers(text: &str) -> Vec<Paper> {
    let mut p: Vec<Paper> =
        serde_json::from_str(include_str!("../../resources/wednesday-materials.json")).unwrap();
    p.truncate(1);
    p[0].summary = text.to_owned();
    p
}
fn check(text: &str, claim: &str) -> Value {
    let p = papers(text);
    scan(claim, &p, false, &Evidence::new(&p))
}
#[test]
fn quantitative_regression() {
    for (src, claim, expected) in [
        (
            "Average operational energy reduction 84.7%",
            "운영 에너지 평균 84.7% [논문 1]",
            "PASS",
        ),
        (
            "Average operational energy reduction 84.7%",
            "운영 에너지 최대 84.7% [논문 1]",
            "ERROR",
        ),
        (
            "Average operational energy reduction 84.7%",
            "운영 에너지 평균 87.4% [논문 1]",
            "ERROR",
        ),
        ("1.8 tCO₂", "1.8 t-C [논문 1]", "ERROR"),
        ("PPD 10.93%p", "PPD 10.93% [논문 1]", "ERROR"),
        ("GWP fell 40–60%", "GWP 40~80% [논문 1]", "ERROR"),
        ("1,000 kg", "1 t [논문 1]", "PASS"),
        ("37/39", "94.87% [논문 1]", "WARNING"),
        ("37/39", "97.87% [논문 1]", "ERROR"),
        ("12 buildings", "120개 건물 [논문 1]", "ERROR"),
        ("84.67%", "84.7% [논문 1]", "WARNING"),
        ("84.7%", "84.7% [논문 2]", "ERROR"),
        ("84.7%", "84.7% [논문 0]", "ERROR"),
        ("84.7%", "84.7% [논문 1~3]", "ERROR"),
        ("none", "84.7% [논문 1]", "PENDING"),
        ("84.7%", "84.7%", "PENDING"),
        ("none", "참고 [논문 1]", "NO_CLAIMS"),
        ("GWP 45%", "PPD 45% [논문 1]", "PENDING"),
    ] {
        let r = check(src, claim);
        assert_eq!(r["status"], expected, "{src} / {claim} {r}")
    }
}

#[test]
fn candidate_never_substitutes_cited_source() {
    let mut p = papers("The ratios were 0.92 and 2.10.");
    p.extend(papers("The DIF was 1.35."));
    let check = |b: &str| {
        let r = scan(b, &p, false, &Evidence::new(&p));
        r["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["reason"] == "OTHER_SOURCE_PAIR")
            .cloned()
    };
    let alt = check("[논문 2]의 결과는 0.92와 2.1배였다.").unwrap();
    assert_eq!(alt["candidate"]["number"], 1);
    assert_eq!(alt["sources"], json!([2]));
    assert_eq!(alt["status"], "PENDING");
    assert!(check("0.92와 2.10배 [논문 1, 2]").is_none());
    assert!(check("0.92와 0.920 [논문 2]").is_none());
    assert!(check("0.92와 2.10 [논문 1]").is_none());
}
#[test]
fn corpus_count_is_separate() {
    let r = check("text", "본 브리핑은 논문 1편을 검토했다.");
    assert_eq!(r["quality"]["quantities"], 0);
    assert_eq!(r["quality"]["grades"]["INPUT"], 1);
    assert_eq!(check("text", "제공된 5편의 초록")["status"], "PENDING");
    assert_eq!(
        check("text", "논문 1편에 따르면")["items"][0]["grade"],
        "UNLINKED"
    );
}

#[test]
fn citations_scoped_to_indented_bullet() {
    let result = check(
        "GWP 12%",
        "*   **결과 [논문 1]**:\n    GWP 12%.\n    GWP 99%.\n새 문단 GWP 12%.\n    GWP 12%.",
    );
    let x = &result["items"];
    assert_eq!(x[0]["inherited_from"], 1);
    assert_eq!(x[0]["status"], "PASS");
    assert_eq!(x[1]["status"], "PENDING");
    assert_eq!(x[2]["reason"], "NO_CITATION");
    assert_eq!(x[3]["reason"], "NO_CITATION");
}

#[test]
fn change_baseline_and_denominator() {
    for (src, bad, good) in [
        (
            "Loss fell from 50% to 40%.",
            "상대적으로 10% 감소",
            "10%p 감소",
        ),
        (
            "Loss fell from 70% to 35%.",
            "상대적으로 35% 감소",
            "상대적으로 50% 감소",
        ),
        (
            "Of 50 valid samples, 40 succeeded.",
            "전체 60건 중 80% 성공",
            "유효한 50건 중 80% 성공",
        ),
        (
            "A reduction relative to steel, not concrete.",
            "콘크리트 대비 감소",
            "강재 대비 감소",
        ),
    ] {
        let bad = check(src, &format!("{bad} [논문 1]"));
        assert_eq!(bad["status"], "ERROR", "{bad}");
        let ok = check(src, &format!("{good} [논문 1]"));
        assert!(
            matches!(ok["status"].as_str(), Some("PASS" | "NO_CLAIMS")),
            "{ok}"
        );
    }
}

#[test]
fn grade_requires_bound_evidence() {
    let p = papers("PPD 10.93%.");
    let pdf = json!({"status":"INDEXED","doi":p[0].doi,"sha256":"example","pages":[{"page":14,"quantities":extract("PPD 10.93%")}]});
    let e = Evidence::with_pdf(&p, vec![pdf.clone()]);
    let r = scan("PPD 10.93% [논문 1]", &p, false, &e);
    assert_eq!(r["items"][0]["grade"], "C");
    assert_eq!(r["quality"]["linked_pct"], 100.0);
    let mut review = json!({"id":r["items"][0]["id"],"doi":p[0].doi,"sha256":"example","page":14,"reviewer":"test","basis":"text"});
    let index = json!([pdf]);
    for grade in ["B", "A"] {
        let out = quality::apply_manual(r.clone(), &index, &json!([review])).unwrap();
        assert_eq!(out["items"][0]["grade"], grade);
        review["table"] = json!("table 1");
        review["conditions"] = json!("conditions");
    }
    for (key, value) in [
        ("page", json!(15)),
        ("sha256", json!("other")),
        ("id", json!("invalid")),
    ] {
        let mut bad = review.clone();
        bad[key] = value;
        assert!(quality::apply_manual(r.clone(), &index, &json!([bad])).is_err());
    }
    assert_eq!(
        check("none", "수치 없음")["quality"]["linked_pct"],
        Value::Null
    );
    assert_eq!(
        check("PPD 10.93%p", "PPD 10.93% [논문 1]")["items"][0]["grade"],
        "F"
    );
}

#[test]
fn pdf_hits_are_candidates_only() {
    let p = papers("목재는 1.8톤의 탄소를 저장한다.");
    let mut pdf = json!({"status":"INDEXED","doi":p[0].doi,"sha256":"example"});
    pdf["pages"] =
        json!([{"page":6,"quantities":extract("1톤의 목재는 대략 1.8톤의 CO2를 저장한다.")}]);
    let e = Evidence::with_pdf(&p, vec![pdf]);
    let r = scan("목재 1.8 tCO₂ [논문 1]", &p, false, &e);
    assert_eq!(r["status"], "PENDING");
    assert_eq!(r["items"][0]["pdf_candidates"]["positions"][0]["page"], 6);
}

#[test]
fn excitation_level_is_not_the_peak_frequency() {
    let r = check(
        "Frequency fell to 0.70 Hz.",
        "최대 수준의 여진 후 0.70 Hz [논문 1]\n| 주파수 0.70 Hz [논문 1] |",
    );
    assert_eq!(r["tables"]["pending"], 0);
    assert_eq!(r["tables"]["compared"], 1);
    assert_eq!(
        check("Frequency fell to 0.70 Hz.", "최대 0.70 Hz [논문 1]")["status"],
        "PENDING"
    );
}

#[test]
fn table_pairs_are_scoped() {
    let src = "Average operational energy reduction 84.7%";
    for (term, expected) in [
        ("평균 84.7%", 0),
        ("최대 84.7%", 1),
        ("84.7%", 1),
        ("평균 87.4%", 1),
    ] {
        let r = check(
            src,
            &format!("운영 에너지 평균 84.7% [논문 1]\n|운영 에너지 {term} [논문 1]|"),
        );
        assert_eq!(r["tables"]["compared"], 1);
        assert_eq!(r["tables"]["pending"], expected, "{r}");
    }
    let mut p = papers(src);
    p.extend(papers(src));
    let r = scan(
        "운영 에너지 평균 84.7% [논문 1]\n|운영 에너지 평균 84.7% [논문 2]|",
        &p,
        false,
        &Evidence::new(&p),
    );
    assert_eq!(r["tables"]["compared"], 0);
    let r = check(
        "GWP 50%",
        "GWP 40% [논문 1]\nGWP 50% [논문 1]\n| GWP 50% [논문 1] |",
    );
    assert_eq!(r["tables"]["unpaired"], 1);
}
#[test]
fn compound_and_coordinates() {
    let mut p = papers("PPD 3%");
    p.extend(papers("한글 GWP 40–60%"));
    let out = scan("GWP 40~60% [자료 1, 자료 2]", &p, true, &Evidence::new(&p));
    let m = &out["items"][0]["evidence"];
    assert_eq!(m["number"], 2);
    assert_eq!(
        &p[1].summary[m["start"].as_u64().unwrap() as usize..m["end"].as_u64().unwrap() as usize],
        "40–60%"
    );
}

#[test]
fn cement_not_strength() {
    let r = check(
        "Cement at 10% gave about 2.8 times this strength but 59 times the emissions and 74% higher material cost.",
        "황토의 강도와 내구성을 높이기 위해 시멘트를 혼합(예: 10%)할 경우 [논문 1]",
    );
    assert_eq!(r["status"], "PASS");
}

#[test]
fn distinguish_strength_and_emissions() {
    let r = check(
        "Cement at 10% gave about 2.8 times this strength but 59 times the emissions.",
        "시멘트 10% 시 강도 2.8배, 배출량 59배 [논문 1]",
    );
    assert_eq!(r["pass"], 3, "{r}");
}

#[test]
fn method_causality_and_conditions() {
    for (src, bad, good, code) in [
        (
            "A critical narrative review",
            "메타 분석",
            "비판적 서술형 문헌고찰",
            "REVIEW_METHOD",
        ),
        (
            "Infiltration may contribute.",
            "침기에 기인합니다",
            "침기가 기여했을 수 있다",
            "CAUSAL_STRENGTH",
        ),
        (
            "HVAC-off heat transfer",
            "대류 열전달 계수는 두 배",
            "HVAC 비가동 시 대류 열전달 계수는 두 배",
            "HVAC_OFF",
        ),
        (
            "In cold-climate projects temporary heating 52–60%",
            "임시 난방 52~60%",
            "한랭지 임시 난방 52~60%",
            "COLD_CLIMATE",
        ),
        (
            "Ergodic simulation",
            "실제 관측됐다",
            "에르고딕 모의 결과",
            "SIMULATION_AS_OBSERVATION",
        ),
        (
            "MAE compared with manual calculation",
            "열저항 법규 대비",
            "열저항 수작업 계산 대비",
            "COMPARATOR",
        ),
        (
            "Correlation analysis",
            "인과관계를 입증했다",
            "인과관계는 확인되지 않았다",
            "CAUSAL_STRENGTH",
        ),
    ] {
        for (claim, flag) in [(bad, true), (good, false)] {
            let v = check(src, &format!("{claim} [논문 1]"));
            assert_eq!(
                v["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["reason"] == code),
                flag,
                "{v}"
            );
        }
    }
}
