// 공급자별 원본 fixture를 외부 연결 없이 검사합니다.
use super::*;
// 통계·RSS·HTML·공고 JSON이 같은 검증 경로로 들어갑니다.
#[test]
fn adapters() {
    // 기존 fixture로 각 어댑터의 자료 수를 대조합니다.
    for (idx, body, n) in [
        // 국가통계포털은 두 지역의 지표를 제공합니다.
        (0, include_str!("../fixtures/kosis_fixture.json"), 2),
        // 한국부동산원의 한 건을 정규화합니다.
        (1, include_str!("../fixtures/reb_fixture.json"), 1),
        // 공공데이터포털 거래가입니다.
        (2, include_str!("../fixtures/data_go_kr_fixture.json"), 1),
        // XML에서는 상세 URL 엔티티를 복원합니다.
        (3, include_str!("../fixtures/molit_fixture.xml"), 1),
        // 지자체 게시판의 제목과 날짜를 연결합니다.
        (4, include_str!("../fixtures/board_fixture.html"), 2),
        // 김천시에도 동일한 표 파서를 적용합니다.
        (5, include_str!("../fixtures/board_fixture.html"), 2),
        // IRIS에는 정정 및 미검증 공고가 있습니다.
        (6, include_str!("../fixtures/iris_fixture.json"), 3),
        // KAIA 상세 링크는 공고 ID로 복원할 수 있습니다.
        (
            7,
            r#"{"items":[{"ancmNm":"스마트건설","ancmId":"99","ancmDe":"2026-03-21","detail_verified":true}]}"#,
            1,
        ),
    ] {
        // 소스별 스키마 오류는 테스트 실패입니다.
        let rows = parse(idx, body).unwrap();
        // 빈 배열을 성공으로 오인하지 않도록 수를 비교합니다.
        assert_eq!(rows.len(), n, "{}", SOURCES[idx].0);
        // 각 레코드에 이름과 출처 주소가 있어야 합니다.
        assert!(
            rows.iter()
                .all(|r| !r.title.is_empty() && r.url.starts_with("https://"))
        );
        // 실제 관측값을 검증합니다.
        match idx {
            0 => assert!(rows[0].excerpt.contains("0.15")),
            1 => assert!(rows[0].excerpt.contains("98.4")),
            2 => assert!(rows[0].excerpt.contains("35,000")),
            3 => assert!(rows[0].url.contains("&id=")),
            6 => {
                assert_eq!(rows[1].metadata["supersedes"], "IRIS-2026-BASE");
                assert_eq!(rows[2].metadata["list_only_unverified"], true);
            }
            _ => {}
        }
    }
}
// 신뢰할 수 없는 도메인·샘플 데이터·잘못된 날짜를 거부합니다.
#[test]
fn source_boundaries() {
    // 공식 호스트의 하위 도메인만 허용됩니다.
    assert!(domain("www.gc.go.kr", "gc.go.kr"));
    // 접미사 가장을 거부합니다.
    assert!(!domain("fakegc.go.kr", "gc.go.kr"));
    // 샘플 통계를 실제 공식 실적으로 세지 않습니다.
    assert!(parse(1, r#"{"is_sample":true,"data":[]}"#).is_err());
    // 잘못된 거래일을 검출합니다.
    assert!(parse_date("2026-02-31").is_none());
    // 연월 형식의 통계 기준일을 보존합니다.
    assert_eq!(parse_date("202603").unwrap().to_string(), "2026-03-01");
}
#[test]
fn current_notice_links() {
    let html =
        include_str!("../fixtures/board_fixture.html").replace("href=", "href=\"#\" data-action=");
    assert_eq!(parse(4, &html).unwrap().len(), 2);
    let kict = r#"<div id="listView"><ul><li class="title"><a href="/board.es?list_no=321" title="건축 신기술">자료</a></li><li aria-title="작성일자">2026-12-29</li></ul></div>"#;
    let rows = parse(8, kict).unwrap();
    assert!(rows[0].url.contains("act=view&list_no=321"));
    assert_eq!(rows[0].title, "건축 신기술");
    assert!(
        parse(
            8,
            &kict.replace("/board.es", "https://example.org/board.es")
        )
        .is_err()
    );
}
