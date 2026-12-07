// 운영 코드를 직접 호출하는 회귀 검사를 테스트 빌드에만 포함합니다.
#[cfg(test)]
#[path = "../tests/regression/academic.rs"]
mod regression;
// 학술 DB 응답에서 필요한 데이터만 읽습니다.
use serde_json::{Value, json};
// 연결 재사용으로 검색 지연을 줄입니다.
use reqwest::blocking::Client;
// 제목의 호환 문자와 공백을 비교하기 위해 정규화합니다.
use unicode_normalization::UnicodeNormalization;
// DOI 중복과 초록의 단어 순서를 관리합니다.
use std::collections::{BTreeMap, HashSet};
// 요청별 제한과 재시도 간격을 초 단위로 설정합니다.
use std::time::Duration;

// 한 건의 검증 자료에 필요한 서지정보를 보관합니다.
#[derive(serde::Deserialize, serde::Serialize, Debug)]
pub struct Paper {
    // 모델과 참고문헌 양쪽에서 같은 제목을 사용합니다.
    pub title: String,
    // 저자 목록을 출처에 표시합니다.
    pub authors: Vec<String>,
    // 발행 기관 또는 저널입니다.
    pub journal: String,
    // 연도가 없는 레코드도 표현합니다.
    pub year: Option<i64>,
    // Crossref 검증에 사용한 DOI입니다.
    pub doi: String,
    // 공개 전문을 볼 수 있는 주소입니다.
    pub oa_url: String,
    // 모델에는 초록만 전달합니다.
    #[serde(rename = "abstract")]
    pub summary: String,
    // 공개 이용 조건입니다.
    pub oa_license: String,
    // 출판본 또는 저장소 버전입니다.
    pub oa_version: String,
}

