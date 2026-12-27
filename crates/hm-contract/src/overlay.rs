//! 悬浮层阶段机的渲染契约：`AppState.overlay`。
//!
//! 场景、等待与无卡组标记、面板及贴屏部件显隐、场景切换时的自动展开由 `hm_core::overlay_vm` 判定。
//!
//! 这里只放形状，外加两条不含业务计算的折叠键命名规则（[`spare_fold_key`](crate::overlay::spare_fold_key) / [`overlay_fold_family`](crate::overlay::overlay_fold_family)）：
//! 渲染层应用 [`OverlayVM::auto_expand`](crate::overlay::OverlayVM::auto_expand) 时要按族比对「本局已自动展开过」，而 `hm-ui` 只依赖本 crate。
//! 另有可交互矩形的点命中判定 [`OverlayRectVM::contains`](crate::overlay::OverlayRectVM::contains)（宿主穿透轮询用；固有方法须与类型同 crate）。
//!
//! # 与窗口级显隐的分工
//!
//! 窗口整扇显不显示归宿主窗口策略（`hm_domain::policy` 的 `overlay_should_show` / `overlay_scene_flags` /
//! `extra_panel_should_show`，作用在 Tauri 窗口上）；本 VM 只回答**窗口已在屏上时**窗口里哪块面板、
//! 哪个贴屏部件该出。热键收起（`overlay-hotkey` 的 `toggle-panel`，本局内有效、新一局复位）是渲染层的
//! 手动态，不进 VM：渲染层在 VM 的结论上再叠一层。

use serde::{Deserialize, Serialize};

/// 悬浮层页（`hm-ui` 的 `Page::Overlay`，悬浮层窗与独立面板窗）按序加载的样式表，`crates/hm-ui/static/styles/` 下的文件名，
/// 样式表的加载顺序。层叠结果取决于这个顺序：`hm-ui` 的引导按它插 `<link>`，
/// hm-contract 的 CSS 层叠 / 对比度用例（`tests/css_locks.rs`）按它算级联——放在契约里两边共用一份。不含业务计算，同本模块的折叠键命名规则。
pub const OVERLAY_STYLESHEETS: [&str; 3] = ["tokens.css", "components-overlay.css", "overlay.css"];

/// 悬浮层的可交互命中白名单。奥秘候选列表可以滚动。
/// `.ohm-chips .ohm-chip` 同理——对手手牌标记层的舞台是横跨客户区上缘的透明带，只有胶囊本身要能
/// 被点到，舞台宿主刻意不挂 `.panel`。冒烟按同一张表量 DOM 矩形、对拍宿主收到的矩形，放在契约里两边共用一份。
pub const OVERLAY_IGNORE_CLOSEST_SEL: &str = ".panel, .arena-draft-handle, .mulligan-handle, .ohm-handle, .secret-cands-grip, .discover-handle, .secret-cands-fold, .secret-cands-list, .ohm-chips .ohm-chip, .mulligan-bar, .mulligan-deck-drawer, .mulligan-card-stats, .mulligan-restore-pill, .discover-pills .discover-pill, .discover-card-stats, .arena-draft-card-stats, #counters-hub, #counter-ctx-menu, #hm-pool-tooltip[data-scroll='1'], #hm-pool-tooltip[data-bridged='1'], #legend-pop, .tools-pop:not(.hidden)";

/// 锁定态的命中矩形选择器：[`OVERLAY_IGNORE_CLOSEST_SEL`] 去掉 [`OVERLAY_DRAG_HANDLE_SELS`]（用例锁住派生关系）。
pub const OVERLAY_RECT_SEL_LOCKED: &str = ".panel, .secret-cands-fold, .secret-cands-list, .ohm-chips .ohm-chip, .mulligan-bar, .mulligan-deck-drawer, .mulligan-card-stats, .mulligan-restore-pill, .discover-pills .discover-pill, .discover-card-stats, .arena-draft-card-stats, #counters-hub, #counter-ctx-menu, #hm-pool-tooltip[data-scroll='1'], #hm-pool-tooltip[data-bridged='1'], #legend-pop, .tools-pop:not(.hidden)";

/// 舞台拖柄在锁定态淡出，且不上报命中矩形。
pub const OVERLAY_DRAG_HANDLE_SELS: &[&str] = &[
    ".arena-draft-handle",
    ".mulligan-handle",
    ".ohm-handle",
    ".secret-cands-grip",
    ".discover-handle",
];

