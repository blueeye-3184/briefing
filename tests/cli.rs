// 실제 빌드된 CLI로 운영 명령의 실패·검증 경로를 검사합니다.
use std::{fs, process::Command};
// 지정일 복구에서 잘못된 날짜로 외부 접속을 시작하지 않습니다.
#[test]
fn invalid_recovery_date() {
    // 네트워크 API를 호출하기 전에 날짜 해석이 실패해야 합니다.
    let status = Command::new(env!("CARGO_BIN_EXE_daily-briefing"))
        .args(["run", "2026-02-31"])
        .output()
        .unwrap();
    // 운영자는 종료 코드로 오류를 확인할 수 있습니다.
    assert!(!status.status.success());
}
// 설정 누락도 manifest에 최종 실패 상태를 남깁니다.
#[test]
fn failed_preflight_creates_artifacts() {
    // 별도의 임시 작업 폴더에서 로컬 .env를 분리합니다.
    let dir = std::env::temp_dir().join(format!("briefing-cli-{}", std::process::id()));
    // 이전 운영 산출물을 건드리지 않습니다.
    fs::create_dir_all(&dir).unwrap();
    // 모든 운영 키를 제거하고 실제 명령을 실행합니다.
    let out = Command::new(env!("CARGO_BIN_EXE_daily-briefing"))
        .current_dir(&dir)
        .env("NOTION_TOKEN", "")
        .env("PARENT_PAGE_ID", "")
        .env("GEMINI_API_KEY", "")
        .env("SLACK_WEBHOOK_URL", "")
        .args(["run", "2026-12-07"])
        .output()
        .unwrap();
    // 인증 누락은 운영 실패로 반환합니다.
    assert!(!out.status.success());
    // Actions에서 읽는 것과 같은 JSON을 재조회합니다.
    let m: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("artifacts/manifest.json")).unwrap()).unwrap();
    // 필수 종료 상태와 시간이 기록돼야 합니다.
    assert_eq!(m["run"]["status"], "FAILED");
    assert!(m["run"]["finished_at"].is_string());
    assert_eq!(m["notion"]["status"], "NOT_STARTED");
    // 파일 및 임시 디렉터리를 제한된 범위에서 정리합니다.
    for f in ["run.log", "manifest.json"] {
        fs::remove_file(dir.join("artifacts").join(f)).unwrap();
    }
    // 빈 하위 폴더만 제거합니다.
    fs::remove_dir(dir.join("artifacts")).unwrap();
    // 테스트 루트를 제거합니다.
    fs::remove_dir(dir).unwrap();
}
// PR 검증 환경에 운영 키가 노출되지 않는지 검사합니다.
#[test]
fn production_gates() {
    // 이관된 실제 워크플로 문서를 읽습니다.
    let wf = include_str!("../.github/workflows/daily_briefing.yml");
    // 생산 작업과 테스트 작업의 설정 범위를 구분합니다.
    let (test, production) = wf.split_once("  briefing:").unwrap();
    // PR에서 실행 가능한 작업에는 운영 비밀 참조가 없어야 합니다.
    assert!(!test.contains("secrets."));
    assert!(test.contains("cargo test --locked"));
    // 운영은 테스트 성공 후 예약 또는 기본 브랜치 수동 실행만 허용합니다.
    for guard in [
        "needs: test",
        "needs.test.result == 'success'",
        "github.event_name == 'schedule'",
        "github.event_name == 'workflow_dispatch'",
        "github.event.repository.default_branch",
        "daily-briefing-production",
        "bin/daily-briefing scheduled \"$CREATED_AT\"",
        "bin/daily-briefing run \"$REPORT_DATE\"",
        "if: always()",
        "artifacts/manifest.json",
        "artifacts/run.log",
    ] {
        assert!(production.contains(guard), "{guard}");
    }
    // 사용하는 모든 외부 액션은 전체 SHA에 고정합니다.
    for line in wf.lines().filter(|s| s.contains("uses:")) {
        let sha = line.split('@').nth(1).unwrap().trim();
        assert_eq!(sha.len(), 40);
        assert!(sha.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
