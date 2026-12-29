//! 분모와 비교 기준이 명시된 계산만 검산한다.
use super::*;
static CHANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bfrom\s+(\d+(?:\.\d+)?)\s*%\s+to\s+(\d+(?:\.\d+)?)\s*%").unwrap()
});
static SUBSET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(\d{1,8}) valid (?:runs|observations|cases|samples),\s*(\d{1,8}) (?:succeeded|passed)").unwrap()
});
static BASE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9]{1,8})\s*(?:건|회|개)\s*중").unwrap());
// 초록에 있는 두 비율 자체의 차이만 제공한다. 초안 판정은 검토 모델에 넘기지 않는다.
pub(crate) fn arithmetic(src: &str) -> Option<String> {
    let (a, b, _, _) = endpoints(src)?;
    let delta = b - a;
    let direction = if delta < 0. { "감소" } else { "증가" };
    let points = format!("{}%p {direction}", (delta.abs() * 1e6).round() / 1e6);
    let relative = if a > 0. {
        format!(
            "{}% {direction}",
            (100. * delta.abs() / a * 1e6).round() / 1e6
        )
    } else {
        "정의 불가".into()
    };
    Some(format!(
        "두 비율 {a}% → {b}%의 단순 산술 차이 {points}, 상대 변화 {relative}."
    ))
}
fn endpoints(src: &str) -> Option<(f64, f64, usize, usize)> {
    if src.matches('%').count() != 2 {
        return None;
    }
    let c = CHANGE.captures(src)?;
    let m = c.get(0)?;
    let (a, b) = (c[1].parse::<f64>().ok()?, c[2].parse::<f64>().ok()?);
    (a.is_finite() && b.is_finite() && a <= 100. && b <= 100. && a != b).then_some((
        a,
        b,
        m.start(),
        m.end(),
    ))
}
fn rounded(value: f64, expected: f64, d: usize) -> bool {
    let k = 10f64.powi(d.min(8) as i32);
    (value * k - (expected * k).round()).abs() < 1e-7
}

pub(super) fn compare(q: &Quantity, claim: &str, ids: &[usize], papers: &[Paper]) -> Option<Value> {
    let &[n] = ids else { return None };
    if q.upper.is_some() || !matches!(q.unit.as_str(), "%" | "%p") {
        return None;
    }
    let p = &papers[n - 1];
    let src = &p.summary;
    let make = |start: usize, end: usize, expected: f64, code: &str, wrong_base: bool| {
        let status = if wrong_base || !rounded(q.value, expected, q.decimals) {
            "ERROR"
        } else if (q.value - expected).abs() > 1e-8 {
            "WARNING"
        } else {
            "PASS"
        };
        json!({"status":status,"reason":code,"sources":ids,
        "evidence":{"number":n,"doi":p.doi,"start":start,"end":end,"computed":expected}})
    };
    if q.unit == "%"
        && let Some(c) = SUBSET.captures(src)
        && SUBSET.find_iter(src).count() == 1
        && let Some(k) = BASE.captures(claim)
        && BASE.find_iter(claim).count() == 1
        && claim.contains("성공")
    {
        let total = c[1].parse::<u32>().ok()?;
        let success = c[2].parse::<u32>().ok()?;
        if total == 0 || success > total {
            return None;
        }
        let m = c.get(0)?;
        let wrong = k[1].parse::<u32>().ok()? != total;
        return Some(make(
            m.start(),
            m.end(),
            100. * success as f64 / total as f64,
            "SUBSET_DENOMINATOR",
            wrong,
        ));
    }
    if q.unit == "%" && !claim.contains("상대") {
        return None;
    }
    let (a, b, start, end) = endpoints(src)?;
    let difference = (a - b).abs();
    let (value, kind) = if q.unit == "%p" {
        (difference, "POINT_CHANGE")
    } else if a > 0. {
        (100. * difference / a, "RELATIVE_CHANGE")
    } else {
        return None;
    };
    let direction = (a > b && claim.contains("증가")) || (a < b && claim.contains("감소"));
    // 수치가 여럿이거나 맥락이 다른 문장은 단정하지 않는다.
    if claim.matches('%').count() != 1 || src.matches('%').count() != 2 {
        return None;
    }
    Some(make(start, end, value, kind, direction))
}
