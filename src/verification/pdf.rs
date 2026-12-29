//! PDF 원문은 토큰 공급자나 실행 로그에 전송하지 않는다.
use super::*;
use crate::library;
use std::{
    collections::HashMap,
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
const TEXT_LIMIT: usize = 2 * 1024 * 1024;
const PAGE_LIMIT: usize = 80;
const NUMBER_LIMIT: usize = 600;
pub type Files = HashMap<String, Vec<u8>>;

#[derive(Default)]
pub struct Index {
    pub files: Files,
    pub records: Vec<Value>,
}

#[cfg(windows)]
fn extractor() -> Command {
    // Windows의 일부 Xpdf 배포판은 표준 입력을 받을 수 없다.
    let mut cmd = Command::new("python");
    cmd.args([
        "-I",
        "-c",
        r#"import sys,pymupdf
doc=pymupdf.open(stream=sys.stdin.buffer.read(),filetype='pdf')
for page in range(min(len(doc),int(sys.argv[1]))):
 sys.stdout.buffer.write(doc[page].get_text().encode('utf-8')+b'\x0c')"#,
    ]);
    cmd.arg(PAGE_LIMIT.to_string());
    cmd.env_clear();
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    cmd
}
#[cfg(not(windows))]
fn extractor() -> Command {
    let mut cmd = if cfg!(target_os = "linux") {
        let mut cmd = Command::new("prlimit");
        cmd.args(["--as=536870912", "--cpu=12", "--", "pdftotext"]);
        cmd
    } else {
        Command::new("pdftotext")
    };
    cmd.env_clear().env("PATH", "/usr/bin:/bin").args([
        "-enc",
        "UTF-8",
        "-l",
        &PAGE_LIMIT.to_string(),
        "-",
        "-",
    ]);
    cmd
}

fn text(data: &[u8]) -> Result<String, &'static str> {
    let mut child = extractor()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "NO_EXTRACTOR")?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    thread::scope(|scope| {
        let sender = scope.spawn(move || stdin.write_all(data));
        let reader = scope.spawn(move || {
            let mut buf = Vec::new();
            stdout
                .take((TEXT_LIMIT + 1) as u64)
                .read_to_end(&mut buf)
                .map(|_| buf)
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() < Duration::from_secs(15) => {
                    thread::sleep(Duration::from_millis(30))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("EXTRACT_TIMEOUT");
                }
            }
        };
        let buf = reader
            .join()
            .map_err(|_| "READ_FAILED")?
            .map_err(|_| "READ_FAILED")?;
        if buf.len() > TEXT_LIMIT {
            return Err("TEXT_LIMIT");
        }
        if !status.success() || !matches!(sender.join(), Ok(Ok(()))) {
            return Err("EXTRACT_FAILED");
        }
        String::from_utf8(buf).map_err(|_| "ENCODING")
    })
}

fn structure(doi: &str, t: &str) -> Value {
    let id = doi
        .trim_start_matches("https://doi.org/")
        .to_ascii_lowercase();
    let mut pages = Vec::new();
    let mut total = 0;
    let mut usable = false;
    let mut matched = false;
    let mut truncated = false;
    for (i, page) in t.split('\u{c}').take(PAGE_LIMIT).enumerate() {
        let normalized = page.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.len() < 30 {
            continue;
        }
        usable = true;
        if i < 2
            && id.starts_with("10.")
            && normalized
                .to_ascii_lowercase()
                .match_indices(&id)
                .any(|(pos, _)| {
                    let after = &normalized[pos + id.len()..];
                    after.is_empty()
                        || after.starts_with(|c: char| c.is_whitespace() || "),;]".contains(c))
                        || after.starts_with(". ")
                })
        {
            matched = true
        }
        let mut values = extract(&normalized);
        if values.len() + total > NUMBER_LIMIT {
            truncated = true;
            values.truncate(NUMBER_LIMIT - total);
        }
        total += values.len();
        if !values.is_empty() {
            pages
                .push(json!({"page":i+1,"normalized_sha256":hash(&normalized),"quantities":values}))
        }
        if total >= NUMBER_LIMIT {
            truncated = true;
            break;
        }
    }
    let status = if !usable {
        "NO_TEXT"
    } else if !matched {
        "DOI_UNCONFIRMED"
    } else {
        "INDEXED"
    };
    json!({"status":status,"page_limit":PAGE_LIMIT,"quantity_limit_reached":truncated,"count":total,"pages":pages})
}

