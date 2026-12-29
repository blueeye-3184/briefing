// 블록 렌더링 규약을 검사합니다.
use super::*;

#[test]
fn long_paragraph_keeps_link_and_diagnoses_changed_target() {
    let input = format!(
        "{} [무료 전문 열람](https://example.org/private)",
        "가".repeat(1795)
    );
    let sent = blocks(&input).unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        signature(&sent[1]).1,
        vec![(
            "무료 전문 열람".into(),
            Some("https://example.org/private".into())
        )]
    );
    let mut read = sent.clone();
    read[1]["paragraph"]["rich_text"][0]["text"]["link"]["url"] =
        json!("https://example.org/other");
    let err = verify_readback(&sent, &read).unwrap_err().to_string();
    assert!(err.contains("2번 블록 1번째 링크") && err.contains("주소 일치=false"));
    assert!(!err.contains("example.org"));
}

#[test]
fn readback_preserves_text_and_link_ranges_across_node_merges() {
    let url = "https://example.org/paper";
    let paragraph = |nodes| vec![block("paragraph", nodes)];
    let linked = |s: &str| json!({"type":"text","text":{"content":s,"link":{"url":url}}});
    let sent = paragraph(vec![
        text("본문"),
        text("\n"),
        text("다음"),
        linked("출처"),
        linked("1"),
    ]);
    let read = paragraph(vec![text("본문\n다음"), linked("출처1")]);
    verify_readback(&sent, &read).unwrap();
    for (actual, field) in [
        (paragraph(vec![text("본문다음"), linked("출처1")]), "텍스트"),
        (paragraph(vec![text("본문\n다음출"), linked("처1")]), "링크"),
        (paragraph(vec![text("본문\n다음출처1")]), "링크"),
        (vec![block("heading_1", vec![text("제목")])], "종류"),
    ] {
        let message = verify_readback(&sent, &actual).unwrap_err().to_string();
        assert!(message.contains("1번") && message.contains(field));
    }
}
// 기존 운영 코드가 생성한 블록 JSON과 글자 단위로 대조합니다.
#[test]
fn python_parity() {
    // 커밋된 fixture이므로 Python 실행 환경이 필요하지 않습니다.
    let v: Value = serde_json::from_str(include_str!("../fixtures/notion-parity.json")).unwrap();
    // 제목·목록·링크·긴 한글 문단을 한 번에 비교합니다.
    assert_eq!(
        json!(blocks(v["content"].as_str().unwrap()).unwrap()),
        v["blocks"]
    );
}
// 본문 병합 시 링크가 모두 유지되는지 검사합니다.
#[test]
fn budget() {
    // 90블록을 넘는 97개 항목을 생성합니다.
    let input = (0..97)
        .map(|i| format!("- 문단 {i} [근거](https://example.org/{i})"))
        .collect::<Vec<_>>()
        .join("\n");
    // 압축 결과에서 링크 순서와 수를 확인합니다.
    let compact = blocks(&input).unwrap();
    // Notion 요청당 상한을 준수합니다.
    assert!(compact.len() <= 90);
    // 마지막 링크까지 보존됐는지 확인합니다.
    let links: Vec<_> = compact
        .iter()
        .flat_map(|b| signature(b).1)
        .filter_map(|(_, u)| u)
        .collect();
    // 순서와 URL 모두 입력과 일치해야 합니다.
    assert_eq!(
        links,
        (0..97)
            .map(|i| format!("https://example.org/{i}"))
            .collect::<Vec<_>>()
    );
    // 제목은 임의로 병합하거나 제거할 수 없습니다.
    assert!(blocks(&["# 제목"; 91].join("\n")).is_err());
}

