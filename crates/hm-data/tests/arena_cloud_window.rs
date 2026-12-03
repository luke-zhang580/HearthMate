use hm_contract::types::ArenaMode;
use hm_data::clock::Clock;
use hm_data::cloud::runtime::{CloudConfig, CloudService, ARENA_CLASS_FETCH_COOLDOWN_MS};
use hm_data::cloud::service::{CloudStatsOptions, CloudStatsService};
use hm_data::cloud::slices::{default_cloud_slice, PATCHES_CONFIG_URL};
use hm_data::meta::MetaStatsDb;
use hm_data::net::http_client::{HttpClient, HttpError, HttpRequest, HttpResponse, StubHttpClient};
use serde_json::json;

const PATCH_DATE: &str = "2026-12-02T01:00:00Z";
const PATCH_MS: i64 = 1_796_173_200_000;
const LAST_PATCH_MS: i64 = PATCH_MS + 3 * 24 * 60 * 60 * 1_000;
const STATS_URL: &str = "https://static.zerotoheroes.com/api/arena/stats";

fn draft(http: &StubHttpClient, mode: &str, time: &str, offered: u32) {
    http.route_json(
        format!("{STATS_URL}/draft/{mode}/{time}/global.gz.json?v=6"),
        &json!({"stats": [{
            "cardId": "BE_183", "statsByWins": {"0": {"offered": offered, "picked": 4}}
        }]}),
    );
}

fn classes(http: &StubHttpClient, mode: &str, time: &str, games: u32) {
    http.route_json(
        format!("{STATS_URL}/classes/{mode}/{time}/overview.gz.json?v=4"),
        &json!({"stats": [{"playerClass": "MAGE", "totalGames": games, "totalsWins": 10}]}),
    );
}

fn rolling_window() -> (tempfile::TempDir, CloudService, StubHttpClient) {
    let dir = tempfile::tempdir().expect("create temporary Arena cloud cache");
    let cloud = CloudService::new(
        CloudConfig {
            enabled: true,
            slice: default_cloud_slice(),
            demo_mode: false,
        },
        CloudStatsService::new(
            dir.path(),
            CloudStatsOptions {
                clock: Clock::Fixed(PATCH_MS + 1_000),
                ..CloudStatsOptions::default()
            },
        ),
        MetaStatsDb::new(),
    );
    let http = StubHttpClient::new();
    http.route_json(
        PATCHES_CONFIG_URL,
        &json!({
            "currentArenaMetaPatch": 258741, "currentConstructedMetaPatch": 258741,
            "patches": [{"number": 258741, "date": PATCH_DATE, "version": "37.2"}]
        }),
    );
    for mode in ["arena", "arena-underground"] {
        draft(&http, mode, "past-3", 25);
        classes(&http, mode, "past-3", 60);
    }
    assert!(cloud.refresh(&http, PATCH_MS + 1_000).committed);
    let snapshot = cloud.snapshot();
    assert_eq!(snapshot.state.arena_patch_start_ms, Some(PATCH_MS));
    assert_eq!(snapshot.state.arena_class_time_slice, "past-3");
    assert!(snapshot.state.arena_cards.is_some());
    assert!(snapshot.state.arena_ug_cards.is_some());
    (dir, cloud, http)
}

#[test]
fn partial_refresh_drops_prior_window_but_keeps_same_window_cards() {
    let (dir, cloud, http) = rolling_window();
    draft(&http, "arena", "last-patch", 40);
    classes(&http, "arena", "last-patch", 75);
    assert!(cloud.refresh(&http, LAST_PATCH_MS).committed);
    let snapshot = cloud.snapshot();
    let state = &snapshot.state;
    assert_eq!(state.arena_class_time_slice, "last-patch");
    assert_eq!(
        state.arena_cards.as_ref().unwrap()["BE_183"].offered_n,
        Some(40.0)
    );
    assert_eq!(
        state.arena_class_normal.as_ref().unwrap()["mage"].games,
        75.0
    );
    assert!(state.arena_ug_cards.is_none());
    assert!(state.arena_class_ug.is_none());

    // With no usable response or on-disk fallback, keep already-published same-window data.
    std::fs::remove_file(dir.path().join("arena-draft-arena-last-patch-global.json")).unwrap();
    std::fs::remove_file(dir.path().join("arena-classes-arena-last-patch.json")).unwrap();
    assert!(
        cloud
            .refresh(&StubHttpClient::new(), LAST_PATCH_MS + 1_000)
            .committed
    );
    let snapshot = cloud.snapshot();
    assert_eq!(
        snapshot.state.arena_cards.as_ref().unwrap()["BE_183"].offered_n,
        Some(40.0)
    );
}

