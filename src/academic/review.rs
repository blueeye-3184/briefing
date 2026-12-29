use super::*;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub(super) enum Grade {
    Verified,
    HighConfidence,
    NeedsReview,
    NoDoi,
    Preprint,
    Rejected,
    Unverified,
    NotChecked,
}

// 정규화된 유니코드 문자 기준 Levenshtein 유사도입니다. 긴 제목도 일치 여부는 별도로 판정합니다.
fn similarity(a: &str, b: &str) -> Option<f64> {
    let n = a.chars().count();
    let m = b.chars().count();
    if n == 0 || m == 0 || n.max(m) > 512 {
        return None;
    }
    let mut row: Vec<usize> = (0..=m).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, y) in b.chars().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x != y)).min(above.min(row[j]) + 1);
            diagonal = above;
        }
    }
    Some(1.0 - row[m] as f64 / n.max(m) as f64)
}

pub(super) fn identity(v: &Value) -> Option<String> {
    let doi = field(v, "/doi").trim();
    if !doi.is_empty() {
        return Some(doi.to_lowercase());
    }
    for path in [
        "/id",
        "/primary_location/landing_page_url",
        "/best_oa_location/landing_page_url",
        "/best_oa_location/pdf_url",
    ] {
        let value = field(v, path).trim();
        if !value.is_empty() {
            return Some(format!("source:{:x}", Sha256::digest(value.as_bytes())));
        }
    }
    None
}

pub(super) fn classify(p: &Paper, m: &Value, wed: bool) -> (Grade, Value) {
    let kind = field(m, "/type");
    let doi = field(m, "/DOI");
    let expected = p.doi.trim_start_matches("https://doi.org/");
    if !doi.eq_ignore_ascii_case(expected) {
        return (Grade::Rejected, json!({"reason":"doi_mismatch"}));
    }
    if kind == "posted-content" {
        return (Grade::Preprint, json!({"reason":"posted_content"}));
    }
    let technical = wed
        && matches!(
            kind,
            "proceedings-article"
                | "report"
                | "book-chapter"
                | "dataset"
                | "monograph"
                | "book"
                | "standard"
        );
    if kind != "journal-article" && !technical {
        return (Grade::Rejected, json!({"reason":"type"}));
    }
    let title = normalized(&p.title);
    let registered = normalized(field(m, "/title/0"));
    let exact = !title.is_empty() && title == registered;
    let score = if exact {
        Some(1.0)
    } else {
        similarity(&title, &registered)
    };
    let family = field(m, "/author/family");
    let given = field(m, "/author/given");
    let author_match = !family.is_empty()
        && !given.is_empty()
        && p.authors.first().is_some_and(|name| {
            let name = normalized(name).replace([' ', ','], "");
            [format!("{given}{family}"), format!("{family}{given}")]
                .iter()
                .any(|s| normalized(s).replace(' ', "") == name)
        });
    let year = m["year"].as_i64();
    let year_match = year.is_some() && p.year == year;
    let grade = if exact {
        Grade::Verified
    } else if score.is_some_and(|s| s >= 0.90) && author_match && year_match {
        Grade::HighConfidence
    } else if score.is_none_or(|s| s >= 0.75) {
        Grade::NeedsReview
    } else {
        Grade::Rejected
    };
    (
        grade,
        json!({"type":kind,"registered_title":field(m,"/title/0"),"similarity":score,
        "registered_year":year,"first_author_match":author_match,"year_match":year_match}),
    )
}