// 완성본과 부분본을 구분해 재실행 시 중복 발행을 방지합니다.
#[test]
fn existing_report() {
    // 새로운 Rust 게시본과 기존 Python 게시본이 공유하는 구조입니다.
    let full = blocks(
        "본문\n## 참고문헌\n1. [DOI](https://doi.org/10.1000/test)\n- **Model Used**: models/test",
    )
    .unwrap();
    // 본문, 출처, 감사 꼬리말 모두 있어야 합니다.
    assert!(verify_existing(&full).is_ok());
    // 마지막 단계가 빠진 페이지를 완료 처리할 수 없습니다.
    assert!(verify_existing(&full[..3]).is_err());
    // 자료가 없는 날도 명시적 결손 보고와 꼬리말이 있어야 합니다.
    assert!(
        verify_existing(
            &blocks("본문\n## DEFICIT REPORT\n0/10건\n- **Model Used**: test").unwrap()
        )
        .is_ok()
    );
}

#[test]
fn actual_payload_limits() {
    let long = "가".repeat(14033);
    let out = blocks(&long).unwrap();
    assert_eq!(
        out.iter()
            .flat_map(|b| signature(b).1)
            .map(|(s, _)| s)
            .collect::<String>(),
        long
    );
    assert!(blocks(&"[a](https://x.io)".repeat(101)).is_err());
    assert!(blocks(&"가".repeat(1800 * 91)).is_err());
    assert!(blocks(&"\u{0001}".repeat(90000)).is_err());
}

#[test]
fn twenty_thousand_korean_chars() {
    let sample = include_str!("../fixtures/briefing-size-sample.md").replace("\r\n", "\n");
    let dense = format!("{}\n\n", sample.trim())
        .repeat(40)
        .chars()
        .take(20_000)
        .collect::<String>();
    let grouped = blocks(&dense).unwrap();
    assert!(grouped.len() <= 90);
    let original = dense.matches("분석 방법과 해석의 한계").count();
    assert_eq!(
        grouped
            .iter()
            .flat_map(|b| signature(b).1)
            .map(|(text, _)| text.matches("분석 방법과 해석의 한계").count())
            .sum::<usize>(),
        original
    );
    let prose = dense.replace("### ", "").replace("## ", "");
    let body = prose
        .chars()
        .chain("기준 문장입니다. ".chars().cycle())
        .take(20_000)
        .collect::<String>();
    let refs = (1..=10)
        .map(|i| format!("\n{i}. [자료 {i}](https://doi.org/10.1234/example{i}) · Journal of BIM"))
        .collect::<String>();
    let doc = format!("## 요약\n{body}\n## 기술 자료\n{refs}\nModel Used · test");
    let rows = blocks(&doc).unwrap();
    let json = json!({"parent":{"page_id":"00000000-0000-0000-0000-000000000000"},"properties":{"title":{"title":[{"text":{"content":"시험 브리핑"}}]}},"children":rows});
    println!(
        "본문 {}자, {}블록, {} bytes, 제목 반복형 {:?}",
        body.chars().count(),
        rows.len(),
        serde_json::to_vec(&json).unwrap().len(),
        blocks(&dense).map(|v| v.len())
    );
    assert_eq!(
        rows.iter()
            .flat_map(|b| signature(b).1)
            .filter(|(_, url)| url.is_some())
            .count(),
        10
    );
    verify_existing(&rows).unwrap();
}

#[test]
fn compact_references_and_formatting() {
    let mut raw =
        "\n```\n설계 → 검증\n```\n| 구분 | 결과 |\n| :--- | --- |\n| **기술** | 10 |\n".to_owned();
    for i in 1..=100 {
        raw.push_str(&format!(
            "[자료 {i}] **제목** [원문](https://example.org/{i})\n"
        ));
    }
    let nodes = blocks(&raw).unwrap();
    let all = nodes
        .iter()
        .flat_map(|b| signature(b).1)
        .map(|(s, _)| s)
        .collect::<String>();
    assert!(all.contains("설계 → 검증") && all.contains("기술 — 10"));
    assert!(!all.contains("**") && !all.contains('`') && !all.contains('|'));
    assert!(all.contains("[자료 100] 제목 원문"));
    assert!(nodes.iter().any(|b| {
        b["paragraph"]["rich_text"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["annotations"]["bold"] == true)
    }));
}
