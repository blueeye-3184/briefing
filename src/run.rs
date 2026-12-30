// 동일한 HTTP 클라이언트를 자료 검색과 외부 서비스에 재사용합니다.
use reqwest::blocking::Client;
// 운영 상태를 JSON으로 보존합니다.
use serde_json::json;
// 페이지 ID는 해시 형태로만 기록합니다.
use sha2::{Digest, Sha256};
// 오류에 안전한 단계 정보를 붙입니다.
use anyhow::{Context, Result, ensure};
// 날짜와 게시·감사 모듈을 연결합니다.
use crate::{academic::Selection, audit::Audit, notion::Publisher, schedule::ReportDate};

// 공백만 있는 필수 설정도 누락으로 처리합니다.
fn setting(name: &str) -> Result<String> {
    // 실제 비밀 값은 오류 메시지에 포함하지 않습니다.
    std::env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("필수 설정 누락 {name}"))
}
// 조회와 게시가 동일한 연결 설정을 사용합니다.
pub(crate) fn http() -> Result<Client> {
    // HTTPS 연결 수립과 응답 대기에 상한을 둡니다.
    Ok(Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("DailyBriefing/10")
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(30))
        .build()?)
}
// Notion 조회 전용 명령도 동일한 게시 위치를 사용합니다.
pub(crate) fn publisher(client: &Client) -> Result<Publisher<'_>> {
    // 키와 부모 페이지의 설정 여부를 확인합니다.
    Ok(Publisher {
        client,
        key: setting("NOTION_TOKEN")?,
        parent: setting("PARENT_PAGE_ID")?,
    })
}
pub fn sources(date: &ReportDate) -> Result<()> {
    let log = crate::supplement::collect(&http()?, date)?;
    println!("{}", serde_json::to_string_pretty(&log)?);
    Ok(())
}
// 게시 키나 Gemini 없이 수집 결과만 확인합니다.
pub fn papers(date: &ReportDate, with_history: bool) -> Result<()> {
    let (_, metrics, degraded) = crate::academic::search(
        &http()?,
        date,
        if with_history {
            Selection::Daily
        } else {
            Selection::Standalone
        },
    )?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"date":date.0.to_string(),"topic":date.day().1,"degraded":degraded,"academic_search":metrics})
        )?
    );
    ensure!(
        matches!(
            metrics["status"].as_str(),
            Some("SEARCH_OK" | "SEARCH_GENUINE_EMPTY")
        ),
        "학술 검색 미완료"
    );
    Ok(())
}
// 로컬 점검용 페이지 트리를 읽습니다.
pub fn tree() -> Result<()> {
    // 인증은 기존 Notion 설정을 사용합니다.
    let client = http()?;
    // 오류에는 비공개 페이지 URL이 남지 않게 합니다.
    publisher(&client)?
        .tree()
        .map_err(|_| anyhow::anyhow!("Notion 트리 조회 실패"))
}
// 날짜별 기존 게시본 상태를 읽습니다.
pub fn inspect(date: &ReportDate) -> Result<()> {
    // 읽기 전용 조회에 Gemini 키는 필요하지 않습니다.
    let client = http()?;
    // 조회 오류에는 토큰이나 비공개 URL을 노출하지 않습니다.
    let page = publisher(&client)?
        .inspect(date)
        .map_err(|_| anyhow::anyhow!("Notion 페이지 또는 본문 확인 실패"))?;
    // 페이지 ID 없이 상태만 표시합니다.
    println!(
        "{} {}",
        date.title(),
        if page.is_some() {
            "PUBLISHED_TEXT"
        } else {
            "NOT_FOUND"
        }
    );
    if let Some((_, blocks)) = page {
        println!("body_sha256={}", crate::notion::body_digest(&blocks)?);
    }
    // 성공 상태를 반환합니다.
    Ok(())
}
// 실행 결과를 반드시 manifest의 최종 상태에 반영합니다.
pub fn execute(date: &ReportDate, preview: bool) -> Result<()> {
    execute_with(date, preview, None)
}

pub fn scheduled(slot: &crate::schedule::Schedule) -> Result<()> {
    execute_with(&slot.date, false, Some(slot))
}

