// 모의 모델 응답만 사용해 길이·실패 전환을 검증합니다.
use super::*;
// 실행별 디렉터리 이름이 병렬 테스트에서 충돌하지 않게 합니다.
static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[test]
fn review_after_condensing_and_retry_before_publication() {
    let papers: Vec<Paper> =
        serde_json::from_str(include_str!("../../resources/wednesday-materials.json")).unwrap();
    let date = crate::schedule::ReportDate::parse("2026-12-02").unwrap();
    for final_code in ["BASE", "PENDING", "OK"] {
        let dir =
            std::env::temp_dir().join(format!("semantic-{}-{final_code}", std::process::id()));
        let mut audit = Audit::in_dir(&date, &dir).unwrap();
        let mut outputs = [
            "가".repeat(20001),
            "오류 [자료 1]".to_owned(),
            r#"[[1,"UNIT"]]"#.to_owned(),
            "재생성 [자료 1]".to_owned(),
            json!([[1, final_code]]).to_string(),
        ]
        .into_iter();
        let result = generate_with(
            &date,
            &papers[..1],
            false,
            &mut audit,
            Evidence::new(&papers[..1]),
            |_, p, _, a| {
                if a.stage == "SEMANTIC_REVIEW" {
                    assert!(p.contains("각 줄의 모든 연구 주장"));
                    assert!(!p.contains(&"가".repeat(20001)));
                    match a.data["gemini_attempts"].as_array().unwrap().len() {
                        5 => return Err("UNAVAILABLE"),
                        6 => return Ok("[]".into()),
                        _ => {}
                    }
                }
                Ok(outputs.next().unwrap())
            },
        );
        assert!(outputs.next().is_none());
        assert_eq!(audit.data["gemini_attempts"][2]["outcome"], "REJECTED");
        let attempts = &audit.data["gemini_attempts"];
        assert_eq!(attempts[4]["outcome"], "UNAVAILABLE");
        assert_eq!(attempts[5]["outcome"], "INVALID_REVIEW");
        assert_eq!(attempts[4]["prompt_sha256"], attempts[6]["prompt_sha256"]);
        assert_ne!(attempts[4]["model"], attempts[6]["model"]);
        assert_eq!(result.is_err(), final_code == "BASE");
        if let Ok(content) = result {
            assert!(content.starts_with("재생성 [자료 1]"));
            assert_eq!(
                content.contains("〔원문 검증 대기〕"),
                final_code == "PENDING"
            );
        }
        for name in [
            "manifest.json",
            "run.log",
            "evidence.json",
            "semantic_review.json",
            "quantitative_review.json",
            "verification_report.md",
        ] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
// 한 시나리오의 시도 결과와 실제 manifest를 반환합니다.
fn scenario(outputs: Vec<Result<String, &'static str>>) -> (bool, Value) {
    // 같은 프로세스의 각 실행을 구분합니다.
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // CI와 개발 환경 모두 쓰기 가능한 임시 디렉터리를 씁니다.
    let dir = std::env::temp_dir().join(format!("briefing-test-{}-{n}", std::process::id()));
    // CI 날짜와 무관하게 월요일 정책을 재현합니다.
    let date = crate::schedule::ReportDate::parse("2026-12-07").unwrap();
    // 초기 manifest와 로그 파일이 같은 경로에 있어야 합니다.
    let mut audit = Audit::in_dir(&date, &dir).unwrap();
    // 외부 호출 전 미완료 상태가 보존됩니다.
    assert_eq!(audit.data["run"]["status"], "RUNNING");
    // 모의 응답을 순서대로 제공합니다.
    let mut responses = outputs.into_iter();
    // 테스트에서도 실제 폴백과 축약·기록 함수를 통과합니다.
    let result = generate_with(
        &date,
        &[],
        false,
        &mut audit,
        Evidence::new(&[]),
        |_, prompt, _, _| {
            if prompt.starts_with("직전 결과는") {
                assert!(prompt.contains(&"가".repeat(20001)));
                assert!(!prompt.contains(&"나".repeat(20001)));
            }
            responses.next().expect("예상 외 추가 호출")
        },
    );
    // 응답을 모두 사용했는지 확인합니다.
    assert!(responses.next().is_none());
    // 디스크의 원자적 갱신 결과를 재조회합니다.
    let stored: Value =
        serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    // 생명주기 동안 메모리와 파일 상태가 일치해야 합니다.
    assert_eq!(stored, audit.data);
    // 테스트가 만든 두 파일만 정리합니다.
    std::fs::remove_file(dir.join("manifest.json")).unwrap();
    // 로그 파일도 해당 테스트 소유입니다.
    std::fs::remove_file(dir.join("run.log")).unwrap();
    // 빈 테스트 폴더를 정리합니다.
    for name in [
        "evidence.json",
        "semantic_review.json",
        "quantitative_review.json",
        "verification_report.md",
    ] {
        if dir.join(name).exists() {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
    }
    std::fs::remove_dir(dir).unwrap();
    // 성공 여부와 각 호출의 유형·결과를 반환합니다.
    (result.is_ok(), stored["gemini_attempts"].clone())
}
// 짧은 본문은 그대로 게시 가능하고 20,000자 초과만 축약합니다.
#[test]
fn length_policy() {
    // 짧은 유효 본문에는 재시도가 없습니다.
    let (ok, rows) = scenario(vec![Ok("브리핑".into())]);
    // 짧은 답변도 성공이며 한글 글자 수가 정확합니다.
    assert!(ok);
    assert_eq!(rows[0]["char_count"], 3);
    let (ok, rows) = scenario(vec![Ok("가".repeat(14033))]);
    assert!(ok);
    assert_eq!(rows[0]["char_count"], 14033);
    assert_eq!(rows[0]["output_limit"], 20000);
    // 초과한 본문은 한 번 축약합니다.
    let (ok, rows) = scenario(vec![Ok("가".repeat(20001)), Ok("나".repeat(20000))]);
    // 축약이 정확히 상한인 경우 성공입니다.
    assert!(ok);
    assert_eq!(rows[1]["attempt_type"], "CONDENSE");
    let long = Ok("가".repeat(20001));
    let (ok, rows) = scenario(vec![
        long.clone(),
        Ok("나".repeat(20001)),
        Ok("다".repeat(9000)),
    ]);
    assert!(ok);
    assert_eq!(rows[2]["attempt_type"], "CONDENSE_RETRY");
    assert_eq!(rows[2]["model"], rows[0]["model"]);
    assert!(!scenario(vec![long; 3]).0);
}
// 일시적 오류에만 다른 모델을 시도합니다.
#[test]
fn model_fallback() {
    // 사용 불가, 제한, 시간 초과 각각에서 같은 계약을 확인합니다.
    for reason in ["UNAVAILABLE", "RATE_LIMITED", "TIMEOUT", "MAX_TOKENS"] {
        // 다음 모델의 성공을 모의합니다.
        let (ok, rows) = scenario(vec![Err(reason), Ok("대체 모델".into())]);
        // 두 시도의 모델과 결과가 달라야 합니다.
        assert!(ok);
        assert_ne!(rows[0]["model"], rows[1]["model"]);
        assert_eq!(rows[0]["outcome"], reason);
    }
    // 형식 오류는 반복 호출하지 않습니다.
    assert!(!scenario(vec![Err("INVALID_RESPONSE")]).0);
    // 축약 중 공급자가 실패하면 다음 모델의 원문 생성으로 진행합니다.
    let (ok, rows) = scenario(vec![
        Ok("가".repeat(20001)),
        Err("UNAVAILABLE"),
        Ok("정상".into()),
    ]);
    // 원문·축약·다음 원문 순서를 점검합니다.
    assert!(ok);
    assert_eq!(rows[1]["attempt_type"], "CONDENSE");
    assert_eq!(rows[2]["attempt_type"], "FULL");
}
// 입력 근거와 출력 참고문헌이 같은 번호 체계를 사용합니다.
#[test]
fn prompts_and_deficits() {
    // 수요일 지정 자료가 Rust 자료형으로 해석되는지 확인합니다.
    let papers: Vec<Paper> =
        serde_json::from_str(include_str!("../../resources/wednesday-materials.json")).unwrap();
    // 모든 운영 템플릿을 읽습니다.
    let t: Value =
        serde_json::from_str(include_str!("../../resources/gemini-prompts.json")).unwrap();
    // 학술본과 수요일 기술자료 각각에서 실제 번호가 들어가야 합니다.
    for wed in [true, false] {
        // 한 건만 확보한 상황을 재현합니다.
        let p = prompt(&t, "주제", &papers[..1], true, wed);
        // 자료가 실제로 본문에 포함되며 자리표시자가 남지 않습니다.
        assert!(p.contains(&papers[0].summary));
        assert!(!p.contains("{evidence}"));
        assert!(p.contains("1/10"));
        // 무조건 원문을 읽었다고 쓰는 것을 금지하는 규칙이 있습니다.
        assert!(p.contains("논문 원문을 읽었다고 표현"));
        // DOI와 결손 상태는 모델이 쓰지 않아도 포함됩니다.
        let refs = references(&t, &papers[..1], wed);
        assert!(refs.contains(&papers[0].doi));
        assert!(refs.contains(if wed {
            "[자료 1] **"
        } else {
            "[논문 1] **"
        }));
        assert!(refs.contains("자료 결손"));
    }
    let mut same = papers;
    same[0].oa_url = same[0].doi.clone();
    let refs = references(&t, &same[..1], true);
    assert!(refs.contains("전문 직접 링크 미확인"));
    assert!(!refs.contains("[무료 전문 열람"));
    // 자료가 0건이면 명시적인 결손 섹션을 붙입니다.
    assert!(references(&t, &[], false).contains("UNKNOWN / DEFICIT REPORT"));
}
// 오류 기록에 원본 비밀 값이 남지 않게 합니다.
#[test]
fn redaction() {
    // 실제 비밀 대신 고정된 시험 문자열을 사용합니다.
    let safe = crate::audit::redact(
        "Bearer dummyvalue ?api_key=demo secret_example ntn_example mailto:a@b.invalid",
    );
    // 입력한 다섯 값이 모두 마스킹되어야 합니다.
    assert_eq!(safe.matches("[REDACTED]").count(), 5);
    // 원문 이메일을 보존하지 않습니다.
    assert!(!safe.contains("b.invalid"));
}

#[test]
fn require_completed_output() {
    for (reason, result) in [
        ("STOP", Ok(())),
        ("MAX_TOKENS", Err("MAX_TOKENS")),
        ("SAFETY", Err("INCOMPLETE_RESPONSE")),
    ] {
        assert_eq!(
            check_finish(&json!({"candidates":[{"finishReason":reason}]})),
            result
        );
    }
    assert!(check_finish(&json!({"candidates":[{}]})).is_err());
}

#[test]
fn quantitative_failure_precedes_model_review() {
    let mut papers: Vec<Paper> =
        serde_json::from_str(include_str!("../../resources/wednesday-materials.json")).unwrap();
    papers[0].summary = "Stored 1.8 tCO₂".into();
    let dir = std::env::temp_dir().join(format!("quantitative-test-{}", std::process::id()));
    let date = crate::schedule::ReportDate::parse("2026-12-02").unwrap();
    let mut audit = Audit::in_dir(&date, &dir).unwrap();
    let result = generate_with(
        &date,
        &papers[..1],
        false,
        &mut audit,
        Evidence::new(&papers[..1]),
        |_, _, _, a| {
            assert_eq!(a.stage, "GEMINI_GENERATION");
            Ok("1.8 t-C [자료 1]".into())
        },
    );
    assert!(result.is_err());
    assert_eq!(audit.data["verification"]["status"], "BLOCKED");
    assert_eq!(
        audit.data["verification_attempts"][0]["summary"]["status"],
        "ERROR"
    );
    assert_eq!(audit.data["gemini_attempts"].as_array().unwrap().len(), 2);
    assert!(
        std::fs::read_to_string(dir.join("verification_report.md"))
            .unwrap()
            .contains("UNIT")
    );
    for name in [
        "manifest.json",
        "run.log",
        "evidence.json",
        "quantitative_review.json",
        "semantic_review.json",
        "verification_report.md",
    ] {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
