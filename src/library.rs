//! 일일 브리핑에서 실제로 인용한 DOI만 별도 Notion 데이터베이스에 보관합니다.
pub(crate) mod pdf;
pub mod recovery;
#[cfg(test)]
#[path = "../tests/regression/library.rs"]
mod regression;
use crate::{
    academic::Paper,
    notion::{Publisher, signature},
    schedule::ReportDate,
};
use anyhow::{Context, Result, ensure};
use reqwest::{
    Method,
    blocking::{RequestBuilder, multipart},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, time::Duration};

fn text(s: &str) -> Value {
    let chars: Vec<_> = s.chars().collect();
    Value::Array(
        chars
            .chunks(950)
            .map(|c| json!({"type":"text","text":{"content":c.iter().collect::<String>()}}))
            .collect(),
    )
}

fn request(n: &Publisher<'_>, method: Method, path: &str) -> RequestBuilder {
    std::thread::sleep(Duration::from_millis(360));
    n.client
        .request(method, format!("https://api.notion.com/v1/{path}"))
        .bearer_auth(&n.key)
        .header("Notion-Version", "2025-09-03")
        .timeout(Duration::from_secs(45))
}
fn response(req: RequestBuilder) -> Result<Value> {
    let res = req.send().context("Notion 연결 실패")?;
    ensure!(
        res.status().is_success(),
        "Notion HTTP {}",
        res.status().as_u16()
    );
    res.json().context("Notion 응답 형식 오류")
}
fn source(n: &Publisher<'_>) -> Result<String> {
    let root = n.children(&n.parent).context("보관함 위치 확인 실패")?;
    let matches: Vec<_> = root
        .iter()
        .filter(|b| b.pointer("/child_database/title") == Some(&json!("Paper Library")))
        .collect();
    ensure!(matches.len() == 1, "Paper Library DB 한 개 필요");
    let id = matches[0]["id"].as_str().context("DB ID 누락")?;
    let db = response(request(n, Method::GET, &format!("databases/{id}")))?;
    ensure!(
        db["data_sources"].as_array().is_some_and(|a| a.len() == 1),
        "데이터 원본 확인 필요"
    );
    Ok(db["data_sources"][0]["id"]
        .as_str()
        .context("원본 ID 누락")?
        .into())
}
fn upload(n: &Publisher<'_>, bytes: Vec<u8>, name: &str) -> Result<String> {
    let file = response(
        request(n, Method::POST, "file_uploads")
            .json(&json!({"mode":"single_part","filename":name,"content_type":"application/pdf"})),
    )?;
    let id = file["id"].as_str().context("파일 ID 누락")?;
    let part = multipart::Part::bytes(bytes)
        .file_name(name.to_owned())
        .mime_str("application/pdf")?;
    let sent = response(
        request(n, Method::POST, &format!("file_uploads/{id}/send"))
            .multipart(multipart::Form::new().part("file", part)),
    )?;
    ensure!(sent["status"] == "uploaded", "파일 전송 미완료");
    Ok(id.to_owned())
}

pub(crate) fn eligible(license: &str) -> bool {
    matches!(
        license,
        "cc0"
            | "public-domain"
            | "cc-by"
            | "cc-by-sa"
            | "cc-by-nd"
            | "cc-by-nc"
            | "cc-by-nc-sa"
            | "cc-by-nc-nd"
    )
}
fn topic(date: &ReportDate) -> String {
    date.day().1.replace(',', "·")
}
fn link(id: &str, date: &ReportDate) -> Value {
    let label = if crate::schedule::research::active() {
        format!("{} 연구", date.0)
    } else {
        date.0.to_string()
    };
    json!({"type":"text","text":{"content":label,"link":{"url":format!("https://www.notion.so/{}",id.replace('-',""))}}})
}