fn execute_with(
    date: &ReportDate,
    preview: bool,
    schedule: Option<&crate::schedule::Schedule>,
) -> Result<()> {
    // 외부 호출 전에 실행 기록을 초기화합니다.
    let mut audit = Audit::new(date)?;
    audit.data["run"]["preview"] = json!(preview);
    audit.data["run"]["edition"] = json!(if crate::schedule::research::active() {
        "research"
    } else {
        "general"
    });
    audit.data["run"]["report_date"] = json!(date.0.to_string());
    if let Some(slot) = schedule {
        let delay = (slot.created - slot.due).num_seconds();
        audit.data["schedule"] = json!({
            "due_at":slot.due.to_rfc3339(), "created_at":slot.created.to_rfc3339(),
            "delay_seconds":delay
        });
        if delay >= 900 {
            println!(
                "::warning::{} 예약 대비 실행 생성 지연 {}분",
                date.0,
                delay / 60
            );
        }
    }
    audit.save()?;
    // 네트워크와 설정 검증을 포함한 파이프라인 결과를 수집합니다.
    let result = pipeline(date, preview, &mut audit);
    if result.is_err()
        && matches!(
            audit.data["verification"]["status"].as_str(),
            Some("ERROR" | "CHECKING")
        )
    {
        audit.record_review("BLOCKED")?;
    }
    // 오류 시에도 완료 시각을 남깁니다.
    audit.data["run"]["finished_at"] = json!(crate::audit::now());
    // 비밀 URL을 포함할 수 있는 원시 오류를 로그에 출력하지 않습니다.
    let status = match &result {
        Ok(status) => *status,
        Err(_) => "FAILED",
    };
    // 종료 결과를 Actions 산출물로 저장합니다.
    audit.data["run"]["status"] = json!(status);
    // 실패 단계는 작업 요약에 바로 표시됩니다.
    if let Err(error) = &result {
        // HTTP 오류는 상태 코드와 분류만 공개하고 비공개 페이지 URL을 숨깁니다.
        let safe = if let Some(http) = error.downcast_ref::<reqwest::Error>() {
            format!(
                "HTTP status={:?}, timeout={}",
                http.status(),
                http.is_timeout()
            )
        } else {
            crate::audit::redact(&error.to_string())
        };
        // 검색어·본문·비밀 값이 아닌 운영 진단만 기록합니다.
        audit.log(&format!("ERROR {safe}"))?;
        // 강제 종료와 애플리케이션 오류를 구분할 수 있습니다.
        audit.data["failure"] =
            json!({"stage":audit.stage,"error_type":"StageError","safe_message":safe});
    }
    // 성공과 실패 모두 기록을 확정합니다.
    audit.save()?;
    // 사람이 읽을 수 있는 최종 한 줄입니다.
    audit.log(status)?;
    // Slack 설정이 있으면 운영 결과만 알립니다.
    if !preview
        && std::env::var("BRIEFING_WORKFLOW_SLACK").as_deref() != Ok("1")
        && let Ok(hook) = setting("SLACK_WEBHOOK_URL")
        && let Ok(client) = http()
    {
        // 알림 실패가 이미 게시된 페이지 재생성을 유발하지 않게 합니다.
        let sent = client
            .post(hook)
            .timeout(std::time::Duration::from_secs(10))
            .json(&json!({"text":format!("{} · {status}",date.title())}))
            .send();
        audit.data["slack_http_status"] = json!(sent.as_ref().ok().map(|r| r.status().as_u16()));
        if !sent.is_ok_and(|r| r.status().is_success()) {
            audit.log("Slack 전송 실패")?;
        }
        audit.save()?;
    }
    // Notion 내부 주소 등은 오류 출력에서 제외합니다.
    result
        .map(|_| ())
        .map_err(|_| anyhow::anyhow!("{} 단계 실패, artifacts/run.log 확인", audit.stage))
}
// 단계별 처리를 수행하고 최종 상태만 반환합니다.
fn pipeline(date: &ReportDate, preview: bool, audit: &mut Audit) -> Result<&'static str> {
    // Gemini와 자료 수집에 필요한 연결을 준비합니다.
    let client = http()?;
    // 운영에만 게시 인증을 요구합니다.
    let notion = if preview {
        None
    } else {
        Some(publisher(&client)?)
    };
    // 실제 발행 전에 완료된 게시본을 검사합니다.
    if let Some(n) = &notion {
        // 외부 요청 직전 단계가 기록됩니다.
        audit.stage = "NOTION_CHECK";
        // 시작 시각을 남겨 시간 초과 위치를 식별합니다.
        audit.log("중복·부분 게시 확인")?;
        // 전날 조회 실패는 오늘 발행을 막지 않으며 과거 페이지를 자동으로 쓰지 않습니다.
        if audit.data.get("schedule").is_some()
            && let Some(previous) = date.0.pred_opt()
        {
            let state = match n.lookup(&ReportDate(previous)) {
                Ok(Some(_)) => "FOUND",
                Ok(None) => "NOT_FOUND",
                Err(_) => "CHECK_FAILED",
            };
            audit.data["schedule"]["previous_date"] = json!(previous.to_string());
            audit.data["schedule"]["previous_status"] = json!(state);
            audit.save()?;
            if state != "FOUND" {
                println!("::warning::{previous} 게시본 확인 필요 ({state})");
            }
        }
        // 재실행에서 완료된 페이지가 있으면 API 사용을 생략합니다.
        if let Some(id) = n.lookup(date)? {
            record_page(audit, &id);
            return Ok("PUBLISHED_TEXT");
        }
    }
    if let Some(n) = &notion
        && std::env::var("BRIEFING_PHASE").as_deref() == Ok("resume")
    {
        audit.stage = "RESTORE";
        let ready: Ready = serde_json::from_reader(std::fs::File::open("ready/report.json")?)?;
        ready.validate(date)?;
        for key in [
            "academic_search",
            "report",
            "traceability",
            "verification",
            "supplement",
            "pdf_review",
            "semantic_review",
            "gemini_attempts",
        ] {
            if let Some(value) = ready.audit.get(key) {
                audit.data[key] = value.clone();
            }
        }
        audit.data["prepared_run"] = ready.audit["run"].clone();
        let mut files = crate::verification::pdf::Files::new();
        for (index, doi) in ready.pdf_keys.into_iter().enumerate() {
            files.insert(doi, std::fs::read(format!("ready/{index}.pdf"))?);
        }
        return publish(n, date, audit, ready.blocks, ready.papers, files);
    }
    // 생성 키는 외부 검색을 시작하기 전에 검증합니다.
    let key = setting("GEMINI_API_KEY")?;
    // 검색 단계로 상태를 이동합니다.
    audit.stage = "ACADEMIC_SEARCH";
    // 시작 시각을 기록합니다.
    audit.log("학술 검색 시작")?;
    // OpenAlex와 Crossref 교차 검증을 수행합니다.
    let (papers, metrics, degraded) = crate::academic::search(&client, date, Selection::Daily)?;
    // 공급자 실패와 진짜 검색 결과 0건을 분리합니다.
    let unavailable = matches!(
        metrics["status"].as_str(),
        Some("OPENALEX_RATE_LIMITED" | "PROVIDER_UNAVAILABLE")
    );
    // DOI를 확인하지 못한 고정 자료는 장애 시에도 검증 근거로 사용하지 않습니다.
    // 자료 수집 결과를 생성 전에 저장합니다.
    audit.data["academic_search"] = metrics;
    // 실패해도 검색 지표가 산출물에 남습니다.
    audit.save()?;
    // 장애 상태의 빈 결과는 정상 브리핑으로 게시할 수 없습니다.
    ensure!(
        !papers.is_empty()
            || (!unavailable
                && audit.data["academic_search"]["status"] != "PROVIDER_INVALID_RESPONSE"),
        "학술 DB 검증 실패"
    );
    if crate::schedule::research::active() {
        ensure!(!papers.is_empty(), "연구 브리핑 근거 논문 없음");
    }
    audit.stage = "PDF_EVIDENCE";
    audit.log("공개 PDF 근거 추출")?;
    let pdf = crate::verification::pdf::Index::collect(&papers);
    audit.data["pdf_review"]=json!(pdf.records.iter().map(|r|json!({"doi":r["doi"],"status":r["status"],"sha256":r["sha256"],"count":r["count"]})).collect::<Vec<_>>());
    let evidence = crate::verification::Evidence::with_pdf(&papers, pdf.records);
    audit.save()?;
    // 생성 단계로 이동합니다.
    audit.stage = "GEMINI_GENERATION";
    // 본문·출처를 합친 검증 대상 텍스트를 받습니다.
    let mut content =
        crate::gemini::generate(&client, &key, date, &papers, degraded, audit, evidence)?;
    let oa = &audit.data["academic_search"]["openalex"];
    if oa["fallback_hits"].as_u64().unwrap_or_default() > 0 {
        let hours = oa["oldest_cache_age_seconds"]
            .as_u64()
            .unwrap_or_default()
            .div_ceil(3600);
        content = format!(
            "검색 제한으로 최대 {hours}시간 전에 수집한 OpenAlex 결과를 함께 사용했습니다.\n\n{content}"
        );
    }
    let history = &audit.data["academic_search"]["citation_history"];
    if let Some(fresh) = history["not_seen"].as_u64() {
        let checked = history["checked"].as_array().map_or(0, Vec::len);
        content = format!(
            "직전 4주 같은 주제 중 {checked}회 대조 · 확인한 회차에서 미인용 {fresh}편 · 재인용 {}편\n\n{content}",
            history["reused"]
        );
    }
    if !crate::schedule::research::active() {
        audit.stage = "SUPPLEMENT";
        audit.log("공식 자료 및 뉴스 조회")?;
        match crate::supplement::collect(&client, date) {
            Ok(log) => {
                let section = crate::supplement::render(&log);
                let appended = !section.is_empty()
                    && crate::notion::blocks(&format!("{content}{section}")).is_ok();
                if appended {
                    content.push_str(&section);
                }
                audit.data["supplement"] = json!({"appended":appended,"official":log["official"].as_array().map(Vec::len),"news":log["news"].as_array().map(Vec::len),
                "providers":log["providers"],"feeds":log["feeds"],"deficits":log["deficits"]});
            }
            Err(_) => audit.data["supplement"] = json!({"error":"collection_failed"}),
        }
    }
    let today = ReportDate::today().0;
    if date.0 < today && audit.data.get("schedule").is_none() {
        content = format!(
            "복구 안내 · {} 회차를 {today}에 다시 작성했습니다. 복구 시점에 확보한 자료를 사용했으며 대상일 이후 공개된 연구가 포함될 수 있습니다.\n\n{content}",
            date.0
        );
        audit.data["run"]["reconstructed_at"] = json!(today.to_string());
    }
    audit.stage = "NOTION_RENDER";
    // 보고서 길이와 공급자 품질 상태를 기록합니다.
    audit.data["report"] = json!({"body_length":content.chars().count(),"quality_state":if degraded{"DEGRADED"}else{"NORMAL"}});
    // 게시 변환 전에 생성 완료를 기록합니다.
    audit.save()?;
    // Notion 전송 전 상한과 본문 구조를 확인합니다.
    let blocks = crate::notion::blocks(&content)?;
    let trace = crate::trace::record(&blocks, &papers, date.technical());
    if let Some(issues) = trace["issues"].as_array()
        && !issues.is_empty()
    {
        println!("::warning::인용 연결 검토 {}건", issues.len());
    }
    audit.data["traceability"] = trace;
    audit.save()?;
    // 게시가 꺼진 검증 실행이면 결과만 저장합니다.
    let Some(n) = notion else {
        std::fs::write("artifacts/preview.md", content)?;
        return Ok("PREVIEW");
    };
    if std::env::var("BRIEFING_PHASE").as_deref() == Ok("prepare") {
        audit.stage = "PREPARE";
        std::fs::create_dir("ready")?;
        let mut pdf_keys = Vec::new();
        for (index, (doi, bytes)) in pdf.files.into_iter().enumerate() {
            std::fs::write(format!("ready/{index}.pdf"), bytes)?;
            pdf_keys.push(doi);
        }
        let ready = Ready {
            blocks,
            papers,
            pdf_keys,
            audit: audit.data.clone(),
        };
        ready.validate(date)?;
        serde_json::to_writer(std::fs::File::create("ready/report.json")?, &ready)?;
        return Ok("PREPARED");
    }
    publish(&n, date, audit, blocks, papers, pdf.files)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Ready {
    blocks: Vec<serde_json::Value>,
    papers: Vec<crate::academic::Paper>,
    pdf_keys: Vec<String>,
    audit: serde_json::Value,
}

