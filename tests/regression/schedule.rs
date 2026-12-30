// 이전 배포와 요일별 주제·검색어·폴더를 비교합니다.
use super::*;

#[test]
fn latest_due_slot_uses_original_creation_time() {
    assert!(
        include_str!("../../.github/workflows/daily_briefing.yml").contains("cron: '17 23 * * *'")
    );
    for (created, date, delay) in [
        ("2026-12-15T16:52:02Z", "2026-12-15", 63302),
        ("2026-12-25T03:12:21Z", "2026-12-25", 14121),
        ("2027-01-01T08:16:59+09:00", "2026-12-31", 86399),
        ("2026-12-31T23:17:00Z", "2027-01-01", 0),
    ] {
        let slot = Schedule::for_edition(created, true).unwrap();
        assert_eq!(slot.date.0.to_string(), date);
        assert_eq!((slot.created - slot.due).num_seconds(), delay);
    }
    assert!(Schedule::from_created("").is_err());
    let late = Schedule::for_edition("2027-01-01T00:10:00+09:00", false).unwrap();
    assert_eq!(late.date.0.to_string(), "2026-12-31");
    assert_eq!(late.due.to_rfc3339(), "2026-12-31T18:17:00+09:00");
    let evening = Schedule::for_edition("2026-12-31T09:17:00Z", false).unwrap();
    assert_eq!(evening.due, evening.created);
}
// 7일을 모두 검증하는 비게시 비교 실행입니다.
#[test]
fn full_week_parity() {
    // Python 운영 코드에서 추출한 기준값입니다.
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../fixtures/schedule-parity.json")).unwrap();
    // 주간 모든 요일이 포함되어야 합니다.
    assert_eq!(cases.len(), 7);
    // 고정된 주간 자료를 순회합니다.
    for case in cases {
        // 전일·익일에 실행해도 지정일이 유지됩니다.
        let date = ReportDate::parse(case["date"].as_str().unwrap()).unwrap();
        // 기존 일자별 제목을 정확히 재현합니다.
        assert_eq!(date.title(), case["title"]);
        // 월·주 폴더 구조를 재현합니다.
        assert_eq!(serde_json::json!(date.folders()), case["folders"]);
        // 검색 범위의 회귀를 방지합니다.
        assert_eq!(serde_json::json!(date.day().2), case["keywords"]);
    }
    // 유효하지 않은 일자는 발행 전에 거부합니다.
    assert!(ReportDate::parse("2026-02-31").is_err());
}
