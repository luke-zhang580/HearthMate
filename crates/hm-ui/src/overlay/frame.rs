//! 悬浮层投影 [`OverlayState`]：悬浮层包的整帧解码类型（体积规约 W-10；WASM-BRIEF-w4 §4.1）。
//!
//! 宿主每帧发整份 `hm_contract::types::AppState`（32 个顶层字段）；悬浮层（全屏层 + 4 扇独立面板窗）只读其中 25 个。
//! `OverlayState` 只声明这 25 个：字段名、serde 口径与 `AppState` 同名字段相同（`camelCase`；`Option` 缺键即
//! `None`，非 `Option` 缺键即整帧解不出、退回合帧闸门），类型除两处瘦身结构外照抄 `AppState`：
//!
//! - `counters`：[`CountersLite`]，只取血量胶囊法力回退用的两项（`CountersVM` 其余 210 个字段不解码，w4-opp-b 读）；
//! - `meta_stats`：按卡 id 的 [`MetaLite`] 表，只取卡牌大图 meta 行要的四项（w4-zoom 读；整表不进 Memo，现查）。
//! - `cards_db`：只取修订号，让已打开的卡牌详情在卡库更新后重新取数。
//!
//! **二级投影**（w4-size，做法同主窗 r14-proj2）：只部分读取的六个子树 `settings` / `hs` / `game` / `opp` / `deck` / `bg`
//! 换成 `slim.rs` 的精简结构（[`OvlSettings`] / [`OvlHs`] / [`OvlGame`] / [`OvlOpp`] / [`OvlDeck`] / [`OvlBg`]），只声明
//! 悬浮层读到的字段，口径与契约逐字段相同（见 `slim.rs` 模块头）。
//!
//! 合帧器只拷 / 只留 [`OVERLAY_FRAME_KEYS`] 里的顶层键（`state::Frame::KEYS`，r14-frame-keys），帧里其余的键收下即丢。
//!
//! 去掉的字段（悬浮层零引用，见 `tests::OVERLAY_DROPPED`）：`arenaRevision` / `matchesRevision`（主窗刷新计数）、
//! `i18n`（字典另走 `Tr`）、`session`（由 `deckPanel.session` / `bgPanel.session` 取代）、
//! `metaStatsSources`（由 `CardVM.meta.note` 取代）、`cloud`（由 `oppPanel` / `deckPanel.metaNotes` / `overlay.mulligan` /
//! `arenaDraft` 取代）、`status`（主窗状态页）。
//!
//! 维护：`AppState` 增删顶层字段时 `tests::every_app_state_field_is_classified` 失败——悬浮层要读就加进投影与
//! [`OVERLAY_FRAME_KEYS`]，不读就加进 `OVERLAY_DROPPED`。字段类型与 `AppState` 不一致时 `tests::project` 编不过。
//! 六个精简结构：字段名或类型与契约子 VM 不一致时 `tests::project`（`same_name!` 逐字段同名搬）编不过；线上名、形状、
//! 「必填 / 缺省」与契约不一致时 `tests::slim_fields_match_the_contract` 失败。

use std::collections::HashMap;

use hm_contract::arena_draft::ArenaDraftVM;
use hm_contract::badges::CounterBadgeVM;
use hm_contract::bg_panel::BgPanelVM;
use hm_contract::deck_panel::DeckPanelVM;
use hm_contract::opp_panel::OppPanelVM;
use hm_contract::overlay::OverlayVM;
use hm_contract::skin::SkinFrameVM;
use hm_contract::types::{BgPoolVM, DiscoverVM, EffectsVM, GraveVM, SecretVM};
use serde::Deserialize;

mod slim;
pub(crate) use slim::{
    OvlBg, OvlBgHero, OvlBoard, OvlBoardMinion, OvlDeck, OvlGame, OvlHs, OvlOfferCard, OvlOpp,
    OvlRedraftCard, OvlSettings,
};
// 只有单测要按类型名构造（`arena/list.rs`）；产品代码经 `OvlHs` 的字段读
#[cfg(test)]
pub(crate) use slim::{OvlArenaOffer, OvlArenaRedraft};

