//! 본문과 표의 교차 대조는 초록 일치 건수와 별도 집계한다.
use super::*;

pub(super) struct Entry {
    pub line: usize,
    pub table: bool,
    pub source: usize,
    pub anchor: Option<usize>,
    pub q: Quantity,
}
pub(super) fn crosscheck(entries: &[Entry], rows: &mut Vec<Value>) -> Value {
    let mut pairs = Vec::new();
    let mut conflicts = 0;
    let mut skipped = 0;
    for cell in entries.iter().filter(|x| x.table) {
        let mut candidates: Vec<_> = entries
            .iter()
            .filter(|x| {
                !x.table
                    && x.source == cell.source
                    && compatible(&x.q, &cell.q)
                    && ((!cell.q.metric.is_empty() && x.q.metric == cell.q.metric)
                        || (cell.q.metric.is_empty()
                            && cell.anchor.is_some()
                            && x.anchor == cell.anchor))
            })
            .collect();
        // 서로 다른 통계량이 함께 보고된 경우 같은 유형만 대조한다.
        if !cell.q.statistic.is_empty()
            && candidates.iter().any(|x| x.q.statistic == cell.q.statistic)
        {
            candidates.retain(|x| x.q.statistic == cell.q.statistic);
        }
        let Some(first) = candidates.first() else {
            skipped += 1;
            continue;
        };
        if candidates
            .iter()
            .skip(1)
            .any(|x| compare(&first.q, &x.q) != "MATCH")
        {
            skipped += 1;
            continue;
        }
        let mut reason = compare(&first.q, &cell.q);
        if reason == "MATCH" && !first.q.statistic.is_empty() && cell.q.statistic.is_empty() {
            reason = "STATISTIC_MISSING"
        }
        let consistent = matches!(reason, "MATCH" | "ROUNDING");
        pairs.push(json!({"line":cell.line,"body_line":first.line,"number":cell.source,"metric":cell.q.metric,"reason":reason,"anchor":cell.anchor}));
        if !consistent {
            conflicts += 1;
            // 기후·표본 차이로 설명될 수 있으므로 표만으로 초안을 폐기하지 않는다.
            rows.push(json!({"kind":"table","status":"PENDING","line":cell.line,"body_line":first.line,"sources":[cell.source],"reason":format!("TABLE_{reason}"),"metric":cell.q.metric}));
        }
    }
    json!({"compared":pairs.len(),"pending":conflicts,"unpaired":skipped,"pairs":pairs})
}
