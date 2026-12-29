//! 규칙으로 표현할 수 있는 연구 조건만 검사한다. 위치는 근거 탐색용 단서다.
use super::*;

fn any(s: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| s.contains(k))
}

pub(super) fn review(s: &str, ids: &[usize], papers: &[Paper]) -> Vec<Value> {
    let c = s.to_ascii_lowercase();
    let mut rows = Vec::new();
    for &n in ids {
        let p = &papers[n - 1];
        // ASCII 소문자화로 원문 UTF-8 위치를 유지한다.
        let src = p.summary.to_ascii_lowercase();
        let mut flag = |reason: &str, keys: &[&str], hard: bool| {
            if let Some((start, end)) = keys
                .iter()
                .find_map(|k| src.find(k).map(|i| (i, i + k.len())))
            {
                let status = if hard && ids.len() == 1 {
                    "ERROR"
                } else {
                    "PENDING"
                };
                rows.push(
                    json!({"kind":"context","reason":reason,"status":status,"sources":[n],
                    "evidence":{"number":n,"doi":p.doi,"start":start,"end":end}}),
                );
            }
        };
        for (kor, en) in [
            ("강재", "steel"),
            ("콘크리트", "concrete"),
            ("목재", "timber"),
        ] {
            if c.contains(&format!("{kor} 대비")) && src.contains("relative to") {
                let excluded = format!(", not {en}");
                if src.contains(&excluded) {
                    flag("COMPARATOR", &[&excluded], true);
                }
            }
        }
        let qualified = any(
            &c,
            &[
                "가능성",
                "수 있",
                "수도 있",
                "추정",
                "추측",
                "잠재",
                "불확실",
                "단정할 수 없",
                "일 수",
                "아니",
                "않",
                "미확인",
                "검토 필요",
            ],
        );
        if any(&c, &["메타 분석", "메타분석", "meta-analysis"])
            && !qualified
            && !any(
                &src,
                &["meta-analysis", "meta analysis", "메타분석", "메타 분석"],
            )
        {
            flag(
                "REVIEW_METHOD",
                &["narrative review", "서술형 문헌고찰", "서술적 문헌고찰"],
                true,
            );
        }
        if !qualified
            && any(
                &c,
                &[
                    "기인",
                    "때문이",
                    "원인이다",
                    "유발",
                    "인과관계가 입증",
                    "인과관계를 입증",
                    "원인으로 확인",
                    "초래했",
                ],
            )
        {
            flag(
                "CAUSAL_STRENGTH",
                &[
                    "may contribute",
                    "could contribute",
                    "could be",
                    "may be",
                    "correlation",
                    "associated with",
                    "association between",
                    "상관관계",
                    "기여할 수",
                    "인과관계는 확인되지",
                ],
                false,
            );
        }
        if any(
            &c,
            &["실측", "관측됐다", "관측되었", "실제 조사", "실제로 나타"],
        ) && !any(&c, &["모의", "실험과", "예측", "시뮬레이션", "아니", "않"])
            && !any(
                &src,
                &[
                    "measured",
                    "observed",
                    "measurement",
                    "field data",
                    "실측",
                    "관측",
                ],
            )
        {
            flag(
                "SIMULATION_AS_OBSERVATION",
                &[
                    "simulation",
                    "simulated",
                    "projected",
                    "시뮬레이션",
                    "모의실험",
                ],
                false,
            );
        }
        if any(&c, &["전세", "jeonse"])
            && c.contains('%')
            && !any(
                &c,
                &[
                    "장기 균형",
                    "전이확률",
                    "전이 확률",
                    "가정",
                    "시뮬레이션",
                    "모의",
                ],
            )
        {
            flag(
                "MODEL_ASSUMPTION",
                &["ergodic", "에르고딕", "전이 확률"],
                false,
            );
        }
        if any(
            &c,
            &["열전달", "열 전달", "대류계수", "대류 계수", "convective"],
        ) && any(&c, &["2배", "두 배", "두배", "twice", "계수는"])
            && !any(
                &c,
                &[
                    "비가동",
                    "미가동",
                    "정지",
                    "꺼진",
                    "가동 중단",
                    "가동하지",
                    "hvac-off",
                    "hvac off",
                ],
            )
        {
            flag("HVAC_OFF", &["hvac-off", "hvac off", "hvac 비가동"], false);
        }
        if any(&c, &["임시 난방", "임시난방", "temporary heating"])
            && c.contains('%')
            && !any(
                &c,
                &[
                    "한랭",
                    "추운",
                    "추위",
                    "저온 기후",
                    "cold-climate",
                    "cold climate",
                ],
            )
        {
            flag(
                "COLD_CLIMATE",
                &["cold-climate", "cold climate", "한랭"],
                false,
            );
        }
        if any(&c, &["열저항", "열 저항", "thermal resistance"])
            && any(
                &c,
                &["규정과 비교", "법규 대비", "규정 대비", "법규 기준 대비"],
            )
        {
            flag(
                "COMPARATOR",
                &["manual calculation", "수작업 계산", "수계산"],
                true,
            );
        }
    }
    rows
}
