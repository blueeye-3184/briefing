// 릴리스 문서 변경과 Git 검증을 수행합니다.
use anyhow::{Result, ensure};
// 외부 명령은 인자 배열로만 호출합니다.
use std::{fs, process::Command};
// 릴리스마다 함께 확인할 다섯 문서입니다.
const DOCS: [&str; 5] = [
    "README.md",
    "docs/history/update.md",
    "docs/history/03.Committee_Opinions.md",
    "docs/history/04.Data_Collection_Log.md",
    "docs/history/LOGLIST.md",
];
// 명령 종료 코드를 검사하고 표준 출력을 반환합니다.
fn command(program: &str, args: &[&str]) -> Result<String> {
    // 문자열을 셸 코드로 해석하지 않습니다.
    let output = Command::new(program).args(args).output()?;
    // 실패하면 진단을 보존하고 상위 작업을 중단합니다.
    ensure!(
        output.status.success(),
        "{program} 실패 {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // 파일 목록과 커밋 번호를 후속 처리에서 읽습니다.
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}
// 사전 푸시 및 릴리스에서 같은 검증을 수행합니다.
fn verify() -> Result<()> {
    // 빌드 가능한 잠금 파일인지 검사합니다.
    command("cargo", &["fmt", "--check"])?;
    // 경고를 오류로 취급합니다.
    command(
        "cargo",
        &[
            "clippy",
            "--all-targets",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    // 운영 네트워크 없이 테스트 전체를 실행합니다.
    command("cargo", &["test", "--locked"])?;
    // 모든 게이트가 성공했습니다.
    Ok(())
}
// 소스 변경에서 문서 누락을 검사합니다.
pub fn pre_push() -> Result<()> {
    // 원격 main과의 차이를 확인합니다.
    let mut changed = command("git", &["diff", "--name-only", "origin/main..HEAD"])?;
    // 이미 원격과 같은 경우 직전 커밋을 검사합니다.
    if changed.is_empty() {
        changed = command("git", &["diff", "--name-only", "HEAD~1..HEAD"])?;
    }
    // 배포 코드가 바뀐 경우에만 문서 게이트를 적용합니다.
    if changed
        .lines()
        .any(|p| p.starts_with("src/") || p.starts_with("tests/") || p == "Cargo.toml")
    {
        // 릴리스 문서 다섯 개가 모두 포함됐는지 확인합니다.
        for path in DOCS {
            ensure!(
                changed.lines().any(|s| s == path),
                "릴리스 문서 누락 {path}"
            );
        }
        // 코드·테스트를 함께 검증합니다.
        verify()?;
    }
    // 검증 성공을 훅에 반환합니다.
    Ok(())
}
// 버전과 설명으로 릴리스 자료를 갱신하고 기존 태그를 보호합니다.
pub fn release(args: &[String]) -> Result<()> {
    // 기존 도구에서 쓰던 플래그 이름을 유지합니다.
    let value = |flag: &str| {
        args.windows(2)
            .find(|p| p[0] == flag)
            .map(|p| p[1].trim())
            .filter(|s| !s.is_empty())
    };
    // 버전 이름을 Git 태그에 적합한 형태로 제한합니다.
    let version = format!(
        "v{}",
        value("--version")
            .ok_or_else(|| anyhow::anyhow!("--version 필요"))?
            .trim_start_matches('v')
    );
    // 중복 버전, 유효하지 않은 태그를 사전에 검사합니다.
    ensure!(
        regex::Regex::new(r"^v[0-9]+(?:\.[0-9]+)*(?:-[a-zA-Z0-9.-]+)?$")?.is_match(&version),
        "잘못된 버전"
    );
    // 변경 설명을 가져옵니다.
    let desc = value("--desc").ok_or_else(|| anyhow::anyhow!("--desc 필요"))?;
    // 설명이 레코드 경계를 넘지 않도록 합니다.
    ensure!(!desc.contains(['\n', '\r']), "설명은 한 줄이어야 합니다");
    // 기록을 변경하기 전에 모든 검사에 통과해야 합니다.
    verify()?;
    // 예행연습은 문서나 Git 상태를 수정하지 않습니다.
    if args.iter().any(|s| s == "--dry-run") {
        println!("{version} {desc} 검증 통과");
        return Ok(());
    }
    // 다른 작업을 릴리스에 섞지 않습니다.
    ensure!(
        command("git", &["diff", "--cached", "--name-only"])?.is_empty(),
        "기존 staged 변경이 있습니다"
    );
    // 기존 태그를 덮어쓰지 않습니다.
    ensure!(
        command("git", &["tag", "--list", &version])?.is_empty(),
        "이미 존재하는 버전"
    );
    // 판단 기록의 날짜를 한국 기준으로 정합니다.
    let day = crate::schedule::ReportDate::today().0;
    // 같은 날짜의 다음 Decision ID를 찾습니다.
    let prefix = format!("T1-{}-", day.format("%Y%m%d"));
    // 문서에서 기존 번호를 읽습니다.
    let opinions = fs::read_to_string(DOCS[2])?;
    // 같은 날 여러 릴리스를 구별합니다.
    let n = opinions
        .split(&prefix)
        .skip(1)
        .filter_map(|s| {
            s.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or(0)
        + 1;
    // 다섯 문서에서 동일한 참조 번호를 씁니다.
    let decision = format!("{prefix}{n:02}");
    // 문서 갱신 전에 다섯 파일의 읽기 가능성을 확인합니다.
    let texts = DOCS
        .iter()
        .map(fs::read_to_string)
        .collect::<std::io::Result<Vec<_>>>()?;
    // 실제 검증과 일치하는 릴리스 기록을 추가합니다.
    for (path, old) in DOCS.iter().zip(texts) {
        // 여러 줄 문서 형식은 보존합니다.
        let line = format!("\n- {day} · {version} · {decision} · {desc}\n");
        // 기존 내용 뒤에 새 기록을 덧붙입니다.
        fs::write(path, format!("{old}{line}"))?;
    }
    // 소스·설정·문서 범위로만 스테이징합니다.
    let mut add = vec![
        "add",
        "--",
        "src",
        "tests",
        "resources",
        "Cargo.toml",
        "Cargo.lock",
        ".github/workflows",
        "scripts",
    ];
    // 거버넌스 문서를 같은 커밋에 포함합니다.
    add.extend(DOCS);
    // 추가 실패 시 커밋을 중단합니다.
    command("git", &add)?;
    // 설명을 단일 Git 인자로 전달합니다.
    let msg = format!("Release {version}: {desc}");
    // 검증된 작업을 릴리스 커밋으로 만듭니다.
    command("git", &["commit", "-m", &msg])?;
    // 릴리스 커밋에 주석 태그를 붙입니다.
    command("git", &["tag", "-a", &version, "-m", &msg])?;
    // 명시한 경우에만 원격으로 전송합니다.
    if args.iter().any(|s| s == "--push") {
        command(
            "git",
            &["push", "--atomic", "origin", "HEAD:main", &version],
        )?;
    }
    // 실행 결과를 출력합니다.
    println!("{version} {decision}");
    // 릴리스 처리를 마칩니다.
    Ok(())
}
