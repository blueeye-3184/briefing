// 운영 코드를 직접 호출하는 회귀 검사를 테스트 빌드에만 포함합니다.
#[cfg(test)]
#[path = "../tests/regression/notion.rs"]
mod regression;
// Notion의 HTTP API와 JSON 블록을 사용합니다.
use reqwest::blocking::Client;
// 오류를 호출자에게 전달합니다.
use anyhow::{Context, Result, ensure};
// 본문 구조와 필드를 조립합니다.
use serde_json::{Value, json};
// 링크와 번호 목록을 식별합니다.
use regex::Regex;
// 정규식은 프로세스당 한 번만 컴파일합니다.
use std::sync::LazyLock;

// Markdown 링크에서 표시 문자열과 URL을 따로 추출합니다.
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\((https?://[^)]+)\)").unwrap());
// 번호 목록의 접두사를 식별합니다.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\.\s+").unwrap());
// 텍스트 노드의 공통 모양입니다.
fn text(value: &str) -> Value {
    json!({"type":"text","text":{"content":value}})
}
// 링크를 잃지 않고 텍스트를 rich_text 배열로 바꿉니다.
fn inline_text(nodes: &mut Vec<Value>, line: &str) {
    static STRONG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*\*([^*\n]+)\*\*").unwrap());
    let mut start = 0;
    for pair in STRONG.captures_iter(line) {
        let span = pair.get(0).unwrap();
        if span.start() > start {
            nodes.push(text(&line[start..span.start()]));
        }
        let mut node = text(&pair[1]);
        node["annotations"] = json!({"bold":true});
        nodes.push(node);
        start = span.end();
    }
    if start < line.len() {
        nodes.push(text(&line[start..]));
    }
}
fn rich(line: &str) -> Vec<Value> {
    // 현재까지 소비한 UTF-8 바이트 위치입니다.
    let mut pos = 0;
    // 일반 텍스트와 링크 노드를 원래 순서로 저장합니다.
    let mut nodes = Vec::new();
    // 매칭된 링크를 하나씩 복원합니다.
    for link in LINK.captures_iter(line) {
        // 전체 Markdown 링크의 위치입니다.
        let span = link.get(0).unwrap();
        // 링크 앞의 본문을 보존합니다.
        if pos < span.start() {
            inline_text(&mut nodes, &line[pos..span.start()]);
        }
        // Notion hyperlink 구조를 사용합니다.
        nodes.push(json!({"type":"text","text":{"content":&link[1],"link":{"url":&link[2]}}}));
        // 다음 일반 텍스트의 시작 위치입니다.
        pos = span.end();
    }
    // 마지막 링크 뒤에 남은 텍스트를 보존합니다.
    if pos < line.len() {
        inline_text(&mut nodes, &line[pos..]);
    }
    // 원래 순서로 반환합니다.
    nodes
}
// 블록 종류에 맞는 JSON을 생성합니다.
fn block(kind: &str, nodes: Vec<Value>) -> Value {
    json!({"object":"block","type":kind,kind:{"rich_text":nodes}})
}
// 한국어와 이모지의 경계를 보존하며 본문을 블록으로 바꿉니다.
pub fn blocks(content: &str) -> Result<Vec<Value>> {
    let rendered = render_blocks(content)?;
    for item in &rendered {
        let kind = item["type"].as_str().unwrap_or_default();
        if let Some(nodes) = item[kind]["rich_text"].as_array() {
            ensure!(nodes.len() <= 100, "Notion 블록의 텍스트 조각 100개 초과");
            for node in nodes {
                for path in ["/text/content", "/text/link/url"] {
                    if let Some(value) = node.pointer(path).and_then(Value::as_str) {
                        ensure!(
                            value.encode_utf16().count() <= 2000,
                            "Notion 텍스트 또는 URL 길이 초과"
                        );
                    }
                }
            }
        }
    }
    // 제목과 부모 정보가 포함된 최종 요청도 create에서 별도로 확인합니다.
    ensure!(
        serde_json::to_vec(&rendered)?.len() <= 495_000,
        "Notion 본문 전송 크기 초과"
    );
    Ok(rendered)
}
fn render_blocks(content: &str) -> Result<Vec<Value>> {
    // 먼저 기존 Markdown 줄 구조를 유지합니다.
    let mut out = Vec::new();
    // 공백 줄은 Notion 블록을 차지하지 않습니다.
    for raw in content.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if raw == "```" || raw == "```text" || raw == "```plaintext" {
            continue;
        }
        let row;
        let raw = if let Some(table) = raw
            .strip_prefix('|')
            .and_then(|s| s.strip_suffix('|'))
            .filter(|s| s.contains('|') && !s.contains("\\|"))
        {
            let cells: Vec<_> = table.split('|').map(str::trim).collect();
            if cells.iter().all(|c| {
                c.trim_matches(':').len() >= 3 && c.trim_matches(':').chars().all(|ch| ch == '-')
            }) {
                continue;
            }
            row = format!("• {}", cells.join(" — "));
            row.as_str()
        } else {
            raw.strip_prefix("> ").unwrap_or(raw)
        };
        // 수평선에는 rich_text가 필요하지 않습니다.
        if raw == "---" {
            out.push(json!({"object":"block","type":"divider","divider":{}}));
            continue;
        }
        // 제목과 목록을 우선 판정합니다.
        let (kind, line) = [
            ("###", "heading_3"),
            ("##", "heading_2"),
            ("#", "heading_1"),
            ("- ", "bulleted_list_item"),
            ("* ", "bulleted_list_item"),
        ]
        .into_iter()
        .find_map(|(p, k)| raw.strip_prefix(p).map(|s| (k, s)))
        .or_else(|| {
            NUMBER
                .find(raw)
                .map(|m| ("numbered_list_item", &raw[m.end()..]))
        })
        .unwrap_or(("paragraph", raw));
        // 긴 줄을 안전한 크기로 나눕니다.
        let mut rest = line.trim();
        // 긴 제목의 후속 부분은 일반 문단입니다.
        let mut current_kind = kind;
        // 원문이 끝날 때까지 본문을 보존합니다.
        while !rest.is_empty() {
            // 글자 단위 경계를 UTF-8 슬라이스 위치로 변환합니다.
            let mut limit = rest.char_indices().nth(1800).map_or(rest.len(), |(i, _)| i);
            // 가능한 경우 단어 중간을 자르지 않습니다.
            if limit < rest.len()
                && let Some(space) = rest[..limit].rfind(' ')
                && rest[..space].chars().count() >= 900
            {
                limit = space + 1;
            }
            // 링크 표시 문구 내부의 공백에서도 Markdown 링크를 자르지 않습니다.
            if limit < rest.len()
                && let Some(span) = LINK
                    .find_iter(rest)
                    .find(|m| m.start() < limit && limit < m.end())
            {
                ensure!(
                    span.start() > 0,
                    "단일 Markdown 링크가 블록 한도를 초과했습니다"
                );
                limit = span.start();
            }
            // 데이터가 있는 조각을 추가합니다.
            out.push(block(current_kind, rich(rest[..limit].trim())));
            // 남은 문자열을 순회합니다.
            rest = rest[limit..].trim_start();
            // 긴 제목만 후속 문단으로 변환합니다.
            if kind.starts_with("heading") {
                current_kind = "paragraph";
            }
        }
    }
    // 운영 상한 내에서는 원래 구조를 그대로 보존합니다.
    if out.len() <= 90 {
        return Ok(out);
    }
    let compact = compact_blocks(&out, false);
    if compact.len() <= 90 {
        return Ok(compact);
    }
    // 두 번째 시도에서만 소제목을 독립 행으로 남겨 주변 문단과 묶습니다.
    let compact = compact_blocks(&out, true);
    ensure!(compact.len() <= 90, "Notion 90블록 한도 초과");
    Ok(compact)
}
fn compact_blocks(out: &[Value], merge_subheadings: bool) -> Vec<Value> {
    // 긴 보고서는 기존처럼 일반 문단과 목록만 합칩니다.
    let mut compact = Vec::new();
    // 합치고 있는 rich_text 노드를 모읍니다.
    let mut pending = Vec::new();
    // 한 문단의 글자 수를 계산합니다.
    let mut length = 0;
    // 제목과 구분선은 별도 블록으로 유지합니다.
    for b in out {
        // 각 블록의 형식을 확인합니다.
        let kind = b["type"].as_str().unwrap();
        // 결합 가능한 본문인지 확인합니다.
        if matches!(
            kind,
            "paragraph" | "numbered_list_item" | "bulleted_list_item"
        ) || (merge_subheadings && kind == "heading_3")
        {
            // 링크 노드를 그대로 복사합니다.
            let nodes = b[kind]["rich_text"].as_array().unwrap();
            // 합친 뒤의 본문 길이를 구합니다.
            let n: usize = nodes
                .iter()
                .filter_map(|v| v["text"]["content"].as_str())
                .map(|s| s.chars().count())
                .sum();
            // rich_text 배열 자체도 Notion 개수 제한을 지킵니다.
            if !pending.is_empty()
                && (length + n + 1 > 1800 || pending.len() + nodes.len() + 1 > 100)
            {
                compact.push(block("paragraph", std::mem::take(&mut pending)));
                length = 0;
            }
            // 줄 사이의 원래 구분을 남깁니다.
            if !pending.is_empty() {
                pending.push(text("\n"));
                length += 1;
            }
            // 새 줄의 노드들을 이어 붙입니다.
            pending.extend_from_slice(nodes);
            // 현재 글자 수를 갱신합니다.
            length += n;
        } else {
            // 제목 앞에서 대기 문단을 확정합니다.
            if !pending.is_empty() {
                compact.push(block("paragraph", std::mem::take(&mut pending)));
                length = 0;
            }
            // 원래 제목이나 구분선을 보존합니다.
            compact.push(b.clone());
        }
    }
    // 마지막 문단을 저장합니다.
    if !pending.is_empty() {
        compact.push(block("paragraph", pending));
    }
    compact
}

// 인증된 연결과 게시 위치를 한데 보관합니다.
pub struct Publisher<'a> {
    pub client: &'a Client,
    pub key: String,
    pub parent: String,
}
// 페이지 탐색과 쓰기를 분리합니다.
impl Publisher<'_> {
    // 인증·시간 제한을 모든 호출에 일관되게 적용합니다.
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::blocking::RequestBuilder {
        // 토큰은 헤더로만 전달합니다.
        self.client
            .request(method, format!("https://api.notion.com/v1/{path}"))
            .bearer_auth(&self.key)
            .header("Notion-Version", "2022-06-28")
            .timeout(std::time::Duration::from_secs(30))
    }
    // 커서를 끝까지 따라가 중복 또는 부분 페이지를 검사합니다.
    pub(crate) fn children(&self, id: &str) -> Result<Vec<Value>> {
        // 한 페이지를 넘는 기존 보고서 목록도 검색합니다.
        let mut items = Vec::new();
        // 첫 요청에는 커서가 없습니다.
        let mut cursor = None::<String>;
        // 다음 페이지가 있는 동안 조회합니다.
        loop {
            // ID는 호출자가 읽은 Notion 블록 또는 설정된 부모입니다.
            let mut req = self
                .request(reqwest::Method::GET, &format!("blocks/{id}/children"))
                .query(&[("page_size", "100")]);
            // 다음 페이지 커서가 있으면 추가합니다.
            if let Some(c) = cursor.as_deref() {
                req = req.query(&[("start_cursor", c)]);
            }
            // 오류 시 페이지 목록을 빈 목록으로 취급하지 않습니다.
            let data: Value = req.send()?.error_for_status()?.json()?;
            // 조회된 실제 항목만 누적합니다.
            items.extend(
                data["results"]
                    .as_array()
                    .context("Notion 목록 누락")?
                    .iter()
                    .cloned(),
            );
            // 마지막 응답에서 목록을 반환합니다.
            if data["has_more"] == false {
                return Ok(items);
            }
            // 잘못된 커서는 중복 생성을 방지하기 위해 오류로 처리합니다.
            let next = data["next_cursor"].as_str().context("Notion 커서 누락")?;
            // 같은 커서를 반복하지 않습니다.
            ensure!(cursor.as_deref() != Some(next), "Notion 커서 반복");
            // 다음 조회의 위치를 저장합니다.
            cursor = Some(next.into());
        }
    }
    // 기존 로컬 점검 도구와 같은 세 단계의 월·주·일 페이지 트리를 읽습니다.
    pub fn tree(&self) -> Result<()> {
        // 부모 페이지부터 깊이 우선으로 조회합니다.
        let mut stack = vec![(self.parent.clone(), 0usize)];
        // 스택에 하위 페이지가 남아 있으면 순회합니다.
        while let Some((id, depth)) = stack.pop() {
            // 현재 계층에서 페이지인 항목만 선택합니다.
            let children = self.children(&id)?;
            // 하위 조회 순서는 원래 표시 순서를 보존합니다.
            let mut next = Vec::new();
            // 각각의 페이지 제목과 ID를 읽습니다.
            for child in children {
                // 일반 본문 블록은 트리에서 제외합니다.
                if let (Some(title), Some(key)) = (
                    child.pointer("/child_page/title").and_then(Value::as_str),
                    child["id"].as_str(),
                ) {
                    // 출력 깊이를 들여쓰기로 표시합니다.
                    println!("{}{title}", "  ".repeat(depth));
                    // 날짜 페이지보다 깊은 본문은 순회하지 않습니다.
                    if depth < 2 {
                        next.push((key.to_owned(), depth + 1));
                    }
                }
            }
            // 다음 pop에서 앞쪽 형제가 먼저 나오게 합니다.
            stack.extend(next.into_iter().rev());
        }
        // 모든 하위 페이지를 정상 조회했습니다.
        Ok(())
    }
    // 주어진 부모에서 같은 제목의 페이지 한 건만 허용합니다.
    pub(crate) fn find(&self, parent: &str, title: &str) -> Result<Option<String>> {
        // 검색은 지정한 부모 계층 안에서만 수행합니다.
        let ids: Vec<_> = self
            .children(parent)?
            .into_iter()
            .filter(|p| p.pointer("/child_page/title").and_then(Value::as_str) == Some(title))
            .map(|p| p["id"].as_str().map(String::from).context("Notion ID 누락"))
            .collect::<Result<_>>()?;
        // 중복 페이지가 이미 있으면 자동 게시를 중단합니다.
        ensure!(ids.len() <= 1, "같은 제목의 페이지가 여러 개 있습니다");
        // 없으면 None을 반환합니다.
        Ok(ids.into_iter().next())
    }
    // 페이지 생성 요청은 한 번만 보내 응답 유실 시 중복 생성을 막습니다.
    pub(crate) fn create(&self, parent: &str, title: &str, children: &[Value]) -> Result<String> {
        // 제목과 본문을 동일한 생성 요청에 포함합니다.
        let body = json!({"parent":{"page_id":parent},"properties":{"title":{"title":[{"text":{"content":title}}]}},"children":children});
        ensure!(
            serde_json::to_vec(&body)?.len() <= 500_000,
            "Notion 페이지 생성 요청 500KB 초과"
        );
        // HTTP 성공 및 반환 ID를 모두 확인합니다.
        let page: Value = self
            .request(reqwest::Method::POST, "pages")
            .json(&body)
            .send()?
            .error_for_status()?
            .json()?;
        // 반환 ID로 본문을 재조회합니다.
        Ok(page["id"].as_str().context("Notion 생성 ID 누락")?.into())
    }
    // 같은 날짜가 이미 있는지 실제 부모 계층에서 점검합니다.
    pub fn lookup(&self, date: &crate::schedule::ReportDate) -> Result<Option<String>> {
        Ok(self.inspect(date)?.map(|(id, _)| id))
    }

    pub fn inspect(
        &self,
        date: &crate::schedule::ReportDate,
    ) -> Result<Option<(String, Vec<Value>)>> {
        // 설정된 프로젝트 페이지에서 시작합니다.
        let mut id = self.parent.clone();
        // 기존 월·주·일 계층을 차례로 찾습니다.
        for title in date.folders().into_iter().chain([date.title()]) {
            // 하나라도 없으면 게시본이 없습니다.
            let Some(child) = self.find(&id, &title)? else {
                return Ok(None);
            };
            // 일치한 페이지에서 다음 단계를 찾습니다.
            id = child;
        }
        // 참고문헌 또는 결손 보고가 포함됐는지 확인합니다.
        let children = self.children(&id)?;
        // 참고문헌 머리글과 감사 기록 사이에 실제 출처가 있는지 검사합니다.
        verify_existing(&children)?;
        // 기존 게시 완료 페이지 ID를 반환합니다.
        Ok(Some((id, children)))
    }
    // 작성 직전 중복 검사와 작성 후 본문 검증을 수행합니다.
    pub fn publish(&self, date: &crate::schedule::ReportDate, blocks: &[Value]) -> Result<String> {
        // 재실행이라면 이미 완료된 게시본을 사용합니다.
        if let Some((id, actual)) = self.inspect(date)? {
            verify_readback(blocks, &actual)?;
            return Ok(id);
        }
        // 월·주 폴더는 필요한 경우에만 생성합니다.
        let mut parent = self.parent.clone();
        // 기존 날짜 체계를 유지합니다.
        for folder in date.folders() {
            parent = match self.find(&parent, &folder)? {
                Some(id) => id,
                None => self.create(&parent, &folder, &[])?,
            };
        }
        // 보고서와 참고문헌을 한 번에 게시합니다.
        let id = self.create(&parent, &date.title(), blocks)?;
        // 모든 블록을 실제로 다시 읽습니다.
        let actual = self.children(&id)?;
        // 누락된 블록이 있으면 성공 처리하지 않습니다.
        verify_readback(blocks, &actual)?;
        // 검증한 보고서 자체의 ID입니다.
        Ok(id)
    }
}

