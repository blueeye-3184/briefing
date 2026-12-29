//! 실행 단위 판정과 재시도 내역을 동일한 스냅샷에서 내보낸다.
use super::*;
use crate::gemini::gate::pending_lines;

impl Audit {
    pub(crate) fn write_review(&self, name: &str, value: &Value) -> anyhow::Result<()> {
        fs::write(self.dir.join(name), serde_json::to_vec_pretty(value)?)?;
        Ok(())
    }
    pub fn record_review(&mut self, status: &str) -> anyhow::Result<()> {
        let q = &self.data["quantitative_review"];
        let ai = &self.data["semantic_review"];
        let pending = pending_lines(&self.data);
        let errors = q["errors"].as_u64().unwrap_or_default()
            + ai["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["reason"] != "PENDING")
                .count() as u64;
        let indexed = self.data["pdf_review"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["status"] == "INDEXED")
            .count();
        let summary = json!({"status":status,"errors":errors,"pending_lines":pending.len(),"pass":q["pass"],"warnings":q["warnings"],"semantic":ai["status"],"body_sha256":q["body_sha256"],"quality":q["quality"],"pdf_indexed":indexed,"table_compared":q["tables"]["compared"],"table_pending":q["tables"]["pending"]});
        self.write_review("quantitative_review.json", q)?;
        self.write_review("semantic_review.json", ai)?;
        let mut md = format!(
            "# 브리핑 검증 보고서\n\n판정 {status} · 정량 일치 {}건 · 경고 {}건 · 오류 {errors}건 · 대기 {}줄 · 의미 검토 {}\n\n초안의 줄 번호는 1부터 센다. 수치 일치는 원문 의미 전체의 확인을 보장하지 않는다.\n\n|줄|항목|판정|사유|자료 번호|\n|---|---|---|---|---|\n",
            q["pass"],
            q["warnings"],
            pending.len(),
            ai["status"].as_str().unwrap_or("-")
        );
        for item in q["items"].as_array().into_iter().flatten() {
            let mut sources = item["sources"].to_string();
            if let Some(n) = item["candidate"]["number"].as_u64() {
                sources.push_str(&format!(" · 재확인 후보 {n}"));
            }
            md.push_str(&format!(
                "|{}|{}|{}|{}|{}|\n",
                item["line"],
                item["kind"].as_str().unwrap_or("정량"),
                item["status"].as_str().unwrap_or("-"),
                item["reason"].as_str().unwrap_or("-"),
                sources
            ));
        }
        for item in ai["findings"].as_array().into_iter().flatten() {
            md.push_str(&format!(
                "|{}|의미|{}|{}|—|\n",
                item["line"],
                ai["status"].as_str().unwrap_or("-"),
                item["reason"].as_str().unwrap_or("-")
            ));
        }
        let quality = &q["quality"];
        if let Some(reviewer) = ai["reviewer_model"].as_str() {
            md.push_str(&format!(
                "\n작성 모델 {} · 검토 모델 {} · 검토 대상 {}줄\n",
                ai["author_model"].as_str().unwrap_or("-"),
                reviewer,
                ai["reviewed_lines"]
            ));
        }
        md.push_str(&format!("\n상위 소제목의 인용을 연결한 수치는 {}건이다. 직접 인용과 구분해 inherited_from 필드에 소제목 줄 번호를 남겼다.\n",quality["inherited"]));
        md.push_str(&format!("\n## 근거 확인 수준\n\n대상 수치 {}건 중 인용 연결 {}건, 근거 위치 연결 {}건, PDF 위치 후보 {}건이다. PDF 색인 {}편.\n\n항목별 등급 {}\n\n본문·표 대조 {}건 중 대기 {}건, 연결 보류 {}건이다.\n",quality["quantities"],quality["linked"],quality["located"],quality["pdf_candidate_items"],indexed,quality["grades"],q["tables"]["compared"],q["tables"]["pending"],q["tables"]["unpaired"]));
        if status != "CHECKING" {
            let snapshot = json!({"summary":summary,"quantitative":q,"semantic":ai});
            self.data["verification_attempts"]
                .as_array_mut()
                .unwrap()
                .push(snapshot);
        }
        self.data["verification"] = summary;
        md.push_str("\n## 판정 이력\n");
        for (i, a) in self.data["verification_attempts"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            md.push_str(&format!(
                "\n- {}차 {} · 오류 {}건 · 검토 대기 {}줄",
                i + 1,
                a["summary"]["status"].as_str().unwrap_or("-"),
                a["summary"]["errors"],
                a["summary"]["pending_lines"]
            ));
        }
        fs::write(self.dir.join("verification_report.md"), md)?;
        self.save()
    }
}