#[test]
fn class_fetch_preserves_prior_window_until_new_data_arrives() {
    let (_dir, cloud, http) = rolling_window();
    let before = cloud.snapshot().arena_revision;
    let fetch = cloud
        .claim_arena_class_fetch("mage", LAST_PATCH_MS)
        .unwrap();
    // Claiming alone must not wipe prior-window Arena stats before new data actually lands.
    let snapshot = cloud.snapshot();
    assert_eq!(snapshot.arena_revision, before);
    assert_eq!(snapshot.state.arena_class_time_slice, "past-3");
    assert!(snapshot.state.arena_cards.is_some());
    assert!(snapshot.state.arena_ug_cards.is_some());

    // Offline RetryAll round across window boundary also preserves prior-window Arena stats.
    let retry_round = cloud.refresh(&StubHttpClient::new(), LAST_PATCH_MS + 500);
    assert!(!retry_round.committed || cloud.snapshot().state.arena_cards.is_some());
    assert_eq!(cloud.snapshot().state.arena_class_time_slice, "past-3");

    // Once new-window data actually arrives, the window advances and stale tables clear.
    classes(&http, "arena-underground", "last-patch", 95);
    assert!(cloud.refresh(&http, LAST_PATCH_MS + 1_000).committed);
    let snapshot = cloud.snapshot();
    assert_eq!(snapshot.state.arena_class_time_slice, "last-patch");
    assert_eq!(
        snapshot.state.arena_class_ug.as_ref().unwrap()["mage"].games,
        95.0
    );
    assert!(snapshot.state.arena_class_normal.is_none());
    assert!(!cloud.refresh_arena_class(fetch, &StubHttpClient::new(), LAST_PATCH_MS + 1_000));
}

#[test]
fn class_failures_cool_down_before_and_after_the_new_window_is_published() {
    let (_dir, cloud, http) = rolling_window();
    let normal = cloud
        .claim_arena_class_fetch_for_mode("mage", Some(ArenaMode::Normal), LAST_PATCH_MS)
        .unwrap();
    let underground = cloud
        .claim_arena_class_fetch_for_mode("mage", Some(ArenaMode::Underground), LAST_PATCH_MS)
        .unwrap();
    assert!(!cloud.finish_arena_class_fetch(underground, (None, None), LAST_PATCH_MS));
    assert_eq!(cloud.snapshot().state.arena_class_time_slice, "past-3");
    assert!(cloud
        .claim_arena_class_fetch("mage", LAST_PATCH_MS + 1)
        .is_none());

    http.route_json(
        format!("{STATS_URL}/draft/arena/last-patch/mage.gz.json?v=6"),
        &json!({"stats": [{
            "cardId": "BE_183", "statsByWins": {"0": {"offered": 51, "picked": 4}}
        }]}),
    );
    assert!(cloud.refresh_arena_class(normal, &http, LAST_PATCH_MS + 2));
    assert_eq!(cloud.snapshot().state.arena_class_time_slice, "last-patch");
    assert!(cloud
        .claim_arena_class_fetch("mage", LAST_PATCH_MS + 3)
        .is_none());

    let retry = cloud
        .claim_arena_class_fetch("mage", LAST_PATCH_MS + ARENA_CLASS_FETCH_COOLDOWN_MS)
        .unwrap();
    assert_eq!(retry.requested(), (false, true));
}

#[test]
fn dropped_claims_release_guide_and_class_fetch_slots() {
    let (_dir, cloud, _http) = rolling_window();
    let guide_job = cloud.claim_arena_guides(LAST_PATCH_MS).expect("first guide claim");
    assert!(cloud.claim_arena_guides(LAST_PATCH_MS).is_none());
    drop(guide_job);
    assert!(
        cloud.claim_arena_guides(LAST_PATCH_MS).is_some(),
        "dropping ArenaGuideFetch must restore arena_guides_due"
    );

    let class_job = cloud
        .claim_arena_class_fetch("mage", LAST_PATCH_MS)
        .expect("first class claim");
    assert!(cloud.claim_arena_class_fetch("mage", LAST_PATCH_MS).is_none());
    drop(class_job);
    assert!(
        cloud.claim_arena_class_fetch("mage", LAST_PATCH_MS).is_some(),
        "dropping ArenaClassFetch must release in-flight request slot"
    );
}

#[test]
fn older_round_cannot_replace_newer_class_window() {
    #[derive(Debug)]
    struct ClassRefreshDuringDownload<'a> {
        cloud: &'a CloudService,
        http: &'a StubHttpClient,
    }

    impl HttpClient for ClassRefreshDuringDownload<'_> {
        fn fetch_response_limited_with_progress(
            &self,
            request: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            if request
                .url
                .ends_with("/cards/arena/past-3/global.gz.json?v=6")
            {
                let fetch = self
                    .cloud
                    .claim_arena_class_fetch("mage", LAST_PATCH_MS)
                    .unwrap();
                assert!(self
                    .cloud
                    .refresh_arena_class(fetch, self.http, LAST_PATCH_MS));
            }
            self.http
                .fetch_response_limited_with_progress(request, progress)
        }
    }

    let (_dir, cloud, http) = rolling_window();
    http.route_json(
        format!("{STATS_URL}/draft/arena/last-patch/mage.gz.json?v=6"),
        &json!({"stats": [{
            "cardId": "BE_183", "statsByWins": {"0": {"offered": 51, "picked": 4}}
        }]}),
    );
    let interleaved = ClassRefreshDuringDownload {
        cloud: &cloud,
        http: &http,
    };
    assert!(cloud.refresh(&interleaved, LAST_PATCH_MS - 1).committed);
    let snapshot = cloud.snapshot();
    assert_eq!(snapshot.state.arena_class_time_slice, "last-patch");
    assert!(snapshot.state.arena_cards.is_none());
    assert_eq!(
        snapshot.state.arena_by_class_normal["mage"]["BE_183"].offered_n,
        Some(51.0)
    );
}
