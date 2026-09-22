//! 内置卡库快照对拍（W1-cards-cloud 自建夹具）。
//!
//! `npm run dump-golden` 没有导出卡库域（它只在 `MANIFEST.json` 里记了快照的 build
//! 与卡数），所以这一组夹具由本包现场产生：
//!
//! ```text
//! node -e "…"   # 从 data/cards-snapshot-zhCN.json.gz 抽 50 张卡，按 canonical JSON 落盘
//!   → fixtures/golden/cards/snapshot-zhCN-sample.json
//! ```
//!
//! 抽样口径是**确定性**的（按 `sha256(id)` 升序取前 50），同一份快照重跑得到同一批卡；
//! 再生命令写在夹具的 `_comment` 里。
//!
//! 对拍内容：
//! 1. `decodeCardsSnapshot` 的外层字段（`v` / `locale` / `build` / `generatedAt` / 卡数）；
//! 2. 抽样 50 张卡的**裁剪口径**——Rust 的 `CardDataWire`（磁盘形态）序列化产物必须与 TS 写进快照的
//!    那条记录逐字段相等（含「缺省即不写」）；
//! 3. 用这份快照建 `CardsDb`，验证双索引、别名查找与 `hm_core::CardsDb` 实现可用。

use hm_data::cards::db::{CardsDb, CardsDbOptions};
use hm_data::cards::{snapshot, CardDataWire};
use serde_json::Value;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn sample_fixture() -> Option<Value> {
    let path = hm_golden::golden_root()
        .join("cards")
        .join("snapshot-zhCN-sample.json");
    if !path.is_file() {
        println!("skip: {} 不存在", path.display());
        return None;
    }
    let text = std::fs::read_to_string(&path).expect("读 snapshot-zhCN-sample.json 失败");
    Some(serde_json::from_str(&text).expect("解析 snapshot-zhCN-sample.json 失败"))
}

/// 解压并解码随包快照；文件缺失时返回 `None`。
fn bundled_snapshot() -> Option<snapshot::CardsSnapshot> {
    let path = repo_root().join("data").join("cards-snapshot-zhCN.json.gz");
    if !path.is_file() {
        println!("skip: {} 不存在", path.display());
        return None;
    }
    let gz = std::fs::read(&path).expect("读随包快照失败");
    let plain = hm_data::net::http_client::gunzip_limited(&gz, 64 * 1024 * 1024)
        .expect("gunzip 随包快照失败");
    let text = String::from_utf8(plain).expect("快照不是合法 UTF-8");
    Some(snapshot::decode_cards_snapshot(&text).expect("decode_cards_snapshot 拒绝了随包快照"))
}

#[test]
fn bundled_snapshot_header_matches_fixture() {
    let (Some(snap), Some(fixture)) = (bundled_snapshot(), sample_fixture()) else {
        return;
    };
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

/// 快照 build 与 `MANIFEST.json` 里 dump-golden 记录的一致——
/// 两边对不上说明金标与随包快照来自不同版本，后续所有卡库相关断言都不可信。
#[test]
fn bundled_snapshot_build_matches_manifest() {
    let Some(snap) = bundled_snapshot() else {
        return;
    };
    let path = hm_golden::golden_root().join("MANIFEST.json");
    if !path.is_file() {
        println!("skip: MANIFEST.json 不存在");
        return;
    }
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
}

#[test]
fn fifty_sampled_cards_match_ts_trimming() {
    let (Some(snap), Some(fixture)) = (bundled_snapshot(), sample_fixture()) else {
        return;
    };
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
    let Some(snap) = bundled_snapshot() else {
        return;
    };
    let value = serde_json::to_value(&snap.cards).expect("序列化卡表失败");
    assert!(
        snapshot::is_valid_cards_array(&value),
        "随包快照里有条目通不过 isValidCardsArray"
    );
}

#[test]
fn cards_db_built_from_snapshot_serves_lookups() {
    let (Some(snap), Some(fixture)) = (bundled_snapshot(), sample_fixture()) else {
        return;
    };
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
        assert_eq!(db.name_of(id), name);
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
    let Some(snap) = bundled_snapshot() else {
        return;
    };
    let text = snapshot::encode_cards_snapshot(&snap).expect("encode 失败");
    let back = snapshot::decode_cards_snapshot(&text).expect("decode 失败");
    assert_eq!(back.build, snap.build);
    assert_eq!(back.locale, snap.locale);
    assert_eq!(back.cards.len(), snap.cards.len());
    assert_eq!(back.cards, snap.cards);
}

/// CR-15：随包快照（build 251952）没有 `battlegroundsNormalDbfId`，池内随从的金卡
/// `TB_BaconUps_*` 靠「同名 + 同 techLevel 的池卡」归一；实查 15 只全部命中、且只有这 15 只。
#[test]
fn bacon_ups_goldens_normalize_to_pool_cards_in_snapshot() {
    let Some(snap) = bundled_snapshot() else {
        return;
    };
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
        ("TB_BaconUps_079", "BGS_004"),
        ("TB_BaconUps_085", "BGS_018"),
        ("TB_BaconUps_087", "BGS_012"),
        ("TB_BaconUps_089", "BGS_020"),
        ("TB_BaconUps_099", "BG_BOT_911"),
        ("TB_BaconUps_109", "BGS_041"),
        ("TB_BaconUps_123", "BGS_071"),
        ("TB_BaconUps_156", "BGS_115"),
        ("TB_BaconUps_159", "BGS_119"),
        ("TB_BaconUps_162", "BGS_123"),
        ("TB_BaconUps_166", "BGS_126"),
        ("TB_BaconUps_167", "BGS_116"),
        ("TB_BaconUps_201", "BGS_104"),
        ("TB_BaconUps_251", "BGS_131"),
    ];
    let want: Vec<(String, String)> = want
        .iter()
        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
        .collect();
    assert_eq!(mapped, want);
    let _ = std::fs::remove_dir_all(&dir);
}