/// 命中矩形上报被宿主拒绝后，同一份内容的补排等待（毫秒，第 n 次补排前等第 n 项）：宿主短暂繁忙时撑过约 1 s；
/// 项数即补排上限，用尽后一直拒绝时不再补排。
pub const OVERLAY_HIT_RESEND_BACKOFF_MS: [u64; 3] = [50, 200, 800];

/// 拖拽 / 拉伸松手、写入回包之后等宿主回显新落位的上限（毫秒）：超过即认为宿主没照写（拒写 / 夹取），回到设置值。
pub const OVERLAY_PENDING_ECHO_TIMEOUT_MS: u32 = 1_500;

/// 悬浮层 panic 自动重载的记账键（sessionStorage；值是统计窗内各次重载的 epoch ms 整数，逗号分隔）。键名不带点
/// （不像文案键）。
pub const OVERLAY_PANIC_RELOAD_KEY: &str = "hmOverlayPanicReloads";

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! overlay_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 悬浮层四场景：等待 / 调度 / 我方回合 / 对方回合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OverlayScene {
    /// 局外
    #[default]
    #[serde(rename = "wait")]
    Wait,
    /// 局内且 `turn ≤ 1`（调度手牌窗口）
    #[serde(rename = "mull")]
    Mull,
    #[serde(rename = "mine")]
    Mine,
    #[serde(rename = "opp")]
    Opp,
}

/// 卡组面板的阶段标记（`body[data-phase]` 的取值；`None` = 不挂标记）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayPhase {
    /// 局间等待：卡组面板换成等待卡
    #[serde(rename = "waiting")]
    Waiting,
    /// 局内没认出卡组（战棋局不进）
    #[serde(rename = "nodeck")]
    NoDeck,
}

/// 悬浮层折叠区块的固定键。
///
/// 备牌区另有按组的动态键 `spare:<ownerCardId>`（[`spare_fold_key`]），归 [`OverlayFoldKey::Spare`] 族
/// （[`overlay_fold_family`]）；动态键在 [`OVERLAY_FOLD_AUTO_EXEMPT`] 里，永不自动展开，所以不进本枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverlayFoldKey {
    /// 奥秘助手
    #[serde(rename = "secrets")]
    Secrets,
    /// 我方持续物
    #[serde(rename = "fxMine")]
    FxMine,
    /// 对方持续物
    #[serde(rename = "fxOpp")]
    FxOpp,
    #[serde(rename = "voidMine")]
    VoidMine,
    #[serde(rename = "voidOpp")]
    VoidOpp,
    #[serde(rename = "godfreyMine")]
    GodfreyMine,
    #[serde(rename = "godfreyOpp")]
    GodfreyOpp,
    /// 我方入场序
    #[serde(rename = "poMine")]
    PoMine,
    /// 对方入场序
    #[serde(rename = "poOpp")]
    PoOpp,
    /// 我方已使用 / 其他区
    #[serde(rename = "myOther")]
    MyOther,
    /// 备牌区（族基键）
    #[serde(rename = "spare")]
    Spare,
}

/// 固定折叠键全集；专家 / 锁定档的「全部展开」按此顺序处理。
pub const OVERLAY_FOLD_KEYS: [OverlayFoldKey; 11] = [
    OverlayFoldKey::Secrets,
    OverlayFoldKey::FxMine,
    OverlayFoldKey::FxOpp,
    OverlayFoldKey::VoidMine,
    OverlayFoldKey::VoidOpp,
    OverlayFoldKey::GodfreyMine,
    OverlayFoldKey::GodfreyOpp,
    OverlayFoldKey::PoMine,
    OverlayFoldKey::PoOpp,
    OverlayFoldKey::MyOther,
    OverlayFoldKey::Spare,
];

/// 跨局重置时预先登记为「本局已自动展开」的族：
/// 备牌默认展开、已使用 / 其他区默认收起，折叠态此后均只由用户说了算，场景切换永不替用户重新展开。
pub const OVERLAY_FOLD_AUTO_EXEMPT: [OverlayFoldKey; 2] =
    [OverlayFoldKey::Spare, OverlayFoldKey::MyOther];

impl OverlayFoldKey {
    /// 序列化名（= 渲染层折叠表的键）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            OverlayFoldKey::Secrets => "secrets",
            OverlayFoldKey::FxMine => "fxMine",
            OverlayFoldKey::FxOpp => "fxOpp",
            OverlayFoldKey::VoidMine => "voidMine",
            OverlayFoldKey::VoidOpp => "voidOpp",
            OverlayFoldKey::GodfreyMine => "godfreyMine",
            OverlayFoldKey::GodfreyOpp => "godfreyOpp",
            OverlayFoldKey::PoMine => "poMine",
            OverlayFoldKey::PoOpp => "poOpp",
            OverlayFoldKey::MyOther => "myOther",
            OverlayFoldKey::Spare => "spare",
        }
    }

    /// 反查固定键；动态键（`spare:<id>`）与未知键回 `None`。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        OVERLAY_FOLD_KEYS.into_iter().find(|k| k.as_str() == key)
    }
}

