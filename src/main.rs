// 날짜별 브리핑을 준비하는 명령의 진입점입니다.
fn main() -> anyhow::Result<()> {
    // 로컬 실행에서만 .env의 설정을 보충합니다.
    let _ = dotenvy::dotenv();
    // 셸 인자에서 실행 파일 이름을 제외합니다.
    let args: Vec<_> = std::env::args().skip(1).collect();
    // 운영 명령과 검증용 명령을 명시적으로 선택합니다.
    match args.as_slice() {
        [cmd, report, index, decisions] if cmd == "grade-draft" => {
            let read = |path: &str| -> anyhow::Result<serde_json::Value> {
                Ok(serde_json::from_slice(&std::fs::read(path)?)?)
            };
            let graded = verification::quality::apply_manual(
                read(report)?,
                &read(index)?,
                &read(decisions)?,
            )?;
            println!("{}", serde_json::to_string_pretty(&graded)?);
        }
        [cmd, doi, file] if cmd == "index-pdf" => {
            anyhow::ensure!(
                std::fs::metadata(file)?.len() <= library::pdf::MAX as u64,
                "20MiB 초과"
            );
            let result = verification::pdf::inspect(doi, &std::fs::read(file)?);
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        [cmd, date, input, draft, extra @ ..] if cmd == "verify-draft" && extra.len() <= 1 => {
            let date = schedule::ReportDate::parse(date)?;
            let papers: Vec<academic::Paper> = serde_json::from_slice(&std::fs::read(input)?)?;
            let body = std::fs::read_to_string(draft)?;
            let evidence = if let Some(path) = extra.first() {
                let pdf: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(path)?)?;
                let records = papers
                    .iter()
                    .map(|p| {
                        pdf.iter()
                            .find(|r| r["doi"] == p.doi)
                            .cloned()
                            .unwrap_or_default()
                    })
                    .collect();
                verification::Evidence::with_pdf(&papers, records)
            } else {
                verification::Evidence::new(&papers)
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&verification::scan(
                    &body,
                    &papers,
                    date.day().0 == "수요일",
                    &evidence
                ))?
            );
        }
        [cmd, doi, url, sha] if cmd == "attach-reviewed" => {
            library::recovery::attach(doi, url, sha)?
        }
        [cmd, month] if cmd == "monthly-preview" || cmd == "monthly" => {
            monthly::run(month, cmd == "monthly")?
        }
        // 문서 동기화와 빌드 검사를 수행합니다.
        [cmd] if cmd == "pre-push" => maintenance::pre_push()?,
        // 릴리스 옵션은 기존 도구와 같은 이름을 사용합니다.
        [cmd, rest @ ..] if cmd == "release" => maintenance::release(rest)?,
        [cmd, date] if cmd == "papers" || cmd == "papers-history" => {
            run::papers(&schedule::ReportDate::parse(date)?, cmd == "papers-history")?
        }
        [cmd, date] if cmd == "sources" => run::sources(&schedule::ReportDate::parse(date)?)?,
        [cmd, date] if cmd == "library" => run::library(&schedule::ReportDate::parse(date)?)?,
        // 요일별 공식 1차 자료를 독립적으로 검증합니다.
        [cmd, date] if cmd == "official" => println!(
            "{}",
            serde_json::to_string_pretty(&official::collect(&schedule::ReportDate::parse(date)?)?)?
        ),
        // 특정 날짜의 제목을 조회하면 외부 서비스에 접속하지 않습니다.
        [cmd, date] if cmd == "title" => println!("{}", schedule::ReportDate::parse(date)?.title()),
        [cmd, created] if cmd == "scheduled" => {
            run::scheduled(&schedule::Schedule::from_created(created)?)?
        }
        // 수동 실행에서 날짜를 생략하면 실행 당시 한국 날짜로 발행합니다.
        [cmd] if cmd == "run" => run::execute(&schedule::ReportDate::today(), false)?,
        // 복구는 반드시 지정한 날짜의 제목과 폴더를 사용합니다.
        [cmd, date] if cmd == "run" => run::execute(&schedule::ReportDate::parse(date)?, false)?,
        // 실제 게시 없이 생성 결과를 검증할 수 있습니다.
        [cmd, date] if cmd == "preview" => run::execute(&schedule::ReportDate::parse(date)?, true)?,
        // 날짜를 생략하면 부모 아래의 월·주·일 트리를 점검합니다.
        [cmd] if cmd == "inspect" => run::tree()?,
        // 날짜별 게시 여부를 읽기 전용으로 검사합니다.
        [cmd, date] if cmd == "inspect" => run::inspect(&schedule::ReportDate::parse(date)?)?,
        // 지원하지 않는 명령은 오류로 반환합니다.
        _ => anyhow::bail!(
            "사용법: daily-briefing run [YYYY-MM-DD] | scheduled RFC3339 | title/inspect/preview/papers/papers-history/library/sources YYYY-MM-DD | monthly-preview/monthly YYYY-MM"
        ),
    }
    // 정상 종료를 운영체제에 전달합니다.
    Ok(())
}
// 요일별 주제와 날짜 폴더 규칙을 불러옵니다.
mod monthly;
mod schedule;
// 학술 DB 조회·교차 검증을 담당합니다.
mod academic;
mod library;
mod supplement;
// 실행 상태와 단계별 로그를 기록합니다.
mod audit;
mod trace;
mod verification;
// 기존 Gemini 생성 공급자를 사용합니다.
mod gemini;
// Markdown 변환과 중복 없는 게시를 담당합니다.
mod notion;
// 운영·복구·미리보기 진입점을 연결합니다.
mod run;
// 운영용 릴리스 및 사전 푸시 검증 도구입니다.
mod maintenance;
// 공식 기관 자료의 수집·검증을 제공합니다.
mod official;