impl Ready {
    fn validate(&self, date: &ReportDate) -> Result<()> {
        ensure!(
            self.audit["run"]["report_date"] == date.0.to_string()
                && self.audit["run"]["topic"] == date.day().1
                && !self.blocks.is_empty(),
            "준비본 날짜·주제·본문 확인 필요"
        );
        Ok(())
    }
}

#[test]
fn prepared_date_is_bound() {
    let date = ReportDate::parse("2026-12-30").unwrap();
    let mut ready = Ready {
        blocks: vec![json!({})],
        papers: vec![],
        pdf_keys: vec![],
        audit: json!({"run":{"report_date":"2026-12-30","topic":date.day().1}}),
    };
    assert!(ready.validate(&date).is_ok());
    assert!(
        ready
            .validate(&ReportDate::parse("2027-01-06").unwrap())
            .is_err()
    );
    ready.blocks.clear();
    assert!(ready.validate(&date).is_err());
}

fn publish(
    n: &Publisher<'_>,
    date: &ReportDate,
    audit: &mut Audit,
    blocks: Vec<serde_json::Value>,
    papers: Vec<crate::academic::Paper>,
    files: crate::verification::pdf::Files,
) -> Result<&'static str> {
    // 게시 단계 시작을 명시합니다.
    audit.stage = "NOTION_PUBLISH";
    audit.data["notion"]["expected_body_sha256"] = json!(crate::notion::body_digest(&blocks)?);
    audit.data["notion"]["status"] = json!("VERIFY_PENDING");
    audit.save()?;
    // 쓰기 요청 전 로그를 기록합니다.
    audit.log("게시 및 본문 재조회 시작")?;
    // 블록 재조회까지 통과해야 게시 완료입니다.
    let id = n.publish(date, &blocks)?;
    // 내부 페이지 ID는 해시만 보관합니다.
    record_page(audit, &id);
    audit.save()?;
    if !papers.is_empty() && audit.data["academic_search"]["status"] == "SEARCH_OK" {
        audit.stage = "PAPER_LIBRARY";
        let report = crate::library::sync(n, date, &id, &blocks, &papers, files)
            .unwrap_or_else(|e| json!({"incomplete":true,"error":e.to_string()}));
        if report["incomplete"] == true {
            println!("::warning::Paper Library 확인 필요");
        }
        audit.data["paper_library"] = report;
    }
    // 호출자가 종료 시각을 기록합니다.
    Ok("PUBLISHED_TEXT")
}

