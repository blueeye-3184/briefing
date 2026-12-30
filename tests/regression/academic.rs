// 내부 후보 검증 함수를 외부 요청 없이 검사합니다.
use super::*;
// 유효한 OA 자료의 최소 레코드입니다.
fn sample() -> Value {
    // 실제 서비스에서 읽는 필드만 채웁니다.
    json!({"title":"BIM","doi":"https://doi.org/10.0000/test","primary_location":{"source":{"type":"journal","display_name":"Journal"}},"best_oa_location":{"is_oa":true,"version":"acceptedVersion","license":"cc-by","pdf_url":"https://example.org/paper"},"abstract_inverted_index":{"검증":[1],"초록":[0]}})
}
// 참조 계약의 조건 하나라도 빠지면 후보에서 제외합니다.
#[test]
fn strict_metadata() {
    // 역색인에서 단어 순서를 복원합니다.
    assert_eq!(candidate(&sample(), false).unwrap().summary, "초록 검증");
    // 각 조건을 독립적으로 위반해 필터를 검증합니다.
    for (field, val) in [
        ("/doi", json!("")),
        ("/title", Value::Null),
        ("/best_oa_location/license", json!("closed")),
        ("/best_oa_location/is_oa", json!(false)),
        ("/best_oa_location/pdf_url", json!("")),
        ("/abstract_inverted_index", json!({})),
        ("/best_oa_location/version", json!("submittedVersion")),
    ] {
        // 매번 정상 레코드에서 시작합니다.
        let mut input = sample();
        // 대상 필드만 변경합니다.
        *input.pointer_mut(field).unwrap() = val;
        // 엄격한 판정에서 거부되어야 합니다.
        assert!(candidate(&input, false).is_none(), "{field}");
    }
    // 철회 자료도 제외합니다.
    let mut revoked = sample();
    // 수요일 정책도 철회 자료는 받을 수 없습니다.
    revoked["is_retracted"] = json!(true);
    // 실제 필터 결과를 확인합니다.
    assert!(candidate(&revoked, true).is_none());
}
// 수요일 기술자료는 저널 제한을 완화합니다.
#[test]
fn wednesday_material() {
    // 주중 일반 모드와 동일한 입력을 사용합니다.
    let mut paper = sample();
    // 컨퍼런스 자료로 변경합니다.
    paper["primary_location"]["source"]["type"] = json!("conference");
    // 평일에는 거부됩니다.
    assert!(candidate(&paper, false).is_none());
    // 수요일에는 후보로 허용합니다.
    assert!(candidate(&paper, true).is_some());
    // HTML·폭·공백 차이가 제목 불일치를 만들지 않아야 합니다.
    assert_eq!(normalized("  ＢIM &amp;   OA "), normalized("bim & OA"));
}
fn registered() -> Value {
    json!({"DOI":"10.0000/TEST","title":["BIM"],"type":"journal-article","year":2026,"author":{"family":"Kim","given":"Min"}})
}

#[test]
fn title_score_never_auto_cites_a_near_match() {
    let mut paper = candidate(&sample(), false).unwrap();
    paper.title = "가나다라마바사아자차".into();
    paper.authors = vec!["Min Kim".into()];
    paper.year = Some(2026);
    let mut m = registered();
    for (title, grade) in [
        ("가나다라마바사아자차", Grade::Verified),
        ("가나다라마바사아자카", Grade::HighConfidence),
        ("가나다라마바사아카타", Grade::NeedsReview),
        ("다른 제목", Grade::Rejected),
    ] {
        m["title"][0] = json!(title);
        assert_eq!(review::classify(&paper, &m, false).0, grade);
    }
    m["title"][0] = json!("가나다라마바사아자카");
    m["year"] = json!(2025);
    assert_eq!(review::classify(&paper, &m, false).0, Grade::NeedsReview);
    m["year"] = json!(2026);
    m["author"] = Value::Null;
    assert_eq!(review::classify(&paper, &m, false).0, Grade::NeedsReview);
}

