use std::process::Command;

fn title(edition: &str, date: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_daily-briefing"))
        .env("BRIEFING_EDITION", edition)
        .args(["title", date])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}
#[test]
fn week_has_separate_titles_across_year_boundary() {
    for (d, topic) in [
        ("2026-12-31", "비구조벽체"),
        ("2027-01-01", "내화실험"),
        ("2027-01-02", "열전달"),
        ("2027-01-03", "연구 공백"),
        ("2027-01-04", "철근콘크리트"),
        ("2027-01-05", "강구조"),
        ("2027-01-06", "CLT"),
    ] {
        let a = title("research", d);
        let b = title("general", d);
        assert!(a.starts_with("[연구]") && a.contains(topic));
        assert!(b.starts_with(&format!("[{d}(")));
        if d == "2027-01-02" {
            for tool in ["FDS", "OpenSees", "Abaqus"] {
                assert!(a.contains(tool));
                assert!(!b.contains(tool));
            }
        }
        assert_ne!(a, b);
    }
}