/// 备牌区折叠键族的前缀：每组一把钥匙 `spare:<ownerCardId>`。
const SPARE_FOLD_PREFIX: &str = "spare:";

/// 某一组备牌的折叠键。乐队经理 / 千变机甲可以同时存在多组，共用一把钥匙时
/// 折起其中一组，另外几组跟着一起没了。
#[must_use]
pub fn spare_fold_key(owner_card_id: &str) -> String {
    format!("{SPARE_FOLD_PREFIX}{owner_card_id}")
}

/// 折叠键所属的族：带后缀的动态键（`spare:<ownerCardId>`）归到基键 `spare` 下，
/// 其余键自成一族；前缀必须带冒号（一个恰好以 `spare` 开头的键不归 `spare` 族）。
#[must_use]
pub fn overlay_fold_family(key: &str) -> &str {
    if key.starts_with(SPARE_FOLD_PREFIX) {
        OverlayFoldKey::Spare.as_str()
    } else {
        key
    }
}

overlay_contract! {
    /// 全屏悬浮层里各面板 / 贴屏部件该不该出（窗口已在屏上的前提下；不含热键收起）。
    pub struct OverlayPanelsVM {
        /// 卡组面板：选秀期、面板在独立窗（extraWindows）、战棋局都不出
        pub deck: bool,
        /// 对手面板：同卡组面板，另看 showOpponentPanel
        pub opp: bool,
        /// 战棋面板：战棋局且 showBgPanel 未关；选秀期 / 面板在独立窗不出
        pub bg: bool,
        /// 竞技场三选一舞台（卡下评分 / 重抽 / 原因胶囊）：选秀进行中且不在对局
        pub arena_stage: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub arena_deck: bool,
        /// 贴屏奥秘候选浮窗的门：普通模式、悬浮层开着、对局中、showSecrets 开着（候选为空时照样不出）
        pub secret_cands: bool,
        /// 留牌贴牌舞台：调度期且候选（去掉幸运币）有 3–4 张
        pub mulligan_stage: bool,
        /// 对手手牌标记层：悬浮层与开关都开着、构筑对局中、对手有手牌
        pub opp_hand_markers: bool,
        /// 奥秘助手退到卡组面板：专家模式、showSecrets 开着、对手面板关着
        pub secrets_in_deck: bool,
    }
}

overlay_contract! {
    /// 独立面板窗（`?panel=`）里的口径。卡组 / 对手两扇窗里本面板恒显；整扇窗显不显示归宿主窗口策略
    /// （`policy::extra_panel_should_show`：选秀期只出竞技场窗、战棋局只出战棋窗）。
    pub struct OverlaySoloVM {
        /// 独立卡组窗的阶段标记（独立窗恒按可预览算）；对手 / 战棋 / 竞技场窗不挂标记
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_phase: Option<OverlayPhase>,
        /// 独立战棋窗里的战棋面板：战棋局且 showBgPanel 未关
        pub bg: bool,
        /// 独立竞技场窗里的三选一列表面板：选秀进行中且不在对局
        pub arena: bool,
    }
}

