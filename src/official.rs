mod press;
mod stats;
// 운영 코드를 직접 호출하는 회귀 검사를 테스트 빌드에만 포함합니다.
#[cfg(test)]
#[path = "../tests/regression/official.rs"]
mod regression;
// 관공서별 요청 주소와 공식 도메인을 정책과 대조합니다.
use reqwest::{Url, blocking::Client};
// 기관별 JSON 양식에 공통 접근자를 사용합니다.
use serde_json::{Value, json};
// 게시 시각과 자료의 유효 기간을 비교합니다.
use chrono::{Datelike, NaiveDate};
// 증거 본문과 링크의 고유 지문을 계산합니다.
use sha2::{Digest, Sha256};
// 잘못된 자료는 원인을 붙여 거부합니다.
use anyhow::{Context, Result, ensure};
// 같은 자료의 반복 채택을 막습니다.
use std::collections::HashSet;
// 기준 날짜와 주제는 운영 실행과 동일합니다.
use crate::schedule::ReportDate;

// 공급자 식별자, 기관 이름, 조회 주소를 개별 항목으로 유지합니다.
const SOURCES: [(&str, &str, &str); 10] = [
    // 국가통계포털의 주택 관련 공식 통계입니다.
    (
        "kosis_official_api",
        "통계청 국가통계포털(KOSIS)",
        "https://kosis.kr/openapi/Param/statisticsParameterData.do",
    ),
    // 한국부동산원 거래가격지수입니다.
    (
        "reb_rone_api",
        "한국부동산원 R-ONE",
        "https://www.reb.or.kr/r-one/openapi/SttsApiTblData.do",
    ),
    // 공공데이터포털 실거래 조회입니다.
    (
        "data_go_kr_api",
        "공공데이터포털",
        "https://apis.data.go.kr/1613000/RTMSDataSvcAptTrade/getRTMSDataSvcAptTrade",
    ),
    // 국토교통부 보도자료 피드입니다.
    (
        "molit_official_rss",
        "국토교통부",
        "https://www.molit.go.kr/dev/board/board_rss.jsp?rss_id=NEWS",
    ),
    // 구미시 고시 목록입니다.
    (
        "gumi_official_notice",
        "구미시",
        "https://www.gumi.go.kr/portal/saeol/gosi/list.do?mid=0401040000&seCode=01",
    ),
    // 김천시 고시 목록입니다.
    (
        "gimcheon_official_notice",
        "김천시",
        "https://www.gc.go.kr/portal/saeol/gosi/list.do?mId=1202180100",
    ),
    // IRIS의 상세 공고를 조회합니다.
    (
        "iris_official_announcement",
        "범부처통합연구지원시스템",
        "https://www.iris.go.kr/contents/retrieveBsnsAncmList.do",
    ),
    // 국토교통과학기술진흥원의 지원 공고입니다.
    (
        "kaia_official_announcement",
        "국토교통과학기술진흥원",
        "https://www.kaia.re.kr/KAIA/contents/K30101000000.do",
    ),
    (
        "kict_press",
        "한국건설기술연구원",
        "https://www.kict.re.kr/board.es?bid=pressrls&mid=a10501050000",
    ),
    (
        "molit_policy_portal",
        "국토교통부",
        "https://www.korea.kr/briefing/pressReleaseList.do?repCodeType=정부부처&repCode=A00006",
    ),
];
// 도메인 자체 또는 점으로 구분되는 하위 도메인만 일치합니다.
fn domain(host: &str, allowed: &str) -> bool {
    host.eq_ignore_ascii_case(allowed)
        || host
            .to_lowercase()
            .ends_with(&format!(".{}", allowed.to_lowercase()))
}
// JSON 문자열 또는 숫자 필드를 읽고 자료에 없는 값은 비워 둡니다.
fn get(v: &Value, names: &[&str]) -> String {
    // 지원하는 스키마 이름을 순서대로 검사합니다.
    names
        .iter()
        .filter_map(|k| v.get(*k))
        .find_map(|v| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}
// API·RSS·게시판을 공통 증거 레코드로 정규화합니다.
struct Candidate {
    title: String,
    url: String,
    date: String,
    excerpt: String,
    kind: &'static str,
    metadata: Value,
    id: String,
}
// HTML 게시판을 표 행 단위로 읽습니다.
fn board(body: &str, base: &str) -> Result<Vec<Value>> {
    // HTML 파서를 사용해 엔티티와 상대 링크를 처리합니다.
    let html = scraper::Html::parse_document(body);
    // 각 게시물은 표 한 행에 해당합니다.
    let row = scraper::Selector::parse("tr").unwrap();
    // 제목 링크가 있는 행만 사용합니다.
    let link = scraper::Selector::parse("td a[href]").unwrap();
    // 번호·소관 부서·게시일을 읽습니다.
    let cell = scraper::Selector::parse("td").unwrap();
    // 상대 링크의 기준 URL입니다.
    let base = Url::parse(base)?;
    // 항목을 문서 순서대로 보관합니다.
    let mut items = Vec::new();
    // 헤더와 공백 행은 건너뜁니다.
    for tr in html.select(&row) {
        // 공고 제목과 상세 URL을 가진 링크가 있어야 합니다.
        let Some(a) = tr.select(&link).next() else {
            continue;
        };
        // 열별 텍스트를 읽습니다.
        let cells: Vec<_> = tr
            .select(&cell)
            .map(|el| el.text().collect::<String>().trim().to_owned())
            .collect();
        // 날짜 없는 행을 공식 일자로 추정하지 않습니다.
        let Some(date) = cells
            .iter()
            .find(|t| t.len() >= 8 && parse_date(t).is_some())
        else {
            continue;
        };
        // 절대 상세 링크와 게시물 정보를 보관합니다.
        let href = a
            .attr("data-action")
            .or_else(|| a.attr("href"))
            .unwrap_or("");
        if href.starts_with('#') || href.is_empty() {
            continue;
        }
        items.push(json!({"ancmId":cells.first(),"ancmNm":a.text().collect::<String>().trim(),"ancmDe":date,"department":cells.get(2),"url":base.join(href)?.as_str(),"detail_verified":false}));
    }
    // 구조가 없는 오류 페이지를 정상 빈 결과로 처리하지 않습니다.
    ensure!(
        html.select(&scraper::Selector::parse("table").unwrap())
            .next()
            .is_some(),
        "게시판 구조 오류"
    );
    // 정규화한 JSON 목록을 반환합니다.
    Ok(items)
}
// 연·월 단위 통계와 시간대를 가진 공고 날짜를 지원합니다.
pub(crate) fn parse_date(raw: &str) -> Option<NaiveDate> {
    // RFC 형식에 시간대가 있으면 한국 날짜로 변환합니다.
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw)
        .or_else(|_| chrono::DateTime::parse_from_rfc2822(raw))
    {
        return Some(
            dt.with_timezone(&chrono::FixedOffset::east_opt(32400)?)
                .date_naive(),
        );
    }
    // 연월 또는 연도까지만 있으면 첫날을 자료 기준일로 사용합니다.
    let s = raw.trim().replace(['.', '/'], "-");
    // 여러 기관에서 제공하는 날짜 형식을 순차 확인합니다.
    for (fmt, val) in [
        ("%Y-%m-%d", s.clone()),
        ("%Y%m%d", s.clone()),
        ("%Y%m%d", format!("{s}01")),
        ("%Y-%m-%d", format!("{s}-01")),
        ("%Y-%m-%d", format!("{s}-01-01")),
    ] {
        if let Ok(d) = NaiveDate::parse_from_str(&val, fmt) {
            return Some(d);
        }
    }
    // 일자를 알 수 없는 레코드는 제외합니다.
    None
}
// 기관별 응답에서 관측값을 꺼냅니다.
fn parse(index: usize, body: &str) -> Result<Vec<Candidate>> {
    // 공급자의 코드·이름·URL을 읽습니다.
    let (provider, publisher, base) = SOURCES[index];
    if index == 9 {
        return press::parse_list(body);
    }
    if index == 8 {
        let html = scraper::Html::parse_document(body);
        let rows = scraper::Selector::parse("#listView > ul").unwrap();
        let links = scraper::Selector::parse("li.title a[href]").unwrap();
        let dates = scraper::Selector::parse("li[aria-title='작성일자']").unwrap();
        let mut out = Vec::new();
        for row in html.select(&rows) {
            let (Some(a), Some(dt)) = (row.select(&links).next(), row.select(&dates).next()) else {
                continue;
            };
            let mut url = Url::parse(base)?.join(a.attr("href").unwrap())?;
            let Some(id) = url
                .query_pairs()
                .find(|(k, _)| k == "list_no")
                .map(|(_, v)| v.into_owned())
            else {
                continue;
            };
            if url.host_str() != Some("www.kict.re.kr") || !id.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            url.set_query(None);
            url.query_pairs_mut().extend_pairs([
                ("mid", "a10501050000"),
                ("bid", "pressrls"),
                ("act", "view"),
                ("list_no", &id),
            ]);
            let title = a.attr("title").unwrap_or("").trim().to_string();
            out.push(Candidate {
                title: title.clone(),
                url: url.into(),
                date: dt.text().collect::<String>().trim().into(),
                excerpt: title,
                kind: "press",
                metadata: json!({}),
                id: format!("kict_{id}"),
            });
        }
        ensure!(!out.is_empty(), "KICT 목록 형식 확인 필요");
        return Ok(out);
    }
    // 국토부 RSS는 상세 URL과 실제 게시일을 보존합니다.
    if index == 3 {
        // XML 파싱 오류는 수집 장애로 처리합니다.
        let xml = roxmltree::Document::parse(body)?;
        // 피드의 개별 보도자료를 순회합니다.
        return Ok(xml
            .descendants()
            .filter(|n| n.has_tag_name("item"))
            .map(|node| {
                // 각 요소의 텍스트를 읽습니다.
                let val = |name: &str| {
                    node.children()
                        .find(|n| n.has_tag_name(name))
                        .and_then(|n| n.text())
                        .unwrap_or("")
                        .to_string()
                };
                // 자료 식별에는 상세 URL을 사용합니다.
                let url = val("link").trim().replacen(
                    "http://www.molit.go.kr/",
                    "https://www.molit.go.kr/",
                    1,
                );
                // 보도자료를 정책 자료로 분류합니다.
                Candidate {
                    title: val("title"),
                    date: val("pubDate"),
                    excerpt: val("description"),
                    id: format!("molit_{:x}", Sha256::digest(url.as_bytes())),
                    url,
                    kind: "policy",
                    metadata: json!({"origin_feed":"molit_ers"}),
                }
            })
            .collect());
    }
    // HTML과 JSON 두 형태를 지원합니다.
    let rows: Vec<Value> = if index >= 4 && body.trim_start().starts_with('<') {
        board(body, base)?
    } else {
        // API 응답 JSON을 해석합니다.
        let data: Value = serde_json::from_str(body)?;
        // 샘플 통계는 실측 자료에 포함하지 않습니다.
        ensure!(
            index != 1 || (data["is_sample"] != true && data["mode"] != "sample"),
            "sample_mode_rejected"
        );
        // 단일 데이터 객체와 배열을 동일한 형태로 변환합니다.
        let values = data
            .pointer("/response/body/items/item")
            .or_else(|| data.get("data"))
            .or_else(|| data.get("list"))
            .or_else(|| data.get("items"))
            .unwrap_or(&data);
        // 잘못된 JSON 오류 응답을 구별합니다.
        if values.is_array() {
            values.as_array().unwrap().clone()
        } else if index == 2 && values.is_object() {
            vec![values.clone()]
        } else {
            anyhow::bail!("기관 응답 형식 오류")
        }
    };
    // 공급자 필드를 공통 자료 구조로 옮깁니다.
    let mut out = Vec::new();
    // 실제 필드가 있는 행만 후보로 채택합니다.
    for row in rows {
        // 자주 사용하는 필드 별칭을 처리합니다.
        let f = |names: &[&str]| get(&row, names);
        // 통계와 공고의 서로 다른 자료 구조를 처리합니다.
        let candidate = match index {
            // 통계표의 명칭·시점·지역·값을 보존합니다.
            0 => {
                let table = f(&["TBL_ID"]);
                let title = f(&["TBL_NM"]);
                let period = f(&["PRD_DE"]);
                let region = f(&["C1_NM"]);
                let val = f(&["DT"]);
                if val.is_empty() || table.is_empty() {
                    continue;
                }
                Candidate {
                    id: format!("kosis_{table}_{period}_{region}"),
                    title: title.clone(),
                    date: period.clone(),
                    excerpt: format!("{title} / {region} / {period} / {val} {}", f(&["UNIT_NM"])),
                    url: format!("https://kosis.kr/statHtml/statHtml.do?orgId=101&tblId={table}"),
                    kind: "statistics",
                    metadata: row.clone(),
                }
            }
            // 부동산원 두 가지 필드 이름을 지원합니다.
            1 => {
                let title = f(&["STAT_NAME", "index_type"]);
                let period = f(&["PERIOD", "base_date"]);
                let region = f(&["region_name"]);
                let val = f(&["INDEX_VAL", "index_value"]);
                if val.is_empty() {
                    continue;
                }
                Candidate {
                    id: format!("reb_{region}_{title}_{period}"),
                    title: title.clone(),
                    date: period.clone(),
                    excerpt: format!("{publisher} {region} {title} {period} 지표값 {val}"),
                    url: "https://www.reb.or.kr/r-one/portal/openapi/openApiDevPage.do".into(),
                    kind: "statistics",
                    metadata: row.clone(),
                }
            }
            // 거래 금액·비교 지역·거래 시점을 사용합니다.
            2 => {
                let title = f(&["aptNm", "단지명"]);
                let val = f(&["dealAmount", "거래금액"]);
                if val.is_empty() {
                    continue;
                }
                let date = format!(
                    "{}-{:02}-{:02}",
                    f(&["dealYear"]),
                    f(&["dealMonth"]).parse::<u32>().unwrap_or(0),
                    f(&["dealDay"]).parse::<u32>().unwrap_or(1)
                );
                Candidate {
                    id: format!("data_{title}_{date}_{val}"),
                    title: title.clone(),
                    date: date.clone(),
                    excerpt: format!(
                        "{publisher} 실거래 단지 {title} 거래시점 {date} 거래금액 {val}만원"
                    ),
                    url: "https://www.data.go.kr/data/15126469/openapi.do".into(),
                    kind: "statistics",
                    metadata: row.clone(),
                }
            }
            // 지자체 고시와 연구기관 공고를 처리합니다.
            _ => {
                let title = f(&["ancmNm", "title"]);
                let date = f(&["ancmDe", "date"]);
                let mut meta = row.clone();
                let detail = row["detail_verified"] == true;
                meta["list_only_unverified"] = json!(index >= 6 && !detail);
                let mut url = f(&["url"]);
                // 상세 링크가 빠진 기관 API는 공고 번호로 원래 상세 경로를 복원합니다.
                let id = f(&["ancmId"]);
                // 목록 HTML만 있는 자료는 상세 검증 상태를 얻지 못합니다.
                if url.is_empty() && !id.is_empty() && index >= 6 {
                    // 공고 번호를 검색 인자로 인코딩합니다.
                    let endpoint = if index == 6 {
                        "https://www.iris.go.kr/contents/retrieveBsnsAncmDtl.do"
                    } else {
                        "https://www.kaia.re.kr/portal/view.do"
                    };
                    // 공고마다 독립된 정규 URL을 생성합니다.
                    url = Url::parse_with_params(endpoint, &[("ancmId", &id)])?.into();
                }
                Candidate {
                    id: format!("{provider}_{id}"),
                    title: title.clone(),
                    date,
                    excerpt: format!(
                        "{publisher} 공식 공고 {title} {}",
                        f(&["department", "mngOrgNm"])
                    ),
                    url,
                    kind: if index >= 6 { "announcement" } else { "notice" },
                    metadata: meta,
                }
            }
        };
        // 제목과 실제 날짜가 확인된 자료를 넘깁니다.
        if !candidate.title.is_empty() && parse_date(&candidate.date).is_some() {
            out.push(candidate);
        }
    }
    // 결과 목록을 전달합니다.
    Ok(out)
}
// 네트워크 요청은 허용한 HTTPS 도메인에서만 수행합니다.
fn fetch(
    index: usize,
    date: &ReportDate,
    allowed: &[String],
    deadline: std::time::Instant,
    region: &str,
) -> Result<String> {
    // 프록시·리디렉션을 통한 도메인 이탈을 방지합니다.
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(if index == 3 {
            4
        } else {
            7
        }))
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    // 기관별 고정 API 주소입니다.
    let mut url = Url::parse(SOURCES[index].2)?;
    // 필요한 API 키만 환경에서 가져옵니다.
    for (i, name, param) in [
        (0, "KOSIS_API_KEY", "apiKey"),
        (1, "REB_API_KEY", "KEY"),
        (2, "DATA_GO_KR_API_KEY", "serviceKey"),
    ] {
        if i == index {
            let key = std::env::var(name).context("기관 API 키 누락")?;
            ensure!(!key.trim().is_empty(), "기관 API 키 누락");
            url.query_pairs_mut().append_pair(param, key.trim());
        }
    }
    if index < 3 {
        let month = stats::period(date)?;
        let fields: &[(&str, &str)] = match index {
            0 => &[
                ("method", "getList"),
                ("format", "json"),
                ("jsonVD", "Y"),
                ("orgId", "101"),
                ("tblId", "DT_1B040A3"),
                ("itmId", "T20"),
                ("objL1", "47190+47150"),
                ("prdSe", "M"),
                ("startPrdDe", &month),
                ("endPrdDe", &month),
            ],
            1 => &[
                ("Type", "json"),
                ("STATBL_ID", "A_2024_00045"),
                ("DTACYCLE_CD", "MM"),
                ("START_WRTTIME", &month),
                ("END_WRTTIME", &month),
                ("pIndex", "1"),
                ("pSize", "1000"),
            ],
            _ => &[
                ("LAWD_CD", region),
                ("DEAL_YMD", &month),
                ("pageNo", "1"),
                ("numOfRows", "1"),
            ],
        };
        url.query_pairs_mut().extend_pairs(fields.iter().copied());
    }
    if index == 9 {
        url.query_pairs_mut()
            .append_pair("endDate", &date.0.to_string())
            .append_pair(
                "startDate",
                &date
                    .0
                    .checked_sub_days(chrono::Days::new(30))
                    .context("조회 시작일 오류")?
                    .to_string(),
            );
    }
    // 리디렉션마다 허용 도메인을 다시 검증합니다.
    for _ in 0..6 {
        ensure!(
            std::time::Instant::now() < deadline,
            "공식 자료 조회 시간 초과"
        );
        // 호스트 경계를 기준으로 검사합니다.
        ensure!(
            url.scheme() == "https"
                && allowed
                    .iter()
                    .any(|d| domain(url.host_str().unwrap_or(""), d)),
            "허용 도메인 이탈"
        );
        // 이 단계의 조회 오류에는 키나 URL을 노출하지 않습니다.
        let mut response = client
            .get(url.clone())
            .send()
            .map_err(|_| anyhow::anyhow!("기관 접속 실패"))?;
        // 일시적인 서버 오류나 호출 제한을 제한된 횟수만 재시도합니다.
        if response.status().as_u16() == 429 || response.status().is_server_error() {
            let secs = response
                .headers()
                .get("Retry-After")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(2);
            ensure!(
                secs <= 4 && std::time::Instant::now() < deadline,
                "기관 재시도 대기 초과"
            );
            std::thread::sleep(std::time::Duration::from_secs(secs));
            response = client
                .get(url.clone())
                .send()
                .map_err(|_| anyhow::anyhow!("기관 재시도 실패"))?;
        }
        // 새 URL은 다음 반복에서 다시 검증합니다.
        if response.status().is_redirection() {
            ensure!(index >= 3, "통계 API 주소 변경 확인 필요");
            url = url.join(
                response
                    .headers()
                    .get("location")
                    .and_then(|h| h.to_str().ok())
                    .context("이동 주소 누락")?,
            )?;
            continue;
        }
        // 인증 오류나 접근 제한을 정상 응답으로 취급하지 않습니다.
        ensure!(
            response.status().is_success(),
            "기관 HTTP {}",
            response.status()
        );
        // 로그인·자동화 방지 페이지도 수집 오류입니다.
        let body = response.text()?;
        // 공개 공고 목록의 부가 기능 스크립트에도 로그인 안내 문구가 있습니다.
        let kaia_listing = index == 7
            && body.contains("data-content=\"등록일\"")
            && body.contains("href=\"?schM=view&amp;id=");
        // 보안 페이지 내용을 근거로 채택하지 않습니다.
        ensure!(
            !body.to_lowercase().contains("captcha")
                && (kaia_listing || !body.contains("로그인이 필요")),
            "기관 인증 필요"
        );
        // 원래 응답 본문을 어댑터에 전달합니다.
        return Ok(body);
    }
    // 과도한 리디렉션은 중단합니다.
    anyhow::bail!("기관 이동 횟수 초과")
}
// 정책별 조회를 실행해 검증 결과를 반환합니다.
pub fn collect(date: &ReportDate) -> Result<Value> {
    // 7개 요일의 원본 정책을 읽습니다.
    let policies: Vec<Value> =
        serde_json::from_str(include_str!("../resources/topic-policies.json"))?;
    // 운영과 같은 요일 기준을 사용합니다.
    let idx = date.0.weekday().num_days_from_monday() as usize;
    // 도메인·최소 수량·최신성을 조회합니다.
    let p = &policies[idx];
    // 허용 도메인 자료형을 검증합니다.
    let allowed: Vec<String> = serde_json::from_value(p["allowed_domains"].clone())?;
    // 기관 이름과 도메인의 대응표입니다.
    let publishers: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_str(include_str!("../resources/publishers.json"))?;
    // 검증된 자료와 공급자별 결과를 모읍니다.
    let (mut sources, mut results, mut deficits) = (Vec::new(), Vec::new(), Vec::new());
    // 원본의 URL 및 ID 기준 중복 제거입니다.
    let (mut ids, mut urls) = (HashSet::new(), HashSet::new());
    // 오류 이후 다른 기관은 계속 확인합니다.
    let mut failures = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
    // 지원하는 기관만 호출합니다.
    let mut rss_ok = false;
    let portal = vec!["www.korea.kr".to_owned()];
    for i in [0, 1, 2, 3, 9, 4, 5, 6, 7, 8] {
        let (name, publisher, url) = SOURCES[i];
        if i == 9 && (rss_ok || !allowed.iter().any(|d| d == "molit.go.kr")) {
            continue;
        }
        let allowed = if i == 9 { &portal } else { &allowed };
        // 해당 요일에 허용되는 기관 도메인인가 확인합니다.
        let u = Url::parse(url)?;
        // 통계 어댑터는 원본 정책의 요일 범위를 유지합니다.
        if !allowed
            .iter()
            .any(|d| domain(u.host_str().unwrap_or(""), d))
            || (i < 2 && idx != 0)
            || (i == 2 && idx != 0 && idx != 6)
        {
            continue;
        }
        // 수집·스키마 실패가 정상 빈 결과로 집계되지 않게 합니다.
        let result = if i < 3 {
            stats::collect(i, date, allowed, deadline)
        } else {
            fetch(i, date, allowed, deadline, "").and_then(|body| parse(i, &body))
        };
        let items = match result {
            Ok(v) => v,
            Err(e) => {
                failures += 1;
                let reason = if e.is::<reqwest::Error>() {
                    "기관 응답 오류".to_owned()
                } else {
                    crate::audit::redact(&e.to_string())
                        .chars()
                        .take(90)
                        .collect()
                };
                results.push(json!({"provider_id":name,"reason":reason,"candidates":[],"rejection_counts":{"provider_error":1}}));
                continue;
            }
        };
        // 공식 자료 검증을 통과한 항목입니다.
        let mut accepted = Vec::new();
        // URL·발행자·시점·발췌문과 상세 공고 상태를 검사합니다.
        for item in items {
            // 자료별 실제 URL을 별도로 검증합니다.
            let Ok(link) = Url::parse(&item.url) else {
                continue;
            };
            // 최종 출처 도메인을 확인합니다.
            let host = link.host_str().unwrap_or("");
            // 허용 기관이 직접 발행한 자료만 포함합니다.
            if link.scheme() != "https"
                || !allowed.iter().any(|d| domain(host, d))
                || !publishers.iter().any(|(d, names)| {
                    domain(host, d) && names.iter().any(|n| publisher.contains(n))
                })
            {
                continue;
            }
            // 날짜와 근거 발췌가 검증 가능해야 합니다.
            let Some(at) = parse_date(&item.date) else {
                continue;
            };
            // 미래 및 유효 기간을 지난 자료를 제외합니다.
            let age = (date.0 - at).num_days();
            // 목록만 있는 공고와 중복 자료를 제외합니다.
            if age < 0
                || age > p["freshness_days"].as_i64().unwrap_or_default()
                || item.excerpt.trim().chars().count() < 10
                || item.metadata["list_only_unverified"] == true
                || ids.contains(&item.id)
                || urls.contains(item.url.trim_end_matches('/'))
            {
                continue;
            }
            // 검증 성공 후에만 중복 집합을 갱신합니다.
            ids.insert(item.id.clone());
            // 동일 링크가 반복되는 자료는 한 번만 채택합니다.
            urls.insert(item.url.trim_end_matches('/').to_owned());
            // 텍스트와 출처 조합을 해싱합니다.
            let hash = format!(
                "{:x}",
                Sha256::digest(
                    format!(
                        "{}|{}|{}",
                        item.title.trim(),
                        item.excerpt.trim(),
                        item.url.trim()
                    )
                    .as_bytes()
                )
            );
            // 공통 스키마 및 원본 기관 메타데이터를 보관합니다.
            let published = format!("{at}T00:00:00+09:00");
            // 원본 메타데이터와 검증 시점을 같은 스키마에 기록합니다.
            let record = json!({
                "source_id":item.id, "title":item.title, "publisher":publisher,
                "published_at":published, "effective_at":published, "retrieved_at":crate::audit::now(),
                "url":item.url, "canonical_url":item.url, "source_type":item.kind,
                "evidence_excerpt":item.excerpt, "content_hash":hash, "verification_status":"verified",
                "final_domain":host, "topic_id":p["topic_id"], "metadata":item.metadata
            });
            // 기관별 결과에도 보존합니다.
            accepted.push(record.clone());
            // 통합 결과에 반영합니다.
            sources.push(record);
        }
        if i == 3 {
            rss_ok = !accepted.is_empty();
        }
        if matches!(i, 3 | 9) && accepted.is_empty() {
            results.push(json!({"provider_id":name,"reason":"대상일에 유효한 보도자료 없음","candidates":[],"rejection_counts":{}}));
            continue;
        }
        // 정상 빈 결과와 실패 응답을 구분합니다.
        results.push(json!({"provider_id":name,"candidates":accepted,"rejection_counts":{}}));
    }
    // 날짜 내림차순과 ID 오름차순으로 재현 가능한 결과를 제공합니다.
    sources.sort_by(|a, b| {
        b["published_at"]
            .as_str()
            .cmp(&a["published_at"].as_str())
            .then(a["source_id"].as_str().cmp(&b["source_id"].as_str()))
    });
    // 요일별 필수 요건을 검사합니다.
    if results.is_empty() {
        deficits.push("configuration_deficit");
    }
    // 장애로 정량 자료를 얻지 못한 경우를 기록합니다.
    if failures > 0 && sources.is_empty() {
        deficits.push("provider_failure_deficit");
    }
    // 최소 자료 수를 검사합니다.
    if sources.len() < p["official_minimum"].as_u64().unwrap_or_default() as usize {
        deficits.push("minimum_count_deficit");
    }
    // 월요일의 정량 지표가 필요합니다.
    if idx == 0 && !sources.iter().any(|s| s["source_type"] == "statistics") {
        deficits.push("monday_quantitative_deficit");
    }
    // 금요일은 검증된 상세 공고가 필요합니다.
    if idx == 4 && !sources.iter().any(|s| s["source_type"] == "announcement") {
        deficits.push("friday_announcement_detail_deficit");
    }
    // JSON으로 검증 결과와 결손 사유를 반환합니다.
    Ok(
        json!({"topic_id":p["topic_id"],"official_sources":sources,"provider_results":results,"status":if deficits.is_empty(){"ready"}else{"source_deficit"},"deficits":deficits,"collected_at":crate::audit::now()}),
    )
}
