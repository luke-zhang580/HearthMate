//! 卡库快照对拍（自建夹具）。
//!
//! 归档前的 TS 导出器没有导出卡库域（它只在 `MANIFEST.json` 里记了快照的 build
//! 与卡数），所以这一组夹具由本包现场产生：
//!
//! ```text
//! node -e "…"   # 从当时的随包 data/cards-snapshot-zhCN.json.gz（build 255026）抽 50 张卡，按 canonical JSON 落盘
//!   → fixtures/golden/cards/snapshot-zhCN-sample.json
//! ```
//!
//! 那份快照已逐字节固定为金标重放输入 `fixtures/golden/cards/cards-snapshot-255026.json.gz`
//! （[`hm_golden::replay_snapshot`]），随包卡库此后照常随补丁更新。抽样口径是**确定性**的
//! （按 `sha256(id)` 升序取前 50），同一份快照重跑得到同一批卡；再生命令写在夹具的 `_comment` 里。
//!
//! 对拍内容：
//! 1. 固定历史快照：`decodeCardsSnapshot` 的外层字段（`v` / `locale` / `build` / `generatedAt` /
//!    卡数），以及 `MANIFEST.cardsSnapshot` 钉的 build / 卡数 / locale / SHA-256；
//! 2. 固定历史快照里抽样 50 张卡的**裁剪口径**——Rust 的 `CardDataWire`（磁盘形态）序列化产物
//!    必须与 TS 写进快照的那条记录逐字段相等（含「缺省即不写」）；
//! 3. 用固定历史快照建 `CardsDb`，验证双索引、别名查找与 `hm_core::CardsDb` 实现可用；
//! 4. 随包快照：全量深校验、encode / decode 往返与战棋金卡归一。新随包 build 与补丁事实
//!    在 `tests/card_support.rs` 核对，补丁日两者都要跑。

use hm_data::cards::db::{CardsDb, CardsDbOptions};
use hm_data::cards::{snapshot, CardDataWire};
use serde_json::Value;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// 金标里的快照样本；随仓库入库，缺失即失败（C3-01）。
fn sample_fixture() -> Value {
    let path = hm_golden::require_golden()
        .join("cards")
        .join("snapshot-zhCN-sample.json");
    hm_golden::require_file(&path);
    let text = std::fs::read_to_string(&path).expect("读 snapshot-zhCN-sample.json 失败");
    serde_json::from_str(&text).expect("解析 snapshot-zhCN-sample.json 失败")
}

/// 解压并解码随包快照；文件缺失即失败（C3-01）。
fn bundled_snapshot() -> snapshot::CardsSnapshot {
    let path = repo_root().join("data").join("cards-snapshot-zhCN.json.gz");
    read_snapshot(path)
}

fn read_snapshot(path: PathBuf) -> snapshot::CardsSnapshot {
    hm_golden::require_file(&path);
    let gz = std::fs::read(&path).expect("读随包快照失败");
    let plain = hm_data::net::http_client::gunzip_limited(&gz, 64 * 1024 * 1024)
        .expect("gunzip 随包快照失败");
    let text = String::from_utf8(plain).expect("快照不是合法 UTF-8");
    snapshot::decode_cards_snapshot(&text).expect("decode_cards_snapshot 拒绝了随包快照")
}

#[test]
fn replay_snapshot_header_matches_fixture() {
    let snap = read_snapshot(hm_golden::replay_snapshot());
    let fixture = sample_fixture();
    assert_eq!(snap.v, snapshot::CARDS_SNAPSHOT_VERSION);
    assert_eq!(snap.locale, fixture["locale"].as_str().expect("locale"));
    assert_eq!(snap.build, fixture["build"].as_i64().expect("build"));
    assert_eq!(
        snap.generated_at,
        fixture["generatedAt"].as_str().expect("generatedAt")
    );
    assert_eq!(
        snap.cards.len() as i64,
        fixture["cardCount"].as_i64().expect("cardCount"),
        "卡数与夹具不一致：快照换了但夹具没重生成"
    );
}

