//! 悬浮层投影 [`OverlayState`]：悬浮层包的整帧解码类型（体积规约 W-10；WASM-BRIEF-w4 §4.1）。
//!
//! 宿主每帧发整份 `hm_contract::types::AppState`（32 个顶层字段）；悬浮层（全屏层 + 4 扇独立面板窗）只读其中 24 个。
//! `OverlayState` 只声明这 24 个：字段名、serde 口径与 `AppState` 同名字段相同（`camelCase`；`Option` 缺键即
//! `None`，非 `Option` 缺键即整帧解不出、退回合帧闸门），类型除两处瘦身结构外照抄 `AppState`：
//!
//! - `counters`：[`CountersLite`]，只取血量胶囊法力回退用的两项（`CountersVM` 其余 210 个字段不解码，w4-opp-b 读）；
//! - `meta_stats`：按卡 id 的 [`MetaLite`] 表，只取卡牌大图 meta 行要的四项（w4-zoom 读；整表不进 Memo，现查）。
//!
//! 合帧器只拷 / 只留 [`OVERLAY_FRAME_KEYS`] 里的顶层键（`state::Frame::KEYS`，r14-frame-keys），帧里其余的键收下即丢。
//!
//! 去掉的字段（悬浮层零引用，见 `tests::OVERLAY_DROPPED`）：`arenaRevision` / `matchesRevision`（主窗刷新计数）、
//! `i18n`（字典另走 `Tr`）、`cardsDb`、`session`（由 `deckPanel.session` / `bgPanel.session` 取代）、
//! `metaStatsSources`（由 `CardVM.meta.note` 取代）、`cloud`（由 `oppPanel` / `deckPanel.metaNotes` / `overlay.mulligan` /
//! `arenaDraft` 取代）、`status`（主窗状态页）。
//!
//! 维护：`AppState` 增删顶层字段时 `tests::every_app_state_field_is_classified` 失败——悬浮层要读就加进投影与
//! [`OVERLAY_FRAME_KEYS`]，不读就加进 `OVERLAY_DROPPED`。字段类型与 `AppState` 不一致时 `tests::project` 编不过。

use std::collections::HashMap;

use hm_contract::arena_draft::ArenaDraftVM;
use hm_contract::badges::CounterBadgeVM;
use hm_contract::bg_panel::BgPanelVM;
use hm_contract::deck_panel::DeckPanelVM;
use hm_contract::opp_panel::OppPanelVM;
use hm_contract::overlay::OverlayVM;
use hm_contract::skin::SkinFrameVM;
use hm_contract::types::{
    AppSettings, BgPoolVM, BgVM, BoardVM, DeckVM, DiscoverVM, EffectsVM, GameVM, GraveVM, HsVM,
    OppVM, SecretVM,
};
use serde::Deserialize;

/// 悬浮层窗口要解码的顶层键（线上名）：交给合帧器只拷这些键（`state::Frame::KEYS`）。顺序 = `AppState` 声明序。
pub(crate) const OVERLAY_FRAME_KEYS: [&str; 24] = [
    "seq",
    "lang",
    "settings",
    "hs",
    "deck",
    "opp",
    "game",
    "secrets",
    "grave",
    "board",
    "counters",
    "effects",
    "discover",
    "bg",
    "bgPool",
    "metaStats",
    "metaStatsSample",
    "overlay",
    "counterBadges",
    "skin",
    "arenaDraft",
    "oppPanel",
    "deckPanel",
    "bgPanel",
];

/// 悬浮层投影：字段名 / serde 口径与 `AppState` 同名字段相同（`counters` / `metaStats` 是瘦身结构）。字段文档见
/// `AppState` 同名字段。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
// 单测要按线上名列出投影字段（`every_app_state_field_is_classified`）；产品代码不序列化整帧
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct OverlayState {
    pub seq: i64,
    pub lang: String,
    pub settings: AppSettings,
    pub hs: HsVM,
    pub deck: Option<DeckVM>,
    pub opp: OppVM,
    pub game: GameVM,
    pub secrets: Option<SecretVM>,
    pub grave: Option<GraveVM>,
    pub board: Option<BoardVM>,
    /// 只取血量胶囊法力回退用的两项（`CountersVM` 其余字段不解码）
    pub counters: Option<CountersLite>,
    pub effects: Option<EffectsVM>,
    pub discover: Option<DiscoverVM>,
    pub bg: Option<BgVM>,
    pub bg_pool: Option<BgPoolVM>,
    /// 卡牌大图 meta 行（w4-zoom）：按卡 id 的瘦身表
    pub meta_stats: Option<HashMap<String, MetaLite>>,
    pub meta_stats_sample: bool,
    pub overlay: Option<OverlayVM>,
    pub counter_badges: Option<Vec<CounterBadgeVM>>,
    pub skin: Option<SkinFrameVM>,
    pub arena_draft: Option<ArenaDraftVM>,
    pub opp_panel: Option<OppPanelVM>,
    pub deck_panel: Option<DeckPanelVM>,
    pub bg_panel: Option<BgPanelVM>,
}

