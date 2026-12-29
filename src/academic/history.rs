use super::*;
use crate::{library, notion::Publisher, schedule::ReportDate};
use chrono::{Days, NaiveDate};

#[derive(Default)]
pub(super) struct History {
    pub cited: BTreeMap<String, Vec<NaiveDate>>,
    checked: Vec<NaiveDate>,
    missing: Vec<NaiveDate>,
    errors: Vec<NaiveDate>,
}

impl History {
    pub fn read(client: &Client, date: &ReportDate) -> Self {
        let Ok(n) = crate::run::publisher(client) else {
            return Self::default();
        };
        Self::collect(date, |d| {
            std::thread::sleep(Duration::from_millis(400));
            Publisher::inspect(&n, d).map(|v| v.map(|(_, blocks)| library::citations(&blocks)))
        })
    }
    fn collect(
        date: &ReportDate,
        mut read: impl FnMut(&ReportDate) -> anyhow::Result<Option<HashSet<String>>>,
    ) -> Self {
        let mut history = Self::default();
        for i in 1..=4 {
            let Some(day) = date.0.checked_sub_days(Days::new(i * 7)) else {
                break;
            };
            match read(&ReportDate(day)) {
                Ok(Some(ids)) => {
                    history.checked.push(day);
                    for id in ids {
                        history
                            .cited
                            .entry(id.to_lowercase())
                            .or_default()
                            .push(day);
                    }
                }
                Ok(None) => history.missing.push(day),
                Err(_) => history.errors.push(day),
            }
        }
        history
    }
    pub fn rank(&self, doi: &str) -> (usize, Option<NaiveDate>) {
        self.cited
            .get(doi)
            .map_or((0, None), |days| (days.len(), days.first().copied()))
    }
    pub fn metrics(&self, papers: &[Paper]) -> Value {
        let repeated = papers
            .iter()
            .filter(|p| self.cited.contains_key(&p.doi.to_lowercase()))
            .count();
        let status = match self.checked.len() {
            4 => "complete",
            0 => "unavailable",
            _ => "partial",
        };
        let dates = |days: &[NaiveDate]| days.iter().map(ToString::to_string).collect::<Vec<_>>();
        json!({"status":status,"checked":dates(&self.checked),"missing":dates(&self.missing),"errors":dates(&self.errors),
            "unique_prior_dois":self.cited.len(),"reused":repeated,
            "not_seen":(!self.checked.is_empty()).then_some(papers.len()-repeated)})
    }
}

#[test]
fn dates_and_failures() {
    let date = ReportDate::parse("2027-01-05").unwrap();
    let mut i = 0;
    let h = History::collect(&date, |d| {
        i += 1;
        assert_eq!(d.day().1, date.day().1);
        assert!(d.0 < date.0);
        match i {
            1 | 4 => Ok(Some(HashSet::from(["ABC".into()]))),
            2 => Ok(None),
            _ => anyhow::bail!("offline"),
        }
    });
    assert_eq!(i, 4);
    assert_eq!(
        h.rank("abc"),
        (2, Some(NaiveDate::from_ymd_opt(2026, 12, 29).unwrap()))
    );
    assert_eq!(h.missing.len(), 1);
    assert_eq!(h.errors.len(), 1);
    assert_eq!(h.metrics(&[])["status"], "partial");
    assert!(History::default().metrics(&[])["not_seen"].is_null());
}