/// 历史输入保持 MANIFEST 记录的版本，不随产品补丁覆盖：build / 卡数 / locale 之外再钉文件的
/// SHA-256（TST-3）——`.gz` 在 `BLESS.allow` 里只能整份 `raw` 放行，字段级审计管不到它，
/// 改动任一字节都要在这里红。
#[test]
fn replay_snapshot_build_matches_manifest() {
    let snap = read_snapshot(hm_golden::replay_snapshot());
    let path = hm_golden::require_golden().join("MANIFEST.json");
    hm_golden::require_file(&path);
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("读 MANIFEST.json 失败"))
            .expect("解析 MANIFEST.json 失败");
    let cards_snapshot = &manifest["cardsSnapshot"];
    assert_eq!(snap.build, cards_snapshot["build"].as_i64().expect("build"));
    assert_eq!(
        snap.cards.len() as i64,
        cards_snapshot["cardCount"].as_i64().expect("cardCount")
    );
    assert_eq!(
        snap.locale,
        cards_snapshot["locale"].as_str().expect("locale")
    );
    let bytes = std::fs::read(hm_golden::replay_snapshot()).expect("读固定历史快照失败");
    assert_eq!(
        hm_core::util::sha256_hex(&bytes),
        cards_snapshot["sha256"].as_str().expect("sha256"),
        "固定历史快照与 MANIFEST.cardsSnapshot.sha256 不符：金标重放输入被改动"
    );
}

#[test]
fn fifty_sampled_cards_match_ts_trimming() {
    let snap = read_snapshot(hm_golden::replay_snapshot());
    let fixture = sample_fixture();
    let want_cards = fixture["cards"].as_array().expect("cards");
    assert_eq!(want_cards.len(), 50, "夹具应抽 50 张卡");
    let by_id: indexmap::IndexMap<&str, &CardDataWire> =
        snap.cards.iter().map(|c| (c.id.as_str(), c)).collect();
    for want in want_cards {
        let id = want["id"].as_str().expect("id");
        let card = by_id
            .get(id)
            .unwrap_or_else(|| panic!("随包快照里没有 {id}：夹具与快照不同版本"));
        let got = serde_json::to_value(card).expect("序列化 CardDataWire 失败");
        assert!(
            hm_golden::json_eq_canonical(&got, want),
            "{id} 裁剪口径不一致\n  got:  {got}\n  want: {want}"
        );
    }
}

/// 快照里**所有**卡都必须通过 `isValidCardsArray` 的深校验——
/// 这正是 `tryLoadCache` 判「缓存损坏」的那把尺子，有一条不过整份快照就会被拒。
#[test]
fn every_snapshot_card_passes_deep_validation() {
    let snap = bundled_snapshot();
    let value = serde_json::to_value(&snap.cards).expect("序列化卡表失败");
    assert!(
        snapshot::is_valid_cards_array(&value),
        "随包快照里有条目通不过 isValidCardsArray"
    );
}