/// `CountersVM` 的瘦身：血量胶囊的法力回退（`GameVM.myManaMax` / `oppManaMax` 缺省时 TS 回退这两项）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase", default)]
pub struct CountersLite {
    pub my_max_resources: i64,
    pub opp_max_resources: i64,
}

/// `MetaStatEntry` 的瘦身：卡牌大图 meta 行要的四项（胜率 / 样本量 / 可信 / 留牌率）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase", default)]
pub struct MetaLite {
    pub wr: Option<f64>,
    pub wr_n: Option<i64>,
    pub wr_reliable: Option<bool>,
    pub mull_keep: Option<f64>,
}

impl crate::state::Frame for OverlayState {
    // 合帧器只拷 / 只留这些顶层键（r14-frame-keys 的键集接口 (a)）。受众不声明：悬浮层与独立面板窗按窗口 label 收全量
    const KEYS: &'static [&'static str] = &OVERLAY_FRAME_KEYS;

    fn lang(&self) -> &str {
        &self.lang
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{AppState, CountersVM, MetaStatEntry};
    use serde_json::{Map, Value};

    const SAMPLE: &str = include_str!("../../../hm-core/tests/fixtures/appstate.sample.json");

    /// 投影中去掉的 `AppState` 顶层键（线上名）。
    const OVERLAY_DROPPED: [&str; 8] = [
        "arenaRevision",
        "matchesRevision",
        "i18n",
        "cardsDb",
        "session",
        "metaStatsSources",
        "cloud",
        "status",
    ];

    fn counters_lite(c: &CountersVM) -> CountersLite {
        CountersLite {
            my_max_resources: c.my_max_resources,
            opp_max_resources: c.opp_max_resources,
        }
    }

    fn meta_lite(m: &MetaStatEntry) -> MetaLite {
        MetaLite {
            wr: m.wr,
            wr_n: m.wr_n,
            wr_reliable: m.wr_reliable,
            mull_keep: m.mull_keep,
        }
    }

    /// 整帧契约 → 投影（逐字段搬）：字段类型与 `AppState` 不一致时这里编不过。
    fn project(a: &AppState) -> OverlayState {
        OverlayState {
            seq: a.seq,
            lang: a.lang.clone(),
            settings: a.settings.clone(),
            hs: a.hs.clone(),
            deck: a.deck.clone(),
            opp: a.opp.clone(),
            game: a.game.clone(),
            secrets: a.secrets.clone(),
            grave: a.grave.clone(),
            board: a.board.clone(),
            counters: a.counters.as_ref().map(counters_lite),
            effects: a.effects.clone(),
            discover: a.discover.clone(),
            bg: a.bg.clone(),
            bg_pool: a.bg_pool.clone(),
            meta_stats: a
                .meta_stats
                .as_ref()
                .map(|m| m.iter().map(|(k, v)| (k.clone(), meta_lite(v))).collect()),
            meta_stats_sample: a.meta_stats_sample,
            overlay: a.overlay.clone(),
            counter_badges: a.counter_badges.clone(),
            skin: a.skin.clone(),
            arena_draft: a.arena_draft.clone(),
            opp_panel: a.opp_panel.clone(),
            deck_panel: a.deck_panel.clone(),
            bg_panel: a.bg_panel.clone(),
        }
    }

    fn sample() -> Value {
        serde_json::from_str(SAMPLE).expect("样例快照是合法 JSON")
    }

    /// 样例快照（全部顶层字段都有值）按投影解出来，与按整帧契约解出来再逐字段搬的结果相同：字段线上名与 serde 口径一致。
    #[test]
    fn projection_decodes_like_the_full_contract() {
        let v = sample();
        let full = AppState::deserialize(&v).expect("整帧契约");
        let ovl = OverlayState::deserialize(&v).expect("悬浮层投影");
        assert_eq!(ovl, project(&full));
        // 样例里保留的 Option 字段都有值，上面的比较才覆盖得到它们的线上名
        assert!(ovl.deck.is_some() && ovl.secrets.is_some() && ovl.grave.is_some());
        assert!(ovl.board.is_some() && ovl.counters.is_some() && ovl.effects.is_some());
        assert!(ovl.discover.is_some() && ovl.bg.is_some() && ovl.bg_pool.is_some());
        assert!(ovl.meta_stats.as_ref().is_some_and(|m| !m.is_empty()));
        assert!(ovl.overlay.is_some() && ovl.counter_badges.is_some() && ovl.skin.is_some());
        assert!(ovl.arena_draft.is_some() && ovl.opp_panel.is_some());
        assert!(ovl.deck_panel.is_some() && ovl.bg_panel.is_some());
    }

    /// `AppState` 的每个顶层键要么进投影、要么在 `OVERLAY_DROPPED`，两边不重叠；投影字段 = [`OVERLAY_FRAME_KEYS`]。
    #[test]
    fn every_app_state_field_is_classified() {
        let full = AppState::deserialize(&sample()).expect("整帧契约");
        let all = serde_json::to_value(&full).expect("序列化");
        let all = all.as_object().expect("对象");
        let rest: Map<String, Value> = all
            .iter()
            .filter(|(k, _)| !OVERLAY_DROPPED.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let ovl = OverlayState::deserialize(&Value::Object(rest.clone()))
            .expect("去掉 OVERLAY_DROPPED 照样解得出");
        assert_eq!(ovl, project(&full), "保留字段没有落进 OVERLAY_DROPPED");
        let kept = serde_json::to_value(&ovl).expect("序列化");
        let mut kept: Vec<&String> = kept.as_object().expect("对象").keys().collect();
        let mut rest: Vec<&String> = rest.keys().collect();
        kept.sort();
        rest.sort();
        assert_eq!(kept, rest, "AppState 顶层键 = 投影字段 ⊔ OVERLAY_DROPPED");
        let mut keys: Vec<&str> = OVERLAY_FRAME_KEYS.to_vec();
        keys.sort_unstable();
        let kept: Vec<&str> = kept.iter().map(|k| k.as_str()).collect();
        assert_eq!(keys, kept, "合帧键集 = 投影字段");
        assert!(
            OVERLAY_DROPPED.iter().all(|k| all.contains_key(*k)),
            "OVERLAY_DROPPED 里没有 AppState 已经删掉的键"
        );
    }

    /// 合帧器只留 [`OVERLAY_FRAME_KEYS`] 时解出来的帧与整帧解出来的相同（键集够用）。
    #[test]
    fn frame_keys_are_enough_to_decode() {
        let v = sample();
        let only: Map<String, Value> = v
            .as_object()
            .expect("对象")
            .iter()
            .filter(|(k, _)| OVERLAY_FRAME_KEYS.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let narrow = OverlayState::deserialize(&Value::Object(only)).expect("只留键集");
        assert_eq!(narrow, OverlayState::deserialize(&v).expect("整帧"));
    }

    /// 悬浮层不读的子树坏了不挡帧（整帧契约会整帧拒收）；`counters` 里瘦身结构之外的字段坏了也不挡；悬浮层读的字段坏了
    /// 照旧拒收。
    #[test]
    fn dropped_subtrees_do_not_gate_the_overlay() {
        let mut v = sample();
        v["cardsDb"] = Value::String("not-a-cards-db".to_owned());
        v["session"] = Value::Bool(true);
        v["cloud"] = Value::from(3);
        v["status"] = Value::String("x".to_owned());
        v["counters"]["mySpellSchools"] = Value::String("bad".to_owned());
        assert!(AppState::deserialize(&v).is_err());
        let ovl = OverlayState::deserialize(&v).expect("悬浮层不读的子树不挡帧");
        assert_eq!(ovl.seq, 17);
        assert!(ovl.counters.is_some());

        let mut bad = sample();
        bad["overlay"]["panels"] = Value::String("x".to_owned());
        assert!(
            OverlayState::deserialize(&bad).is_err(),
            "悬浮层读的字段照旧必须合契约"
        );
        let mut bad = sample();
        bad["game"] = Value::Null;
        assert!(OverlayState::deserialize(&bad).is_err(), "必填字段照旧必填");
    }

    /// 瘦身结构防漂移：`CountersLite` / `MetaLite` 的每个字段在契约 `CountersVM` / `MetaStatEntry` 的序列化结果里同名存在、
    /// 值相等（样例里这几项都有值）。
    #[test]
    fn lite_fields_match_contract_types() {
        let v = sample();
        let full = CountersVM::deserialize(&v["counters"]).expect("契约计数器");
        let full = serde_json::to_value(&full).expect("序列化");
        let lite = CountersLite::deserialize(&v["counters"]).expect("瘦身计数器");
        let lite = serde_json::to_value(&lite).expect("序列化");
        let lite = lite.as_object().expect("对象");
        assert_eq!(lite.len(), 2);
        for (k, val) in lite {
            assert_eq!(full.get(k), Some(val), "CountersVM.{k}");
        }

        let metas = v["metaStats"].as_object().expect("样例有 metaStats");
        assert!(!metas.is_empty());
        for (id, raw) in metas {
            let full = MetaStatEntry::deserialize(raw).expect("契约 meta");
            let full = serde_json::to_value(&full).expect("序列化");
            let lite = MetaLite::deserialize(raw).expect("瘦身 meta");
            let lite = serde_json::to_value(&lite).expect("序列化");
            let lite = lite.as_object().expect("对象");
            assert_eq!(lite.len(), 4);
            for (k, val) in lite {
                assert!(!val.is_null(), "样例 {id} 的 {k} 有值，才验得到线上名");
                assert_eq!(full.get(k), Some(val), "MetaStatEntry.{k}（{id}）");
            }
        }
    }
}
