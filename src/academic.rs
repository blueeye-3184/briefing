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
    #[serde(default)]
    pub pdf_url: Option<String>,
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
    if !doi
        .strip_prefix("https://doi.org/10.")
        .and_then(|d| d.split_once('/'))
        .is_some_and(|(prefix, suffix)| {
            !prefix.is_empty() && !suffix.is_empty() && !doi.chars().any(char::is_whitespace)
        })
        || field(v, "/title").trim().is_empty()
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
        pdf_url: loc["pdf_url"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned),
        // 순서대로 이어 붙인 초록입니다.
        summary: words.into_values().collect::<Vec<_>>().join(" "),
        // 공개 이용 조건을 기록합니다.
        oa_license: license,
        // 원문 버전을 기록합니다.
        oa_version: version.to_owned(),
    })
}

mod discovery;
mod history;
use history::History;
mod provider;
mod review;
use provider::{Cache, Provider};
use review::Grade;
use std::{path::Path, time::Instant};

fn preliminary(row: &Value, wed: bool) -> Result<Paper, Grade> {
    if row["is_retracted"] == true || field(row, "/title").trim().is_empty() {
        return Err(Grade::Rejected);
    }
    if field(row, "/type") == "preprint"
        || field(row, "/best_oa_location/version") == "submittedVersion"
    {
        return Err(Grade::Preprint);
    }
    if field(row, "/doi").trim().is_empty() {
        return Err(Grade::NoDoi);
    }
    candidate(row, wed).ok_or(Grade::Rejected)
}

// 화요일 목조 건축의 재료와 접합부를 한 번의 제목 검색으로 보완한다.
const TIMBER_SEARCH: &str = r#""cross-laminated timber" OR glulam OR "glued laminated timber" OR "timber connections" OR "timber joints" OR "CLT panels" OR "CLT walls" OR 집성재 OR "목구조 접합부" OR "직교집성판""#;

fn green_building(title: &str) -> bool {
    let t = normalized(title).replace('-', " ");
    let compact = t.replace(' ', "");
    if ["집성재", "직교집성판"]
        .iter()
        .any(|word| compact.contains(word))
    {
        return true;
    }
    if t.split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "clt")
        && [
            "panel",
            "wall",
            "joint",
            "connection",
            "seismic",
            "fire",
            "floor",
            "beam",
            "column",
            "구조",
            "벽",
            "내화",
            "내진",
        ]
        .iter()
        .any(|word| t.contains(word))
    {
        return true;
    }
    [
        "glulam",
        "목조",
        "목재",
        "목구조",
        "흙건축",
        "흙 건축",
        "건축",
        "건물",
        "한옥",
        "timber",
        "wooden building",
        "wood construction",
        "earthen",
        "rammed earth",
        "green building",
        "sustainable building",
        "low carbon building",
        "sustainable architecture",
        "building material",
        "building energy",
    ]
    .iter()
    .any(|term| t.contains(term))
}

// 모델에 보내는 자료와 사람이 확인할 후보를 분리합니다.
fn assess(
    rows: Vec<Value>,
    wed: bool,
    history: &History,
    mut crossref: impl FnMut(&Paper) -> Option<Value>,
) -> (Vec<Paper>, Vec<Value>) {
    let mut papers = Vec::new();
    let mut review = Vec::new();
    let mut seen = HashSet::new();
    let mut ranked = Vec::new();
    for row in rows {
        let id = review::identity(&row);
        if let Some(key) = &id
            && !seen.insert(key.clone())
        {
            continue;
        }
        let rank = history.rank(id.as_deref().unwrap_or_default());
        let order = row["topic_position"].as_u64().unwrap_or(u64::MAX);
        ranked.push((rank, order, id, row));
    }
    // 같은 DOI의 첫 관측을 유지한 뒤 동순위는 기존 검색 관련도 순서를 보존합니다.
    ranked.sort_by_key(|v| (v.0, v.1));
    for ((count, last), _, id, row) in ranked {
        let (grade, detail) = match preliminary(&row, wed) {
            Err(g) => (g, Value::Null),
            Ok(_) if row["off_topic"] == true => {
                (Grade::Rejected, json!({"reason":"topic_mismatch"}))
            }
            Ok(_) if papers.len() >= crate::schedule::research::target() => {
                (Grade::NotChecked, json!({"reason":"target_reached"}))
            }
            Ok(p) => {
                if let Some(m) = crossref(&p) {
                    let (grade, detail) = review::classify(&p, &m, wed);
                    if grade == Grade::Verified {
                        papers.push(p)
                    }
                    (grade, detail)
                } else {
                    (Grade::Unverified, Value::Null)
                }
            }
        };
        review.push(json!({"grade":grade,"id":id,"title":row["title"],"doi":row["doi"],"source":row.get("origin").and_then(Value::as_str).unwrap_or("OpenAlex"),
            "openalex_id":row["id"],"year":row["publication_year"],"first_author":row.pointer("/authorships/0/author/display_name"),
            "journal":row.pointer("/primary_location/source/display_name"),"license":row.pointer("/best_oa_location/license"),
            "pdf_url":row.pointer("/best_oa_location/pdf_url"),"landing_page_url":row.pointer("/best_oa_location/landing_page_url"),
            "prior_count":count,"last_cited":last.map(|d|d.to_string()),"check":detail}));
    }
    (papers, review)
}