#[test]
fn cards_db_built_from_snapshot_serves_lookups() {
    let snap = read_snapshot(hm_golden::replay_snapshot());
    let fixture = sample_fixture();
    let dir = std::env::temp_dir().join(format!("hm-golden-cards-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut db = CardsDb::new(&dir, CardsDbOptions::default());
    let total = snap.cards.len();
    db.load_from_array(snap.cards);
    assert_eq!(db.count(), total);

    for want in fixture["cards"].as_array().expect("cards") {
        let id = want["id"].as_str().expect("id");
        let dbf = want["dbfId"].as_i64().expect("dbfId");
        let name = want["name"].as_str().expect("name");
        // 精确 id / dbfId / 别名三条路都要查得到同一张
        assert_eq!(db.get(id).map(|c| c.dbf_id), Some(dbf), "{id} 按 id 查不到");
        assert_eq!(
            db.get_by_dbf(dbf).map(|c| c.id.as_str()),
            Some(id),
            "{id} 按 dbfId 查不到"
        );
        assert_eq!(hm_core::CardsDb::name_of(&db, id), name);
        // trait 实现走的是同一份索引，返回的是索引里那张卡的**引用**
        let via_trait =
            hm_core::CardsDb::get_by_alias(&db, id).unwrap_or_else(|| panic!("{id} 查不到"));
        assert_eq!(via_trait.id, id);
        assert_eq!(via_trait.name, name);
        assert_eq!(
            via_trait.cost,
            want["cost"].as_i64().expect("cost"),
            "{id} 的 cost 转换错"
        );
        assert!(
            std::ptr::eq(via_trait, db.get(id).expect("固有查表")),
            "{id}：trait 与固有方法必须返回同一条索引项"
        );
    }
    // 这份快照是 zhCN：随手验一条「按 CORE_ 前缀互查」仍走同一张卡
    let first = fixture["cards"][0]["id"].as_str().expect("id");
    let stripped = hm_data::cards::strip_set_prefix(first);
    assert!(
        db.get_by_alias(&format!("CORE_{stripped}")).is_some()
            || db.get_by_alias(stripped).is_some(),
        "别名查找对 {first} 失效"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 快照 → Rust → 快照 的往返：`encode` 出来的文本必须还能被 `decode` 吃回去，
/// 且卡表逐条相等（随包快照脚本与运行期下载共用同一套裁剪规则的锁）。
#[test]
fn snapshot_round_trips_through_rust() {
    let snap = bundled_snapshot();
    let text = snapshot::encode_cards_snapshot(&snap).expect("encode 失败");
    let back = snapshot::decode_cards_snapshot(&text).expect("decode 失败");
    assert_eq!(back.build, snap.build);
    assert_eq!(back.locale, snap.locale);
    assert_eq!(back.cards.len(), snap.cards.len());
    assert_eq!(back.cards, snap.cards);
}

/// CR-15：随包快照（当时 build 251952）的裁剪不保留 `battlegroundsNormalDbfId`，池内随从的金卡
/// `TB_BaconUps_*` 靠「同名 + 同 techLevel 的池卡」归一；实查 15 只全部命中、且只有这 15 只。
#[test]
fn bacon_ups_goldens_normalize_to_pool_cards_in_snapshot() {
    let snap = bundled_snapshot();
    let dir = std::env::temp_dir().join(format!("hm-golden-cards-ups-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut db = CardsDb::new(&dir, CardsDbOptions::default());
    let ups: Vec<String> = snap
        .cards
        .iter()
        .filter(|c| c.id.starts_with("TB_BaconUps_"))
        .map(|c| c.id.clone())
        .collect();
    db.load_from_array(snap.cards);
    let mapped: Vec<(String, String)> = ups
        .iter()
        .filter_map(|id| {
            let (base, golden) = hm_core::bg::pool::bg_pool_base_of(id, false, &db);
            (base != *id).then(|| {
                assert!(golden, "{id} 归一后按金卡计");
                (id.clone(), base)
            })
        })
        .collect();
    let want = [
        ("TB_BaconUps_045", "BG_LOE_077"),
        ("TB_BaconUps_057", "BGS_008"),
        ("TB_BaconUps_079", "BGS_004"),
        ("TB_BaconUps_085", "BGS_018"),
        ("TB_BaconUps_089", "BGS_020"),
        ("TB_BaconUps_099", "BG_BOT_911"),
        ("TB_BaconUps_109", "BGS_041"),
        ("TB_BaconUps_149", "BGS_034"),
        ("TB_BaconUps_154", "BGS_040"),
        ("TB_BaconUps_156", "BGS_115"),
        ("TB_BaconUps_159", "BGS_119"),
        ("TB_BaconUps_162", "BGS_123"),
        ("TB_BaconUps_166", "BGS_126"),
        ("TB_BaconUps_167", "BGS_116"),
        ("TB_BaconUps_251", "BGS_131"),
    ];
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
        .collect();
    assert_eq!(mapped, want);
    let _ = std::fs::remove_dir_all(&dir);
}
