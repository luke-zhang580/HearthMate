//! 主窗投影 [`MainState`]：主窗包的整帧解码类型（体积规约 W-10；w-size 报告 §3.6 / §7 R-2）。
//!
//! 宿主每帧发的是整份 `hm_contract::types::AppState`（32 个顶层字段，含悬浮层专属的阶段机 / 面板 VM 与对局态
//! 子树）；主窗各页只读其中 14 个。`MainState` 只声明这 14 个：字段名、serde 口径与 `AppState` 逐一相同
//! （`camelCase`；`Option` 缺键即 `None`，非 `Option` 缺键即整帧解不出、退回合帧闸门），帧里其余的键由 serde
//! 按未知字段跳过——它们的子 VM 反序列化代码不再被主窗包引用，LTO 一并剥掉。页面照旧
//! `ctx.state.with(|s| s.as_ref().map(|s| s.settings.…))`，读的字段名不变。
//!
//! **二级投影**：`settings` / `hs` / `cards_db` / `opp` / `game` / `cloud` / `status.health` 使用主窗精简结构（`frame/slim.rs`），
//! 只含主窗直接读取的字段，字段名、类型、serde 口径照抄契约。设置表单按键读取的其余字段保留在 `settings_json`，
//! 避免同一份设置同时做完整类型解码与 JSON 保留。其余顶层字段的类型与 `AppState` 相同。
//!
//! 保留的字段与读点（逐页核对 @ d19e0e53；「设置页」指批 3 迁移的 `#tab-settings`，对照 TS `appSettings.ts`）：
//!
//! | 字段 | 读点 |
//! | --- | --- |
//! | `seq` | 页面不读；帧身份（合帧器按原始 JSON 的 `seq` 去重，这里留作单测 / 排查用，一个整数） |
//! | `arena_revision` | 竞技场页 `ArenaFrame`（记录刷新） |
//! | `matches_revision` | 卡组页 `DeckFrame`、卡组库 `LibFrame` / 行统计、战绩页 `FetchFrame` |
//! | `lang` | 交付时切 `Tr`（`state::apply_delivery`）；壳（`<html lang>` / 标题、语言快捷切换）、状态页、侧栏恢复通知、卡组库、组卡器 `lang_key`、竞技场、战绩页、卡牌大图卡图语言；设置页 |
//! | `settings` | 壳（`ui_mode` / `last_seen_version`）、皮肤注入、状态页（HTTP 悬浮层、预览开关）、首启（`onboarding_done` / 悬浮层开关 / `counter_modes`）、侧栏、卡组库 / 环境卡组 / 原型矩阵（`cloud_stats_enabled`）、竞技场（`memory_reader_enabled` / `cloud_stats_enabled`）、战绩页（`streamer_mode` / `show_session`）；设置页整页 |
//! | `hs`（[`MainHs`]） | 壳（`app_version` / `update_available`）、关于、状态页（`http_overlay_ready`）、组卡器（`card_sets_degraded`）、竞技场（`arena_offer` / `arena_redraft` / `arena_season`）；设置页（`http_overlay_ready` / `update_source_configured` / `hotkey_register_error` / `hotkey_register_failures` / `hs_path_rejected` / `app_version`）；壳的战绩没存上提示（`lost_matches`，C8）；状态页侧栏首启旧版凭据提示（`obs_secret_issue` / `twitch_secret_issue`，M7） |
//! | `cards_db`（[`MainCardsDb`]） | 卡组页 / 卡组库（分析缓存的卡库代次：`revision` / `status` / `locale` / `count` / `build`）、复盘卡牌缓存（`revision`）、组卡器 `lang_key`（`locale`） |
//! | `deck`（[`MainDeck`]） | 卡组页（牌表、备牌、剩余张数、来源与战绩）、卡组库（「保存当前卡组」看 `code`） |
//! | `opp`（[`MainOpp`]） | 卡组页（`deck_imported`）；设置页主播模式乐观脱敏（读写 `name`） |
//! | `game`（[`MainGame`]） | 卡组页（`game_type` / `is_arena` / `my_class` / `format_type` / `in_game` / `result`）、组卡器（`my_class`）、战绩页（`result`） |
//! | `session` | 战绩页「今日会话」卡 |
//! | `cloud`（[`MainCloud`]） | 竞技场（`arena_classes` / `degraded`） |
//! | `status` | 壳（`arena_context`）、侧栏（`health` / `onboarding` / 恢复通知）、状态页整页（`page`）、首启（`onboarding`）、「我已重启」回退行 |
//! | `skin` | 批 3 皮肤单源：`crate::skin` 改读宿主 `SkinFrameVM`、设置页皮肤编辑器 |
//!
//! 去掉的字段（主窗零引用；TS 主窗渲染层同样不读）：`i18n`（交付帧里恒为空表，字典另走 `Tr`，见 `state` 模块头）；
//! 对局态子树 `secrets` / `grave` / `board` / `counters` / `effects` / `discover` / `bg` / `bg_pool`；meta 统计
//! `meta_stats` / `meta_stats_sources` / `meta_stats_sample`；悬浮层专属 `overlay` / `counter_badges` /
//! `arena_draft` / `opp_panel` / `deck_panel` / `bg_panel`。
//!
//! **设置的原始 JSON**（[`MainState::settings_json`]，r13 w3-size-r13）：设置页的依赖规则 / 档位 / 行值按 camelCase 键名取值，
//! 要一份 `AppSettings` 线上形状的映射。此前设置页每帧把 `settings` 整份再序列化一遍（`AppSettings: Serialize` 只为这一处
//! 链进主窗包）；现在交付时把帧里的 `settings` 子树原样拿走（[`Frame::keep_raw`]，按值移出、不拷贝），只把数规整成
//! `AppSettings` 序列化会给的形态（[`settings_wire_map`]），两者逐键相等（单测锁住）。不进 serde：投影字段、线上键都不变。
//!
//! 维护：`AppState` 增删顶层字段时 `tests::every_app_state_field_is_classified` 失败——主窗要读就加进
//! `MainState`（类型照抄 `AppState`，并在上表补读点），不读就加进 `DROPPED`。字段类型与 `AppState` 不一致时
//! `tests::project` 编不过。精简结构：字段名或类型与契约子 VM 不一致时 `tests::project`（`same_name!` 逐字段
//! 同名搬）编不过；线上名、形状、「必填 / 缺省」与契约不一致时 `tests::slim_fields_match_the_contract` 失败。
//! 主窗要读这几个子树里的新字段：照抄契约字段加进 `slim.rs`，`same_name!` 列表同步补上。

