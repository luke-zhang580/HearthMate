use super::*;
use crate::net::http_client::StubHttpClient;
use serde_json::json;

const NOW: f64 = 1_789_819_200_000.0;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hm-cloud-{tag}-{}-{}",
        std::process::id(),
        NOW as i64 + rand_suffix()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn rand_suffix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as i64)
}

fn service(dir: &std::path::Path, clock: Clock) -> CloudStatsService {
    CloudStatsService::new(
        dir,
        CloudStatsOptions {
            enabled: true,
            clock,
            ..CloudStatsOptions::default()
        },
    )
}

fn fixed(at_ms: f64) -> Clock {
    Clock::Fixed(at_ms as i64)
}

fn advance(svc: &mut CloudStatsService, delta_ms: f64) {
    svc.clock = fixed(svc.now() + delta_ms);
}

fn bg_payload() -> Value {
    json!({ "lastUpdated": 1_700_000_000, "heroStats": [
        { "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }
    ] })
}

fn padded_json(payload: &Value, size: usize) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(payload).expect("JSON");
    bytes.resize(size, b' ');
    bytes
}

fn gzip_json(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(bytes).expect("gzip write");
    enc.finish().expect("gzip finish")
}

fn overview_payload() -> Value {
    json!({ "archetypeStats": [
        { "id": 7, "name": "priest", "winrate": 0.55, "totalGames": 1200 }
    ] })
}

/// 2026-10-15 狂野概览实测 21,851,729 B：reqwest 自动解 gzip 后超过旧 16 MiB 闸门。
#[test]
fn large_constructed_overview_loads_plain_and_gzip() {
    let plain = padded_json(&overview_payload(), 22 * 1024 * 1024);
    for compressed in [false, true] {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut svc = service(dir.path(), fixed(NOW));
        svc.configure_slice(&CloudSlice {
            constructed_format: Some("wild".into()),
            ..CloudSlice::default()
        });
        let url = svc.constructed_overview_url();
        let stub = StubHttpClient::new();
        stub.route_bytes(
            &url,
            if compressed {
                gzip_json(&plain)
            } else {
                plain.clone()
            },
        );
        let rows = svc
            .constructed_archetypes(&stub)
            .expect("large valid overview");
        assert_eq!(rows["priest"].n, 1200.0);
        assert!(!svc.cloud_degraded());
        assert!(dir
            .path()
            .join("constructed-archetypes-wild-legend-diamond-last-patch.json")
            .is_file());
        let req = stub.last_request(&url).expect("request");
        assert_eq!(
            req.headers,
            vec![("Accept-Encoding".into(), "gzip, identity".into())]
        );
        assert!(svc.constructed_archetypes(&stub).is_some());
        assert_eq!(
            stub.call_count(&url),
            1,
            "valid cached overview avoids another request"
        );
    }
}

#[test]
fn oversized_constructed_overview_keeps_good_cache() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut svc = service(dir.path(), fixed(NOW));
    let url = svc.constructed_overview_url();
    let stub = StubHttpClient::new();
    stub.route_json(&url, &overview_payload());
    svc.constructed_archetypes(&stub).expect("initial overview");
    let cache = dir
        .path()
        .join("constructed-archetypes-legend-diamond-last-patch.json");
    let before = std::fs::read(&cache).expect("cache");
    advance(&mut svc, CLOUD_CACHE_TTL_MS as f64 + 1.0);
    let oversized = padded_json(&overview_payload(), 64 * 1024 * 1024 + 1);
    for compressed in [false, true] {
        stub.route_bytes(
            &url,
            if compressed {
                gzip_json(&oversized)
            } else {
                oversized.clone()
            },
        );
        let rows = svc.constructed_archetypes(&stub).expect("stale fallback");
        assert_eq!(rows["priest"].n, 1200.0);
        assert!(svc.cloud_degraded());
        assert_eq!(svc.updated_at, Some(NOW));
        assert_eq!(svc.stale_updated_at, Some(NOW));
        assert_eq!(std::fs::read(&cache).expect("cache unchanged"), before);
        let statuses = svc.endpoint_statuses();
        let error = statuses["constructed-archetypes-legend-diamond-last-patch"]
            .last_error
            .as_ref()
            .expect("size error");
        assert_eq!(error.reason, CloudEndpointFailReason::InvalidPayload);
        assert!(error
            .detail
            .as_deref()
            .expect("size detail")
            .contains("67108864"));
    }
}

#[test]
fn other_cloud_endpoints_keep_16_mib_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut svc = service(dir.path(), fixed(NOW));
    let url = svc.endpoint_url(
        EndpointField::BgHeroOverviewPath,
        &[("mmr", "mmr-100"), ("time", "last-patch")],
    );
    let stub = StubHttpClient::new();
    stub.route_bytes(&url, padded_json(&bg_payload(), 16 * 1024 * 1024 + 1));
    assert!(svc.bg_hero_stats(&stub).is_none());
    assert!(!dir
        .path()
        .join("bg-hero-stats-mmr-100-last-patch.json")
        .exists());
    let statuses = svc.endpoint_statuses();
    let error = statuses["bg-hero-stats-mmr-100-last-patch"]
        .last_error
        .as_ref()
        .expect("size error");
    assert_eq!(error.reason, CloudEndpointFailReason::InvalidPayload);
    assert!(error
        .detail
        .as_deref()
        .expect("size detail")
        .contains("16777216"));
}

