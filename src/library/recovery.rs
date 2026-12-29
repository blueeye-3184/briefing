//! 관리자가 첫 페이지 DOI와 이용 조건을 직접 대조한 PDF만 보충한다.
use super::*;

fn check_target(props: &Value, doi: &str) -> Result<()> {
    ensure!(props["DOI"]["url"] == doi, "대상 DOI 불일치");
    ensure!(
        props["검증 등급"]["select"]["name"] == "Verified",
        "서지 검증 필요"
    );
    let license = props["라이선스"]["rich_text"][0]["plain_text"]
        .as_str()
        .unwrap_or("");
    ensure!(eligible(license), "라이선스 확인 필요");
    ensure!(
        props["원문 PDF"]["files"] == json!([]) && props["SHA256"]["rich_text"] == json!([]),
        "기존 파일 또는 해시가 있어 덮어쓰지 않습니다"
    );
    Ok(())
}

pub fn attach(doi: &str, url: &str, expected: &str) -> Result<()> {
    ensure!(
        doi.starts_with("https://doi.org/10.")
            && expected.len() == 64
            && expected.bytes().all(|b| b.is_ascii_hexdigit()),
        "DOI URL 및 검토한 SHA-256 필요"
    );
    let client = crate::run::http()?;
    let n = crate::run::publisher(&client)?;
    let db = source(&n)?;
    let query = response(
        request(&n, Method::POST, &format!("data_sources/{db}/query"))
            .json(&json!({"filter":{"property":"DOI","url":{"equals":doi}},"page_size":2})),
    )?;
    ensure!(
        query["results"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
            && query["has_more"] == false,
        "단일 DOI 행 필요"
    );
    let row = &query["results"][0];
    check_target(&row["properties"], doi)?;
    let id = row["id"].as_str().context("행 ID 누락")?;
    let path = format!("pages/{id}");
    let bytes = pdf::download(url)?;
    let size = bytes.len();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    ensure!(
        hash.eq_ignore_ascii_case(expected),
        "검토한 원본과 SHA-256 불일치"
    );
    let name = format!("reviewed-{}.pdf", &hash[..16]);
    let file = upload(&n, bytes, &name)?;
    let latest = response(request(&n, Method::GET, &path))?;
    check_target(&latest["properties"], doi)?;
    response(
        request(&n, Method::PATCH, &path).json(&json!({"properties":{
            "원문 PDF":{"files":[{"name":name,"type":"file_upload","file_upload":{"id":file}}]},
            "SHA256":{"rich_text":text(&hash)},"보관 상태":{"select":{"name":"확인 필요"}}
        }})),
    )?;
    let read = response(request(&n, Method::GET, &path))?;
    verify_attachment(&read["properties"], doi, size, &hash)?;
    mark_attached(&n, id)?;
    println!(
        "{}",
        json!({"doi":doi,"sha256":hash,"size_bytes":size,"verified_at":crate::audit::now()})
    );
    Ok(())
}

#[test]
fn recovery_is_additive_only() {
    let mut p = json!({"DOI":{"url":"doi"},"검증 등급":{"select":{"name":"Verified"}},
        "라이선스":{"rich_text":[{"plain_text":"cc-by-nc"}]},"원문 PDF":{"files":[]},"SHA256":{"rich_text":[]}});
    assert!(check_target(&p, "doi").is_ok());
    assert!(check_target(&p, "other").is_err());
    p["원문 PDF"]["files"] = json!([{}]);
    assert!(check_target(&p, "doi").is_err());
    p["원문 PDF"]["files"] = json!([]);
    p["SHA256"]["rich_text"] = json!([{}]);
    assert!(check_target(&p, "doi").is_err());
    p["SHA256"]["rich_text"] = json!([]);
    p["라이선스"]["rich_text"] = json!([]);
    assert!(check_target(&p, "doi").is_err());
}