/// 悬浮层窗口要解码的顶层键（线上名）：交给合帧器只拷这些键（`state::Frame::KEYS`）。顺序 = `AppState` 声明序。
pub(crate) const OVERLAY_FRAME_KEYS: [&str; 25] = [
    "seq",
    "lang",
    "settings",
    "hs",
    "cardsDb",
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
    pub settings: OvlSettings,
    pub hs: OvlHs,
    pub cards_db: CardsRevision,
    pub deck: Option<OvlDeck>,
    pub opp: OvlOpp,
    pub game: OvlGame,
    pub secrets: Option<SecretVM>,
    pub grave: Option<GraveVM>,
    pub board: Option<OvlBoard>,
    /// 只取血量胶囊法力回退用的两项（`CountersVM` 其余字段不解码）
    pub counters: Option<CountersLite>,
    pub effects: Option<EffectsVM>,
    pub discover: Option<DiscoverVM>,
    pub bg: Option<OvlBg>,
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

/// 卡牌详情只依赖卡库内容修订，不解码下载状态与其它卡库元数据。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default)]
pub struct CardsRevision {
    pub revision: u64,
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

    fn decode(frame: &serde_json::Value) -> Result<Self, serde_json::Error> {
        crate::tree_de::overlay_state(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::slim::{OvlHsWindow, OvlMemReader};
    use super::*;
    use hm_contract::types::{
        AppSettings, AppState, ArenaOfferCard, ArenaOfferVM, ArenaRedraftCardVM, ArenaRedraftVM,
        BgHeroVM, BgVM, BoardMinionVM, BoardVM, CardsDbVM, CountersVM, DeckVM, GameVM, HsVM,
        HsWindowVM, MemReaderVM, MetaStatEntry, OppVM,
    };
    use serde::de::DeserializeOwned;
    use serde::Serialize;
    use serde_json::{Map, Value};

    const SAMPLE: &str = include_str!("../../../hm-core/tests/fixtures/appstate.sample.json");

    /// 投影中去掉的 `AppState` 顶层键（线上名）。
    const OVERLAY_DROPPED: [&str; 7] = [
        "arenaRevision",
        "matchesRevision",
        "i18n",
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

    /// 契约子 VM → 悬浮层精简结构，逐字段**同名**搬：`same_name!(h => OvlHs { a, b; c => f })` 展开成
    /// `OvlHs { a: h.a, b: h.b, c: f(h.c) }`（按值拿，`h` 是拥有所有权的契约值；`;` 之后是嵌套精简结构的字段，经 `f`
    /// 再搬一层——`Option` 用 [`opt`]、`Vec` 用 [`each`] 包同名搬函数）。结构体字面量不带 `..`，精简结构的字段一个都不能漏；契约里没有同名字段、或类型不同，
    /// 都编不过（二级投影的编译期防漂移守卫，同 `app/frame.rs`）。
    macro_rules! same_name {
        ($src:ident => $slim:ident { $($field:ident),* $(,)? $(; $($nested:ident => $f:expr),+ $(,)?)? }) => {
            $slim { $($field: $src.$field,)* $($($nested: ($f)($src.$nested),)+)? }
        };
    }

    fn opt<A, B>(f: fn(A) -> B) -> impl Fn(Option<A>) -> Option<B> {
        move |a| a.map(f)
    }

    fn each<A, B>(f: fn(A) -> B) -> impl Fn(Vec<A>) -> Vec<B> {
        move |v| v.into_iter().map(f).collect()
    }

    fn settings_of(s: AppSettings) -> OvlSettings {
        same_name!(s => OvlSettings {
            click_through_locked,
            extra_windows,
            hotkey_toggle_overlay,
            overlay_enabled,
            overlay_font_scale,
            overlay_hints_seen,
            overlay_opacity,
            overlay_pos_arena,
            overlay_pos_bg,
            overlay_pos_deck,
            overlay_pos_mulligan,
            overlay_pos_opp,
            overlay_pos_opp_hand_markers,
            overlay_pos_streamer_mask,
            overlay_pos_streamer_mask_bg,
            overlay_preview,
            overlay_scale,
            overlay_size_deck,
            overlay_size_opp,
            show_discover,
            show_timer,
            streamer_mask_always,
            streamer_mode,
            turn_sound,
            turn_sound_volume,
            ui_mode,
        })
    }

    fn mem_reader_of(m: MemReaderVM) -> OvlMemReader {
        same_name!(m => OvlMemReader { hover_card_id })
    }

    fn hs_window_of(_: HsWindowVM) -> OvlHsWindow {
        OvlHsWindow {}
    }

    fn hs_of(h: HsVM) -> OvlHs {
        same_name!(h => OvlHs {
            scene,
            process_running,
            extra_deck_window_ready;
            mem_reader => opt(mem_reader_of),
            hs_window => opt(hs_window_of),
            arena_offer => opt(arena_offer_of),
            arena_redraft => opt(arena_redraft_of),
        })
    }

    fn arena_offer_of(o: ArenaOfferVM) -> OvlArenaOffer {
        same_name!(o => OvlArenaOffer { ; cards => each(offer_card_of) })
    }

    fn offer_card_of(c: ArenaOfferCard) -> OvlOfferCard {
        same_name!(c => OvlOfferCard {
            card_id,
            name,
            cost,
            rarity,
            wr,
            wr_tone,
            low_data,
            recommended,
            is_package_card,
        })
    }

    fn arena_redraft_of(r: ArenaRedraftVM) -> OvlArenaRedraft {
        same_name!(r => OvlArenaRedraft { ; cards => each(redraft_card_of) })
    }

    fn redraft_card_of(c: ArenaRedraftCardVM) -> OvlRedraftCard {
        same_name!(c => OvlRedraftCard { card_id, name, cost, low_data, replace_count })
    }

    fn board_of(b: BoardVM) -> OvlBoard {
        same_name!(b => OvlBoard { ; mine => each(minion_of), opp => each(minion_of) })
    }

    fn minion_of(m: BoardMinionVM) -> OvlBoardMinion {
        same_name!(m => OvlBoardMinion {
            entity_id,
            assemble,
            card_id,
            name,
            cost,
            play_index,
            titan_used,
            titan_max,
            marks,
            atk_hp,
            keywords,
        })
    }

    fn bg_hero_of(h: BgHeroVM) -> OvlBgHero {
        same_name!(h => OvlBgHero {
            hero_card_id,
            name,
            tech_level,
            place,
            is_mine,
            is_next_opponent,
            last_board,
            boards,
            is_teammate,
        })
    }

    fn game_of(g: GameVM) -> OvlGame {
        same_name!(g => OvlGame {
            in_game,
            turn,
            my_turn,
            game_type,
            format_type,
            my_class,
            result,
            turn_started_at,
            coin_play,
            my_hero_hp,
            my_hero_max_hp,
            my_hero_armor,
            opp_hero_hp,
            opp_hero_max_hp,
            opp_hero_armor,
            my_hero_keywords,
            opp_hero_keywords,
            my_mana,
            opp_mana,
            my_mana_max,
            opp_mana_max,
            my_hero_atk,
            opp_hero_atk,
            my_spell_power,
            opp_spell_power,
            match_started_at,
            is_arena,
            streamer_mask_until,
        })
    }

    fn opp_of(o: OppVM) -> OvlOpp {
        same_name!(o => OvlOpp {
            klass,
            hand_size,
            deck_count,
            played,
            summoned,
            hand,
            deck,
            deck_imported,
            deck_model_reliable,
            guess,
            deck_known,
            arena_package_hints,
            odds_column,
        })
    }

    fn deck_of(d: DeckVM) -> OvlDeck {
        same_name!(d => OvlDeck {
            name,
            total_remaining,
            hand_size,
            cards,
            created_cards,
            unknown_count,
            sideboards,
            hand,
            runes,
            record,
            top_known,
            bottom_known,
            model_tainted,
            odds_column,
            meta_notes,
            lib_deck_id,
        })
    }

    fn bg_of(b: BgVM) -> OvlBg {
        same_name!(b => OvlBg {
            anomaly,
            my_trinkets,
            triples_near,
            my_combat_board,
            duo_boards;
            heroes => each(bg_hero_of),
        })
    }

    /// 整帧契约 → 投影（逐字段搬）：字段类型与 `AppState` 不一致时这里编不过；六个子树经上面的同名搬。
    fn project(a: &AppState) -> OverlayState {
        OverlayState {
            seq: a.seq,
            lang: a.lang.clone(),
            settings: settings_of(a.settings.clone()),
            hs: hs_of(a.hs.clone()),
            cards_db: CardsRevision {
                revision: a.cards_db.revision,
            },
            deck: a.deck.clone().map(deck_of),
            opp: opp_of(a.opp.clone()),
            game: game_of(a.game.clone()),
            secrets: a.secrets.clone(),
            grave: a.grave.clone(),
            board: a.board.clone().map(board_of),
            counters: a.counters.as_ref().map(counters_lite),
            effects: a.effects.clone(),
            discover: a.discover.clone(),
            bg: a.bg.clone().map(bg_of),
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

    /// 整帧解码走只认对象的后端（`value_de::ObjDe`，`state::decode_frame`）：样例逐路径换类型 / 删键，与 `serde_json`
    /// 的 `&Value` 后端同成败、同值、同报错原文。
    #[test]
    fn decodes_through_obj_de_like_the_value_backend() {
        crate::value_de::parity::check_frame_with::<OverlayState>(3, crate::tree_de::overlay_state);
        let frame = sample();
        assert_eq!(
            crate::state::decode_frame::<OverlayState>(&frame).expect("生产整帧解码"),
            OverlayState::deserialize(&frame).expect("契约解码")
        );
    }

    /// 悬浮层不读的子树坏了不挡帧（整帧契约会整帧拒收）；`counters` 里瘦身结构之外的字段坏了也不挡；悬浮层读的字段坏了
    /// 照旧拒收。
    #[test]
    fn dropped_subtrees_do_not_gate_the_overlay() {
        let mut v = sample();
        v["cardsDb"]["status"] = Value::String("not-a-status".to_owned());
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

        // 二级投影：六个子树里悬浮层不读的字段坏了也不挡帧；读的必填字段照旧必填
        let mut v = sample();
        v["settings"]["obsUrl"] = Value::from(3);
        v["hs"]["loopHealth"] = Value::String("not-a-loop-health-vm".to_owned());
        v["hs"]["memReader"]["attached"] = Value::Null;
        v["hs"]["hsWindow"]["client"] = Value::Bool(true);
        v["game"]["myThinkSec"] = Value::Null;
        v["opp"]["history"] = Value::from(1);
        v["deck"]["mulliganHand"] = Value::String("x".to_owned());
        v["bg"]["hpCurve"] = Value::Bool(false);
        v["bg"]["heroes"][0]["health"] = Value::Null;
        v["board"]["mine"][0]["taunt"] = Value::String("x".to_owned());
        v["hs"]["arenaOffer"]["source"] = Value::from(7);
        v["hs"]["arenaOffer"]["cards"][0]["pickRate"] = Value::String("x".to_owned());
        v["hs"]["arenaRedraft"]["runId"] = Value::Null;
        assert!(AppState::deserialize(&v).is_err());
        let ovl = OverlayState::deserialize(&v).expect("子树里悬浮层不读的字段不挡帧");
        assert!(ovl.hs.hs_window.is_some(), "hsWindow 只看有无：对象照收");
        for (key, field) in [
            ("settings", "overlayScale"),
            ("hs", "processRunning"),
            ("game", "inGame"),
            ("game", "turn"),
            ("opp", "deckImported"),
            ("deck", "name"),
            ("bg", "heroes"),
            ("board", "mine"),
        ] {
            let mut bad = sample();
            if let Value::Object(sub) = &mut bad[key] {
                sub.remove(field);
            }
            assert!(
                OverlayState::deserialize(&bad).is_err(),
                "{key}.{field}：子树里悬浮层读的必填字段照旧必填"
            );
        }
        let mut no_window = sample();
        no_window["hs"]["hsWindow"] = Value::Null;
        let ovl = OverlayState::deserialize(&no_window).expect("hsWindow 为 null");
        assert!(ovl.hs.hs_window.is_none(), "null 与契约一样为 None");
    }

    /// 二级投影的运行期防漂移守卫：精简结构按样例快照（悬浮层读的字段都有值；样例缺的两项在这里补上）解出来，与按契约
    /// 子 VM 解出来再同名搬的结果相同；精简结构的每个字段在契约子 VM 的序列化里都有同名键、值（形状）相同（嵌套精简结构
    /// 只核它声明的键）；从样例里删掉这个键，契约与精简结构「解得出 / 解不出」相同（必填 / 缺键取缺省的口径一致）。
    #[test]
    fn slim_fields_match_the_contract() {
        let mut v = sample();
        // 样例快照没有这两项（契约里是带 `default` 的新字段），补上才核得到线上名
        v["opp"]["oddsColumn"] = Value::Bool(true);
        v["deck"]["libDeckId"] = Value::String("lib-1".to_owned());
        v["cardsDb"]["revision"] = Value::from(7);
        for key in ["myHeroKeywords", "oppHeroKeywords"] {
            v["game"][key] = serde_json::json!([{"key": "marker.ELUSIVE"}]);
        }
        v["board"]["mine"][0]["keywords"] = serde_json::json!([{"key": "marker.RUSH"}]);
        v["board"]["mine"][0]["assemble"] =
            serde_json::json!({"en":["Combo:","Draw a card."],"zh":["连击：","抽一张牌。"]});
        check_slim::<CardsDbVM, CardsRevision>(&v, "/cardsDb", |c| CardsRevision {
            revision: c.revision,
        });
        check_slim::<AppSettings, OvlSettings>(&v, "/settings", settings_of);
        check_slim::<HsVM, OvlHs>(&v, "/hs", hs_of);
        check_slim::<MemReaderVM, OvlMemReader>(&v, "/hs/memReader", mem_reader_of);
        check_slim::<HsWindowVM, OvlHsWindow>(&v, "/hs/hsWindow", hs_window_of);
        check_slim::<GameVM, OvlGame>(&v, "/game", game_of);
        check_slim::<OppVM, OvlOpp>(&v, "/opp", opp_of);
        check_slim::<DeckVM, OvlDeck>(&v, "/deck", deck_of);
        check_slim::<BgVM, OvlBg>(&v, "/bg", bg_of);
        check_slim::<BgHeroVM, OvlBgHero>(&v, "/bg/heroes/0", bg_hero_of);
        check_slim::<BoardVM, OvlBoard>(&v, "/board", board_of);
        check_slim::<BoardMinionVM, OvlBoardMinion>(&v, "/board/mine/0", minion_of);
        check_slim::<ArenaOfferVM, OvlArenaOffer>(&v, "/hs/arenaOffer", arena_offer_of);
        check_slim::<ArenaOfferCard, OvlOfferCard>(&v, "/hs/arenaOffer/cards/0", offer_card_of);
        check_slim::<ArenaRedraftVM, OvlArenaRedraft>(&v, "/hs/arenaRedraft", arena_redraft_of);
        check_slim::<ArenaRedraftCardVM, OvlRedraftCard>(
            &v,
            "/hs/arenaRedraft/cards/0",
            redraft_card_of,
        );
        // 精简结构的缺省与契约相同（`OvlSettings` 是 TS 出厂值）
        assert_eq!(OvlSettings::default(), settings_of(AppSettings::default()));
        assert_eq!(OvlHs::default(), hs_of(HsVM::default()));
        assert_eq!(OvlGame::default(), game_of(GameVM::default()));
        assert_eq!(OvlOpp::default(), opp_of(OppVM::default()));
        assert_eq!(OvlDeck::default(), deck_of(DeckVM::default()));
        assert_eq!(OvlBg::default(), bg_of(BgVM::default()));
    }

    /// `slim` 序列化出的树是 `full` 的子树：对象逐键（`slim` 的 `null` 对应 `full` 缺键也算），数组逐项，其余值相等。
    fn wire_subset(slim: &Value, full: &Value) -> bool {
        match (slim, full) {
            (Value::Object(s), Value::Object(f)) => s
                .iter()
                .all(|(k, sv)| f.get(k).map_or(sv.is_null(), |fv| wire_subset(sv, fv))),
            (Value::Array(s), Value::Array(f)) => {
                s.len() == f.len() && s.iter().zip(f).all(|(a, b)| wire_subset(a, b))
            }
            _ => slim == full,
        }
    }

    fn check_slim<Full, Slim>(v: &Value, path: &str, copy_fields: fn(Full) -> Slim)
    where
        Full: DeserializeOwned + Serialize,
        Slim: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug,
    {
        let Some(Value::Object(sub)) = v.pointer(path) else {
            panic!("样例里 {path} 是对象");
        };
        let raw = Value::Object(sub.clone());
        let full = Full::deserialize(&raw).expect("契约子 VM");
        let slim = Slim::deserialize(&raw).expect("悬浮层精简结构");
        let Value::Object(full_wire) = serde_json::to_value(&full).expect("序列化") else {
            panic!("{path}：契约子 VM 序列化成对象");
        };
        let Value::Object(slim_wire) = serde_json::to_value(&slim).expect("序列化") else {
            panic!("{path}：精简结构序列化成对象");
        };
        assert_eq!(
            slim,
            copy_fields(full),
            "{path}：精简结构 = 契约子 VM 同名搬"
        );
        for (field, value) in &slim_wire {
            assert!(
                !value.is_null(),
                "{path}.{field}：样例里要有值，否则核不到线上名（夹具缺了就补上）"
            );
            assert!(
                full_wire.get(field).is_some_and(|f| wire_subset(value, f)),
                "{path}.{field}：契约子 VM 里同名、同形状"
            );
            let mut cut = sub.clone();
            cut.remove(field);
            let cut = Value::Object(cut);
            assert_eq!(
                Full::deserialize(&cut).is_ok(),
                Slim::deserialize(&cut).is_ok(),
                "{path}.{field}：缺键时必填 / 取缺省与契约一致"
            );
        }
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
