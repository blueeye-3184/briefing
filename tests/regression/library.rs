use super::*;

#[test]
fn only_references_and_unique_dois() {
    let blocks=crate::notion::blocks("[본문](https://doi.org/10.1/body)\n## 참고문헌\n[DOI](https://doi.org/10.1/aBC) [자료](https://doi.org/10.1/abc) [링크](https://example.org)").unwrap();
    assert_eq!(
        citations(&blocks),
        HashSet::from(["https://doi.org/10.1/abc".into()])
    );
}
#[test]
fn preserve_analysis_and_existing_links() {
    let date = ReportDate::parse("2026-12-29").unwrap();
    let props = json!({"관련 브리핑":{"rich_text":[link("a",&date)]},"연구 주제":{"multi_select":[{"name":topic(&date),"id":"tag"}]},"분석 상태":{"select":{"name":"완료"}}});
    assert_eq!(update_links(&props, "a", &date).unwrap(), json!({}));
    let changes = update_links(&props, "b", &ReportDate::parse("2026-12-30").unwrap()).unwrap();
    assert_eq!(
        changes["관련 브리핑"]["rich_text"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(changes["연구 주제"]["multi_select"][0]["id"], "tag");
    assert!(changes.get("분석 상태").is_none());
    assert!(changes.get("원문 PDF").is_none());
}
#[test]
fn license_and_text_limits() {
    assert!(eligible("cc-by-nc"));
    assert!(!eligible("cc-by-unknown"));
    let long = "📚한".repeat(1100);
    let chunks = text(&long);
    assert_eq!(chunks.as_array().unwrap().len(), 3);
    assert_eq!(
        chunks
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["text"]["content"].as_str().unwrap())
            .collect::<String>(),
        long
    );
}