fn update_links(props: &Value, page: &str, date: &ReportDate) -> Result<Value> {
    let mut changes = json!({});
    let existing = props["관련 브리핑"]["rich_text"]
        .as_array()
        .context("브리핑 필드 누락")?;
    let target = link(page, date);
    if let Some(found) = existing
        .iter()
        .find(|r| r["text"]["link"]["url"] == target["text"]["link"]["url"])
    {
        ensure!(
            found["text"]["content"] == target["text"]["content"],
            "브리핑 날짜 불일치"
        );
    } else {
        ensure!(existing.len() < 99, "브리핑 연결 한도");
        let mut links = Vec::new();
        let mut insert_at = None;
        for r in existing {
            ensure!(r["type"] == "text", "기존 링크 수동 확인 필요");
            if let Some(value) = r["text"]["content"].as_str()
                && r["text"]["link"]["url"].is_string()
                && let Ok(previous) =
                    chrono::NaiveDate::parse_from_str(value.trim_end_matches(" 연구"), "%Y-%m-%d")
            {
                ensure!(
                    target["text"]["content"] != value,
                    "같은 날짜의 다른 브리핑 확인 필요"
                );
                if previous > date.0 && insert_at.is_none() {
                    insert_at = Some(links.len());
                }
            }
            let mut node = json!({"type":"text","text":r["text"]});
            if let Some(annotations) = r.get("annotations") {
                node["annotations"] = annotations.clone();
            }
            links.push(node);
        }
        let separator = json!({"type":"text","text":{"content":" · "}});
        if let Some(pos) = insert_at {
            links.insert(pos, separator);
            links.insert(pos, target);
        } else {
            if !links.is_empty() {
                links.push(separator);
            }
            links.push(target);
        }
        changes["관련 브리핑"] = json!({"rich_text":links});
    }
    let tags = props["연구 주제"]["multi_select"]
        .as_array()
        .context("주제 필드 누락")?;
    if !tags.iter().any(|v| v["name"] == topic(date)) {
        let mut all: Vec<_> = tags.iter().map(|t| json!({"id":t["id"]})).collect();
        all.push(json!({"name":topic(date)}));
        changes["연구 주제"] = json!({"multi_select":all});
    }
    Ok(changes)
}

fn upsert(
    n: &Publisher<'_>,
    source: &str,
    p: &Paper,
    page: &str,
    date: &ReportDate,
    events: &mut Vec<Value>,
    cached: Option<Vec<u8>>,
) -> Result<&'static str> {
    let doi = p.doi.to_lowercase();
    let query = response(
        request(n, Method::POST, &format!("data_sources/{source}/query"))
            .json(&json!({"filter":{"property":"DOI","url":{"equals":doi}},"page_size":2})),
    )?;
    let items = query["results"].as_array().context("DOI 조회 실패")?;
    ensure!(items.len() <= 1 && query["has_more"] == false, "DOI 중복");
    let (existing, mut props) = if let Some(row) = items.first() {
        let props = &row["properties"];
        let changes = update_links(props, page, date)?;
        let files = props["원문 PDF"]["files"]
            .as_array()
            .context("파일 필드 누락")?;
        ensure!(
            !files.is_empty() || props["SHA256"]["rich_text"] == json!([]),
            "기존 PDF 해시가 있으나 첨부가 없어 수동 확인 필요"
        );
        let id = row["id"].as_str().context("기존 ID 누락")?;
        if !files.is_empty() && changes == json!({}) {
            return Ok(if props["보관 상태"]["select"]["name"] == "첨부 완료" {
                "existing"
            } else {
                "check_pdf"
            });
        }
        (Some((id, !files.is_empty())), changes)
    } else {
        (
            None,
            json!({"논문 제목":{"title":text(&p.title)},"DOI":{"url":doi},"저자":{"rich_text":text(&p.authors.join(", "))},
        "학술지":{"rich_text":text(&p.journal)},"발행 연도":{"number":p.year},"초록":{"rich_text":text(&p.summary)},
        "연구 주제":{"multi_select":[{"name":topic(date)}]},"검증 등급":{"select":{"name":"Verified"}},
        "분석 상태":{"select":{"name":"미분석"}},"관련 브리핑":{"rich_text":[link(page,date)]},
        "출처 URL":{"url":p.oa_url},"라이선스":{"rich_text":text(&p.oa_license)}}),
        )
    };
    let mut status = if existing.is_some_and(|(_, has)| has)
        && items[0]["properties"]["보관 상태"]["select"]["name"] != "첨부 완료"
    {
        "check_pdf"
    } else {
        "existing"
    };
    let mut digest = None;
    if !existing.is_some_and(|(_, has)| has) {
        status = "link_only";
        if let Some(url) = p.pdf_url.as_deref().filter(|_| eligible(&p.oa_license)) {
            status = "check_pdf";
            let downloaded = cached
                .map_or_else(|| pdf::download(url), Ok)
                .inspect_err(|e| {
                    events.push(
                    json!({"stage":"PDF_DOWNLOAD","at":crate::audit::now(),"detail":e.to_string()}),
                )
                });
            if let Ok(data) = downloaded {
                let hash = format!("{:x}", Sha256::digest(&data));
                let size = data.len();
                events.push(json!({"stage":"PDF_SOURCE","at":crate::audit::now(),"size_bytes":size,"sha256":hash,"detail":"원본 크기 및 해시 기록"}));
                let name = format!("{}-{}.pdf", p.year.unwrap_or_default(), &hash[..16]);
                if let Ok(upload_id) = upload(n, data, &name).inspect_err(|e|events.push(json!({"stage":"NOTION_UPLOAD","at":crate::audit::now(),"detail":e.to_string()}))) {
                    props["원문 PDF"] = json!({"files":[{"name":name,"type":"file_upload","file_upload":{"id":upload_id}}]});
                    props["SHA256"] = json!({"rich_text":text(&hash)});
                    digest = Some((hash,size));
                    status = "attached";
                }
            }
        }
        let label = match status {
            "attached" | "check_pdf" => "확인 필요",
            _ => "링크만",
        };
        props["보관 상태"] = json!({"select":{"name":label}});
        if let Some(row) = items.first()
            && props.as_object().unwrap().len() == 1
            && row["properties"]["보관 상태"]["select"]["name"] == label
        {
            return Ok(status);
        }
    }
    let written = if let Some((id, _)) = existing {
        response(
            request(n, Method::PATCH, &format!("pages/{id}")).json(&json!({"properties":props})),
        )?
    } else {
        response(request(n, Method::POST, "pages").json(
            &json!({"parent":{"type":"data_source_id","data_source_id":source},"properties":props}),
        ))?
    };
    let id = written["id"].as_str().context("등록 ID 누락")?;
    let read = response(request(n, Method::GET, &format!("pages/{id}")))?;
    let actual = &read["properties"];
    ensure!(
        actual["DOI"]["url"] == doi && update_links(actual, page, date)? == json!({}),
        "등록 재조회 불일치"
    );
    if let Some((hash, size)) = digest {
        verify_attachment(actual, &doi, size, &hash)?;
        mark_attached(n, id)?;
        events.push(json!({"stage":"PDF_READBACK","at":crate::audit::now(),"size_bytes":size,"sha256":hash,"detail":"첨부 크기 및 해시 일치"}));
    }
    Ok(status)
}

