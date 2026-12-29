use super::*;

pub(super) fn period(date: &ReportDate) -> Result<String> {
    let last = date
        .0
        .with_day(1)
        .and_then(|d| d.pred_opt())
        .context("전월 계산 실패")?;
    Ok(last.format("%Y%m").to_string())
}

fn total(xml: &str) -> Result<u64> {
    let doc = roxmltree::Document::parse(xml).map_err(|_| anyhow::anyhow!("실거래 XML 오류"))?;
    let get = |tag: &str| {
        doc.descendants()
            .find(|n| n.has_tag_name(tag))
            .and_then(|n| n.text())
            .map(str::trim)
    };
    ensure!(
        matches!(get("resultCode"), Some("000" | "00")),
        "실거래 API 응답 오류"
    );
    get("totalCount")
        .and_then(|s| s.parse().ok())
        .context("실거래 총건수 누락")
}

fn pair(index: usize, period: &str, body: &str) -> Result<[String; 2]> {
    let data: Value = serde_json::from_str(body).context("통계 JSON 오류")?;
    let rows = if index == 0 {
        data.as_array().context("KOSIS 통계표 조회 실패")?
    } else {
        ensure!(
            data.pointer("/SttsApiTblData/0/head/1/RESULT/CODE")
                .and_then(Value::as_str)
                == Some("INFO-000"),
            "R-ONE 통계표 조회 실패"
        );
        data.pointer("/SttsApiTblData/1/row")
            .and_then(Value::as_array)
            .context("R-ONE 자료 누락")?
    };
    let city = |name: &str, code: &str, cls: &str| -> Result<String> {
        let mut matches = rows.iter().filter(|r| {
            if index == 0 {
                r["TBL_ID"] == "DT_1B040A3"
                    && r["ITM_ID"] == "T20"
                    && r["PRD_DE"] == period
                    && r["C1"] == code
                    && r["C1_NM"] == name
            } else {
                r["STATBL_ID"] == "A_2024_00045"
                    && r["DTACYCLE_CD"] == "MM"
                    && r["WRTTIME_IDTFR_ID"] == period
                    && get(r, &["ITM_ID"]) == "100001"
                    && get(r, &["CLS_ID"]) == cls
                    && r["CLS_NM"] == name
            }
        });
        let row = matches
            .next()
            .context("전월 지역 통계 미발표 또는 항목 불일치")?;
        ensure!(matches.next().is_none(), "지역 통계 중복");
        if index == 0 {
            let n = get(row, &["DT"]).parse::<u64>().context("인구수 누락")?;
            Ok(format!("{n}명"))
        } else {
            let n = get(row, &["DTA_VAL"]).parse::<f64>().context("지수 누락")?;
            ensure!(n.is_finite() && n > 0.0, "지수 범위 오류");
            Ok(format!("{n:.2}"))
        }
    };
    Ok([
        city("구미시", "47190", "510103")?,
        city("김천시", "47150", "510101")?,
    ])
}

pub(super) fn collect(
    index: usize,
    date: &ReportDate,
    allowed: &[String],
    deadline: std::time::Instant,
) -> Result<Vec<Candidate>> {
    let period = period(date)?;
    let body = fetch(index, date, allowed, deadline, "47190")?;
    let [gumi, gimcheon] = if index == 2 {
        let a = total(&body)?;
        let b = total(&fetch(index, date, allowed, deadline, "47150")?)?;
        [format!("{a}건"), format!("{b}건")]
    } else {
        pair(index, &period, &body)?
    };
    let (indicator, url) = match index {
        0 => (
            "주민등록인구",
            "https://kosis.kr/statHtml/statHtml.do?orgId=101&tblId=DT_1B040A3",
        ),
        1 => (
            "아파트 매매가격지수",
            "https://www.reb.or.kr/r-one/portal/openapi/openApiDevPage.do",
        ),
        _ => (
            "아파트 매매 신고자료 조회 건수",
            "https://www.data.go.kr/data/15126469/openapi.do",
        ),
    };
    let label = format!(
        "{}-{} {indicator} · 구미 {gumi} · 김천 {gimcheon}",
        &period[..4],
        &period[4..]
    );
    Ok(vec![Candidate {
        id: format!("{}_{period}", SOURCES[index].0),
        title: label.clone(),
        excerpt: label,
        url: url.into(),
        date: period.clone(),
        kind: "statistics",
        metadata: json!({"period":period,"indicator":indicator,"gumi":gumi,"gimcheon":gimcheon}),
    }])
}

#[test]
fn regional_checks() {
    let d = ReportDate::parse("2027-01-04").unwrap();
    assert_eq!(period(&d).unwrap(), "202612");
    assert_eq!(
        total("<response><resultCode>000</resultCode><totalCount>0</totalCount></response>")
            .unwrap(),
        0
    );
    assert!(
        total("<response><resultCode>30</resultCode><totalCount>0</totalCount></response>")
            .is_err()
    );
    let rows = json!([{"TBL_ID":"DT_1B040A3","ITM_ID":"T20","PRD_DE":"202611","C1":"47150","C1_NM":"김천시","DT":"100"},{"TBL_ID":"DT_1B040A3","ITM_ID":"T20","PRD_DE":"202611","C1":"47190","C1_NM":"구미시","DT":"200"}]);
    assert_eq!(
        pair(0, "202611", &rows.to_string()).unwrap(),
        ["200명", "100명"]
    );
    assert!(pair(0, "202612", &rows.to_string()).is_err());
    let data = json!({"SttsApiTblData":[{"head":[{},{"RESULT":{"CODE":"INFO-000"}}]},{"row":[{"STATBL_ID":"A_2024_00045","DTACYCLE_CD":"MM","WRTTIME_IDTFR_ID":"202611","ITM_ID":100001,"CLS_ID":510103,"CLS_NM":"구미시","DTA_VAL":98.417},{"STATBL_ID":"A_2024_00045","DTACYCLE_CD":"MM","WRTTIME_IDTFR_ID":"202611","ITM_ID":100001,"CLS_ID":510101,"CLS_NM":"김천시","DTA_VAL":99.20}]}]});
    assert_eq!(
        pair(1, "202611", &data.to_string()).unwrap(),
        ["98.42", "99.20"]
    );
    assert!(pair(1, "202611", &data.to_string().replace("510103", "510101")).is_err());
}
