//! 기존 Notion 게시본에서 같은 요일을 한 달 단위로 모읍니다.
use crate::{
    notion::{self, Publisher},
    schedule::ReportDate,
};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, Months, NaiveDate};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    time::Duration,
};

struct Daily {
    day: NaiveDate,
    page: String,
    themes: BTreeSet<&'static str>,
    recovery: Option<String>,
    excerpt: String,
    action: Option<String>,
    dois: BTreeSet<String>,
    related: Vec<(String, String)>,
}

fn month(raw: &str, today: NaiveDate) -> Result<NaiveDate> {
    if raw == "previous" {
        return today
            .with_day(1)
            .unwrap()
            .checked_sub_months(Months::new(1))
            .context("이전 달 없음");
    }
    let day = NaiveDate::parse_from_str(&format!("{raw}-01"), "%Y-%m-%d")?;
    ensure!(
        day.format("%Y-%m").to_string() == raw && day <= today,
        "대상 월 확인 필요"
    );
    Ok(day)
}
fn calendar(first: NaiveDate) -> [Vec<NaiveDate>; 7] {
    let mut groups: [Vec<_>; 7] = Default::default();
    for d in (1..=31).filter_map(|i| first.with_day(i)) {
        groups[d.weekday().num_days_from_monday() as usize].push(d);
    }
    groups
}

