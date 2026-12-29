use super::*;
#[cfg(test)]
#[path = "../../tests/regression/provider.rs"]
mod regression;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path, time::Instant};

const DAY: i64 = 86400;
#[derive(Serialize, Deserialize)]
struct Entry {
    at: i64,
    data: Value,
}

#[derive(Default)]
pub(super) struct Cache(BTreeMap<String, Entry>);
impl Cache {
    pub fn load(path: &Path, now: i64) -> Self {
        let mut entries: BTreeMap<String, Entry> = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        entries.retain(|_, v| (0..=8 * DAY).contains(&now.saturating_sub(v.at)));
        Self(entries)
    }
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(&self.0)?)?;
        fs::rename(tmp, path)?;
        Ok(())
    }
}

pub(super) enum Response {
    Data(Value),
    Limited(u64),
    Temporary,
    NotFound,
    Invalid,
    Denied,
}
pub(super) fn retry_after(value: Option<&str>, now: i64) -> u64 {
    value
        .and_then(|s| {
            s.parse().ok().or_else(|| {
                chrono::DateTime::parse_from_rfc2822(s)
                    .ok()
                    .map(|t| t.timestamp().saturating_sub(now).max(0) as u64)
            })
        })
        .unwrap_or(5)
}

// 성공한 공개 서지 필드만 저장하고 요청 주소, 인증 정보, 오류 본문은 버립니다.
pub(super) fn request(req: reqwest::blocking::RequestBuilder, openalex: bool) -> Response {
    let Ok(res) = req.timeout(Duration::from_secs(10)).send() else {
        return Response::Temporary;
    };
    match res.status().as_u16() {
        429 => {
            return Response::Limited(retry_after(
                res.headers()
                    .get("Retry-After")
                    .and_then(|v| v.to_str().ok()),
                Utc::now().timestamp(),
            ));
        }
        404 if !openalex => return Response::NotFound,
        408 | 500..=599 => return Response::Temporary,
        401 | 403 => return Response::Denied,
        200 => {}
        _ => return Response::Invalid,
    }
    let Ok(mut v) = res.json::<Value>() else {
        return Response::Invalid;
    };
    if openalex {
        let Some(rows) = v["results"].as_array_mut() else {
            return Response::Invalid;
        };
        if rows.iter().any(|v| !v.is_object()) {
            return Response::Invalid;
        }
        for row in rows.iter_mut() {
            row.as_object_mut().unwrap().retain(|k, _| {
                matches!(
                    k.as_str(),
                    "id" | "title"
                        | "doi"
                        | "type"
                        | "publication_year"
                        | "is_retracted"
                        | "best_oa_location"
                        | "primary_location"
                        | "authorships"
                        | "abstract_inverted_index"
                )
            });
        }
        Response::Data(v["results"].take())
    } else if let Some(items) = v.pointer("/message/items").and_then(Value::as_array) {
        Response::Data(json!({"items":items.iter().filter_map(|m|{
            let doi=field(m,"/DOI");
            let title=field(m,"/title/0");
            (!doi.is_empty() && !title.is_empty()).then(||json!({"doi":doi,"title":title}))
        }).collect::<Vec<_>>()}))
    } else {
        let m = &v["message"];
        if field(m, "/DOI").is_empty()
            || field(m, "/title/0").trim().is_empty()
            || field(m, "/type").is_empty()
        {
            return Response::Invalid;
        }
        Response::Data(json!({"DOI":m["DOI"],"type":m["type"],"title":m["title"],
            "author":m.pointer("/author/0"),"year":m.pointer("/published/date-parts/0/0").or_else(||m.pointer("/issued/date-parts/0/0"))}))
    }
}