// 빠진 값은 채택 검사에서 걸러질 빈 문자열로 취급합니다.
fn field<'a>(v: &'a Value, path: &str) -> &'a str {
    // JSON 경로에 실제 문자열이 있어야 읽습니다.
    v.pointer(path).and_then(Value::as_str).unwrap_or("")
}
// Crossref 및 OpenAlex 제목 비교 규칙입니다.
fn normalized(title: &str) -> String {
    // HTML 엔티티와 유니코드 폭·공백 차이를 정리합니다.
    html_escape::decode_html_entities(title)
        .nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// OpenAlex 후보에서 라이선스·철회·버전·초록을 검사합니다.
fn candidate(v: &Value, wednesday: bool) -> Option<Paper> {
    // 공개 위치 중 최선으로 표시된 레코드를 사용합니다.
    let loc = &v["best_oa_location"];
    // DOI를 가진 자료만 다음 단계로 진행합니다.
    let doi = field(v, "/doi");
    // 공개 전문 주소는 PDF를 우선합니다.
    let url = [field(loc, "/pdf_url"), field(loc, "/landing_page_url")]
        .into_iter()
        .find(|s| !s.is_empty())?;
    // 라이선스 문자열을 기존 접두사 정책과 비교합니다.
    let license = field(loc, "/license").to_lowercase();
    // 출판 상태를 가져옵니다.
    let version = field(loc, "/version");
    // 비공개 자료, 철회 자료, 승인되지 않은 라이선스를 제외합니다.
    if !doi.starts_with("https://doi.org/")
        || v["is_retracted"] == true
        || loc["is_oa"] != true
        || ![
            "cc-by",
            "cc0",
            "public-domain",
            "pd",
            "open-government",
            "kogl",
        ]
        .iter()
        .any(|p| license.starts_with(p))
    {
        // 필수 조건이 부족한 레코드는 채택하지 않습니다.
        return None;
    }
    // 평일 일반 모드에서는 저널과 피어리뷰 이후 버전을 요구합니다.
    if !wednesday
        && (field(v, "/primary_location/source/type") != "journal"
            || !matches!(version, "acceptedVersion" | "publishedVersion"))
    {
        // 수요일에만 더 넓은 공개 자료를 허용합니다.
        return None;
    }
    // 역색인 위치를 기준으로 초록 단어를 복원합니다.
    let mut words = BTreeMap::new();
    // 단어별 출현 위치 배열을 순회합니다.
    for (word, positions) in v["abstract_inverted_index"].as_object()? {
        // 여러 번 등장한 단어도 원래 위치에 놓습니다.
        for pos in positions.as_array()? {
            // 숫자 위치가 없는 잘못된 레코드는 제외합니다.
            words.insert(pos.as_u64()?, word.as_str());
        }
    }
    // 초록이 비어 있으면 근거로 사용할 수 없습니다.
    if words.is_empty() {
        return None;
    }
    // 필터를 통과한 후보를 Crossref에 전달합니다.
    Some(Paper {
        // 제목은 두 DB 사이의 일치 판정에 사용합니다.
        title: v["title"].as_str()?.to_owned(),
        // 저자 순서를 보존합니다.
        authors: v["authorships"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| {
                a.pointer("/author/display_name")?
                    .as_str()
                    .map(String::from)
            })
            .collect(),
        // 주요 출처의 정식 이름을 보관합니다.
        journal: field(v, "/primary_location/source/display_name").to_owned(),
        // 연도가 누락된 경우 None을 보관합니다.
        year: v["publication_year"].as_i64(),
        // 빌린 주소를 결과 데이터가 소유하도록 복사합니다.
        doi: doi.to_owned(),
        // 검증한 공개 URL을 보존합니다.
        oa_url: url.to_owned(),
        // 순서대로 이어 붙인 초록입니다.
        summary: words.into_values().collect::<Vec<_>>().join(" "),
        // 공개 이용 조건을 기록합니다.
        oa_license: license,
        // 원문 버전을 기록합니다.
        oa_version: version.to_owned(),
    })
}

// 적격 자료와 manifest에 기록할 실제 호출 지표를 반환합니다.
pub fn search(client: &Client, keywords: [&str; 3], wed: bool) -> (Vec<Paper>, Value, bool) {
    // API 키와 요청자 이메일은 각 서비스에 필요한 범위로 제한합니다.
    let key = std::env::var("OPENALEX_API_KEY").unwrap_or_default();
    // 기본 연락처는 기존 운영값을 사용합니다.
    let mail =
        std::env::var("OPENALEX_MAILTO").unwrap_or_else(|_| "blueeye.research@gmail.com".into());
    // OpenAlex 호출 횟수와 성공·제한 횟수를 집계합니다.
    let (mut requests, mut success, mut limited) = (0, 0, 0);
    // 공급자 장애와 문법 오류를 정상 빈 결과와 구분합니다.
    let (mut outage, mut invalid) = (false, false);
    // DOI 중복 제거를 위해 순서와 집합을 따로 유지합니다.
    let (mut candidates, mut seen) = (Vec::new(), HashSet::new());
    // 요일별 세 개 검색어를 모두 확인합니다.
    for (i, keyword) in keywords.into_iter().enumerate() {
        // 두 검색 사이에만 간격을 둡니다.
        if i > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        // 수요일에는 저널 외의 공개 기술자료도 조회합니다.
        let filter = if wed {
            "open_access.is_oa:true,is_retracted:false,has_abstract:true"
        } else {
            "open_access.is_oa:true,type:article,is_retracted:false,primary_location.source.type:journal,has_abstract:true"
        };
        // 일시적인 제한이나 서버 오류를 최대 세 번 시도합니다.
        for attempt in 0..3 {
            // 사용자 입력을 쿼리 문자열에 안전하게 인코딩합니다.
            let mut req = client
                .get("https://api.openalex.org/works")
                .query(&[
                    ("search", keyword),
                    ("filter", filter),
                    ("per_page", "20"),
                    ("mailto", mail.as_str()),
                ])
                .timeout(Duration::from_secs(10));
            // OpenAlex 키는 OpenAlex에만 전달합니다.
            if !key.is_empty() {
                req = req.header("api-key", &key).query(&[("api_key", &key)]);
            }
            // 매번 실제 HTTP 요청을 집계합니다.
            requests += 1;
            // 기본 대기 간격을 지수적으로 증가시킵니다.
            let mut delay = 2_u64.pow(attempt + 1);
            // 응답 코드와 파싱 결과를 나눠 처리합니다.
            match req.send() {
                // 정상 응답의 자료 목록을 읽습니다.
                Ok(res) if res.status().is_success() => {
                    // 배열 이외의 응답은 공급자 형식 오류로 기록합니다.
                    match res
                        .json::<Value>()
                        .ok()
                        .and_then(|v| v["results"].as_array().cloned())
                    {
                        // 성공한 쿼리의 후보를 채택합니다.
                        Some(rows) => {
                            success += 1;
                            for p in rows.iter().filter_map(|v| candidate(v, wed)) {
                                if seen.insert(p.doi.to_lowercase()) {
                                    candidates.push(p);
                                }
                            }
                        }
                        // 빈 응답 본문과 정상 빈 배열을 구분합니다.
                        None => invalid = true,
                    }
                    // 이 검색어의 재시도를 끝냅니다.
                    break;
                }
                // 요청 제한에는 공급자가 지정한 대기 시간을 따릅니다.
                Ok(res) if res.status().as_u16() == 429 => {
                    // 제한 건수를 누적합니다.
                    limited += 1;
                    // 초 단위와 HTTP 날짜 형식을 모두 지원합니다.
                    if let Some(header) = res
                        .headers()
                        .get("Retry-After")
                        .and_then(|v| v.to_str().ok())
                    {
                        // 잘못된 지시에는 기본 대기를 사용합니다.
                        delay = header
                            .parse()
                            .ok()
                            .or_else(|| {
                                chrono::DateTime::parse_from_rfc2822(header).ok().map(|t| {
                                    (t.timestamp() - chrono::Utc::now().timestamp()).max(0) as u64
                                })
                            })
                            .unwrap_or(delay);
                    }
                }
                // 기타 영구 HTTP 오류는 같은 요청을 반복하지 않습니다.
                Ok(res) if !res.status().is_server_error() => {
                    outage = true;
                    break;
                }
                // 연결 또는 서버 오류는 다음 시도에서 회복될 수 있습니다.
                _ => outage = true,
            }
            // 마지막 실패 뒤에는 불필요하게 대기하지 않습니다.
            if attempt < 2 {
                std::thread::sleep(Duration::from_secs(delay.min(30)));
            }
        }
    }
    // Crossref에서 제목과 자료 유형을 다시 확인합니다.
    let mut papers = Vec::new();
    // 결과 순서를 유지하며 목표 10건까지만 검증합니다.
    for p in candidates {
        // 등록 기관에만 DOI 조회를 전송합니다.
        let response = client
            .get(format!(
                "https://api.crossref.org/works/{}",
                &p.doi["https://doi.org/".len()..]
            ))
            .timeout(Duration::from_secs(8))
            .send();
        // 연결 장애를 공급자 실패로 구분합니다.
        let Ok(res) = response else {
            outage = true;
            continue;
        };
        // 과부하와 미등록 DOI를 구별합니다.
        if !res.status().is_success() {
            outage |= res.status().is_server_error() || res.status().as_u16() == 429;
            continue;
        }
        // 형식 오류가 있는 API 응답은 채택하지 않습니다.
        let Ok(v) = res.json::<Value>() else {
            invalid = true;
            continue;
        };
        // 레코드의 자료 유형을 확인합니다.
        let kind = field(&v, "/message/type");
        // 수요일 외에는 저널 논문만 채택합니다.
        let allowed = kind == "journal-article"
            || wed
                && matches!(
                    kind,
                    "proceedings-article"
                        | "report"
                        | "book-chapter"
                        | "posted-content"
                        | "dataset"
                        | "monograph"
                        | "book"
                        | "standard"
                );
        // 제목과 유형이 모두 일치한 자료만 모델에 노출합니다.
        if allowed && normalized(field(&v, "/message/title/0")) == normalized(&p.title) {
            papers.push(p);
        }
        // 목표 수량에서 멈춥니다.
        if papers.len() == 10 {
            break;
        }
    }
    // 검색 품질과 게시 가능성을 구분하는 상태를 결정합니다.
    let status = if !papers.is_empty() {
        "SEARCH_OK"
    } else if limited > 0 && success < 3 {
        "OPENALEX_RATE_LIMITED"
    } else if outage {
        "PROVIDER_UNAVAILABLE"
    } else if invalid {
        "PROVIDER_INVALID_RESPONSE"
    } else {
        "SEARCH_GENUINE_EMPTY"
    };
    // 부분 성공은 메타데이터에 표시합니다.
    let degraded = if status == "SEARCH_GENUINE_EMPTY" {
        false
    } else {
        limited > 0 || papers.len() < 10 || success < 3
    };
    // 후속 단계에서 동일한 지표를 저장하도록 묶습니다.
    let metrics = json!({"status":status,"query_count":3,"request_count":requests,"rate_limited_count":limited,"success_count":success,"eligible_paper_count":papers.len(),"polite_pool_configured":!mail.is_empty()||!key.is_empty()});
    // 호출자에게 검증 결과를 넘깁니다.
    (papers, metrics, degraded)
}
