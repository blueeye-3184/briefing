//! 단위가 있는 값만 추출한다. 좌표는 원본 UTF-8 바이트 기준이며 끝 위치는 제외한다.
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

static VALUE: LazyLock<Regex> = LazyLock::new(|| {
    let n = r"[−+-]?(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\.[0-9]+)?";
    Regex::new(&format!(r"(?i)(?P<lo>{n})\s*(?:(?:%\s*)?(?:~|–|—|-|∼|～|\bto\b)\s*(?P<hi>{n})\s*)?(?P<unit>%\s*(?:포인트|p\b)|%p|percentage points?\b|%|percent\b|퍼센트포인트|퍼센트|(?:t|톤)\s*[- ]?\s*(?:co[₂2]|c(?-u:\b)|이산화탄소)|kg\b|kg|tonnes?\b|tons?\b|t(?-u:\b)|톤|buildings?\b|개\s*건물|동의\s*건물|건물|articles?\b|papers?\b|studies\b|편|mpa|kwh|kw|hz|°\s*c|℃|μm|mm(?-u:\b)|ms(?-u:\b)|㎡|m²|times\b|배)")).unwrap()
});
static RATIO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9]{1,8})\s*/\s*([0-9]{1,8})").unwrap());
static STAT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)average|mean\b|평균|maximum|peak\b|max\.?\b|up to|최대|minimum|min\.?\b|최소|median|중앙값",
    )
    .unwrap()
});

#[derive(Debug, Serialize, Clone)]
pub struct Quantity {
    pub start: usize,
    pub end: usize,
    pub value: f64,
    pub upper: Option<f64>,
    pub unit: String,
    pub statistic: &'static str,
    pub metric: &'static str,
    pub decimals: usize,
}
fn canonical(s: &str) -> String {
    let s = s.to_lowercase().replace([' ', '\t', '\n', '\r'], "");
    match s.as_str() {
        "percent" | "퍼센트" => "%",
        "%포인트" | "percentagepoint" | "percentagepoints" | "퍼센트포인트" => "%p",
        "tonne" | "tonnes" | "ton" | "tons" | "톤" => "t",
        "t-c" | "tc" | "톤c" | "톤-c" => "t-C",
        "tco₂" | "tco2" | "t-co2" | "t-co₂" | "톤co₂" | "톤co2" | "톤이산화탄소" => {
            "tCO₂"
        }
        "building" | "buildings" | "개건물" | "동의건물" | "건물" => "buildings",
        "article" | "articles" | "paper" | "papers" | "studies" | "편" => "papers",
        "℃" => "°c",
        "㎡" => "m²",
        "times" => "배",
        other => other,
    }
    .into()
}

