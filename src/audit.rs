mod review;
// manifest와 실행 로그 파일을 기록합니다.
use std::{fs, io::Write};
// 기존 JSON 스키마를 유지합니다.
use serde_json::{Value, json};
// 한국 표준시의 ISO 8601 시각을 만듭니다.
pub fn now() -> String {
    // 고정된 UTC+9를 적용합니다.
    chrono::Utc::now()
        .with_timezone(&chrono::FixedOffset::east_opt(32400).unwrap())
        .to_rfc3339()
}
// 한 실행의 manifest 및 작업 단계를 함께 보관합니다.
pub struct Audit {
    // 현재 실행에서만 사용하는 산출물 디렉터리입니다.
    dir: std::path::PathBuf,
    pub data: Value,
    pub stage: &'static str,
}
// 실행 중 각 변경을 디스크에 즉시 기록합니다.
impl Audit {
    // 첫 외부 요청 전에 manifest를 생성합니다.
    pub fn new(date: &crate::schedule::ReportDate) -> anyhow::Result<Self> {
        // 운영 산출물 경로는 Actions 업로드 설정과 같습니다.
        Self::in_dir(date, std::path::Path::new("artifacts"))
    }
    // 테스트·복구별 산출물을 독립된 폴더에 보관합니다.
    pub fn in_dir(
        date: &crate::schedule::ReportDate,
        dir: &std::path::Path,
    ) -> anyhow::Result<Self> {
        // 폴더를 먼저 만들어 로그 쓰기 실패를 조기에 확인합니다.
        fs::create_dir_all(dir)?;
        // 이전 실행의 로컬 로그와 이번 실행을 분리합니다.
        fs::File::create(dir.join("run.log"))?;
        // Actions 실행 번호를 가져옵니다.
        let id = std::env::var("GITHUB_RUN_ID").ok();
        // 초기 상태는 기존 모니터링 도구와 호환됩니다.
        let audit = Self {
            // 같은 폴더 아래에서 원자적으로 manifest를 교체합니다.
            dir: dir.to_owned(),
            stage: "INITIALIZE",
            data: json!({"schema_version":1,"run":{"run_id":id,"commit_sha":std::env::var("GITHUB_SHA").ok(),"decision_id":format!("{}-{}",date.0.format("%Y%m%d"),id.as_deref().unwrap_or("local")),"topic":date.day().1,"started_at":now(),"finished_at":null,"status":"RUNNING"},"academic_search":{"status":"NOT_STARTED","query_count":0,"request_count":0,"rate_limited_count":0,"success_count":0,"eligible_paper_count":0,"polite_pool_configured":false},"gemini_attempts":[],"report":{"body_length":null,"quality_state":null},"notion":{"status":"NOT_STARTED","page_id_hash":null,"expected_image_count":0,"uploaded_image_count":0,"read_back_image_count":0},"infographics":[],"failure":null}),
        };
        // 외부 연결 전 초기 상태를 보존합니다.
        audit.save()?;
        // 준비한 실행 기록을 반환합니다.
        Ok(audit)
    }
    // 같은 디렉터리에서 임시 파일을 교체합니다.
    pub fn save(&self) -> anyhow::Result<()> {
        // 완성된 JSON만 최종 경로에 노출합니다.
        fs::write(
            self.dir.join("manifest.tmp"),
            serde_json::to_vec_pretty(&self.data)?,
        )?;
        // 한 번에 파일을 교체합니다.
        fs::rename(
            self.dir.join("manifest.tmp"),
            self.dir.join("manifest.json"),
        )?;
        // 모든 쓰기 결과를 호출자가 확인합니다.
        Ok(())
    }
    // 공급자 응답 원문 대신 호출명과 시각을 기록합니다.
    pub fn log(&self, msg: &str) -> anyhow::Result<()> {
        // 운영자가 단계별 체류 시간을 계산할 수 있게 합니다.
        let line = format!("[{}] [{}] {}", now(), self.stage, redact(msg));
        // Actions에서도 같은 기록을 확인할 수 있습니다.
        println!("{line}");
        // 강제 종료 전에 로그가 파일에 남도록 요청별로 씁니다.
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .open(self.dir.join("run.log"))?,
            "{line}"
        )?;
        // 저장 성공을 반환합니다.
        Ok(())
    }
}
// 오류 메시지와 로그에서 인증 정보를 제거합니다.
pub fn redact(message: &str) -> String {
    // 서비스 토큰, 이메일, API 키 및 웹훅을 한 번에 식별합니다.
    static SECRET: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(Bearer\s+|AIzaSy|secret_|ntn_|https://hooks\.slack\.com/services/|mailto:|[?&](?:mailto|api_key|apiKey|serviceKey|authKey)=|api-key:\s*)[^&\s]+").unwrap()
    });
    // 접두사만 남겨 오류 종류를 확인할 수 있게 합니다.
    SECRET.replace_all(message, "${1}[REDACTED]").into_owned()
}
