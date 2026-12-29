//! 공식 자료와 언론 보도는 논문 판정 및 모델 입력에서 분리합니다.
use crate::{official, schedule::ReportDate};
use anyhow::{Result, ensure};
use chrono::Datelike;
use reqwest::{Url, blocking::Client};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

fn clean(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['[', ']', '<', '>', '*', '`'], "")
}
fn relevant(title: &str, policy: &Value) -> Option<String> {
    let normalized = |s: &str| s.replace(' ', "").to_lowercase();
    let title = normalized(title);
    // 친환경 농업, 금융 데이터베이스 등 다른 분야의 동음이의어를 제외합니다.
    if ![
        "건축",
        "건설",
        "건물",
        "주거",
        "주택",
        "부동산",
        "아파트",
        "지가",
        "토지",
        "도시",
        "조경",
        "공원",
        "목조",
        "황토",
        "국토",
        "국토부",
        "bim",
        "스마트시티",
        "공간정보",
        "건축사",
        "리모델링",
        "인프라",
        "아파트",
        "재개발",
        "재건축",
        "분양",
    ]
    .iter()
    .any(|term| title.contains(term))
    {
        return None;
    }
    let matches = |word: &&Value| {
        word.as_str()
            .is_some_and(|s| !s.is_empty() && title.contains(&normalized(s)))
    };
    if policy["excluded_keywords"]
        .as_array()?
        .iter()
        .find(matches)
        .is_some()
    {
        return None;
    }
    policy["required_keywords"]
        .as_array()?
        .iter()
        .find(matches)?
        .as_str()
        .map(str::to_owned)
}
fn parse_news(body: &str, date: &ReportDate, policy: &Value) -> Result<Vec<Value>> {
    let xml = roxmltree::Document::parse(body)?;
    ensure!(xml.root_element().has_tag_name("rss"), "RSS 형식 오류");
    let mut records = Vec::new();
    for row in xml.descendants().filter(|n| n.has_tag_name("item")) {
        let field = |tag: &str| {
            row.children()
                .find(|c| c.has_tag_name(tag))
                .and_then(|c| c.text())
                .unwrap_or("")
                .trim()
        };
        let title = clean(field("title"));
        let Some(kw) = relevant(&title, policy) else {
            continue;
        };
        let Some(published) = official::parse_date(field("pubDate")) else {
            continue;
        };
        if !(0..7).contains(&(date.0 - published).num_days()) {
            continue;
        }
        let Ok(mut url) = Url::parse(field("link")) else {
            continue;
        };
        if url.scheme() != "https"
            || url.host_str() != Some("www.yna.co.kr")
            || !url.path().starts_with("/view/")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            continue;
        }
        url.set_query(None);
        url.set_fragment(None);
        records.push(json!({"url":url.as_str(),"title":title,"publisher":"연합뉴스","published_at":published.to_string(),"keyword":kw}));
    }
    Ok(records)
}
fn fetch(client: &Client, feed: &str, date: &ReportDate, p: &Value) -> Result<Vec<Value>> {
    let res = client
        .get(format!("https://www.yna.co.kr/rss/{feed}.xml"))
        .timeout(Duration::from_secs(10))
        .send()
        .map_err(|_| anyhow::anyhow!("RSS 접속 실패"))?;
    ensure!(
        res.status().is_success(),
        "RSS HTTP {}",
        res.status().as_u16()
    );
    parse_news(&res.text()?, date, p)
}
pub fn collect(client: &Client, date: &ReportDate) -> Result<Value> {
    let policies: Value = serde_json::from_str(include_str!("../resources/topic-policies.json"))?;
    let p = &policies[date.0.weekday().num_days_from_monday() as usize];
    let official = official::collect(date)?;
    let mut gov = Vec::new();
    let mut statistics = Vec::new();
    for r in official["official_sources"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let title = clean(r["title"].as_str().unwrap_or(""));
        if r["source_type"] == "statistics" && date.0.weekday() == chrono::Weekday::Mon {
            statistics.push(json!({"url":r["url"],"title":title,"publisher":r["publisher"],"published_at":"","keyword":"전월 통계"}));
        } else if let Some(kw) = relevant(&title, p) {
            gov.push(json!({"url":r["url"],"title":title,"publisher":r["publisher"],"published_at":r["published_at"],"keyword":kw}));
        }
    }
    gov.truncate(3);
    gov.extend(statistics);
    let mut feeds = Vec::new();
    let mut news = Vec::new();
    let mut seen = HashSet::new();
    for feed in ["industry", "economy"] {
        match fetch(client,feed,date,p){
            Ok(batch)=>{
                feeds.push(json!({"feed":feed,"matched":batch.len()}));
                for row in batch{
                    if seen.insert(row["url"].as_str().unwrap().to_owned()){news.push(row)}
                }
            }
            Err(e)=>feeds.push(json!({"feed":feed,"error":if e.is::<reqwest::Error>(){"RSS 응답 오류".to_string()}else{e.to_string()}}))
        }
    }
    news.sort_by(|a, b| b["published_at"].as_str().cmp(&a["published_at"].as_str()));
    news.truncate(3);
    let log = json!({"date":date.0.to_string(),"official":gov,"news":news,"feeds":feeds,
        "providers":official["provider_results"].as_array().into_iter().flatten().map(|r|json!({"id":r["provider_id"],"reason":r["reason"],"accepted":r["candidates"].as_array().map(Vec::len)})).collect::<Vec<_>>(),
        "deficits":official["deficits"]});
    std::fs::create_dir_all("artifacts")?;
    std::fs::write(
        format!("artifacts/sources-{}.json", date.0),
        serde_json::to_vec_pretty(&log)?,
    )?;
    Ok(log)
}
pub fn render(log: &Value) -> String {
    let mut out = String::new();
    for (key, heading) in [("official", "공식 자료"), ("news", "산업·정책 뉴스")] {
        let Some(rows) = log[key].as_array().filter(|a| !a.is_empty()) else {
            continue;
        };
        out.push_str(&format!("\n\n## {heading} · 보조 자료\n"));
        for r in rows {
            let get = |k: &str| r[k].as_str().unwrap_or("");
            let url = get("url").replace('(', "%28").replace(')', "%29");
            if get("keyword") == "전월 통계" {
                out.push_str(&format!(
                    "- [{}]({}) · {}\n",
                    clean(get("title")),
                    url,
                    get("publisher")
                ));
                continue;
            }
            out.push_str(&format!(
                "- [{}]({}) · {} · {} · {}\n",
                clean(get("title")),
                url,
                get("publisher"),
                get("published_at").get(..10).unwrap_or(""),
                get("keyword")
            ));
        }
    }
    out
}
#[test]
fn rss_boundaries() {
    assert_eq!(
        relevant(
            "친환경 농업 기반 구축 사업",
            &json!({"required_keywords":["친환경"],"excluded_keywords":[]})
        ),
        None
    );
    let mut rows = String::new();
    for (day, host, title) in [
        (29, "www.yna.co.kr", "목조 건축 정책"),
        (30, "www.yna.co.kr", "목조"),
        (22, "www.yna.co.kr", "목조"),
        (29, "www.yna.co.kr.evil", "목조"),
        (29, "www.yna.co.kr", "무관"),
        (29, "www.yna.co.kr", "목조 광고"),
    ] {
        rows += &format!(
            "<item><title>{title}</title><link>https://{host}/view/id?track=abc</link><pubDate>2026-12-{day}</pubDate></item>"
        );
    }
    let news = parse_news(
        &format!("<rss>{rows}</rss>"),
        &ReportDate::parse("2026-12-29").unwrap(),
        &json!({"required_keywords":["목조"],"excluded_keywords":["광고"]}),
    )
    .unwrap();
    assert_eq!(news.len(), 1);
    assert_eq!(news[0]["url"], "https://www.yna.co.kr/view/id");
    assert!(render(&json!({"news":news})).contains("목조 건축 정책"));
}

#[test]
fn monthly_statistics_do_not_imply_a_publication_day() {
    let md = render(
        &json!({"official":[{"keyword":"전월 통계","title":"2026-11 주민등록인구 · 구미 200명 · 김천 100명","publisher":"KOSIS","url":"https://kosis.kr/" }]}),
    );
    assert!(md.contains("구미 200명 · 김천 100명](https://kosis.kr/) · KOSIS"));
    assert!(!md.contains("2026-11-01"));
    assert!(crate::notion::blocks(&md).is_ok());
}