fn mark_attached(n: &Publisher<'_>, id: &str) -> Result<()> {
    let result = response(request(n, Method::PATCH, &format!("pages/{id}")).json(
        &json!({"properties":{
            "보관 상태":{"select":{"name":"첨부 완료"}}
        }}),
    ))?;
    ensure!(
        result["properties"]["보관 상태"]["select"]["name"] == "첨부 완료",
        "상태 재확인 필요"
    );
    Ok(())
}

fn verify_attachment(actual: &Value, doi: &str, size: usize, hash: &str) -> Result<()> {
    ensure!(
        actual["DOI"]["url"] == doi
            && actual["원문 PDF"]["files"]
                .as_array()
                .is_some_and(|a| a.len() == 1)
            && actual["원문 PDF"]["files"][0]["type"] == "file"
            && actual["SHA256"]["rich_text"][0]["plain_text"] == hash,
        "첨부 검증 실패"
    );
    let url = actual["원문 PDF"]["files"][0]["file"]["url"]
        .as_str()
        .context("첨부 주소 누락")?;
    let saved = pdf::download(url).map_err(|_| anyhow::anyhow!("첨부 PDF 재다운로드 실패"))?;
    verify_bytes(&saved, size, hash)
}

fn verify_bytes(saved: &[u8], size: usize, hash: &str) -> Result<()> {
    ensure!(saved.len() == size, "첨부 PDF 크기 불일치");
    ensure!(
        format!("{:x}", Sha256::digest(saved)) == hash,
        "첨부 PDF SHA-256 불일치"
    );
    Ok(())
}

pub(crate) fn citations(blocks: &[Value]) -> HashSet<String> {
    blocks
        .iter()
        .skip_while(|b| {
            let (k, parts) = signature(b);
            k != "heading_2"
                || !parts
                    .iter()
                    .any(|(s, _)| s.contains("참고문헌") || s.contains("기술 자료"))
        })
        .skip(1)
        .take_while(|b| b["type"] != "divider" && b["type"] != "heading_2")
        .flat_map(|b| signature(b).1)
        .filter_map(|(_, url)| url)
        .filter(|u| u.starts_with("https://doi.org/"))
        .map(|s| s.to_lowercase())
        .collect()
}
pub fn sync(
    n: &Publisher<'_>,
    date: &ReportDate,
    page: &str,
    blocks: &[Value],
    papers: &[Paper],
    mut files: crate::verification::pdf::Files,
) -> Result<Value> {
    let source = source(n)?;
    let mut dois = citations(blocks);
    ensure!(!dois.is_empty() || papers.is_empty(), "참고문헌 DOI 없음");
    let mut results = Vec::new();
    for p in papers {
        if !dois.remove(&p.doi.to_lowercase()) {
            continue;
        }
        let mut events = Vec::new();
        let status = match upsert(n, &source, p, page, date, &mut events, files.remove(&p.doi)) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("::warning::Paper Library {}", e);
                events.push(
                    json!({"stage":"NOTION_ROW","at":crate::audit::now(),"detail":e.to_string()}),
                );
                "failed"
            }
        };
        results.push(json!({"doi":p.doi,"status":status,"events":events}));
    }
    let incomplete = !dois.is_empty()
        || results
            .iter()
            .any(|r| matches!(r["status"].as_str(), Some("failed" | "check_pdf")));
    Ok(json!({"incomplete":incomplete,"unmatched":dois.len(),"items":results}))
}