#[test]
fn envelope_head_parses_leading_fetched_at() {
    assert_eq!(
        parse_envelope_head(r#"{"fetchedAt":123,"data":{}}"#),
        Some(123.0)
    );
    assert_eq!(parse_envelope_head(r#" { "fetchedAt" : 1.5 , "#), Some(1.5));
    assert!(parse_envelope_head(r#"{"data":{},"fetchedAt":1}"#).is_none());
}

/// 工作副本回来提交：时间戳只累进，晚到分表不得回滚整轮刷新的切片与开关。
#[test]
fn absorb_round_keeps_timestamps_monotonic() {
    let dir = tmp_dir("absorb");
    let mut live = service(&dir, fixed(1_000.0));
    live.updated_at = Some(500.0);
    let mut partial = live.clone();
    let mut round = live.clone();
    round.updated_at = Some(400.0);
    round.stale_updated_at = Some(300.0);
    round.enabled = false;
    round.configure_slice(&CloudSlice {
        constructed_format: Some("wild".into()),
        arena_time_slice: Some("past-3".into()),
        ..slices::default_cloud_slice()
    });
    live.absorb_round(round, true);
    assert_eq!(live.updated_at, Some(500.0), "旧副本不得让 updated_at 倒退");
    assert_eq!(live.stale_updated_at, Some(300.0));
    assert!(!live.enabled);
    assert_eq!(live.constructed_format(), "wild");
    assert_eq!(live.arena_time(), "past-3");
    partial.updated_at = Some(900.0);
    partial.stale_updated_at = Some(200.0);
    live.absorb_round(partial, false);
    assert_eq!(live.updated_at, Some(900.0));
    assert_eq!(live.stale_updated_at, Some(300.0));
    assert!(!live.enabled, "晚到分表不得重新打开云统计");
    assert_eq!(
        live.constructed_format(),
        "wild",
        "晚到分表不得回滚构筑环境"
    );
    assert_eq!(live.arena_time(), "past-3", "晚到分表不得回滚竞技场时间窗");
}

#[test]
fn disabled_service_returns_none_everywhere() {
    let dir = tmp_dir("disabled");
    let mut svc = CloudStatsService::new(&dir, CloudStatsOptions::default());
    let stub = StubHttpClient::new();
    assert!(svc.bg_hero_stats(&stub).is_none());
    assert!(svc.arena_discover_pool(&stub).is_none());
    assert!(svc.assemble_card_pools(&stub, "constructed").is_none());
    assert!(svc.arena_class_stats(&stub, "arena").is_none());
    assert!(svc.constructed_archetypes(&stub).is_none());
    assert!(svc.load_arena_meta_patch(&stub).is_none());
    assert!(svc
        .get_constructed_card_stats_with_archetype(&stub, &[], None, None, None, None)
        .stats
        .is_none());
    assert_eq!(stub.call_count(""), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fetch_writes_envelope_in_ts_shape() {
    let dir = tmp_dir("envelope");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let url = svc.endpoint_url(
        EndpointField::BgHeroOverviewPath,
        &[("mmr", "mmr-100"), ("time", "last-patch")],
    );
    stub.route_json(&url, &bg_payload());
    let stats = svc.bg_hero_stats(&stub).expect("stats");
    assert_eq!(stats.len(), 1);
    let text = std::fs::read_to_string(dir.join("bg-hero-stats-mmr-100-last-patch.json"))
        .expect("cache file");
    assert!(text.starts_with(r#"{"fetchedAt":"#), "{text}");
    let env: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(
        env["data"]["heroStats"][0]["heroCardId"],
        json!("BG_HERO_A")
    );
    assert_eq!(svc.updated_at, Some(NOW));
    assert!(!svc.cloud_degraded());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fresh_cache_short_circuits_network() {
    let dir = tmp_dir("fresh");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let url = svc.endpoint_url(
        EndpointField::BgHeroOverviewPath,
        &[("mmr", "mmr-100"), ("time", "last-patch")],
    );
    stub.route_json(&url, &bg_payload());
    svc.bg_hero_stats(&stub).expect("first");
    advance(&mut svc, 60_000.0);
    svc.bg_hero_stats(&stub).expect("second");
    assert_eq!(stub.call_count(&url), 1, "TTL 内必须命中缓存");
}

#[test]
fn expired_cache_falls_back_when_network_fails() {
    let dir = tmp_dir("stale");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let url = svc.endpoint_url(
        EndpointField::BgHeroOverviewPath,
        &[("mmr", "mmr-100"), ("time", "last-patch")],
    );
    stub.route_json(&url, &bg_payload());
    svc.bg_hero_stats(&stub).expect("first");
    // TTL 过期 + 端点 503
    advance(&mut svc, CLOUD_CACHE_TTL_MS as f64 + 1.0);
    stub.route_status(&url, 503);
    let stats = svc.bg_hero_stats(&stub).expect("stale fallback");
    assert_eq!(stats.len(), 1);
    assert_eq!(svc.updated_at, Some(NOW), "stale 回落不得倒退 updatedAt");
    assert_eq!(svc.stale_updated_at, Some(NOW));
    assert!(svc.cloud_degraded());
    let status = svc
        .endpoint_statuses()
        .get("bg-hero-stats-mmr-100-last-patch")
        .cloned()
        .expect("status");
    assert_eq!(
        status.last_error.as_ref().map(|e| e.reason),
        Some(CloudEndpointFailReason::Http)
    );
    assert_eq!(
        status.last_error.and_then(|e| e.detail).as_deref(),
        Some("HTTP 503")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_payload_is_not_written_to_disk() {
    let dir = tmp_dir("invalid");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let url = svc.endpoint_url(
        EndpointField::BgHeroOverviewPath,
        &[("mmr", "mmr-100"), ("time", "last-patch")],
    );
    stub.route_json(&url, &json!({ "heroStats": [] }));
    assert!(svc.bg_hero_stats(&stub).is_none());
    assert!(
        !dir.join("bg-hero-stats-mmr-100-last-patch.json").exists(),
        "校验不过不得写盘"
    );
    let status = svc
        .endpoint_statuses()
        .get("bg-hero-stats-mmr-100-last-patch")
        .cloned()
        .expect("status");
    assert_eq!(
        status.last_error.map(|e| e.reason),
        Some(CloudEndpointFailReason::InvalidPayload)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arena_legendary_reference_uses_only_fresh_same_mode_last_patch_offers() {
    let dir = tmp_dir("arena-bucket-offers");
    let mut svc = service(&dir, fixed(NOW));
    svc.endpoints.arena_legendary_buckets_path =
        "arena/stats/legendary-buckets/{mode}/{time}.gz.json?v=1".into();
    let stub = StubHttpClient::new();
    let raw = json!({"buckets":[{"legendaryCardId":"L","packageCardIds":["X","Y"],"playerClass":"MAGE","offered":40}]});
    let rows = parse::parse_arena_legendary_buckets(&raw);
    for (mode, id) in [("arena", "X"), ("arena-underground", "Y")] {
        let url = svc.endpoint_url(
            EndpointField::ArenaLegendaryBucketsPath,
            &[("mode", mode), ("time", "last-patch")],
        );
        stub.route_json(url, &raw);
        let draft = svc.endpoint_url(
            EndpointField::ArenaDraftPath,
            &[
                ("mode", mode),
                ("time", "last-patch"),
                ("context", "global"),
            ],
        );
        stub.route_json(
            append_query_if_bare(&draft, "v=6"),
            &json!({
                "dataPoints":100000,"stats":[{"cardId":id,"statsByWins":{"0":{"offered":100000}}}]
            }),
        );
    }
    for (mode, id) in [("arena", "X"), ("underground", "Y")] {
        assert_eq!(
            svc.arena_legendary_buckets(&stub, mode),
            Some(hm_core::tracker::ArenaBucketReference::new(
                rows.clone(),
                &[id.into()]
            ))
        );
    }
    advance(&mut svc, CLOUD_CACHE_TTL_MS as f64 + 1.0);
    assert_eq!(
        svc.arena_legendary_buckets(&StubHttpClient::new(), "arena"),
        Some(hm_core::tracker::ArenaBucketReference::new(rows, &[]))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// draft 的 `statsByWins` 漂移（没有解析器读的 "0" 档）时——旧校验放行：好缓存被覆盖、
/// 端点记健康、选取率整列消失。现在拒收：旧缓存原样保留并回落、端点记降级（状态页报数据源异常）。
#[test]
fn drifted_arena_draft_payload_keeps_the_good_cache() {
    let dir = tmp_dir("arena-draft-drift");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let time = svc.arena_time();
    let vars = [
        ("mode", "arena"),
        ("time", time.as_str()),
        ("context", "global"),
    ];
    let match_url = append_query_if_bare(
        &svc.endpoint_url(EndpointField::ArenaCardsPath, &vars),
        "v=6",
    );
    let draft_url = append_query_if_bare(
        &svc.endpoint_url(EndpointField::ArenaDraftPath, &vars),
        "v=6",
    );
    stub.route_json(
        &match_url,
        &json!({ "stats": [
            { "cardId": "X", "stats": { "drawn": 10, "drawnThenWin": 5 } }
        ] }),
    );
    stub.route_json(
        &draft_url,
        &json!({ "stats": [
            { "cardId": "X", "statsByWins": { "0": { "offered": 10, "picked": 2 } } }
        ] }),
    );
    let first = svc
        .arena_card_stats(&stub, "arena", "global")
        .expect("first");
    assert_eq!(first["X"].offered_n, Some(10.0));
    let draft_name = format!("arena-draft-arena-{time}-global");
    let cache_file = dir.join(format!("{draft_name}.json"));
    let good = std::fs::read_to_string(&cache_file).expect("首轮写好缓存");

    advance(&mut svc, CLOUD_CACHE_TTL_MS as f64 + 1.0);
    stub.route_json(
        &draft_url,
        &json!({ "stats": [
            { "cardId": "X", "statsByWins": { "1": { "offered": 10, "picked": 2 } } }
        ] }),
    );
    let second = svc
        .arena_card_stats(&stub, "arena", "global")
        .expect("second");
    assert_eq!(
        second["X"].offered_n,
        Some(10.0),
        "回落旧缓存，选取率不消失"
    );
    assert_eq!(
        std::fs::read_to_string(&cache_file).expect("缓存"),
        good,
        "好缓存不被漂移载荷覆盖"
    );
    assert!(svc.cloud_degraded(), "端点记降级");
    let status = svc
        .endpoint_statuses()
        .get(&draft_name)
        .cloned()
        .expect("status");
    assert_eq!(
        status.last_error.map(|e| e.reason),
        Some(CloudEndpointFailReason::InvalidPayload)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn future_fetched_at_within_week_counts_as_expired() {
    // 时钟回拨后未来 ≤7 天的 fetchedAt 不能被夹成 now 当新鲜数据
    let dir = tmp_dir("skew-near");
    let mut svc = service(&dir, fixed(NOW));
    let future = NOW + 3.0 * 24.0 * 60.0 * 60.0 * 1000.0;
    std::fs::write(
        dir.join("arena-discover-latest.json"),
        json!({ "fetchedAt": future, "data": { "cards": [{ "cardId": "A" }] } }).to_string(),
    )
    .expect("write");
    let stub = StubHttpClient::new();
    assert_eq!(
        svc.arena_discover_pool(&stub)
            .map(|samples| samples.card_ids)
            .as_deref(),
        Some(["A".to_string()].as_slice()),
        "网络失败时仍可作陈旧数据回落"
    );
    assert_eq!(
        stub.call_count(&svc.endpoint_url(EndpointField::ArenaDiscoverPath, &[])),
        1,
        "未来时间戳必须判过期、触发重拉"
    );
    assert_eq!(svc.updated_at, None, "不得显示「刚更新」");
    assert_eq!(svc.stale_updated_at, Some(future));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clock_skew_beyond_a_week_invalidates_cache() {
    let dir = tmp_dir("skew");
    let mut svc = service(&dir, fixed(NOW));
    std::fs::write(
        dir.join("arena-discover-latest.json"),
        json!({ "fetchedAt": NOW + CLOCK_SKEW_MAX_MS + 1.0, "data": { "cards": [{ "cardId": "A" }] } })
            .to_string(),
    )
    .expect("write");
    let stub = StubHttpClient::new();
    assert!(
        svc.arena_discover_pool(&stub).is_none(),
        "远未来时间戳视为损坏"
    );
    // 未来但 ≤7 天：保留原值、判过期；离线时仍作陈旧数据回落
    std::fs::write(
        dir.join("arena-discover-latest.json"),
        json!({ "fetchedAt": NOW + 1000.0, "data": { "cards": [{ "cardId": "A" }] } }).to_string(),
    )
    .expect("write");
    assert_eq!(
        svc.arena_discover_pool(&stub)
            .map(|samples| samples.card_ids)
            .as_deref(),
        Some(["A".to_string()].as_slice())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oldest_cache_age_reads_head_only() {
    let dir = tmp_dir("age");
    let svc = service(&dir, fixed(NOW));
    assert!(svc.oldest_cache_age_ms().is_none());
    std::fs::write(
        dir.join("arena-discover-latest.json"),
        format!(r#"{{"fetchedAt":{},"data":{{}}}}"#, NOW - 3600.0),
    )
    .expect("write");
    std::fs::write(
        dir.join("arena-meta-patch.json"),
        format!(r#"{{"fetchedAt":{},"data":{{}}}}"#, NOW - 100.0),
    )
    .expect("write");
    assert_eq!(svc.oldest_cache_age_ms(), Some(3600.0), "取最老的那份");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prune_removes_only_old_json_files() {
    let dir = tmp_dir("prune");
    let svc = service(&dir, fixed(NOW));
    std::fs::write(dir.join("old.json"), "{}").expect("write");
    std::fs::write(dir.join("keep.txt"), "{}").expect("write");
    // mtime 用真实墙钟；给一个「未来」的 now 让所有文件都过期
    let far_future = crate::clock::system_now_ms() as f64 + CLOUD_CACHE_PRUNE_AGE_MS + 10_000.0;
    let removed = svc.prune_cache(CLOUD_CACHE_PRUNE_AGE_MS, far_future);
    assert_eq!(removed, vec!["old.json".to_string()]);
    assert!(dir.join("keep.txt").exists());
    // 年龄未到不删
    std::fs::write(dir.join("new.json"), "{}").expect("write");
    assert!(svc
        .prune_cache(
            CLOUD_CACHE_PRUNE_AGE_MS,
            crate::clock::system_now_ms() as f64
        )
        .is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

fn trinket_payload() -> Value {
    json!({ "trinketStats": [
        { "trinketCardId": "BG30_MagicItem_426", "dataPoints": 900, "pickRate": 0.4,
          "averagePlacement": 3.7,
          "averagePlacementAtMmr": [{ "mmr": 50, "dataPoints": 400, "placement": 3.9 }],
          "pickRateAtMmr": [{ "mmr": 50, "dataPoints": 400, "pickRate": 0.3 }] }
    ] })
}

/// 饰品统计走时间窗 URL + 12 h 缓存；关掉云统计不出网。
#[test]
fn trinket_stats_fetch_cache_and_disable() {
    let dir = tmp_dir("trinket");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let url = svc.endpoint_url(EndpointField::BgTrinketStatsPath, &[("time", "last-patch")]);
    assert_eq!(
        url,
        "https://static.zerotoheroes.com/api/bgs/trinket-stats/last-patch/overview-from-hourly.gz.json"
    );
    stub.route_json(&url, &trinket_payload());
    let stats = svc.bg_trinket_stats(&stub).expect("stats");
    assert_eq!(stats["BG30_MagicItem_426"].avg_place, 3.7);
    assert_eq!(stats["BG30_MagicItem_426"].pick_rate, Some(0.4));
    assert!(
        dir.join("bg-trinket-stats-last-patch.json").exists(),
        "落缓存"
    );
    let status = svc
        .endpoint_statuses()
        .get("bg-trinket-stats-last-patch")
        .cloned()
        .expect("status");
    assert!(!status.degraded);
    advance(&mut svc, 60_000.0);
    svc.bg_trinket_stats(&stub).expect("second");
    assert_eq!(stub.call_count(&url), 1, "TTL 内命中缓存");
    assert!(svc
        .current_slice_cache_keys()
        .contains(&"bg-trinket-stats-last-patch".to_string()));

    let mut off = service(&tmp_dir("trinket-off"), fixed(NOW));
    off.enabled = false;
    let before = stub.call_count(&url);
    assert!(off.bg_trinket_stats(&stub).is_none());
    assert_eq!(stub.call_count(&url), before, "云统计关闭时不请求");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn assemble_pools_fetch_cache_and_reject_noise() {
    let dir = tmp_dir("assemble");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let url = crate::cards::assemble_pools::POOL_FILES[0].1;
    stub.route_json(
        url,
        &json!({
            "countedThrough": "2026-11-07 00:50:30",
            "cards": { "BE_004": { "bases": { "X": 1 }, "donors": {} } }
        }),
    );
    let json = svc.assemble_card_pools(&stub, "constructed").expect("json");
    assert_eq!(json["cards"]["BE_004"]["bases"]["X"], 1);
    assert!(dir.join("assemble-card-pools-constructed.json").exists());
    advance(&mut svc, 60_000.0);
    svc.assemble_card_pools(&stub, "constructed")
        .expect("cached");
    assert_eq!(stub.call_count(url), 1, "TTL 内命中缓存");
    assert!(svc.assemble_card_pools(&stub, "nope").is_none());
    let keys = svc.current_slice_cache_keys();
    assert!(
        keys[10].starts_with("constructed-cards-agg-"),
        "下标 10 仍是构筑聚合键：{}",
        keys[10]
    );
    assert_eq!(
        &keys[12..16],
        &[
            "assemble-card-pools-constructed".to_string(),
            "assemble-card-pools-arena".to_string(),
            "assemble-card-pools-brawl".to_string(),
            "assemble-card-pools-all".to_string(),
        ]
    );
    assert_eq!(
        &keys[16..],
        &[
            "arena-legendary-buckets-arena-last-patch".to_string(),
            "arena-legendary-buckets-arena-underground-last-patch".to_string(),
        ]
    );

    let bad_dir = tmp_dir("assemble-bad");
    let mut bad = service(&bad_dir, fixed(NOW));
    stub.route_json(url, &json!({"cards": {"AV_COIN1": {}}}));
    assert!(bad.assemble_card_pools(&stub, "constructed").is_none());
    assert!(!bad_dir
        .join("assemble-card-pools-constructed.json")
        .exists());
    assert!(bad.cloud_degraded());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&bad_dir);
}

#[test]
fn assemble_pools_reject_bad_bodies_and_cutoffs_before_replacing_disk_cache() {
    let dir = tempfile::tempdir().expect("临时缓存目录");
    let mut svc = service(dir.path(), fixed(NOW));
    let stub = StubHttpClient::new();
    let url = crate::cards::assemble_pools::POOL_FILES[0].1;
    let name = "assemble-card-pools-constructed";
    let through = "2026-11-09 03:00:00";
    let old = json!({
        "countedThrough": "2026-11-07 00:50:30",
        "cards": {"BE_004": {"bases": {"OLD": 1}}}
    });
    stub.route_json(url, &old);
    assert_eq!(
        svc.assemble_card_pools(&stub, "constructed"),
        Some(old.clone())
    );
    let cache = dir.path().join(format!("{name}.json"));
    let old_bytes = std::fs::read(&cache).expect("旧磁盘缓存");
    advance(&mut svc, CLOUD_CACHE_TTL_MS as f64 + 1.0);
    for bad in [
        json!({"countedThrough": through, "cards": {"BE_004": {"byClass": {"NOTACLASS": {"bases": {"NOISE": 1}}}}}}),
        json!({"countedThrough": through, "cards": {"BE_004": null}}),
        json!({"countedThrough": through, "cards": {"BE_004": {"bases": [], "donors": []}}}),
        json!({"cards": {"BE_004": {"bases": {"MISSING_TIME": 1}}}}),
        json!({"countedThrough": "2026-11-09T03:00:00Z", "cards": {"BE_004": {"bases": {"BAD_TIME": 1}}}}),
    ] {
        stub.route_json(url, &bad);
        assert_eq!(
            svc.assemble_card_pools(&stub, "constructed"),
            Some(old.clone()),
            "{bad}"
        );
        assert_eq!(std::fs::read(&cache).expect("旧缓存原样"), old_bytes);
        assert!(svc.cloud_degraded());
    }
    let corrected = json!({
        "countedThrough": through,
        "cards": {"BE_004": {"byClass": {"MAGE": {"donors": {"ZERO": 0}}}}, "NOISE": null}
    });
    stub.route_json(url, &corrected);
    assert_eq!(
        svc.assemble_card_pools(&stub, "constructed"),
        Some(corrected.clone())
    );
    assert_eq!(svc.read_envelope(name).expect("新缓存").data, corrected);
    assert!(!svc.cloud_degraded());
}

#[test]
fn slice_change_clears_endpoint_status_and_keys() {
    let dir = tmp_dir("slice");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    svc.bg_hero_stats(&stub);
    assert!(!svc.endpoint_statuses().is_empty());
    let mut next = slices::default_cloud_slice();
    next.arena_time_slice = Some("past-3".into());
    next.constructed_format = Some("wild".into());
    let applied = svc.configure_slice(&next);
    assert_eq!(applied.arena_time_slice.as_deref(), Some("past-3"));
    assert!(svc.endpoint_statuses().is_empty(), "切片变了旧状态必须清空");
    let keys = svc.current_slice_cache_keys();
    assert!(
        keys.contains(&"arena-cards-arena-past-3-global".to_string()),
        "{keys:?}"
    );
    assert!(
        keys.contains(&"constructed-archetypes-wild-legend-diamond-last-patch".to_string()),
        "{keys:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_global_context_needs_placeholder() {
    let dir = tmp_dir("ctx");
    let mut opts = CloudStatsOptions {
        enabled: true,
        clock: fixed(NOW),
        ..CloudStatsOptions::default()
    };
    opts.endpoints.arena_cards_path = "arena/{mode}/{time}/global.gz.json".into();
    let mut svc = CloudStatsService::new(&dir, opts);
    let stub = StubHttpClient::new();
    assert!(
        svc.arena_card_stats(&stub, "arena", "mage").is_none(),
        "路径无 {{context}} 时不得把全职业表冒充职业表"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn meta_patch_uses_shared_cache_key() {
    let dir = tmp_dir("patch");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    stub.route_json(
        PATCHES_CONFIG_URL,
        &json!({
            "currentArenaMetaPatch": 1,
            "currentConstructedMetaPatch": 2,
            "patches": [
                { "number": 1, "date": "2026-09-01" },
                { "number": 2, "date": "2026-08-01", "version": "36.6" }
            ]
        }),
    );
    let arena = svc.load_arena_meta_patch(&stub).expect("arena");
    assert_eq!(arena.number, 1);
    let constructed = svc.load_constructed_meta_patch(&stub).expect("constructed");
    assert_eq!(constructed.version.as_deref(), Some("36.6"));
    assert_eq!(
        stub.call_count(PATCHES_CONFIG_URL),
        1,
        "两个字段共用一份缓存"
    );
    assert!(dir.join("arena-meta-patch.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// patches.json 与其他端点同口径记健康 / 降级——拉不到时降级提示要亮，恢复后转健康，
/// 过期缓存回落时照样记失败原因。
#[test]
fn meta_patch_failures_mark_the_endpoint_degraded() {
    let dir = tmp_dir("patch-degraded");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    stub.route_status(PATCHES_CONFIG_URL, 503);
    assert!(svc.load_arena_meta_patch(&stub).is_none());
    assert!(svc.cloud_degraded(), "没有缓存可回落也要记降级");

    stub.route_json(
        PATCHES_CONFIG_URL,
        &json!({
            "currentArenaMetaPatch": 1,
            "currentConstructedMetaPatch": 2,
            "patches": [
                { "number": 1, "date": "2026-09-01" },
                { "number": 2, "date": "2026-08-01", "version": "36.6" }
            ]
        }),
    );
    assert_eq!(svc.load_arena_meta_patch(&stub).map(|p| p.number), Some(1));
    assert!(!svc.cloud_degraded(), "恢复后转健康");

    advance(&mut svc, CLOUD_CACHE_TTL_MS as f64 + 1.0);
    stub.route_status(PATCHES_CONFIG_URL, 503);
    let constructed = svc
        .load_constructed_meta_patch(&stub)
        .expect("过期缓存回落");
    assert_eq!(constructed.version.as_deref(), Some("36.6"));
    assert!(svc.cloud_degraded());
    let error = svc.endpoint_statuses()["arena-meta-patch"]
        .last_error
        .clone()
        .map(|e| (e.reason, e.detail));
    assert_eq!(
        error,
        Some((CloudEndpointFailReason::Http, Some("HTTP 503".to_string())))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn constructed_aggregate_decodes_only_the_stats_envelope() {
    let current = json!({
        "stats": { "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } },
        "sourceUpdatedAt": 1234.0
    });
    let (stats, ts) = decode_constructed_aggregate(&current);
    assert_eq!(stats.expect("stats").len(), 1);
    assert_eq!(ts, Some(1234.0));
    let (none, _) = decode_constructed_aggregate(&json!({ "stats": {} }));
    assert!(none.is_none());
    // 正文直接是卡牌表（没有 stats 外壳）：不认，当作没有旧聚合
    let bare = json!({ "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } });
    assert_eq!(decode_constructed_aggregate(&bare), (None, None));
}

/// 聚合缓存的正文直接是卡牌表时按「无旧聚合」处理：缓存再新也不拿它直接返回，照常出网取概览；
/// 网络也取不到时没有数据可回落，不把这份正文当成合法聚合用。
#[test]
fn bare_card_map_aggregate_is_ignored_and_refetched() {
    let dir = tmp_dir("constructed-bare-agg");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    std::fs::write(
        dir.join("constructed-cards-agg-legend-diamond-last-patch.json"),
        json!({
            "fetchedAt": NOW,
            "data": { "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } }
        })
        .to_string(),
    )
    .expect("write");
    let out = svc.get_constructed_card_stats_with_archetype(&stub, &[], None, None, None, None);
    assert!(out.stats.is_none(), "这份正文不得被当成聚合返回");
    assert!(out.selection.is_none());
    assert!(
        stub.call_count(&svc.constructed_overview_url()) > 0,
        "没有可用的旧聚合要出网"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preferred_archetype_needs_clear_lead() {
    let detail = |id: i64, cards: &[&str]| ConstructedArchetypeDetail {
        id,
        name: format!("a{id}"),
        rows: cards
            .iter()
            .map(|c| ConstructedCardDataRow {
                card_id: Some((*c).to_string()),
                ..ConstructedCardDataRow::default()
            })
            .collect(),
        raw: Value::Null,
        fresh: true,
        fetched_at: NOW,
        source_updated_at: None,
    };
    let preferred: IndexSet<String> = ["A", "B", "C", "D", "E", "F"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let clear = [
        detail(1, &["A", "B", "C", "D", "E"]),
        detail(2, &["A", "X", "Y"]),
    ];
    let hit = pick_preferred_constructed_archetype(&clear, &preferred).expect("hit");
    assert_eq!(hit.0.id, 1);
    assert_eq!(hit.1, 5);
    // 领先不足 2 → 回落聚合
    let tie = [
        detail(1, &["A", "B", "C", "D", "E"]),
        detail(2, &["A", "B", "C", "D"]),
    ];
    assert!(pick_preferred_constructed_archetype(&tie, &preferred).is_none());
    // 命中不足 max(5, 半数)
    let thin = [detail(1, &["A", "B"])];
    assert!(pick_preferred_constructed_archetype(&thin, &preferred).is_none());
}

#[test]
fn constructed_flow_writes_aggregate_and_picks_archetype() {
    let dir = tmp_dir("constructed");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    let overview_url = svc.constructed_overview_url();
    // 单一原型，概览一个就够（hot=1，覆盖率 1.0）
    stub.route_json(
        &overview_url,
        &json!({ "archetypeStats": [
            { "id": 7, "name": "pure-paladin", "winrate": 0.55, "totalGames": 1200 }
        ] }),
    );
    let detail_url = svc.endpoint_url(
        EndpointField::ConstructedArchetypePath,
        &[
            ("format", "standard"),
            ("rank", "legend-diamond"),
            ("time", "last-patch"),
            ("id", "7"),
        ],
    );
    let rows: Vec<Value> = ["A", "B", "C", "D", "E", "F"]
        .iter()
        .map(|c| {
            json!({ "cardId": c, "drawn": 300, "drawnThenWin": 150,
                    "drawnBeforeMulligan": 120, "keptInMulligan": 60,
                    "inHandAfterMulligan": 90, "inHandAfterMulliganThenWin": 45 })
        })
        .collect();
    stub.route_json(
        &detail_url,
        &json!({ "lastUpdated": 1_700_000_000, "cardsData": rows }),
    );
    let deck: Vec<String> = ["A", "B", "C", "D", "E", "F"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let out = svc.get_constructed_card_stats_with_archetype(&stub, &deck, None, None, None, None);
    let stats = out.stats.expect("stats");
    assert_eq!(stats.len(), 6);
    assert_eq!(stats["A"].wr, Some(50.0));
    assert_eq!(stats["A"].mull_keep, Some(50.0));
    match out.selection.expect("selection") {
        ConstructedSelection::Archetype {
            archetype_id,
            matched_cards,
            ..
        } => {
            assert_eq!(archetype_id, 7);
            assert_eq!(matched_cards, 6);
        }
        other => panic!("应命中单一原型：{other:?}"),
    }
    assert_eq!(out.constructed_source_updated_at, Some(1_700_000_000_000.0));

    // 无卡组偏好 → 聚合并落盘
    let agg = svc.get_constructed_card_stats_with_archetype(&stub, &[], None, None, None, None);
    assert_eq!(agg.selection, Some(ConstructedSelection::Aggregate));
    assert!(dir
        .join("constructed-cards-agg-legend-diamond-last-patch.json")
        .exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cached_public_deck_selects_its_archetype_without_overview() {
    let dir = tempfile::tempdir().expect("cache directory");
    let mut svc = service(dir.path(), fixed(NOW));
    let stub = StubHttpClient::new();
    let code = "AAECAa0GAewHAoYIicMCAA==";
    let fingerprint = hm_core::deckstring::deck_list_fingerprint(Some(code)).unwrap();
    svc.write_cache(
        "constructed-decks-legend-diamond-last-patch",
        &json!({
            "deckStats": [{"format": "standard", "decklist": code, "archetypeId": 7,
                "archetypeName": "observed-priest", "playerClass": "priest", "totalGames": 1200}]
        }),
        NOW,
    );
    let detail = svc.endpoint_url(
        EndpointField::ConstructedArchetypePath,
        &[
            ("format", "standard"),
            ("rank", "legend-diamond"),
            ("time", "last-patch"),
            ("id", "7"),
        ],
    );
    stub.route_json(
        &detail,
        &json!({"id": 7, "format": "standard", "cardsData": [
            {"cardId": "A", "drawnBeforeMulligan": 250, "keptInMulligan": 150}
        ]}),
    );
    let out = svc.get_constructed_card_stats_with_archetype(
        &stub,
        &["A".into()],
        None,
        Some("PRIEST"),
        Some(&fingerprint),
        None,
    );
    assert!(matches!(
        out.selection,
        Some(ConstructedSelection::Archetype {
            archetype_id: 7,
            matched_cards: 1,
            ..
        })
    ));
    assert_eq!(out.stats.unwrap()["A"].mull_keep, Some(60.0));
    assert_eq!(stub.call_count(&detail), 1);
    assert_eq!(stub.call_count(&svc.constructed_overview_url()), 0);
}

#[test]
fn complete_deck_mulligan_shows_verified_cold_archetype_observations() {
    use hm_contract::presentation::UiText;
    use hm_contract::types::{CardLiteVM, CloudConstructedVM, CoinPlay};
    use hm_core::overlay_stage::{mulligan_stage_vm, MulliganStageInput};

    let dir = tempfile::tempdir().unwrap();
    let mut svc = service(dir.path(), fixed(NOW));
    svc.configure_slice(&CloudSlice {
        constructed_format: Some("wild".into()),
        ..CloudSlice::default()
    });
    let stub = StubHttpClient::new();
    let public_archetype = json!({ "id": 42162, "name": "zee-shaman", "format": "wild",
        "heroCardClass": "shaman", "totalGames": 114, "totalWins": 57, "winrate": 0.5 });
    let mut overview: Vec<Value> = (1..=24)
        .map(|id| {
            json!({
                "id": id, "name": format!("hot-{id}"), "heroCardClass": "shaman", "format": "wild",
                "totalGames": 200 - id, "winrate": 0.5,
            })
        })
        .collect();
    overview.push(public_archetype.clone());
    let (_, plan) = parse::select_constructed_archetypes_default(&overview, Some("SHAMAN"));
    assert!(!plan.iter().any(|a| a.id == 42162));
    stub.route_json(
        svc.constructed_overview_url(),
        &json!({"archetypeStats": overview}),
    );
    let detail_url = svc.endpoint_url(
        EndpointField::ConstructedArchetypePath,
        &[
            ("format", "wild"),
            ("rank", "legend-diamond"),
            ("time", "last-patch"),
            ("id", "42162"),
        ],
    );
    let public_row = |id, offered, kept, in_hand, wins| {
        json!({
            "cardId": id, "drawnBeforeMulligan": offered, "keptInMulligan": kept,
            "inHandAfterMulligan": in_hand, "inHandAfterMulliganThenWin": wins,
        })
    };
    let mut detail = public_archetype;
    detail["cardsData"] = json!([
        public_row("DINO_411", 2, 1, 1, 0),
        public_row("JAIL_457", 23, 4, 9, 5),
        public_row("WC_042", 15, 15, 27, 15),
        public_row("GIL_531", 2, 1, 2, 1),
        public_row("CATA_722", 0, 0, 1, 0),
    ]);
    detail["matchupInfo"] = json!([{ "opponentClass": "hunter", "coinPlayInfo": [{
        "coinPlay": "coin", "totalGames": 2, "wins": 1,
        "cardsData": [public_row("WC_042", 1, 1, 1, 1)],
    }] }]);
    stub.route_json(&detail_url, &detail);
    let mut db = crate::archetypes::ArchetypeDb::new();
    db.load_from_values(&[
        serde_json::from_str(include_str!("../../../../data/archetypes.json")).unwrap(),
    ]);
    let cards: Vec<String> = [
        "DINO_411",
        "JAIL_457",
        "CORE_WC_042",
        "CORE_GIL_531",
        "JAIL_800",
        "CORE_UNG_809",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let mut excluded = cards.clone();
    excluded.push("BE_013".into());
    assert!(db.match_complete_deck("SHAMAN", &excluded).is_none());
    assert!(db.match_complete_deck("SHAMAN", &cards[..5]).is_none());
    let (arch, matched_cards) = db
        .match_complete_deck("SHAMAN", &cards)
        .expect("six confirmed core cards");
    let local = CompleteDeckArchetype {
        cloud_id: arch.cloud_id.expect("cloud id"),
        cloud_key: crate::archetypes::db::archetype_cloud_key(arch).expect("cloud key"),
        klass: arch.klass.clone(),
        matched_cards,
    };
    let slice = parse::constructed_mulligan_slice_from(Some("coin"), Some("HUNTER"));
    let result = svc.get_constructed_card_stats_with_archetype(
        &stub,
        &cards,
        Some(&slice),
        Some("SHAMAN"),
        Some("local-fingerprint"),
        Some(&local),
    );
    assert!(matches!(
        result.selection,
        Some(ConstructedSelection::Archetype {
            archetype_id: 42162,
            matched_cards: 4,
            ..
        })
    ));
    assert_eq!(stub.call_count(&detail_url), 1);
    assert_eq!(result.stats.as_ref().unwrap()["DINO_411"].mull_keep, None);
    let hand: Vec<CardLiteVM> = cards[..4]
        .iter()
        .enumerate()
        .map(|(i, id)| CardLiteVM {
            card_id: id.clone(),
            pos: Some(i as i64 + 1),
            ..Default::default()
        })
        .collect();
    let cloud = json!({ "constructed": CloudConstructedVM {
        format: "wild".into(), rank: "legend-diamond".into(), time: "last-patch".into(),
        archetype_id: Some(42162), archetype_name: Some("zee-shaman".into()), matched_cards: Some(6),
        opponent_class: Some("hunter".into()), coin_play: Some(CoinPlay::Coin),
        ..Default::default()
    }});
    let input = MulliganStageInput {
        hand: &hand,
        meta: &Value::Null,
        sources: &Value::Null,
        sample: false,
        cloud: Some(&cloud),
        has_local: false,
        personal: None,
        arena: None,
        constructed_observations: Some(&result.mulligan_observations),
        miss_key: None,
        data_source: hm_contract::types::MulliganDataSource::Both,
    };
    let overlay = mulligan_stage_vm(&input).unwrap();
    assert!(overlay.miss.is_none());
    let expected = [
        ("50%", "-50.00", 2),
        ("17.4%", "+5.56", 23),
        ("100%", "+5.56", 15),
        ("50%", "0.00", 2),
    ];
    for (card, (keep, impact, n)) in overlay.cards.iter().zip(expected) {
        assert!(card.tone.is_none());
        assert_eq!(card.keep_text, UiText::raw(keep));
        assert_eq!(
            card.wr_impact,
            Some(UiText::with_vars(
                "overlay.mullArenaImpactValue",
                [("value", UiText::raw(impact))]
            ))
        );
        assert_eq!(
            card.sample,
            Some(UiText::with_vars(
                "overlay.mullLowSample",
                [("n", UiText::raw(n.to_string()))]
            ))
        );
        let stats = &result.mulligan_observations[crate::cards::strip_set_prefix(&card.card_id)];
        assert_eq!(stats.baseline, Some((50.0, 114)));
        assert_eq!(stats.entry.mull_keep_sliced, Some(false));
    }
    let mixed = ["CATA_722", "DINO_412", "UNKNOWN"].map(|id| CardLiteVM {
        card_id: id.into(),
        ..Default::default()
    });
    let overlay = mulligan_stage_vm(&MulliganStageInput {
        hand: &mixed,
        ..input
    })
    .unwrap();
    assert!(
        overlay.miss.is_none(),
        "opening win rate is independently visible"
    );
    let opening = overlay
        .cards
        .iter()
        .find(|card| card.card_id == "CATA_722")
        .unwrap();
    assert_eq!(opening.keep_pct, None);
    assert_eq!(opening.keep_wr, Some(0.0));
    assert_eq!(opening.tone, None);
    assert_eq!(
        opening.wr_impact,
        Some(UiText::with_vars(
            "overlay.mullArenaImpactValue",
            [("value", UiText::raw("-50.00"))]
        ))
    );
}

#[test]
fn constructed_falls_back_to_stale_aggregate_when_overview_dies() {
    let dir = tmp_dir("constructed-fallback");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    std::fs::write(
        dir.join("constructed-cards-agg-legend-diamond-last-patch.json"),
        json!({
            "fetchedAt": NOW - CLOUD_CACHE_TTL_MS as f64 - 1.0,
            "data": { "stats": { "A": { "wr": 55.0, "wrN": 100, "wrReliable": true } },
                      "sourceUpdatedAt": 999.0 }
        })
        .to_string(),
    )
    .expect("write");
    let out =
        svc.get_constructed_card_stats_with_archetype(&stub, &["A".into()], None, None, None, None);
    assert_eq!(out.stats.expect("stats").len(), 1);
    assert_eq!(out.selection, Some(ConstructedSelection::Aggregate));
    assert_eq!(out.constructed_source_updated_at, Some(999.0));
    assert_eq!(
        svc.stale_updated_at,
        Some(NOW - CLOUD_CACHE_TTL_MS as f64 - 1.0)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 云统计关着，原型库刷新一个请求都不发。
#[test]
fn archetype_refresh_inputs_respect_the_cloud_switch() {
    let dir = tmp_dir("refresh-off");
    let mut svc = CloudStatsService::new(&dir, CloudStatsOptions::default());
    let stub = StubHttpClient::new();
    let overview = svc.constructed_overview_url();
    stub.route_json(&overview, &json!({ "archetypeStats": [] }));
    assert!(svc.archetype_refresh_inputs(&stub, 24).is_none());
    assert_eq!(stub.call_count(&overview), 0, "关着就不出网");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 概览取前 N、逐个拉明细；个别明细失败记进 failed，不拖垮整份。
#[test]
fn archetype_refresh_inputs_collect_top_and_details() {
    let dir = tmp_dir("refresh-on");
    let mut svc = service(&dir, fixed(NOW));
    let stub = StubHttpClient::new();
    stub.route_json(
        svc.constructed_overview_url(),
        &json!({ "archetypeStats": [
            { "id": 1, "name": "attack-druid", "totalGames": 1000, "winrate": 0.58 },
            { "id": 2, "name": "face-hunter", "totalGames": 800, "winrate": 0.51 },
            { "id": 3, "name": "tail", "totalGames": 10, "winrate": 0.4 }
        ] }),
    );
    let detail_url = |id: &str| {
        svc.endpoint_url(
            EndpointField::ConstructedArchetypePath,
            &[
                ("format", &svc.constructed_format()),
                ("rank", &svc.slice.constructed_rank),
                ("time", &svc.slice.constructed_time),
                ("id", id),
            ],
        )
    };
    let (url1, url3) = (detail_url("1"), detail_url("3"));
    stub.route_json(
        url1,
        &json!({ "cardsData": [
            { "cardId": "CATA_131", "inStartingDeck": 1800, "drawn": 900, "drawnThenWin": 500 }
        ] }),
    );
    let got = svc.archetype_refresh_inputs(&stub, 2).expect("有概览");
    assert_eq!(
        got.top.iter().map(|a| a.id).collect::<Vec<_>>(),
        vec![1, 2],
        "只取前 N"
    );
    assert_eq!(got.details.len(), 1);
    assert_eq!(got.details[0].0, 1);
    assert_eq!(got.details[0].1[0].card_id.as_deref(), Some("CATA_131"));
    assert_eq!(got.failed, vec![2], "明细 404 记失败");
    assert_eq!(got.format, "standard");
    assert_eq!(stub.call_count(&url3), 0, "top 之外的不拉");
}

/// 计划外修复：设置里选「近 7 天」时，构筑原型概览 / 明细按构筑端点的拼写 `past-7` 请求
/// （旧拼写 `past-seven` 对构筑端点回 403，整块构筑云统计拿不到，2026-09-23 实测）；
/// 缓存键仍沿用设置拼写（不动已有缓存文件名）。
#[test]
fn constructed_urls_use_endpoint_time_spelling() {
    let dir = tmp_dir("constructed-time");
    let mut svc = service(&dir, fixed(NOW));
    svc.configure_slice(&CloudSlice {
        constructed_time: "past-seven".to_string(),
        ..CloudSlice::default()
    });
    let url = svc.constructed_overview_url();
    assert!(url.contains("/legend-diamond/past-7/"), "{url}");
    assert!(!url.contains("past-seven"), "{url}");
    let stub = StubHttpClient::new();
    stub.route_json(
        &url,
        &json!({ "archetypeStats": [
            { "id": 7, "name": "pure-paladin", "winrate": 0.55, "totalGames": 1200 }
        ] }),
    );
    assert!(svc.constructed_archetypes(&stub).is_some());
    assert_eq!(stub.call_count(&url), 1);
    assert!(
        dir.join("constructed-archetypes-legend-diamond-past-seven.json")
            .is_file(),
        "缓存键沿用设置拼写"
    );
    // 原型明细同样换拼写
    let pick = parse::ConstructedArchetypePick {
        id: 7,
        name: None,
        total_games: None,
        hero_card_class: None,
    };
    let _ = svc.load_constructed_archetype_details(&stub, &[pick]);
    let detail_url = svc.endpoint_url(
        EndpointField::ConstructedArchetypePath,
        &[
            ("format", "standard"),
            ("rank", "legend-diamond"),
            ("time", "past-7"),
            ("id", "7"),
        ],
    );
    assert!(stub.call_count(&detail_url) >= 1, "明细按 past-7 请求");
    let _ = std::fs::remove_dir_all(&dir);
}
