//! 한 프로세스는 한 회차만 처리한다. 기존 날짜·주제와 경로는 종합판에서 유지한다.
pub fn active() -> bool {
    std::env::var("BRIEFING_EDITION").as_deref() == Ok("research")
}

pub fn target() -> usize {
    if active() { 5 } else { 10 }
}

pub const TOPICS: [(&str, [&str; 3]); 7] = [
    (
        "철근콘크리트 구조부재의 내화성능",
        [
            "철근콘크리트 내화성능",
            "reinforced concrete columns fire resistance",
            "concrete beams fire resistance",
        ],
    ),
    (
        "강구조 및 합성구조의 내화성능",
        [
            "강구조 내화성능",
            "steel columns fire resistance",
            "composite beams fire resistance",
        ],
    ),
    (
        "목구조·CLT·집성재의 내화성능",
        [
            "목구조 내화성능",
            "cross laminated timber fire resistance",
            "glulam fire resistance",
        ],
    ),
    (
        "비구조벽체·ALC·황토벽돌의 내진성능",
        [
            "비구조벽체 내진성능",
            "seismic masonry infill walls",
            "seismic performance autoclaved aerated concrete walls",
        ],
    ),
    (
        "건축 구조부재 내화실험과 화재 거동",
        [
            "구조부재 내화시험",
            "structural fire resistance experiments",
            "fire tests structural columns",
        ],
    ),
    (
        "구조부재 열전달·열응력 유한요소 해석과 FDS–OpenSees·Abaqus 연계",
        [
            "구조부재 화재 열해석",
            "FDS OpenSees structural fire",
            "FDS Abaqus structural fire",
        ],
    ),
    (
        "건축물 구조 내화 연구 종합과 연구 공백",
        [
            "건축물 내화 연구",
            "structural fire engineering review",
            "fire resistance buildings review",
        ],
    ),
];

pub const TITLES: [[&str; 2]; 7] = [
    [
        "concrete column fire",
        "reinforced concrete fire resistance",
    ],
    ["steel column fire", "composite beam fire"],
    ["timber fire resistance", "glulam fire"],
    ["seismic infill walls", "seismic partition walls"],
    ["fire resistance tests", "structural fire experiments"],
    [
        "finite element fire resistance",
        "(OpenSees OR Abaqus) AND (fire OR FDS)",
    ],
    ["structural fire review", "fire resistance review"],
];

pub fn relevant(index: usize, title: &str) -> bool {
    let s = title.to_lowercase().replace([' ', '-'], "");
    let any = |terms: &[&str]| terms.iter().any(|term| s.contains(term));
    if index == 5 {
        let solver = any(&["opensees", "abaqus", "오픈시스", "아바쿠스"]);
        let fds = title
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("fds"))
            || any(&["firedynamicssimulator"]);
        if (fds && solver)
            || (solver && any(&["fire", "화재", "내화", "고온", "elevatedtemperature"]))
            || (fds && any(&["structural", "heattransfer", "열전달", "구조부재"]))
        {
            return true;
        }
    }
    if index == 3 {
        return any(&[
            "seismic",
            "earthquake",
            "cyclic",
            "내진",
            "지진",
            "반복하중",
        ]) && any(&[
            "infill",
            "wall",
            "masonry",
            "partition",
            "벽체",
            "조적",
            "벽돌",
        ]);
    }
    any(&["fire", "내화", "화재", "가열", "elevatedtemperature"])
        && match index {
            0 => any(&["concrete", "콘크리트", "rccolumn", "rcbeam", "rcslab"]),
            1 => any(&["steel", "composite", "강재", "합성", "강구조"]),
            2 => any(&[
                "timber",
                "wood",
                "glulam",
                "clt",
                "집성",
                "목조",
                "목구조",
                "목재",
            ]),
            5 => any(&[
                "numerical",
                "simulation",
                "finiteelement",
                "thermal",
                "해석",
                "열전달",
            ]),
            _ => any(&[
                "beam", "column", "structur", "slab", "building", "wall", "concrete", "timber",
                "steel", "구조", "건축", "부재", "기둥", "벽체",
            ]),
        }
}

#[test]
fn saturday_fire_models() {
    for title in [
        "Coupled FDS–OpenSees analysis",
        "FDS와 아바쿠스 연계",
        "Fire resistance of beams using ABAQUS",
        "OpenSeesPy for structures at elevated temperatures",
        "Structural response using Fire Dynamics Simulator",
        "Finite element thermal analysis of beams in fire",
    ] {
        assert!(relevant(5, title), "{title}");
    }
    assert!(!relevant(5, "Seismic analysis in OpenSees and Abaqus"));
    assert!(!relevant(5, "Smoke visibility using FDS"));
    assert!(!relevant(3, "FDS OpenSees"));
}

#[test]
fn material_and_hazard_are_separate() {
    assert!(relevant(
        0,
        "Fire resistance of reinforced concrete columns"
    ));
    assert!(!relevant(0, "Ambient strength of concrete columns"));
    assert!(relevant(1, "Steel beams in fire"));
    assert!(relevant(2, "Fire resistance of CLT"));
    assert!(relevant(3, "비구조 벽체의 내진성능"));
    assert!(!relevant(3, "Fire resistant wall panels"));
    assert!(!relevant(4, "Forest fire mapping"));
}