use std::sync::Arc;

use hm_contract::skin::SkinFrameVM;
use hm_contract::types::SessionRecapVM;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::state::Frame;

mod slim;

#[cfg(test)]
pub use slim::MainHealth;
pub use slim::{
    MainArenaRun, MainCard, MainCardsDb, MainCloud, MainDeck, MainDeckAnalysis, MainDeckStats,
    MainDeckStatsBatchReply, MainGame, MainHs, MainMatchSummary, MainOpp, MainSettings,
    MainSideboard, MainStatus,
};

/// 主窗投影：`AppState` 里主窗读的 14 个顶层字段（读点见模块头）。字段文档见 `AppState` 同名字段。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
// 单测要按线上名列出投影字段（`every_app_state_field_is_classified`）；产品代码不序列化整帧
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(rename_all = "camelCase")]
pub struct MainState {
    pub seq: i64,
    pub arena_revision: i64,
    pub matches_revision: i64,
    pub lang: String,
    pub settings: MainSettings,
    pub hs: MainHs,
    pub cards_db: MainCardsDb,
    pub deck: Option<MainDeck>,
    pub opp: MainOpp,
    pub game: MainGame,
    pub session: Option<SessionRecapVM>,
    pub cloud: Option<MainCloud>,
    pub status: Option<MainStatus>,
    pub skin: Option<SkinFrameVM>,
    /// 完整设置的线上形状（camelCase 键 → 值，与契约 `AppSettings` 的序列化逐键相等；见模块头）。
    /// 不是帧里的键：交付时由 [`Frame::keep_raw`] 填，单测里手搭的帧为空表。
    #[serde(skip)]
    pub settings_json: Arc<Map<String, Value>>,
}

impl Frame for MainState {
    // 投影的 14 个顶层键（线上名，按 `AppState` 声明序；契约单源，宿主按同一张表裁主窗投影的订阅，r14-frame-keys）
    const KEYS: &'static [&'static str] = &hm_contract::ipc::MAIN_PROJECTION_KEYS;
    const AUDIENCE: Option<&'static str> = Some(hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN);

    fn lang(&self) -> &str {
        &self.lang
    }

    /// 在帧树上按字段手写解：与本结构体的 derive 同成败、同值（单测对拍），
    /// derive 版只留给单测。
    fn decode(frame: &Value) -> Result<Self, serde_json::Error> {
        crate::tree_de::main_state(frame)
    }

    fn keep_raw(&mut self, frame: Value) {
        if let Value::Object(mut frame) = frame {
            if let Some(Value::Object(settings)) = frame.remove("settings") {
                self.settings_json = Arc::new(settings_wire_map(settings));
            }
        }
    }
}