overlay_contract! {
    /// 悬浮层阶段机（`AppState.overlay`）：宿主每帧按本帧对局态、`hs` 与设置算好下发。
    ///
    /// 全部字段都是本帧事实的纯函数（不读时钟、不带帧间状态）：内容不变时热帧去重照常生效。
    /// 「每个折叠键本局只自动展开一次」的帧间记账留在渲染层（见 [`OverlayVM::auto_expand`]）。
    pub struct OverlayVM {
        /// 本帧场景：局外 wait；局内 turn ≤ 1 为 mull，否则按 myTurn 分 mine / opp
        pub scene: OverlayScene,
        /// 本局标识（matchStartedAt|inGame）：变了就是新一局，渲染层清空本局已自动展开集、折叠态回默认
        pub match_key: String,
        /// 结算画面：对局刚结束（胜负已出）、炉石仍停在 GAMEPLAY——保留这一局的牌表与结果行
        pub settling: bool,
        /// 全屏层卡组面板的阶段标记（只在预览开着时挂）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub phase: Option<OverlayPhase>,
        /// 全屏层各面板 / 贴屏部件的显隐
        pub panels: OverlayPanelsVM,
        /// 独立面板窗里的口径
        pub solo: OverlaySoloVM,
        /// 本帧场景与设置要自动展开的折叠键（未扣本局已展开的）：渲染层只对本局尚未自动展开过的键置展开并登记
        pub auto_expand: Vec<OverlayFoldKey>,
        /// 留牌贴牌舞台的逐格评分：panels.mulliganStage 为真时给；要读 meta，由宿主帧装配叠上
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mulligan: Option<crate::overlay_stage::MulliganStageVM>,
        /// 对手手牌标记层的逐张胶囊：panels.oppHandMarkers 为真时给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hand_markers: Option<crate::overlay_stage::OppHandMarkersVM>,
        /// Live log revision used to refresh an open card-detail grid.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub power_revision: Option<u64>,
        /// 炉石失焦且用户关闭后台记牌器：前端据此同时抑制留牌驻留与发现舞台浮出其他应用窗口。
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub trackers_in_background: bool,
    }
}

/* ───────────── 悬浮层 ↔ 宿主的命令入参与事件载荷 ─────────────
 *
 * WASM 悬浮层（`hm-ui`）与宿主共用这一份：宿主按 `OverlayHotkeyPayload` 序列化 `overlay-hotkey` 事件；`overlay-set-ignore`
 * 的入参宿主不按 `OverlayIgnoreRequest` 反序列化，由校验器（`hm_domain::ipc_validate`）逐字段取值后落成 `OverlayRectVM`，
 * 改这里的字段名或形状要同步改校验器（`hm-app` `policy.rs` 的用例锁住）。
 */

/// 可交互矩形（`overlay-set-ignore` 入参的一项）：逻辑像素、相对悬浮层左上角。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct OverlayRectVM {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl OverlayRectVM {
    /// 点是否落在矩形内（左闭右开，与 CSS 命中一致）。
    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// `overlay-set-ignore` 的入参（命令参数名 `payload`）：`ignore` 是 webview 自己的命中结论，
/// `rects` 是宿主命中测试的权威依据。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OverlayIgnoreRequest {
    pub ignore: bool,
    pub rects: Vec<OverlayRectVM>,
    /// The visible opponent play list and its open card grid also receive clicks while locked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct_rects: Vec<OverlayRectVM>,
    /// Request of the visible played-card pool, for dismissals received by the game window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_pool: Option<u64>,
}

/// 全局热键推给悬浮层的动作（`overlay-hotkey` 事件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayHotkeyAction {
    ToggleLock,
    TogglePanel,
    NextDeck,
}

