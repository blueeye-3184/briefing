use super::*;

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(180)
}
#[test]
fn rate_limit_stops_remaining_queries_but_not_other_provider() {
    let mut oa = Provider::default();
    let mut cr = Provider::default();
    let mut cache = Cache::default();
    let mut waits = Vec::new();
    for i in 0..3 {
        assert!(
            oa.get(
                &mut cache,
                format!("oa:{i}"),
                deadline(),
                || Response::Limited(7),
                |d| waits.push(d)
            )
            .is_none()
        );
    }
    assert_eq!(
        (oa.request_count, oa.rate_limited_count, oa.skipped),
        (2, 2, 2)
    );
    assert!(oa.stopped && waits.contains(&Duration::from_secs(7)));
    assert!(
        cr.get(
            &mut cache,
            "cr:doi".into(),
            deadline(),
            || Response::Data(json!({"DOI":"test"})),
            |_| {}
        )
        .is_some()
    );
    assert_eq!(cr.request_count, 1);
}
#[test]
fn retry_after_supports_seconds_dates_and_long_waits() {
    assert_eq!(retry_after(Some("10"), 0), 10);
    assert_eq!(retry_after(Some("Thu, 01 Jan 1970 00:01:02 GMT"), 0), 62);
    assert_eq!(retry_after(Some("unknown"), 0), 5);
    let mut p = Provider::default();
    let mut c = Cache::default();
    assert!(
        p.get(
            &mut c,
            "oa:k".into(),
            deadline(),
            || Response::Limited(u64::MAX),
            |_| panic!("no wait")
        )
        .is_none()
    );
    assert_eq!(p.request_count, 1);
    let mut c = Cache::default();
    let mut p = Provider::default();
    assert!(
        p.get(
            &mut c,
            "oa:k".into(),
            Instant::now(),
            || panic!("budget"),
            |_| {}
        )
        .is_none()
    );
    assert!(p.unavailable);
}
#[test]
fn cache_round_trip_and_expiry() {
    let now = Utc::now().timestamp();
    let path = std::env::temp_dir().join(format!("briefing-cache-{}.json", std::process::id()));
    let mut c = Cache::default();
    for (key, age) in [
        ("fresh", 0),
        ("last", 7 * DAY),
        ("expired", 9 * DAY),
        ("future", -3600),
    ] {
        c.0.insert(
            format!("oa:{key}"),
            Entry {
                at: now - age,
                data: json!([{"title":key}]),
            },
        );
    }
    c.save(&path).unwrap();
    let mut c = Cache::load(&path, now);
    assert_eq!(c.0.len(), 2);
    let mut p = Provider::default();
    assert!(
        p.get(
            &mut c,
            "oa:fresh".into(),
            deadline(),
            || panic!("cache missed"),
            |_| {}
        )
        .is_some()
    );
    let data = p
        .get(
            &mut c,
            "oa:last".into(),
            deadline(),
            || Response::Limited(99),
            |_| {},
        )
        .unwrap();
    assert_eq!(data[0]["title"], "last");
    assert_eq!((p.cache_hits, p.fallback_hits), (1, 1));
    assert_eq!(c.0["oa:last"].at, now - 7 * DAY);
    c.save(&path).unwrap();
    let mut c = Cache::load(&path, Utc::now().timestamp());
    let mut next = Provider::default();
    assert!(
        next.get(
            &mut c,
            "oa:new".into(),
            deadline(),
            || panic!("retry-after ignored"),
            |_| {}
        )
        .is_none()
    );
    assert!(next.stopped && next.retry_at.is_some());
    c.0.remove("pause:oa");
    let mut p = Provider::default();
    assert_eq!(
        p.get(
            &mut c,
            "oa:last".into(),
            deadline(),
            || Response::Data(json!([])),
            |_| {}
        ),
        Some(json!([]))
    );
    assert_eq!(p.fallback_hits, 0);
    fs::write(&path, "not json").unwrap();
    assert!(Cache::load(&path, now).0.is_empty());
    fs::remove_file(path).unwrap();
}

#[test]
fn not_found_is_not_throttling_and_failures_are_not_cached() {
    let mut c = Cache::default();
    let mut p = Provider::default();
    assert!(
        p.get(
            &mut c,
            "cr:missing".into(),
            deadline(),
            || Response::NotFound,
            |_| {}
        )
        .is_none()
    );
    assert_eq!(p.not_found, 1);
    assert!(!p.stopped && c.0.is_empty());
    let mut outcomes = [
        Response::Temporary,
        Response::Data(json!({"DOI":"10.x/test"})),
    ]
    .into_iter();
    assert!(
        p.get(
            &mut c,
            "cr:other".into(),
            deadline(),
            || outcomes.next().unwrap(),
            |_| {}
        )
        .is_some()
    );
    assert_eq!(p.request_count, 3);
    assert!(
        p.get(
            &mut c,
            "cr:other".into(),
            deadline(),
            || panic!("cache missed"),
            |_| {}
        )
        .is_some()
    );
    assert_eq!(p.cache_hits, 1);
}
