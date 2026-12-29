//! 본문 인용을 유지한 채 다른 초록에 집중된 수치 쌍만 검토 단서로 제시한다.
use super::*;
use std::collections::BTreeMap;
static DECIMAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+\.[0-9]+").unwrap());

fn tokens(s: &str) -> BTreeMap<String, usize> {
    let mut values = BTreeMap::new();
    for m in DECIMAL.find_iter(s) {
        if s[..m.start()].ends_with(['/', '.', ','])
            || s[m.end()..].starts_with('/')
            || s[m.end()..]
                .strip_prefix('.')
                .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        {
            continue;
        }
        let key = m.as_str().trim_end_matches('0').trim_end_matches('.');
        if key.contains('.') && key.len() <= 24 {
            values.entry(key.to_owned()).or_insert(m.start());
        }
    }
    values
}

pub struct Anchors(Vec<BTreeMap<String, usize>>);
impl Anchors {
    pub fn new(papers: &[Paper]) -> Self {
        Self(papers.iter().map(|p| tokens(&p.summary)).collect())
    }
    pub fn candidate(&self, s: &str, ids: &[usize], papers: &[Paper]) -> Option<Value> {
        if ids.is_empty() {
            return None;
        }
        let numbers = tokens(s);
        let mut by_source = BTreeMap::<usize, Vec<Value>>::new();
        for key in numbers.keys() {
            let mut sources = self
                .0
                .iter()
                .enumerate()
                .filter_map(|(i, t)| t.get(key).map(|pos| (i + 1, *pos)));
            if let Some((n, pos)) = sources.next()
                && sources.next().is_none()
                && !ids.contains(&n)
            {
                by_source
                    .entry(n)
                    .or_default()
                    .push(json!({"decimal":key,"start":pos}));
            }
        }
        let mut eligible = by_source.into_iter().filter(|(_, a)| a.len() >= 2);
        let (n, positions) = eligible.next()?;
        if eligible.next().is_some() {
            return None;
        }
        Some(
            json!({"kind":"attribution","status":"PENDING","reason":"OTHER_SOURCE_PAIR","sources":ids,
        "candidate":{"number":n,"doi":papers[n-1].doi,"positions":positions}}),
        )
    }
}

pub fn corpus(q: &Quantity, s: &str, papers: &[Paper]) -> Option<Value> {
    if q.unit != "papers"
        || q.upper.is_some()
        || !["본 브리핑", "제공된", "이번 브리핑", "이번에 수집한"]
            .iter()
            .any(|term| s[..q.start].contains(term))
    {
        return None;
    }
    let same = q.value == papers.len() as f64;
    Some(
        json!({"kind":"corpus","claim":q,"reason":"INPUT_PAPER_COUNT",
    "status":if same{"PASS"}else{"PENDING"},"sources":[],"input_count":papers.len()}),
    )
}
