//! 네트워크를 사용하지 않는 검증·복원 명령.
use super::*;
use anyhow::{Result, ensure};
use std::fs;

fn read<T: serde::de::DeserializeOwned>(path: &str) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub fn execute(args: &[String]) -> Result<()> {
    let result = match args {
        [cmd, report, index, decisions] if cmd == "grade-draft" => {
            quality::apply_manual(read(report)?, &read(index)?, &read(decisions)?)?
        }
        [cmd, doi, file] if cmd == "index-pdf" => {
            ensure!(
                fs::metadata(file)?.len() <= crate::library::pdf::MAX as u64,
                "20MiB 초과"
            );
            pdf::inspect(doi, &fs::read(file)?)
        }
        [cmd, date, input, draft, extra @ ..] if cmd == "verify-draft" && extra.len() <= 1 => {
            let date = crate::schedule::ReportDate::parse(date)?;
            let papers: Vec<Paper> = read(input)?;
            let body = fs::read_to_string(draft)?;
            let evidence = if let Some(path) = extra.first() {
                let pdf: Vec<Value> = read(path)?;
                let records = papers
                    .iter()
                    .map(|p| {
                        pdf.iter()
                            .find(|r| r["doi"] == p.doi)
                            .cloned()
                            .unwrap_or_default()
                    })
                    .collect();
                Evidence::with_pdf(&papers, records)
            } else {
                Evidence::new(&papers)
            };
            scan(&body, &papers, date.day().0 == "수요일", &evidence)
        }
        _ => anyhow::bail!(
            "사용법: index-pdf DOI FILE | verify-draft DATE PAPERS BODY [INDEX] | grade-draft REPORT INDEX REVIEWS"
        ),
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
