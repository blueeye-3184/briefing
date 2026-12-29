use super::*;
use scraper::{Html, Selector};

pub(super) fn parse_list(body: &str) -> Result<Vec<Candidate>> {
    let doc = Html::parse_document(body);
    let link = Selector::parse("a[href^='/briefing/pressReleaseView.do?']").unwrap();
    let heading = Selector::parse(".text strong").unwrap();
    let info = Selector::parse(".source > span").unwrap();
    let mut out = Vec::new();
    for a in doc.select(&link) {
        let Some(h) = a.select(&heading).next() else {
            continue;
        };
        let title = h
            .text()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let tags = a
            .select(&info)
            .map(|s| s.text().collect::<String>().trim().to_owned())
            .collect::<Vec<_>>();
        if tags.len() != 2
            || tags[1] != "국토교통부"
            || parse_date(&tags[0]).is_none()
            || title.is_empty()
        {
            continue;
        }
        let Ok(url) = Url::parse("https://www.korea.kr")?.join(a.attr("href").unwrap()) else {
            continue;
        };
        if !url
            .query_pairs()
            .any(|(k, v)| k == "repCode" && v == "A00006")
        {
            continue;
        }
        let Some((_, id)) = url.query_pairs().find(|(k, _)| k == "newsId") else {
            continue;
        };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        out.push(Candidate {
            title: title.clone(),
            excerpt: format!("국토교통부 보도자료 {title}"),
            date: tags[0].clone(),
            kind: "policy",
            url: format!("https://www.korea.kr/briefing/pressReleaseView.do?newsId={id}"),
            id: format!("molit_press_{id}"),
            metadata: json!({"origin_feed":"korea.kr","department":"A00006"}),
        });
    }
    ensure!(
        !out.is_empty(),
        "정책브리핑 국토부 보도자료 없음 또는 형식 변경"
    );
    Ok(out)
}

#[test]
fn ministry_and_link_are_required() {
    let row = r#"<a href="/briefing/pressReleaseView.do?newsId=123&amp;repCode=A00006&amp;pageIndex=1"><span class="text"><strong>주택 정책</strong><span class="source"><span>2026-12-28</span><span>국토교통부</span></span></span></a>"#;
    let c = parse_list(row).unwrap();
    assert_eq!(
        c[0].url,
        "https://www.korea.kr/briefing/pressReleaseView.do?newsId=123"
    );
    for invalid in [
        row.replace("A00006", "A00001"),
        row.replace("국토교통부", "다른 기관"),
        row.replace("123", "bad"),
        row.replace("12-28", "02-31"),
        row.replace("/briefing/", "https://example.org/briefing/"),
    ] {
        assert!(parse_list(&invalid).is_err());
    }
}