pub fn inspect(doi: &str, bytes: &[u8]) -> Value {
    let mut r = if bytes.len() > library::pdf::MAX || !bytes.starts_with(b"%PDF-") {
        json!({"status":"INVALID_PDF"})
    } else {
        match text(bytes) {
            Ok(s) => structure(doi, &s),
            Err(status) => json!({"status":status}),
        }
    };
    r["sha256"] = json!(format!("{:x}", Sha256::digest(bytes)));
    r["bytes"] = json!(bytes.len());
    r["doi"] = json!(doi);
    r
}

impl Index {
    pub fn collect(papers: &[Paper]) -> Self {
        let mut out = Self::default();
        let start = Instant::now();
        for paper in papers {
            let url = paper
                .pdf_url
                .as_deref()
                .filter(|_| library::eligible(&paper.oa_license));
            let mut record = if let Some(url) = url {
                if start.elapsed() >= Duration::from_secs(100) {
                    json!({"status":"BUDGET"})
                } else {
                    match library::pdf::download(url) {
                        Ok(bytes) => {
                            let r = inspect(&paper.doi, &bytes);
                            out.files.insert(paper.doi.clone(), bytes);
                            r
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let status = msg
                                .strip_prefix("PDF HTTP ")
                                .and_then(|s| s.parse::<u16>().ok());
                            json!({"status":"DOWNLOAD_FAILED","http_status":status})
                        }
                    }
                }
            } else {
                json!({"status":"NO_ELIGIBLE_URL"})
            };
            record["doi"] = json!(paper.doi);
            out.records.push(record);
        }
        out
    }
}

// PDF의 같은 숫자는 탐색 후보일 뿐 자동으로 확인 등급을 올리지 않는다.
pub fn locate(report: &mut Value, e: &Evidence) {
    for row in report["items"].as_array_mut().unwrap() {
        if row["kind"] != "quantity" {
            continue;
        }
        let Some(n) = row["evidence"]["number"].as_u64().or_else(|| {
            (row["sources"].as_array()?.len() == 1)
                .then(|| row["sources"][0].as_u64())
                .flatten()
        }) else {
            continue;
        };
        let pdf = &e.index[n as usize - 1]["pdf"];
        if pdf["status"] != "INDEXED" {
            continue;
        }
        let mut hits = Vec::new();
        for page in pdf["pages"].as_array().into_iter().flatten() {
            for q in page["quantities"].as_array().into_iter().flatten() {
                if ["value", "upper", "unit"]
                    .into_iter()
                    .all(|k| q[k] == row["claim"][k])
                {
                    hits.push(json!({"page":page["page"],"start":q["start"],"end":q["end"]}));
                    if hits.len() >= 8 {
                        break;
                    }
                }
            }
            if hits.len() >= 8 {
                break;
            }
        }
        if !hits.is_empty() {
            row["pdf_candidates"] = json!({"number":n,"sha256":pdf["sha256"],"positions":hits})
        }
    }
}

#[test]
fn page_numbers_and_identity() {
    let pdf = structure(
        "https://doi.org/10.1234/example",
        "Article DOI 10.1234/example published this year\u{c}\u{c}Results show an average reduction of 84.7%.",
    );
    assert_eq!(pdf["status"], "INDEXED");
    assert_eq!(pdf["pages"][0]["page"], 3);
    assert_eq!(pdf["pages"][0]["quantities"][0]["value"], 84.7);
    assert_eq!(
        structure(
            "10.1234/test",
            "Article DOI 10.1234/test123 published this year"
        )["status"],
        "DOI_UNCONFIRMED"
    );
    assert_eq!(structure("10.1234/test", " ")["status"], "NO_TEXT");
    assert_eq!(inspect("10.1234/test", b"html")["status"], "INVALID_PDF");
}