/// `overlay-hotkey` 事件载荷：`panel` 只在 `toggle-panel` 时有意义，取值 `deck` / `opp` /
/// `bg` / `arena`（宿主 `policy::ExtraPanel::name`）。这里收成字符串：别的动作带了认不出的 `panel` 时照收
/// 渲染层仅在 `toggle-panel` 分支对 `panel` 做白名单校验。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayHotkeyPayload {
    pub action: OverlayHotkeyAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 序列化名与 `as_str` 逐项一致、`from_key` 能反查全部固定键（同 `names` 模块的口径）。
    #[test]
    fn fold_key_names_roundtrip() {
        for key in OVERLAY_FOLD_KEYS {
            let json = serde_json::to_value(key).expect("序列化");
            assert_eq!(json, serde_json::Value::from(key.as_str()));
            assert_eq!(OverlayFoldKey::from_key(key.as_str()), Some(key));
        }
        assert_eq!(OverlayFoldKey::from_key("spare:ETC_080"), None);
        assert_eq!(OverlayFoldKey::from_key(""), None);
    }

    /// 按组生成动态备牌键，查询所属折叠族时归到基键 `spare`。
    #[test]
    fn spare_fold_key_and_family() {
        assert_eq!(spare_fold_key("ETC_080"), "spare:ETC_080");
        assert_eq!(overlay_fold_family("spare:ETC_080"), "spare");
        assert_eq!(overlay_fold_family("spare"), "spare");
        // 其余键就是自己一族（不能把 poMine / secrets 误并进来）
        assert_eq!(overlay_fold_family("poMine"), "poMine");
        assert_eq!(overlay_fold_family("secrets"), "secrets");
        // 前缀必须带冒号：一个恰好以 spare 开头的键不归 spare 族
        assert_eq!(
            overlay_fold_family("spareSomethingElse"),
            "spareSomethingElse"
        );
    }

    /// 线上字面量：场景 / 阶段 / 折叠键采用约定字符串；可选字段缺省不写出。
    #[test]
    fn wire_literals_and_omitted_optionals() {
        let vm = OverlayVM {
            scene: OverlayScene::Opp,
            match_key: "1700000000000|1".to_string(),
            phase: Some(OverlayPhase::NoDeck),
            auto_expand: vec![OverlayFoldKey::Secrets, OverlayFoldKey::FxMine],
            ..OverlayVM::default()
        };
        let v = serde_json::to_value(&vm).expect("序列化");
        assert_eq!(v["scene"], "opp");
        assert_eq!(v["matchKey"], "1700000000000|1");
        assert_eq!(v["phase"], "nodeck");
        assert_eq!(v["autoExpand"], serde_json::json!(["secrets", "fxMine"]));
        assert_eq!(v["panels"]["arenaStage"], false);
        assert!(
            v["solo"].get("deckPhase").is_none(),
            "缺省的 deckPhase 不写出：{v}"
        );
        let back: OverlayVM = serde_json::from_value(v).expect("反序列化");
        assert_eq!(back, vm);
        let waiting = serde_json::to_value(OverlayPhase::Waiting).expect("序列化");
        assert_eq!(waiting, "waiting");
        assert_eq!(
            serde_json::to_value(OverlayScene::default()).expect("序列化"),
            "wait"
        );
    }

    /// `overlay-hotkey` 载荷与 `overlay-set-ignore` 入参的字段与线上字面量。
    #[test]
    fn overlay_ipc_payload_wire_shapes() {
        let p = OverlayHotkeyPayload {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some("opp".to_string()),
        };
        assert_eq!(
            serde_json::to_string(&p).expect("序列化"),
            r#"{"action":"toggle-panel","panel":"opp"}"#
        );
        let lock = OverlayHotkeyPayload {
            action: OverlayHotkeyAction::ToggleLock,
            panel: None,
        };
        assert_eq!(
            serde_json::to_string(&lock).expect("序列化"),
            r#"{"action":"toggle-lock"}"#,
            "panel 缺省不写出"
        );
        let next: OverlayHotkeyPayload =
            serde_json::from_str(r#"{"action":"next-deck"}"#).expect("反序列化");
        assert_eq!(next.action, OverlayHotkeyAction::NextDeck);
        assert!(serde_json::from_str::<OverlayHotkeyPayload>(r#"{"action":"nextDeck"}"#).is_err());
        let req = OverlayIgnoreRequest {
            direct_rects: Vec::new(),
            played_pool: None,
            ignore: false,
            rects: vec![OverlayRectVM {
                x: 1.0,
                y: 2.0,
                w: 3.0,
                h: 4.0,
            }],
        };
        assert_eq!(
            serde_json::to_value(&req).expect("序列化"),
            serde_json::json!({ "ignore": false, "rects": [{ "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0 }] })
        );
    }

    /// 锁定态命中矩形选择器 = 白名单按 `, ` 拆开后去掉三枚拖柄；三枚拖柄都在白名单里（否则解锁态拖不动）。
    #[test]
    fn locked_rect_selector_is_the_whitelist_minus_drag_handles() {
        let all: Vec<&str> = OVERLAY_IGNORE_CLOSEST_SEL.split(", ").collect();
        assert_eq!(
            OVERLAY_DRAG_HANDLE_SELS,
            &[
                ".arena-draft-handle",
                ".mulligan-handle",
                ".ohm-handle",
                ".secret-cands-grip",
                ".discover-handle",
            ]
        );
        for h in OVERLAY_DRAG_HANDLE_SELS {
            assert!(all.contains(h), "{h} 不在白名单里");
        }
        let derived: Vec<&str> = all
            .iter()
            .copied()
            .filter(|s| !OVERLAY_DRAG_HANDLE_SELS.contains(s))
            .collect();
        assert_eq!(OVERLAY_RECT_SEL_LOCKED, derived.join(", "));
    }

    /// 矩形点命中左闭右开：左 / 上边算在内，右 / 下边不算。
    #[test]
    fn rect_contains_is_half_open() {
        let r = OverlayRectVM {
            x: 10.0,
            y: 20.0,
            w: 30.0,
            h: 40.0,
        };
        assert!(r.contains(10.0, 20.0));
        assert!(r.contains(39.5, 59.5));
        assert!(!r.contains(40.0, 30.0));
        assert!(!r.contains(20.0, 60.0));
        assert!(!r.contains(9.5, 30.0));
        assert!(!r.contains(20.0, 19.5));
    }
}