pub fn library(date: &ReportDate) -> Result<()> {
    let client = http()?;
    let publisher = publisher(&client)?;
    let (id, blocks) = publisher
        .inspect(date)
        .map_err(|_| anyhow::anyhow!("브리핑 조회 실패"))?
        .context("게시본 없음")?;
    let target = crate::library::citations(&blocks);
    let (papers, _, _) = crate::academic::search(&client, date, Selection::Published(&target))?;
    let report = crate::library::sync(&publisher, date, &id, &blocks, &papers, Default::default())?;
    let bytes = serde_json::to_string_pretty(&report)?;
    std::fs::write(format!("artifacts/paper-library-{}.json", date.0), &bytes)?;
    println!("{bytes}");
    ensure!(report["incomplete"] == false, "미확인 논문이 남아 있습니다");
    Ok(())
}
// 실제 일일 보고서의 ID만 해싱합니다.
fn record_page(audit: &mut Audit, id: &str) {
    // 운영 계약의 게시 성공 상태입니다.
    audit.data["notion"]["status"] = json!("PUBLISHED_TEXT");
    // 원본 페이지 식별자는 로그에 남기지 않습니다.
    audit.data["notion"]["page_id_hash"] =
        json!(format!("{:x}", Sha256::digest(id.as_bytes()))[..12]);
}