#[derive(Default, Serialize)]
pub(super) struct Provider {
    pub request_count: usize,
    pub rate_limited_count: usize,
    pub success_count: usize,
    pub cache_hits: usize,
    pub fallback_hits: usize,
    pub oldest_cache_age_seconds: i64,
    pub stopped: bool,
    pub skipped: usize,
    pub unavailable: bool,
    pub invalid: bool,
    pub not_found: usize,
    pub retry_at: Option<i64>,
    #[serde(skip)]
    last: Option<Instant>,
}
impl Provider {
    // 검색어가 바뀌어도 같은 공급자의 대기 시간과 중단 상태를 이어갑니다.
    pub fn get(
        &mut self,
        cache: &mut Cache,
        key: String,
        deadline: Instant,
        mut send: impl FnMut() -> Response,
        mut wait: impl FnMut(Duration),
    ) -> Option<Value> {
        let now = Utc::now().timestamp();
        let openalex = key.starts_with("oa:");
        let cached = cache.0.get(&key).filter(|e| {
            (0..=8 * DAY).contains(&now.saturating_sub(e.at))
                && if openalex {
                    e.data.is_array()
                } else {
                    e.data.is_object()
                }
        });
        if let Some(entry) = cached
            && now - entry.at
                < if openalex || key.starts_with("search:") {
                    DAY
                } else {
                    8 * DAY
                }
        {
            self.cache_hits += 1;
            self.oldest_cache_age_seconds = self.oldest_cache_age_seconds.max(now - entry.at);
            return Some(entry.data.clone());
        }
        let fallback = cached
            .filter(|e| openalex && e.data.as_array().is_some_and(|a| !a.is_empty()))
            .map(|e| (e.at, e.data.clone()));
        let cooldown = if openalex { "pause:oa" } else { "pause:cr" };
        if let Some(until) = cache.0.get(cooldown).and_then(|e| e.data.as_i64())
            && until > now
        {
            self.retry_at = Some(until);
            self.stopped = true;
            self.unavailable = true;
        }
        if self.stopped {
            self.skipped += 1;
        }
        for attempt in 0..2 {
            if self.stopped {
                break;
            }
            if let Some(last) = self.last {
                let gap = Duration::from_millis(if openalex { 1000 } else { 500 });
                wait(gap.saturating_sub(last.elapsed()));
            }
            if deadline.saturating_duration_since(Instant::now()) < Duration::from_secs(10) {
                self.stopped = true;
                self.unavailable = true;
                break;
            }
            self.last = Some(Instant::now());
            self.request_count += 1;
            let delay = match send() {
                Response::Data(data) => {
                    self.success_count += 1;
                    cache.0.insert(
                        key,
                        Entry {
                            at: now,
                            data: data.clone(),
                        },
                    );
                    return Some(data);
                }
                Response::NotFound => {
                    self.not_found += 1;
                    return None;
                }
                Response::Invalid => {
                    self.invalid = true;
                    return None;
                }
                Response::Denied => {
                    self.unavailable = true;
                    self.stopped = true;
                    return None;
                }
                Response::Limited(seconds) => {
                    self.rate_limited_count += 1;
                    let at = Utc::now().timestamp();
                    let until =
                        at.saturating_add(i64::try_from(seconds.max(2)).unwrap_or(i64::MAX));
                    cache.0.insert(
                        cooldown.to_owned(),
                        Entry {
                            at,
                            data: json!(until),
                        },
                    );
                    self.retry_at = Some(until);
                    seconds.max(2)
                }
                Response::Temporary => 2,
            };
            // 긴 Retry-After를 임의로 단축해 재요청하지 않습니다.
            if attempt == 1
                || delay > 30
                || deadline.saturating_duration_since(Instant::now())
                    < Duration::from_secs(delay + 10)
            {
                self.stopped = true;
                self.unavailable = true;
                break;
            }
            wait(Duration::from_secs(delay));
            cache.0.remove(cooldown);
            self.retry_at = None;
        }
        // 갱신에 실패한 검색어만 직전 주까지의 자료를 사용할 수 있습니다.
        if let Some((at, data)) = fallback {
            self.fallback_hits += 1;
            self.oldest_cache_age_seconds = self.oldest_cache_age_seconds.max(now - at);
            return Some(data);
        }
        None
    }
}