fn clean(s: &str) -> String {
    s.replace(['*', '`'], "")
        .replace('[', "〔")
        .replace(']', "〕")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn excerpt(s: &str) -> String {
    let s = clean(s);
    if s.chars().count() <= 300 {
        return s;
    }
    let head: String = s.chars().take(300).collect();
    if let Some((sentence, _)) = head.rsplit_once(". ")
        && sentence.chars().count() >= 55
    {
        return format!("{sentence}.");
    }
    format!("{head}…")
}
fn extract(day: NaiveDate, id: String, blocks: &[Value]) -> Result<Daily> {
    notion::verify_existing(blocks)?;
    let terms: &[&[&str]] = &[
        &["구미", "김천", "분양", "공급", "거래", "임대"],
        &["목조", "황토", "탄소", "내화", "단열", "수분"],
        &["BIM", "자동화", "간섭", "파라메트릭", "IFC", "생성형"],
        &["녹지", "열섬", "보행", "생태", "빗물", "공공공간"],
        &["공모", "실증", "연구비", "컨소시엄", "지원", "안전"],
        &["계약", "협업", "공정", "인력", "원가", "자동화"],
        &["표준화", "품질", "호환", "보안", "IFC", "메타데이터"],
    ];
    let mut themes = BTreeSet::new();
    let mut recovery = None;
    let mut section = 0;
    let mut best = None;
    let mut action = None;
    let mut dois = BTreeSet::new();
    let mut related = Vec::new();
    for block in blocks {
        let (kind, nodes) = notion::signature(block);
        let content: String = nodes.iter().map(|(s, _)| s.as_str()).collect();
        let has = |terms: &[&str]| terms.iter().any(|t| content.contains(t));
        if kind.starts_with("heading") {
            section = if has(&["보조 자료"]) {
                5
            } else if has(&["참고문헌", "기술 자료", "DEFICIT REPORT"]) {
                4
            } else if has(&["적용", "실무", "시사점", "활용 방안", "제언"]) {
                3
            } else if has(&["요약", "Summary", "결론"]) {
                2
            } else {
                1
            };
            continue;
        }
        if section >= 4 {
            for (name, url) in nodes {
                let Some(url) = url else { continue };
                if section == 4 && url.starts_with("https://doi.org/") {
                    dois.insert(url.to_lowercase());
                } else if section == 5 && url.starts_with("https://") {
                    related.push((clean(&name), url))
                }
            }
            continue;
        }
        for &term in terms[day.weekday().num_days_from_monday() as usize] {
            if content.contains(term) {
                themes.insert(term);
            }
        }
        for line in content.lines() {
            let line = line.trim();
            if line.starts_with("복구 안내 ·") {
                recovery = Some(clean(line));
                continue;
            }
            if line.chars().count() < 45
                || [
                    "복구 안내",
                    "직전 4주 같은 주제",
                    "자료 결손",
                    "적격 논문 수집",
                    "검색 품질",
                    "본 보고서",
                    "본 브리핑",
                    "피어리뷰",
                    "제공된 논문",
                    "초록에만",
                    "미달",
                    "발행일",
                ]
                .iter()
                .any(|s| line.contains(s))
            {
                continue;
            }
            if section == 3 && action.is_none() {
                action = Some(excerpt(line));
                continue;
            }
            let rank = if section == 2 {
                3
            } else if line.contains("[논문") || line.contains("[자료") {
                2
            } else {
                1
            };
            if best.as_ref().is_none_or(|(r, _)| rank > *r) {
                best = Some((rank, excerpt(line)))
            }
        }
    }
    let summary = best
        .map(|(_, s)| s)
        .unwrap_or_else(|| "핵심 문장을 자동 추출하지 못했습니다. 일일 원문을 확인하세요.".into());
    Ok(Daily {
        day,
        themes,
        recovery,
        page: id,
        excerpt: summary,
        action,
        dois,
        related,
    })
}

fn render(title: &str, days: &[Daily], missing: &[String], future: &[String]) -> String {
    let mut refs: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for day in days {
        for doi in &day.dois {
            refs.entry(doi)
                .or_default()
                .push(day.day.format("%m/%d").to_string());
        }
    }
    let repeated = refs.values().filter(|dates| dates.len() > 1).count();
    let mut out = format!(
        "# {title}\n\n일일 브리핑 {}건 · 고유 DOI {}건 · 여러 날짜에 인용한 DOI {}건\n",
        days.len(),
        refs.len(),
        repeated
    );
    if !missing.is_empty() {
        writeln!(out, "\n확인 필요 · {}", missing.join(", ")).unwrap();
    }
    if !future.is_empty() {
        writeln!(out, "\n발행 예정 · {}", future.join(", ")).unwrap();
    }
    if days.is_empty() {
        return out;
    }
    let mut topics = BTreeMap::new();
    for daily in days {
        for term in &daily.themes {
            topics
                .entry(term)
                .or_insert_with(Vec::new)
                .push(daily.day.format("%m/%d").to_string());
        }
    }
    let mut common: Vec<_> = topics
        .into_iter()
        .filter(|(_, dates)| dates.len() >= 2)
        .collect();
    common.sort_by_key(|(_, dates)| std::cmp::Reverse(dates.len()));
    if !common.is_empty() {
        out.push_str("\n## 여러 회차에 나온 주제어\n");
        for (term, dates) in common {
            writeln!(out, "- {term} · {}회 ({})", dates.len(), dates.join(", ")).unwrap();
        }
    }
    out.push_str("\n## 이번 달 근거 비교\n");
    let mut seen = BTreeSet::new();
    for daily in days {
        let new = daily.dois.iter().filter(|s| seen.insert(*s)).count();
        writeln!(
            out,
            "- {} · DOI {}건 중 이달 첫 인용 {}건, 앞선 회차와 중복 {}건",
            daily.day.format("%m/%d"),
            daily.dois.len(),
            new,
            daily.dois.len() - new
        )
        .unwrap();
    }
    out.push_str("\n## 날짜별 핵심 내용\n아래 문장은 일일 원문에서 발췌했습니다. 논문·자료 번호는 각 날짜의 참고문헌을 따릅니다.\n");
    for daily in days {
        writeln!(
            out,
            "\n### [{} 일일 브리핑](https://www.notion.so/{})\n{}\n",
            daily.day,
            daily.page.replace('-', ""),
            daily.recovery.as_ref().map_or_else(
                || daily.excerpt.clone(),
                |note| format!("{note}\n\n{}", daily.excerpt)
            )
        )
        .unwrap();
        if let Some(action) = &daily.action {
            writeln!(out, "실무 적용 · {action}").unwrap();
        }
    }
    if !refs.is_empty() {
        out.push_str("\n## 중복을 제거한 참고문헌\n");
        let mut sorted: Vec<_> = refs.into_iter().collect();
        sorted.sort_by_key(|(_, dates)| std::cmp::Reverse(dates.len()));
        for (url, dates) in sorted {
            writeln!(
                out,
                "- [{}]({}) · {}",
                url.trim_start_matches("https://doi.org/"),
                url.replace('(', "%28").replace(')', "%29"),
                dates.join(", ")
            )
            .unwrap();
        }
    }
    let mut links = BTreeSet::new();
    for (name, url) in days.iter().flat_map(|d| &d.related) {
        if links.insert(url) {
            if links.len() == 1 {
                out.push_str("\n## 공식 자료 및 뉴스\n");
            }
            writeln!(out, "- [{name}]({url})").unwrap();
        }
    }
    out
}

fn delay() {
    std::thread::sleep(Duration::from_millis(360))
}
fn publish(n: &Publisher<'_>, folder: &str, title: &str, content: &str) -> Result<&'static str> {
    let blocks = notion::blocks(content)?;
    delay();
    let (id, status) = match n.find(folder, title)? {
        Some(id) => (id, "existing"),
        None => {
            delay();
            (n.create(folder, title, &blocks)?, "published")
        }
    };
    delay();
    notion::verify_readback(&blocks, &n.children(&id)?)?;
    Ok(status)
}

pub fn run(raw: &str, write: bool) -> Result<()> {
    let today = ReportDate::today().0;
    let first = month(raw, today)?;
    let closed = first < today.with_day(1).unwrap();
    ensure!(
        !write || closed,
        "진행 중인 달은 monthly-preview만 허용합니다"
    );
    let key = first.format("%Y-%m").to_string();
    let dir = std::path::PathBuf::from("artifacts/monthly").join(&key);
    fs::create_dir_all(&dir)?;
    let client = crate::run::http()?;
    let n = crate::run::publisher(&client)?;
    let month_title = ReportDate(first).folders()[0].clone();
    let root = n
        .find(&n.parent, &month_title)
        .map_err(|_| anyhow::anyhow!("월 조회 실패"))?
        .context("대상 월 폴더 없음")?;
    let mut pages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for i in 1..=5 {
        delay();
        let Some(week) = n
            .find(&root, &format!("{i}주차 분석"))
            .map_err(|_| anyhow::anyhow!("주차 조회 실패"))?
        else {
            continue;
        };
        delay();
        for child in n
            .children(&week)
            .map_err(|_| anyhow::anyhow!("일자 목록 조회 실패"))?
        {
            if let (Some(title), Some(id)) = (
                child.pointer("/child_page/title").and_then(Value::as_str),
                child["id"].as_str(),
            ) {
                pages
                    .entry(title.to_owned())
                    .or_default()
                    .push(id.to_owned());
            }
        }
    }
    let mut index = format!(
        "# {key} 월간 브리핑\n\n{today} 기준 · 일일 원문에서 주제어와 핵심 문장을 추출했습니다.\n\n"
    );
    let mut reports = Vec::new();
    let mut folder = None;
    let mut failed = false;
    for (i, dates) in calendar(first).iter().enumerate() {
        let (weekday, topic, _) = ReportDate(dates[0]).day();
        let title = format!("[{key} 월간·{weekday}] {topic}");
        let mut missing = Vec::new();
        let mut future = Vec::new();
        let mut days = Vec::new();
        let mut unsafe_input = false;
        for &d in dates {
            if d > today {
                future.push(d.to_string());
                continue;
            }
            let names: Vec<_> = pages
                .iter()
                .filter(|(title, _)| title.starts_with(&format!("[{d}(")))
                .collect();
            if names.is_empty() {
                missing.push(d.to_string());
                continue;
            }
            if names.len() != 1 || names[0].1.len() != 1 || names[0].0 != &ReportDate(d).title() {
                missing.push(format!("{d} 중복 또는 제목 불일치"));
                unsafe_input = true;
                continue;
            }
            let id = names[0].1[0].clone();
            delay();
            let result = n.children(&id).and_then(|v| extract(d, id, &v));
            match result {
                Ok(day) => days.push(day),
                Err(_) => {
                    missing.push(format!("{d} 조회 또는 완성도 검증 실패"));
                    unsafe_input = true;
                }
            }
        }
        let content = render(&title, &days, &missing, &future);
        let filename = format!("{:02}-{weekday}.md", i + 1);
        fs::write(dir.join(&filename), &content)?;
        writeln!(
            index,
            "- [{weekday} · {topic}]({key}/{filename}) · {}건",
            days.len()
        )
        .unwrap();
        if !missing.is_empty() {
            writeln!(index, "  - 확인 필요 · {}", missing.join(", ")).unwrap();
        }
        if !future.is_empty() {
            writeln!(index, "  - 발행 예정 · {}", future.join(", ")).unwrap();
        }
        if notion::blocks(&content).is_err() {
            missing.push("Notion 블록 변환 실패".into());
            unsafe_input = true;
        }
        let mut status = "preview";
        if write {
            status = if unsafe_input || days.is_empty() {
                "blocked"
            } else {
                let target = (|| -> Result<&str> {
                    if folder.is_none() {
                        delay();
                        folder = Some(match n.find(&root, "월간 브리핑")? {
                            Some(id) => id,
                            None => {
                                delay();
                                n.create(&root, "월간 브리핑", &[])?
                            }
                        });
                    }
                    publish(&n, folder.as_deref().unwrap(), &title, &content)
                })();
                target.unwrap_or("publish_or_readback_failed")
            };
        }
        if unsafe_input || days.is_empty() || (write && !matches!(status, "published" | "existing"))
        {
            failed = true
        }
        let row = json!({"weekday":weekday,"count":days.len(),"status":status,"missing":missing,"future":future});
        println!("{row}");
        reports.push(row);
        fs::write(
            dir.join("report.json"),
            serde_json::to_vec_pretty(&reports)?,
        )?;
    }
    fs::write(dir.with_extension("md"), index)?;
    ensure!(!failed, "월간 보고서 확인 필요 · report.json 참조");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_boundaries() {
        let date = NaiveDate::from_ymd_opt(2027, 1, 2).unwrap();
        assert_eq!(month("previous", date).unwrap().to_string(), "2026-12-01");
        assert!(month("2027-02", date).is_err());
        assert!(month("2026-2", date).is_err());
        let groups = calendar(month("2024-02", date).unwrap());
        assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), 29);
        for (i, group) in groups.iter().enumerate() {
            assert!(
                group.len() >= 4
                    && group
                        .iter()
                        .all(|d| d.weekday().num_days_from_monday() as usize == i)
            );
        }
    }
    #[test]
    fn reconstructed_entry_keeps_notice_and_summary() {
        let body = "복구 안내 · 2026-12-02 회차를 2026-12-29에 다시 작성했습니다. 복구 시점의 자료를 포함합니다.\n\n## 요약\nBIM 설계 자동화는 모델에서 도면을 생성하는 작업과 별개로 입력 자료의 정확성을 먼저 확인해야 합니다.\n\n## 기술 자료\n- [원문](https://doi.org/10.1/test)\n\nModel Used · test";
        let blocks = notion::blocks(body).unwrap();
        let day = extract(
            NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
            "id".into(),
            &blocks,
        )
        .unwrap();
        assert!(day.excerpt.starts_with("BIM"));
        let md = render("월간", &[day], &[], &[]);
        assert_eq!(md.matches("복구 안내").count(), 1);
        assert!(md.contains("2026-12-29"));
    }
    #[test]
    fn recurring_evidence() {
        let days = [1, 8].map(|d| Daily {
            day: NaiveDate::from_ymd_opt(2026, 12, d).unwrap(),
            page: "a-b".into(),
            themes: BTreeSet::from(["목조"]),
            recovery: None,
            excerpt: "본문".into(),
            action: None,
            dois: BTreeSet::from(["https://doi.org/10.1/example".into()]),
            related: vec![],
        });
        let md = render("월간", &days, &["12/15".into()], &["12/22".into()]);
        assert!(md.contains("목조 · 2회 (12/01, 12/08)"));
        assert!(
            md.contains("첫 인용 0건")
                && md.contains("확인 필요 · 12/15")
                && md.contains("발행 예정 · 12/22")
        );
        assert_eq!(md.matches("https://doi.org/").count(), 1);
        assert!(notion::blocks(&md).is_ok());
    }
}
