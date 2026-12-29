use super::*;
use std::collections::BTreeMap;

// KCI 식별자와 DOI가 각각 있는 경우를 구분해 교차 검증 전 후보로만 취급합니다.
fn kci_records(body: &str) -> anyhow::Result<Vec<Value>> {
    let doc = roxmltree::Document::parse(body)?;
    anyhow::ensure!(
        !doc.descendants().any(
            |n| n.has_tag_name("error") || n.has_tag_name("errorCode") && n.text() != Some("0")
        ),
        "KCI error"
    );
    let mut rows = Vec::new();
    for info in doc.descendants().filter(|n| n.has_tag_name("articleInfo")) {
        let val = |tag: &str| {
            info.descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .unwrap_or("")
                .trim()
        };
        let id = info.attribute("article-id").unwrap_or("");
        if !val("article-title").is_empty() && !id.is_empty() {
            rows.push(json!({"kci_id":id,"title":val("article-title"),"doi":val("doi")}));
        }
    }
    anyhow::ensure!(
        !rows.is_empty()
            || doc.descendants().any(|n| n.has_tag_name("total")
                || n.has_tag_name("totalCount")
                || n.has_tag_name("records")),
        "KCI format"
    );
    Ok(rows)
}

fn kci(client: &Client, term: &str) -> (&'static str, Vec<Value>) {
    let Ok(token) = std::env::var("KCI_API_KEY") else {
        return ("not_configured", vec![]);
    };
    if token.trim().is_empty() {
        return ("not_configured", vec![]);
    }
    let res = client
        .get("https://open.kci.go.kr/po/openapi/openApiSearch.kci")
        .query(&[
            ("apiCode", "articleSearch"),
            ("key", token.as_str()),
            ("title", term),
            ("displayCount", "10"),
        ])
        .timeout(Duration::from_secs(10))
        .send();
    let Ok(res) = res else {
        return ("connection_error", vec![]);
    };
    if res.status().as_u16() == 429 {
        return ("rate_limited", vec![]);
    }
    if !res.status().is_success() {
        return ("http_error", vec![]);
    }
    match res.text().ok().and_then(|s| kci_records(&s).ok()) {
        Some(rows) => ("ok", rows),
        None => ("invalid_response", vec![]),
    }
}

pub(super) fn identifier(s: &str) -> Option<String> {
    let id = s.trim().to_ascii_lowercase();
    let id = id.strip_prefix("https://doi.org/").unwrap_or(&id);
    (id.starts_with("10.")
        && id.contains('/')
        && !id
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ',' | '|' | '+' | '!')))
    .then(|| format!("https://doi.org/{id}"))
}

pub(super) struct Discovery {
    pub metrics: Value,
    pub candidates: BTreeMap<String, Value>,
}

impl Discovery {
    pub fn merge(self, items: &mut Vec<Value>) -> Value {
        let mut remaining = self.candidates;
        for item in items.iter_mut() {
            if let Some(id) = review::identity(item)
                && let Some(extra) = remaining.remove(&id)
            {
                item["discovery"] = extra;
            }
        }
        for (id, mut row) in remaining {
            row["grade"] = if id.starts_with("kci:") {
                json!("NoDoi")
            } else {
                json!("Unverified")
            };
            row["id"] = json!(id);
            items.push(row);
        }
        self.metrics
    }
}

pub(super) fn search(
    client: &Client,
    term: &str,
    cache: &mut Cache,
    cr: &mut Provider,
    deadline: Instant,
) -> Discovery {
    let cross = cr.get(
        cache,
        format!("search:cr:{term}"),
        deadline,
        || {
            let req = client.get("https://api.crossref.org/works").query(&[
                ("query.title", term),
                ("filter", "type:journal-article"),
                ("rows", "12"),
                ("select", "DOI,title"),
            ]);
            provider::request(req, false)
        },
        std::thread::sleep,
    );
    let (status, domestic) = kci(client, term);
    let mut candidates = BTreeMap::new();
    for row in cross
        .as_ref()
        .and_then(|v| v["items"].as_array())
        .into_iter()
        .flatten()
    {
        if let Some(id) = identifier(field(row, "/doi")) {
            candidates.insert(
                id.clone(),
                json!({"doi":id,"title":row["title"],"source":"Crossref"}),
            );
        }
    }
    let count = candidates.len();
    for row in &domestic {
        let id = identifier(field(row, "/doi"));
        let key = id
            .clone()
            .unwrap_or_else(|| format!("kci:{}", field(row, "/kci_id")));
        let item = candidates
            .entry(key)
            .or_insert_with(|| json!({"title":row["title"],"doi":id,"source":"KCI"}));
        item["kci_id"] = row["kci_id"].clone();
    }
    let metrics = json!({"crossref_query_ok":cross.is_some(),"crossref_count":count,"kci_status":status,"kci_count":domestic.len()});
    Discovery {
        metrics,
        candidates,
    }
}

#[test]
fn kci_and_crossref_candidates_cannot_bypass_checks() {
    let xml = r#"<records><record><articleInfo article-id="ART001"><title-group><article-title>친환경 건축</article-title></title-group><doi>10.1/ABC</doi></articleInfo></record></records>"#;
    assert_eq!(kci_records(xml).unwrap()[0]["kci_id"], "ART001");
    assert!(kci_records("<error>denied</error>").is_err());
    assert_eq!(identifier("10.1/ABC").unwrap(), "https://doi.org/10.1/abc");
    assert!(identifier("10.1/abc|x").is_none());
    let mut out = vec![];
    Discovery {
        metrics: json!({}),
        candidates: BTreeMap::from([
            ("kci:1".into(), json!({})),
            ("https://doi.org/10.1/a".into(), json!({})),
        ]),
    }
    .merge(&mut out);
    assert_eq!(out[0]["grade"], "Unverified");
    assert_eq!(out[1]["grade"], "NoDoi");
}