#[test]
fn duplicate_and_unverified_items_stay_out_of_citations() {
    let mut no_doi = sample();
    no_doi["doi"] = Value::Null;
    no_doi["id"] = json!("https://openalex.org/W123");
    let mut preprint = sample();
    preprint["doi"] = json!("https://doi.org/10.0000/preprint");
    preprint["type"] = json!("preprint");
    let mut missing = sample();
    missing["doi"] = json!("https://doi.org/10.0000/unavailable");
    let mut other = sample();
    other["doi"] = json!("https://doi.org/10.0000/mismatch");
    let mut repeated = sample();
    repeated["doi"] = json!("https://doi.org/10.0000/TEST");
    let mut calls = 0;
    let (papers, review) = assess(
        vec![
            no_doi.clone(),
            no_doi,
            preprint,
            missing,
            other,
            sample(),
            repeated,
        ],
        false,
        &History::default(),
        |p| {
            calls += 1;
            (!p.doi.ends_with("unavailable")).then(registered)
        },
    );
    assert_eq!(calls, 3);
    assert_eq!(papers.len(), 1);
    assert_eq!(papers[0].title, "BIM");
    assert_eq!(
        review
            .iter()
            .map(|v| v["grade"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["NoDoi", "Preprint", "Unverified", "Rejected", "Verified"]
    );
    assert_eq!(review[4]["pdf_url"], "https://example.org/paper");
    assert!(review[4]["landing_page_url"].is_null());
}

#[test]
fn crossref_type_and_retraction_safety() {
    let p = candidate(&sample(), false).unwrap();
    let mut m = registered();
    m["type"] = json!("posted-content");
    assert_eq!(review::classify(&p, &m, true).0, Grade::Preprint);
    m["type"] = json!("report");
    assert_eq!(review::classify(&p, &m, false).0, Grade::Rejected);
    assert_eq!(review::classify(&p, &m, true).0, Grade::Verified);
    let mut revoked = sample();
    revoked["is_retracted"] = json!(true);
    let (papers, review) = assess(vec![revoked, sample()], false, &History::default(), |_| {
        panic!("revoked DOI")
    });
    assert!(papers.is_empty());
    assert_eq!(review[0]["grade"], "Rejected");
}

#[test]
fn uncited_first_then_least_frequent_and_oldest() {
    let mut h = History::default();
    let mut rows = Vec::new();
    for i in 0..13 {
        let mut row = sample();
        let id = format!("https://doi.org/10.0000/{i}");
        row["doi"] = json!(id);
        let date = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        match i {
            0 => {
                h.cited.insert(id, vec![date(15), date(8)]);
            }
            1 => {
                h.cited.insert(id, vec![date(22)]);
            }
            2 => {
                h.cited.insert(id, vec![date(1)]);
            }
            _ => {}
        }
        rows.push(row);
    }
    let (papers, items) = assess(rows, false, &h, |p| {
        if p.doi.ends_with("/3") {
            return None;
        }
        let mut m = registered();
        m["DOI"] = json!(p.doi.trim_start_matches("https://doi.org/"));
        Some(m)
    });
    assert_eq!(papers.len(), 10);
    assert!(papers[0].doi.ends_with("/4"));
    assert!(papers[9].doi.ends_with("/2"));
    assert_eq!(items[0]["grade"], "Unverified");
    assert_eq!(items[11]["grade"], "NotChecked");
    assert_eq!(items[12]["prior_count"], 2);
}

#[test]
fn alternate_topic_results_without_relaxing_verification() {
    assert!(!green_building(
        "Comparative Analysis of Construction Technology Content in Textbooks"
    ));
    assert!(!green_building("친환경 농산물 구매 의도"));
    assert!(green_building("Mass-Timber Buildings"));
    assert!(green_building("현대 황토 건축"));
    for title in [
        "CLT panels",
        "집성재의 강도",
        "목구조 접합부",
        "Glulam joints",
        "직교집성판",
    ] {
        assert!(green_building(title), "{title}");
    }
    assert!(!green_building("CLT in language teaching"));
    let rows = (0..5)
        .map(|i| {
            let mut row = sample();
            row["doi"] = json!(format!("https://doi.org/10.0000/{i}"));
            row["topic_position"] = json!(i % 2);
            row["off_topic"] = json!(i == 4);
            row
        })
        .collect();
    let (papers, review) = assess(rows, false, &History::default(), |p| {
        let mut m = registered();
        m["DOI"] = json!(p.doi.trim_start_matches("https://doi.org/"));
        Some(m)
    });
    assert_eq!(papers.len(), 4);
    assert!(papers[1].doi.ends_with("/2"));
    assert_eq!(review[2]["check"]["reason"], "topic_mismatch");
}

#[test]
fn daily_discovery_does_not_require_notion_history() {
    assert_eq!(
        daily_topics(&Selection::Daily, "화요일"),
        Some(["mass timber buildings", "rammed earth"])
    );
    assert_eq!(daily_topics(&Selection::Standalone, "화요일"), None);
    assert_eq!(
        daily_topics(&Selection::Published(&HashSet::new()), "화요일"),
        None
    );
}