pub enum Selection<'a> {
    Standalone,
    Daily,
    Published(&'a HashSet<String>),
}
// 주제 검색은 일일 실행 종류에만 의존한다. 과거 인용은 순위 계산에만 사용한다.
fn daily_topics(mode: &Selection<'_>, day: &str) -> Option<[&'static str; 2]> {
    if !matches!(mode, Selection::Daily) {
        return None;
    }
    Some(match day {
        "월요일" => ["구미 부동산", "김천 주택"],
        "화요일" => ["mass timber buildings", "rammed earth"],
        "수요일" => ["BIM automation", "generative building design"],
        "목요일" => ["landscape design", "urban green space"],
        "금요일" => ["건설 연구개발", "건축 기술개발"],
        "토요일" => ["architectural practice management", "architectural firms"],
        _ => ["building information database", "BIM data management"],
    })
}
pub fn search(
    client: &Client,
    date: &crate::schedule::ReportDate,
    mode: Selection<'_>,
) -> anyhow::Result<(Vec<Paper>, Value, bool)> {
    let history = if matches!(mode, Selection::Daily) {
        History::read(client, date)
    } else {
        History::default()
    };
    let published = if let Selection::Published(ids) = mode {
        Some(ids)
    } else {
        None
    };
    let (day, topic, keywords) = date.day();
    let wed = date.technical();
    let research = crate::schedule::research::active();
    std::fs::create_dir_all("artifacts")?;
    let key = std::env::var("OPENALEX_API_KEY").unwrap_or_default();
    let mail =
        std::env::var("OPENALEX_MAILTO").unwrap_or_else(|_| "blueeye.research@gmail.com".into());
    let path = Path::new("artifacts/academic-cache-v1.json");
    let mut cache = Cache::load(path, chrono::Utc::now().timestamp());
    let mut oa = Provider::default();
    let mut cr = Provider::default();
    let mut rows = Vec::new();
    let mut previous = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(180);
    let filter = if wed {
        "open_access.is_oa:true,is_retracted:false,has_abstract:true"
    } else {
        "open_access.is_oa:true,type:article,is_retracted:false,primary_location.source.type:journal,has_abstract:true"
    };
    let extra = discovery::search(client, keywords[0], &mut cache, &mut cr, deadline);
    let mut discovery_queries = Vec::new();
    let mut queries: Vec<_> = keywords
        .into_iter()
        .map(|k| (k, filter.to_string(), "OpenAlex"))
        .collect();
    queries.push((
        keywords[0],
        format!("{filter},authorships.institutions.country_code:KR"),
        "OpenAlex_KR",
    ));
    let ids = extra
        .candidates
        .keys()
        .filter(|k| k.starts_with("https://doi.org/"))
        .cloned()
        .collect::<Vec<_>>();
    if !ids.is_empty() {
        queries.push(("", format!("{filter},doi:{}", ids.join("|")), "DOI_batch"));
    }
    let titles = if research && published.is_none() {
        Some(crate::schedule::research::TITLES[date.index()])
    } else {
        daily_topics(&mode, day)
    };
    if let Some(terms) = titles {
        for term in terms {
            queries.push((
                "",
                format!(
                    "{filter},title.search:{term},to_publication_date:{}",
                    date.0
                ),
                "OpenAlex_topic",
            ));
        }
    }
    if let Some(target) = published {
        let mut ids: Vec<_> = target
            .iter()
            .filter(|d| discovery::identifier(d).is_some())
            .cloned()
            .collect();
        ids.sort();
        if !ids.is_empty() {
            queries.push(("", format!("{filter},doi:{}", ids.join("|")), "Published"));
        }
    }
    if !research && day == "화요일" && published.is_none() {
        // 먼저 받은 DOI를 보존하므로 주제별 순위가 있는 결과를 앞에 둔다.
        queries.insert(
            0,
            (
                "",
                format!(
                    "{filter},title.search:{TIMBER_SEARCH},to_publication_date:{}",
                    date.0
                ),
                "OpenAlex_timber",
            ),
        );
    }
    let query_count = queries.len();
    for (keyword, filter, origin) in queries {
        let by_title = matches!(origin, "OpenAlex_timber" | "OpenAlex_topic");
        let before = oa.fallback_hits;
        let result = oa.get(
            &mut cache,
            format!("oa:{filter}:{keyword}"),
            deadline,
            || {
                let mut req = client.get("https://api.openalex.org/works").query(&[
                    ("filter", filter.as_str()),
                    ("per_page", if keyword.is_empty() { "25" } else { "20" }),
                    ("mailto", mail.as_str()),
                ]);
                if by_title {
                    req = req.query(&[("sort", "publication_date:desc")]);
                }
                if !keyword.is_empty() {
                    req = req.query(&[("search", keyword)]);
                }
                if !key.is_empty() {
                    req = req.query(&[("api_key", key.as_str())]);
                }
                provider::request(req, true)
            },
            std::thread::sleep,
        );
        discovery_queries.push(json!({"source":origin,"count":result.as_ref().and_then(Value::as_array).map(Vec::len),"fallback":oa.fallback_hits>before}));
        if let Some(Value::Array(mut batch)) = result {
            if origin == "DOI_batch" {
                batch.retain(|v| {
                    review::identity(v).is_some_and(|id| extra.candidates.contains_key(&id))
                });
            }
            for (position, item) in batch.iter_mut().enumerate() {
                if by_title {
                    item["topic_position"] = json!(position);
                }
                if published.is_none()
                    && (if research {
                        !crate::schedule::research::relevant(date.index(), field(item, "/title"))
                    } else {
                        day == "화요일" && !green_building(field(item, "/title"))
                    })
                {
                    item["off_topic"] = json!(true);
                }
                item["origin"] = json!(origin);
            }
            if oa.fallback_hits > before {
                previous.append(&mut batch);
            } else {
                rows.append(&mut batch);
            }
        }
    }
    // 같은 DOI에 대해 새 검색이 철회·라이선스 변경을 알리면 이전 판정으로 덮지 않습니다.
    rows.append(&mut previous);
    if let Some(target) = published {
        rows.retain(|row| review::identity(row).is_some_and(|id| target.contains(&id)));
    }
    let (papers, mut review) = assess(rows, wed, &history, |p| {
        let doi = p.doi.strip_prefix("https://doi.org/")?;
        cr.get(
            &mut cache,
            format!("cr:{}", doi.to_lowercase()),
            deadline,
            || {
                let mut url = reqwest::Url::parse("https://api.crossref.org/works/").unwrap();
                url.path_segments_mut().unwrap().pop_if_empty().push(doi);
                provider::request(client.get(url), false)
            },
            std::thread::sleep,
        )
    });
    let discovery = extra.merge(&mut review);
    let saved = cache.save(path).is_ok();
    let mut counts = std::collections::BTreeMap::new();
    for item in &review {
        *counts
            .entry(item["grade"].as_str().unwrap())
            .or_insert(0usize) += 1;
    }
    let status = if !papers.is_empty() {
        "SEARCH_OK"
    } else if oa.retry_at.is_some() && oa.stopped {
        "OPENALEX_RATE_LIMITED"
    } else if oa.unavailable || cr.unavailable {
        "PROVIDER_UNAVAILABLE"
    } else if oa.invalid || cr.invalid {
        "PROVIDER_INVALID_RESPONSE"
    } else {
        "SEARCH_GENUINE_EMPTY"
    };
    let degraded = status != "SEARCH_GENUINE_EMPTY"
        && (papers.len() < crate::schedule::research::target()
            || oa.rate_limited_count + cr.rate_limited_count > 0
            || oa.unavailable
            || cr.unavailable
            || oa.invalid
            || cr.invalid
            || oa.fallback_hits > 0);
    let metrics = json!({"citation_history":history.metrics(&papers),"status":status,"query_count":query_count,"discovery":discovery,"queries":discovery_queries,"request_count":oa.request_count,"rate_limited_count":oa.rate_limited_count,
        "success_count":oa.success_count,"eligible_paper_count":papers.len(),"polite_pool_configured":!mail.is_empty(),
        "api_key_configured":!key.trim().is_empty(),"openalex":oa,"crossref":cr,"cache_saved":saved,"grades":counts});
    let output = json!({"report_date":date.0.to_string(),"topic":topic,"collected_at":crate::audit::now(),
        "academic_search":metrics,"items":review});
    std::fs::write(
        format!("artifacts/paper-review-{}.json", date.0),
        serde_json::to_vec_pretty(&output)?,
    )?;
    Ok((papers, metrics, degraded))
}