pub fn metric(s: &str) -> &'static str {
    let s = s.to_lowercase();
    let mut best = None;
    for (key, terms) in [
        ("SAMPLE_MASS", &["sample mass", "시료 질량"][..]),
        ("CEMENT", &["cement", "시멘트"][..]),
        ("EMISSIONS", &["emissions", "배출량"][..]),
        ("PPD", &["ppd", "불만족률"][..]),
        ("UTCI", &["utci"][..]),
        (
            "GWP",
            &["gwp", "global warming potential", "지구온난화"][..],
        ),
        ("HEATING", &["temporary heating", "임시 난방"][..]),
        (
            "ENERGY",
            &["operational energy", "운영 에너지", "운영에너지"][..],
        ),
        ("STRENGTH", &["strength", "강도"][..]),
        ("PARSING", &["parsing", "parse success", "파싱"][..]),
        ("JEONSE", &["전세", "jeonse"][..]),
        ("MOISTURE", &["humidity", "습도"][..]),
    ] {
        for term in terms {
            if let Some(pos) = s.rfind(term)
                && best.is_none_or(|(p, _)| pos > p)
            {
                best = Some((pos, key))
            }
        }
    }
    best.map_or("", |(_, key)| key)
}
fn num(s: &str) -> Option<f64> {
    s.replace(',', "")
        .replace('−', "-")
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
}
fn context(s: &str, start: usize) -> (&str, &'static str) {
    let left = s[..start]
        .rsplit([';', '|', '\n', ',', '。'])
        .next()
        .unwrap_or("");
    let left = left.rsplit(". ").next().unwrap_or("");
    let stat = STAT
        .find_iter(left)
        .last()
        .filter(|m| {
            let gap = &left[m.end()..];
            gap.chars().count() <= 55
                && !gap.contains(['%', '→'])
                && !gap.contains("수준의")
                && !gap.contains("level event")
                && !gap.contains(|x: char| x.is_ascii_digit())
        })
        .map(|m| match m.as_str().to_lowercase().as_str() {
            "average" | "mean" | "평균" => "mean",
            "minimum" | "min" | "min." | "최소" => "min",
            "median" | "중앙값" => "median",
            _ => "max",
        })
        .unwrap_or("");
    (left, stat)
}
pub fn extract(s: &str) -> Vec<Quantity> {
    let mut out = Vec::new();
    for c in VALUE.captures_iter(s) {
        let whole = c.get(0).unwrap();
        let (start, end) = (whole.start(), whole.end());
        if s[..start].ends_with(['.', '/'])
            && s[..start]
                .chars()
                .rev()
                .nth(1)
                .is_some_and(|x| x.is_ascii_digit())
        {
            continue;
        }
        let Some(value) = num(&c["lo"]) else { continue };
        let upper = c.name("hi").and_then(|m| num(m.as_str()));
        let (left, statistic) = context(s, start);
        let mut unit = canonical(&c["unit"]);
        let right = &s[end..];
        if unit == "t"
            && ["의 이산화탄소", "의 CO2", "의 CO₂", "(tCO₂)", "(tCO2)"]
                .iter()
                .any(|x| right.starts_with(x))
        {
            unit = "tCO₂".into()
        }
        if unit == "t" && right.starts_with("의 탄소") {
            unit = "carbon_unspecified".into()
        }
        if unit == "t" && right.starts_with("당") {
            continue;
        }
        // 분모, 면적당 질량과 총 질량을 같은 지표로 대조하지 않는다.
        if let Some(rest) = right.strip_prefix('/')
            && let Some(denom) = rest.split([' ', ',', '.', ')', ';', '|', '\n']).next()
        {
            unit.push('/');
            unit.extend(denom.chars().take(20))
        }
        let metric = if unit == "배" && c["unit"].eq_ignore_ascii_case("times") {
            let noun = right
                .split_whitespace()
                .take(2)
                .collect::<Vec<_>>()
                .join(" ");
            metric(&noun)
        } else {
            metric(left)
        };
        out.push(Quantity {
            start,
            end,
            value,
            upper,
            unit,
            statistic,
            metric,
            decimals: c["lo"].split_once('.').map_or(0, |p| p.1.len()),
        });
    }
    for c in RATIO.captures_iter(s) {
        let m = c.get(0).unwrap();
        let (a, b) = (num(&c[1]).unwrap(), num(&c[2]).unwrap());
        if b == 0.0
            || a > b
            || s[..m.start()].ends_with(['/', '.'])
            || s[m.end()..].starts_with('/')
        {
            continue;
        }
        out.push(Quantity {
            start: m.start(),
            end: m.end(),
            value: a / b * 100.,
            upper: None,
            unit: "ratio".into(),
            statistic: "",
            metric: metric(context(s, m.start()).0),
            decimals: 8,
        });
    }
    out.sort_by_key(|v| v.start);
    out
}
fn eq(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}
fn near(a: f64, b: f64, d: usize) -> bool {
    let k = 10_f64.powi(d.min(8) as i32);
    eq((a * k).round() / k, b)
}
fn scaled(x: &Quantity) -> f64 {
    if x.unit == "kg" {
        x.value / 1000.
    } else {
        x.value
    }
}
fn family(s: &str) -> &str {
    match s {
        "kg" | "t" => "mass",
        "ratio" | "%" => "%",
        _ => s,
    }
}
pub fn compatible(a: &Quantity, b: &Quantity) -> bool {
    family(&a.unit) == family(&b.unit)
        || matches!(
            (a.unit.as_str(), b.unit.as_str()),
            ("%", "%p") | ("%p", "%") | ("t-C", "tCO₂") | ("tCO₂", "t-C")
        )
}
pub fn compare(a: &Quantity, b: &Quantity) -> &'static str {
    if !compatible(a, b) {
        return "UNKNOWN";
    }
    if family(&a.unit) != family(&b.unit) {
        return if eq(a.value, b.value) {
            "UNIT"
        } else {
            "UNKNOWN"
        };
    }
    if !a.statistic.is_empty() && !b.statistic.is_empty() && a.statistic != b.statistic {
        return "STATISTIC";
    }
    if a.upper.is_some() != b.upper.is_some() {
        return "UNKNOWN";
    }
    if let (Some(x), Some(y)) = (a.upper, b.upper) {
        if a.unit != b.unit {
            return "UNKNOWN";
        }
        if !eq(x, y) || !eq(a.value, b.value) {
            return "RANGE";
        }
    }
    if eq(scaled(a), scaled(b)) {
        return "MATCH";
    }
    if (a.unit == b.unit || a.unit == "ratio") && near(a.value, b.value, b.decimals) {
        return "ROUNDING";
    }
    if b.unit == "ratio" {
        return "UNKNOWN";
    }
    "VALUE"
}
