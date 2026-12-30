// 운영 코드를 직접 호출하는 회귀 검사를 테스트 빌드에만 포함합니다.
#[cfg(test)]
#[path = "../tests/regression/schedule.rs"]
mod regression;
// 날짜 계산과 요일 번호를 제공합니다.
pub mod research;
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, Utc};

// GitHub의 재실행에서도 최초 생성 시각을 기준으로 같은 예약 회차를 선택합니다.
pub struct Schedule {
    pub date: ReportDate,
    pub created: DateTime<FixedOffset>,
    pub due: DateTime<FixedOffset>,
}

impl Schedule {
    pub fn from_created(raw: &str) -> anyhow::Result<Self> {
        Self::for_edition(raw, research::active())
    }
    fn for_edition(raw: &str, research: bool) -> anyhow::Result<Self> {
        let kst = FixedOffset::east_opt(9 * 3600).unwrap();
        let created = DateTime::parse_from_rfc3339(raw)?.with_timezone(&kst);
        let hour = if research { 8 } else { 18 };
        let offset = Duration::minutes(hour * 60 + 17);
        let date = (created - offset).date_naive();
        let due = (date.and_time(chrono::NaiveTime::MIN) + offset)
            .and_local_timezone(kst)
            .unwrap();
        Ok(Self {
            date: ReportDate(date),
            created,
            due,
        })
    }
}

// 원래 일정의 월요일부터 일요일까지 주제와 검색어를 보관합니다.
const DAYS: [(&str, &str, [&str; 3]); 7] = [
    // 월요일은 구미·김천 부동산 정책을 조사합니다.
    (
        "월요일",
        "구미/김천 지역 부동산 정책 및 시장 흐름 분석",
        ["부동산 정책", "지역 부동산 시장", "주택 시장 분석"],
    ),
    // 화요일은 친환경 건축을 조사합니다.
    (
        "화요일",
        "친환경 건축 기술 (목조 건축, 현대 황토 건축) 최신 트렌드",
        ["친환경 목조 건축", "목조 건축", "친환경 건축 기술"],
    ),
    // 수요일은 BIM 기술을 조사합니다.
    (
        "수요일",
        "설계 자동화 기술 및 BIM (Building Information Modeling) 최신 동향",
        ["BIM 설계 자동화", "BIM 건축", "설계 자동화"],
    ),
    // 목요일은 조경과 외부 공간을 조사합니다.
    (
        "목요일",
        "최신 조경 디자인 및 외부 공간 설계 트렌드",
        ["조경 디자인 외부공간", "조경 디자인", "도시 외부공간"],
    ),
    // 금요일은 연구개발 공고를 조사합니다.
    (
        "금요일",
        "건축 관련 R&D 국책 과제 및 IRIS 공모전 동향",
        ["건축 R&D 정책", "건설 기술 R&D", "건축 정책 과제"],
    ),
    // 토요일은 건축사사무소 운영을 조사합니다.
    (
        "토요일",
        "건축사사무소 운영 시스템 효율화 방안",
        ["건축사사무소 실무", "건축설계 관리", "건축사사무소"],
    ),
    // 일요일은 건축 데이터베이스를 조사합니다.
    (
        "일요일",
        "건축 관련 데이터베이스(DB) 관리 및 활용 방안",
        [
            "건축 정보 데이터베이스",
            "건축 BIM 데이터",
            "건축 정보 시스템",
        ],
    ),
];

// 기준일을 한 번 정해 자정이 지나도 제목과 검색 주제가 일치하도록 합니다.
pub struct ReportDate(pub NaiveDate);
// 날짜에서 게시에 필요한 정보를 계산합니다.
impl ReportDate {
    // 지정일 복구에서는 날짜 형식과 실제 달력을 함께 검증합니다.
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        // 물음표는 날짜 오류를 호출자에게 돌려줍니다.
        Ok(Self(NaiveDate::parse_from_str(raw, "%Y-%m-%d")?))
    }
    // 예약 실행에는 한국 표준시를 사용합니다.
    pub fn today() -> Self {
        // 한국 표준시 오프셋은 하루 범위 안의 고정값입니다.
        let kst = FixedOffset::east_opt(9 * 3600).expect("유효한 KST");
        // 실행 시각에서 한국 달력 날짜를 추출합니다.
        Self(Utc::now().with_timezone(&kst).date_naive())
    }
    // 월요일을 0번으로 사용하는 기존 주제표를 조회합니다.
    pub fn day(&self) -> (&'static str, &'static str, [&'static str; 3]) {
        // 고정된 표에서 문자열을 빌려 사용합니다.
        let i = self.index();
        if research::active() {
            let (topic, keywords) = research::TOPICS[i];
            (DAYS[i].0, topic, keywords)
        } else {
            DAYS[i]
        }
    }
    pub fn index(&self) -> usize {
        self.0.weekday().num_days_from_monday() as usize
    }
    pub fn technical(&self) -> bool {
        !research::active() && self.index() == 2
    }
    // 날짜와 요일로 중복 검사용 페이지 제목을 만듭니다.
    pub fn title(&self) -> String {
        // 일정표의 요일과 주제를 동시에 가져옵니다.
        let (day, topic, _) = self.day();
        // 기존 Notion 제목 형식을 보존합니다.
        let prefix = if research::active() { "[연구] " } else { "" };
        format!("{prefix}[{}({day})] {topic}", self.0)
    }
    // 월 폴더와 주차 폴더를 기존 형식으로 계산합니다.
    pub fn folders(&self) -> [String; 2] {
        // 매월 1~7일을 1주차로 셉니다.
        [
            self.0
                .format(if research::active() {
                    "연구 브리핑 %Y년 %m월"
                } else {
                    "%Y년 %m월"
                })
                .to_string(),
            format!("{}주차 분석", (self.0.day() - 1) / 7 + 1),
        ]
    }
}

// 고정 날짜에서 제목과 폴더가 함께 복구되는지 검사합니다.
#[test]
fn recovery_date() {
    // 장애가 발생한 월요일을 선택합니다.
    let date = ReportDate::parse("2026-12-07").unwrap();
    // 월요일 제목이 일치해야 중복 페이지를 찾을 수 있습니다.
    assert_eq!(
        date.title(),
        "[2026-12-07(월요일)] 구미/김천 지역 부동산 정책 및 시장 흐름 분석"
    );
    // 첫 주와 둘째 주의 경계를 확인합니다.
    assert_eq!(date.folders(), ["2026년 12월", "1주차 분석"]);
    // 둘째 주는 8일에 시작합니다.
    assert_eq!(
        ReportDate::parse("2026-12-08").unwrap().folders()[1],
        "2주차 분석"
    );
}