/// `AppSettings` 里的整数（`i64`）键；其余的数（含位置 / 尺寸等嵌套对象里的）全是 `f64`。
/// `tests::settings_wire_map_equals_serialized_settings` 按 `AppSettings` 的序列化结果核对这张表。
const SETTINGS_INT_KEYS: [&str; 4] = [
    "httpOverlayPort",
    "onboardingStep",
    "overlayHintsSeen",
    "settingsVersion",
];

/// 帧里的 `settings` 对象 → `AppSettings` 序列化会给的形态：`f64` 键上写成整数字面量的数（经 JS 往返的帧——`get-state`
/// 回包、事件回落——里 `1.0` 会变成 `1`）改成浮点数，与宿主契约的 `serde_json::to_value(&AppSettings)` 逐键相等。
fn settings_wire_map(mut settings: Map<String, Value>) -> Map<String, Value> {
    for (key, value) in &mut settings {
        if !SETTINGS_INT_KEYS.contains(&key.as_str()) {
            floats_in(value);
        }
    }
    settings
}

/// 把 `value` 里所有的数改成浮点形态（数值不变）。
fn floats_in(value: &mut Value) {
    match value {
        Value::Number(n) if !n.is_f64() => {
            if let Some(f) = n.as_f64() {
                *value = Value::from(f);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(floats_in),
        Value::Object(map) => map.values_mut().for_each(floats_in),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{
        AppSettings, AppState, CardsDbVM, CloudVM, DeckVM, GameVM, HsVM, OppVM, StatusHealthVM,
        StatusVM,
    };
    use serde::de::DeserializeOwned;
    use serde::Serialize;
    use serde_json::{Map, Value};

    const SAMPLE: &str = include_str!("../../../hm-core/tests/fixtures/appstate.sample.json");

    /// 投影中去掉的 `AppState` 顶层键（线上名）。
    const DROPPED: [&str; 18] = [
        "i18n",
        "secrets",
        "grave",
        "board",
        "counters",
        "effects",
        "discover",
        "bg",
        "bgPool",
        "metaStats",
        "metaStatsSources",
        "metaStatsSample",
        "overlay",
        "counterBadges",
        "arenaDraft",
        "oppPanel",
        "deckPanel",
        "bgPanel",
    ];

    /// 契约子 VM → 主窗精简结构，逐字段**同名**搬：`same_name!(h => MainHs { a, b })` 展开成
    /// `MainHs { a: h.a, b: h.b }`（按值拿，`h` 是拥有所有权的契约值）。结构体字面量不带 `..`，精简结构的字段一个
    /// 都不能漏；契约里没有同名字段、或类型不同，都编不过（二级投影的编译期防漂移守卫）。
    macro_rules! same_name {
        ($src:ident => $slim:ident { $($field:ident),+ $(,)? }) => {
            $slim { $($field: $src.$field),+ }
        };
    }

    fn hs_of(h: HsVM) -> MainHs {
        same_name!(h => MainHs {
            app_version,
            hs_path_rejected,
            update_available,
            update_source_configured,
            hotkey_register_error,
            http_overlay_ready,
            arena_season,
            arena_offer,
            card_sets_degraded,
            arena_redraft,
            hotkey_register_failures,
            lost_matches,
            obs_secret_issue,
            twitch_secret_issue,
        })
    }

    fn opp_of(o: OppVM) -> MainOpp {
        same_name!(o => MainOpp { name, deck_imported })
    }

    fn game_of(g: GameVM) -> MainGame {
        same_name!(g => MainGame {
            in_game,
            game_type,
            format_type,
            my_class,
            result,
            is_arena,
        })
    }

    fn cards_db_of(d: CardsDbVM) -> MainCardsDb {
        same_name!(d => MainCardsDb { revision, status, locale, count, build })
    }

    fn settings_of(s: AppSettings) -> MainSettings {
        same_name!(s => MainSettings {
            overlay_enabled, overlay_preview, overlay_opacity, counter_modes, show_session,
            http_overlay_enabled, http_overlay_port, cloud_stats_enabled, memory_reader_enabled,
            streamer_mode, skin_preset, skin_base, skin_bg_mode, skin_bg_color, skin_bg_image,
            skin_bg_mask, skin_bg_blur, skin_bg_fit, skin_accent, skin_class_scheme,
            skin_semantic_scheme, skin_advanced_json, onboarding_done, ui_mode,
            prev_settings_snapshot, last_seen_version,
        })
    }

    fn cloud_of(c: CloudVM) -> MainCloud {
        same_name!(c => MainCloud { degraded, arena_classes })
    }

    fn deck_of(d: DeckVM) -> MainDeck {
        MainDeck {
            name: d.name,
            source: d.source,
            code: d.code,
            total_remaining: d.total_remaining,
            hand_size: d.hand_size,
            cards: d.cards.into_iter().map(card_of).collect(),
            created_cards: d.created_cards,
            unknown_count: d.unknown_count,
            sideboards: d
                .sideboards
                .into_iter()
                .map(|s| MainSideboard {
                    owner_card_id: s.owner_card_id,
                    owner_name: s.owner_name,
                    cards: s.cards.into_iter().map(card_of).collect(),
                })
                .collect(),
            record: d.record,
        }
    }

    fn card_of(c: hm_contract::types::CardVM) -> MainCard {
        same_name!(c => MainCard { card_id, name, cost, rarity, initial, remaining, premium })
    }

    fn health_of(h: StatusHealthVM) -> MainHealth {
        same_name!(h => MainHealth { kind, pill })
    }

    fn status_of(s: StatusVM) -> MainStatus {
        MainStatus {
            health: health_of(s.health),
            arena_context: s.arena_context,
            page: s.page,
            onboarding: s.onboarding,
        }
    }

    /// 整帧契约 → 投影（逐字段搬）：字段类型与 `AppState` 不一致时这里编不过；精简子树经上面的同名搬。
    fn project(a: &AppState) -> MainState {
        MainState {
            seq: a.seq,
            arena_revision: a.arena_revision,
            matches_revision: a.matches_revision,
            lang: a.lang.clone(),
            settings: settings_of(a.settings.clone()),
            hs: hs_of(a.hs.clone()),
            cards_db: cards_db_of(a.cards_db.clone()),
            deck: a.deck.clone().map(deck_of),
            opp: opp_of(a.opp.clone()),
            game: game_of(a.game.clone()),
            session: a.session.clone(),
            cloud: a.cloud.clone().map(cloud_of),
            status: a.status.clone().map(status_of),
            skin: a.skin.clone(),
            settings_json: Arc::default(),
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
        let main = MainState::deserialize(&v).expect("主窗投影");
        assert_eq!(main, project(&full));
        // 样例里保留的 Option 字段都有值，上面的比较才覆盖得到它们的线上名
        assert!(main.deck.is_some() && main.session.is_some() && main.cloud.is_some());
        assert!(main.status.is_some() && main.skin.is_some());
    }

    /// `AppState` 的每个顶层键要么进投影、要么在 `DROPPED`，两边不重叠（`AppState` 新增字段必须在这里归类）。
    #[test]
    fn every_app_state_field_is_classified() {
        let full = AppState::deserialize(&sample()).expect("整帧契约");
        let all = serde_json::to_value(&full).expect("序列化");
        let all = all.as_object().expect("对象");
        let rest: Map<String, Value> = all
            .iter()
            .filter(|(k, _)| !DROPPED.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let main =
            MainState::deserialize(&Value::Object(rest.clone())).expect("去掉 DROPPED 照样解得出");
        assert_eq!(main, project(&full), "保留字段没有落进 DROPPED");
        let kept = serde_json::to_value(&main).expect("序列化");
        let mut kept: Vec<&String> = kept.as_object().expect("对象").keys().collect();
        let mut rest: Vec<&String> = rest.keys().collect();
        kept.sort();
        rest.sort();
        assert_eq!(kept, rest, "AppState 顶层键 = 投影字段 ⊔ DROPPED");
        // 宿主按 MAIN_PROJECTION_KEYS 裁主窗订阅：MainState 新增字段忘了登记键表，宿主就不发它（同悬浮层「合帧键集 = 投影字段」）
        let mut keys: Vec<&str> = hm_contract::ipc::MAIN_PROJECTION_KEYS.to_vec();
        keys.sort_unstable();
        let kept: Vec<&str> = kept.iter().map(|k| k.as_str()).collect();
        assert_eq!(keys, kept, "主窗字段集 = MAIN_PROJECTION_KEYS");
        assert!(
            DROPPED.iter().all(|k| all.contains_key(*k)),
            "DROPPED 里没有 AppState 已经删掉的键"
        );
    }

    /// 悬浮层专属 / 主窗不读的子树形状不对时，主窗照样解帧（整帧契约会整帧拒收）；主窗要读的字段坏了照旧拒收。
    #[test]
    fn dropped_subtrees_do_not_gate_the_main_window() {
        let mut v = sample();
        v["counters"] = Value::String("not-a-counters-vm".to_owned());
        v["bgPanel"] = Value::Bool(true);
        assert!(AppState::deserialize(&v).is_err());
        let main = MainState::deserialize(&v).expect("主窗不读的子树不挡帧");
        assert_eq!(main.seq, 17);

        let mut bad = sample();
        bad["game"] = Value::Null;
        assert!(
            MainState::deserialize(&bad).is_err(),
            "主窗读的字段照旧必填"
        );

        // 二级投影：主窗读的子树里不读的字段坏了也不挡帧；读的必填字段照旧必填
        let mut v = sample();
        v["opp"]["deck"] = Value::Bool(true);
        v["hs"]["loopHealth"] = Value::String("not-a-loop-health-vm".to_owned());
        v["game"]["turn"] = Value::Null;
        assert!(AppState::deserialize(&v).is_err());
        assert!(
            MainState::deserialize(&v).is_ok(),
            "子树里主窗不读的字段不挡帧"
        );
        let mut bad = sample();
        if let Value::Object(game) = &mut bad["game"] {
            game.remove("inGame");
        }
        assert!(
            MainState::deserialize(&bad).is_err(),
            "子树里主窗读的必填字段照旧必填"
        );
    }

    #[test]
    fn status_keeps_display_facts_and_skips_unused_health_inputs() {
        let original = sample();
        let expected = crate::tree_de::main_state(&original).expect("有效帧");
        let mut value = original.clone();
        for field in [
            "err",
            "warn",
            "unknown",
            "rows",
            "groups",
            "firstErr",
            "firstWarn",
            "firstUnknown",
        ] {
            value["status"]["health"][field] = serde_json::json!({"unused": true});
        }
        assert!(AppState::deserialize(&value).is_err());
        assert_eq!(
            crate::tree_de::main_state(&value).expect("展示字段仍完整"),
            expected
        );
        assert_eq!(
            MainState::deserialize(&value).expect("投影 derive"),
            expected
        );

        for path in [
            "/status/health/kind",
            "/status/health/pill/key",
            "/status/page/rows",
            "/status/onboarding/steps",
        ] {
            let mut value = original.clone();
            *value.pointer_mut(path).expect("样例展示字段") = Value::Bool(false);
            assert!(
                crate::tree_de::main_state(&value).is_err(),
                "必读字段 {path}"
            );
            assert!(
                MainState::deserialize(&value).is_err(),
                "投影 derive {path}"
            );
        }
    }

    /// 二级投影的运行期防漂移守卫：精简结构按样例快照（这些子树里主窗读的字段都有值）解出来，与按契约子 VM
    /// 解出来再同名搬的结果相同；精简结构的每个字段在契约子 VM 的序列化里都有同名键、值（形状）相同；从样例里删掉
    /// 这个键，契约与精简结构「解得出 / 解不出」相同（必填 / 缺键取缺省的口径一致）。
    #[test]
    fn slim_fields_match_the_contract() {
        check_slim::<HsVM, MainHs>("hs", hs_of);
        check_slim::<OppVM, MainOpp>("opp", opp_of);
        check_slim::<GameVM, MainGame>("game", game_of);
        check_slim::<CardsDbVM, MainCardsDb>("cardsDb", cards_db_of);
        check_slim::<AppSettings, MainSettings>("settings", settings_of);
        check_slim::<CloudVM, MainCloud>("cloud", cloud_of);
        check_slim::<DeckVM, MainDeck>("deck", deck_of);
        check_slim::<StatusVM, MainStatus>("status", status_of);
        check_slim::<StatusHealthVM, MainHealth>("status/health", health_of);
        assert_eq!(MainSettings::default(), settings_of(AppSettings::default()));
    }

    fn check_slim<Full, Slim>(key: &str, copy_fields: fn(Full) -> Slim)
    where
        Full: DeserializeOwned + Serialize,
        Slim: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug,
    {
        let v = sample();
        let v = v.pointer(&format!("/{key}")).expect("样例子树");
        let Value::Object(sub) = v else {
            panic!("样例里 {key} 是对象");
        };
        let full = Full::deserialize(v).expect("契约子 VM");
        let slim = Slim::deserialize(v).expect("主窗精简结构");
        let Value::Object(full_wire) = serde_json::to_value(&full).expect("序列化") else {
            panic!("{key}：契约子 VM 序列化成对象");
        };
        let Value::Object(slim_wire) = serde_json::to_value(&slim).expect("序列化") else {
            panic!("{key}：精简结构序列化成对象");
        };
        assert_eq!(
            slim,
            copy_fields(full),
            "{key}：精简结构 = 契约子 VM 同名搬"
        );
        assert!(!slim_wire.is_empty(), "{key}：精简结构至少一个字段");
        for (field, value) in &slim_wire {
            assert!(
                !value.is_null(),
                "{key}.{field}：样例里要有值，否则核不到线上名（夹具缺了就补上）"
            );
            assert!(
                full_wire
                    .get(field)
                    .is_some_and(|full| projection_matches(full, value)),
                "{key}.{field}：契约子 VM 里同名、同形状"
            );
            let mut cut = sub.clone();
            cut.remove(field);
            let cut = Value::Object(cut);
            assert_eq!(
                Full::deserialize(&cut).is_ok(),
                Slim::deserialize(&cut).is_ok(),
                "{key}.{field}：缺键时必填 / 取缺省与契约一致"
            );
        }
    }

    fn projection_matches(full: &Value, slim: &Value) -> bool {
        match (full, slim) {
            (Value::Object(full), Value::Object(slim)) => slim.iter().all(|(key, value)| {
                full.get(key)
                    .is_some_and(|full| projection_matches(full, value))
            }),
            (Value::Array(full), Value::Array(slim)) => {
                full.len() == slim.len()
                    && full
                        .iter()
                        .zip(slim)
                        .all(|(full, slim)| projection_matches(full, slim))
            }
            _ => full == slim,
        }
    }

    /// 浮点数里值为整数的写成整数字面量（`JSON.stringify` 的口径：`1.0` → `1`）。
    fn js_numbers(value: &mut Value) {
        match value {
            Value::Number(n) => {
                if let Some(f) = n.as_f64().filter(|f| n.is_f64() && f.fract() == 0.0) {
                    *value = Value::from(f as i64);
                }
            }
            Value::Array(items) => items.iter_mut().for_each(js_numbers),
            Value::Object(map) => map.values_mut().for_each(js_numbers),
            _ => {}
        }
    }

    /// 交付时留下的 `settings_json` 与此前设置页每帧做的 `serde_json::to_value(&settings)` 逐键相等：宿主直出的字节
    /// （Channel）与经 JS 往返的形态（`get-state` 回包 / 事件回落：整数值的浮点数丢了 `.0`）两种来源都成立；整数键表
    /// 与 `AppSettings` 的 `i64` 字段一致。
    #[test]
    fn settings_wire_map_equals_serialized_settings() {
        let mut v = sample();
        // 样例里把 f64 键与嵌套位置都放成整数值，JS 往返才会丢 `.0`
        v["settings"]["overlayScale"] = Value::from(1.0);
        v["settings"]["overlayPosDeck"] = serde_json::json!({ "x": -1.0, "y": 40.0 });
        let typed = AppSettings::deserialize(&v["settings"]).expect("样例设置");
        let Value::Object(expected) = serde_json::to_value(&typed).expect("序列化") else {
            panic!("设置序列化成对象");
        };
        for js in [false, true] {
            let mut frame = v.clone();
            if js {
                js_numbers(&mut frame);
                assert!(
                    frame["settings"]["overlayScale"].is_u64(),
                    "夹具确实丢了 .0"
                );
            }
            let mut main = MainState::deserialize(&frame).expect("主窗投影");
            assert!(main.settings_json.is_empty(), "解码本身不填");
            main.keep_raw(frame);
            assert_eq!(*main.settings_json, expected, "js = {js}");
            assert_eq!(main.settings, settings_of(typed.clone()));
        }
        let ints: Vec<&str> = expected
            .iter()
            .filter(|(_, v)| v.is_i64() || v.is_u64())
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(
            ints, SETTINGS_INT_KEYS,
            "整数键表与 AppSettings 的 i64 字段一致"
        );

        let mut no_settings = MainState::default();
        no_settings.keep_raw(Value::Null);
        assert!(no_settings.settings_json.is_empty());
    }
}