// 전송 전과 사고 후 조회에서 동일하게 재계산할 수 있는 본문 검증값입니다.
pub fn body_digest(blocks: &[Value]) -> Result<String> {
    use sha2::{Digest, Sha256};
    let content: Vec<_> = blocks.iter().map(signature).collect();
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&content)?)
    ))
}

pub(crate) fn verify_readback(expected: &[Value], actual: &[Value]) -> Result<()> {
    ensure!(
        actual.len() == expected.len(),
        "Notion 게시 후 블록 수 불일치 (기대 {}, 실제 {})",
        expected.len(),
        actual.len()
    );
    for (index, (before, after)) in expected.iter().zip(actual).enumerate() {
        let (kind, parts) = signature(before);
        let (actual_kind, actual_parts) = signature(after);
        let number = index + 1;
        ensure!(kind == actual_kind, "Notion {number}번 블록 종류 불일치");
        if parts != actual_parts {
            let content = |nodes: &[(String, Option<String>)]| {
                nodes.iter().map(|(s, _)| s.as_str()).collect::<String>()
            };
            ensure!(
                content(&parts) == content(&actual_parts),
                "Notion {number}번 블록 텍스트 불일치"
            );
            // 원문과 URL을 노출하지 않고 첫 불일치의 위치와 종류를 기록합니다.
            let links = |nodes: &[(String, Option<String>)]| {
                let mut start = 0;
                nodes
                    .iter()
                    .filter_map(|(s, url)| {
                        let from = start;
                        start += s.chars().count();
                        url.as_ref().map(|u| (from, start, u.clone()))
                    })
                    .collect::<Vec<_>>()
            };
            let sent = links(&parts);
            let read = links(&actual_parts);
            let index = sent.iter().zip(&read).take_while(|(a, b)| a == b).count();
            let detail = match (sent.get(index), read.get(index)) {
                (Some((a, b, u)), Some((c, d, v))) => {
                    format!("범위 {a}..{b} → {c}..{d}, 주소 일치={}", u == v)
                }
                _ => format!("개수 {} → {}", sent.len(), read.len()),
            };
            anyhow::bail!(
                "Notion {number}번 블록 {}번째 링크 불일치 ({detail})",
                index + 1
            );
        }
    }
    Ok(())
}
// 공급자가 붙이는 필드를 제외하고 게시 내용을 비교합니다.
pub(crate) fn signature(v: &Value) -> (String, Vec<(String, Option<String>)>) {
    // JSON 블록의 실제 형식을 읽습니다.
    let kind = v["type"].as_str().unwrap_or_default();
    // 문자열과 URL을 쌍으로 비교합니다.
    let mut parts: Vec<(String, Option<String>)> = Vec::new();
    for node in v[kind]["rich_text"].as_array().into_iter().flatten() {
        let content = node["text"]["content"].as_str().unwrap_or_default();
        let url = node["text"]["link"]["url"].as_str();
        // Notion은 링크 대상이 같은 인접 텍스트를 한 조각으로 반환할 수 있습니다.
        if let Some((previous, link)) = parts.last_mut()
            && link.as_deref() == url
        {
            previous.push_str(content);
        } else {
            parts.push((content.into(), url.map(String::from)));
        }
    }
    // 블록 종류도 비교 대상입니다.
    (kind.into(), parts)
}
// 부분 작성 페이지에 성공 표시를 붙이지 않도록 구조와 출처를 확인합니다.
pub(crate) fn verify_existing(items: &[Value]) -> Result<()> {
    // 본문과 출처를 정확히 구분할 수 있는 고정 머리글을 찾습니다.
    let find = |s: &str| {
        ["참고문헌", "기술 자료", "DEFICIT REPORT"]
            .iter()
            .any(|term| s.contains(term))
    };
    // 블록의 종류, 텍스트, 링크를 함께 읽습니다.
    let rows: Vec<_> = items.iter().map(signature).collect();
    // 본문 다음에 시스템이 붙인 출처 섹션이 있어야 합니다.
    let i = rows
        .iter()
        .position(|(k, nodes)| k == "heading_2" && nodes.iter().any(|(s, _)| find(s)))
        .context("기존 페이지 참고문헌 머리글 누락")?;
    // 비어 있는 제목 또는 구분선만 있으면 부분 게시 상태입니다.
    ensure!(
        rows[..i]
            .iter()
            .any(|(_, nodes)| nodes.iter().any(|(s, _)| !s.trim().is_empty())),
        "기존 페이지 본문 누락"
    );
    // 결손 보고와 실제 연구자료 목록을 구분합니다.
    let deficit = rows[i].1.iter().any(|(s, _)| s.contains("DEFICIT REPORT"));
    // 실제 자료가 있으면 DOI 또는 공개 전문 링크가 있어야 합니다.
    ensure!(
        deficit
            || rows[i + 1..]
                .iter()
                .any(|(_, nodes)| nodes.iter().any(|(_, url)| url
                    .as_ref()
                    .is_some_and(|u| u.starts_with("https://doi.org/")))),
        "기존 페이지의 DOI 확인 필요"
    );
    // 끝까지 작성된 보고서의 감사 기록을 확인합니다.
    ensure!(
        rows[i + 1..]
            .iter()
            .any(|(_, nodes)| nodes.iter().any(|(s, _)| s.contains("Model Used"))),
        "기존 페이지의 완료 기록 누락"
    );
    // 완성된 중복본에 한해 게시를 생략합니다.
    Ok(())
}
