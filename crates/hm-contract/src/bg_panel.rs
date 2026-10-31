//! 悬浮层战棋面板的渲染契约（WASM 批 5 O-05；台账 `ir2/raw/C.md` §1.1 O-05 行）：`AppState.bgPanel` 与置顶命令
//! `bg-pin` 的入参 / 回包。
//!
//! 此前战棋面板「环境行出不出、商店哪几张补三连 / 命中置顶、英雄血量与云端场均怎么写、对手那一列取谁的盘面、随从池
//! 种族 chips 怎么排、今日战棋看哪个桶、名次分布怎么摘要、饰品 / 黑暗赠礼候选够不够样本（本机 3 次 / 云端 100 样本）」
//! 全在渲染层（`src/renderer/src/overlayBg.ts` + `overlayBg/*.ts`、`src/shared/overlay/bg.ts`、`src/shared/bgTribes.ts`），
//! 本局置顶还存在渲染层的模块内存里（全屏层与独立战棋窗各一份）。批 5 起由宿主（`hm_core::bg::panel`）按同一口径判定、
//! 随帧下发 [`BgPanelVM`]（只发悬浮层类窗口）；本局置顶挪进宿主（战棋会话），读写经类型化命令 `bg-pin`
//! （[`BgPinRequest`] / [`BgPinReply`]）。
//!
//! # 与 `BgVM` / `BgPoolVM` 的分工
//!
//! 原样画的数据（英雄身份 / 血量 / 等级 / 名次、阵容、异常 / 我方饰品 / 差一张三连、随从池档位与「余 n」）照旧读
//! `AppState.bg` 与低频分片 `bgPool`；本 VM 只放要判定 / 拼接的派生，按下标或 cardId 与它们对齐，不复制卡牌数组——
//! 「上次战斗」对手那一列例外：那份盘面要从八个英雄里挑，挑出来的那份随 VM 带上（最多 7 张）。
//!
//! # 仍留在渲染层的
//!
//! 折叠 / 展开态（随从池、等级手风琴、「上次战斗」）、随从池当前选中的种族（视图状态；生效值与筛选用本模块的
//! [`bg_pool_effective_race`] / [`bg_pool_race_matches`]）、血线之外的几何、悬停延时、键值表「键」的取词裁剪
//! （今日战棋的 [`BgSessionMetricVM::label_key`]：[`BgSessionMetricVM::label_template`] 为 `true` 时文案模板去掉 `{n}` 与尾部 `×`）。
//!
//! 只放纯类型与两条不含业务计算的筛选规则（同 [`crate::overlay`] 的例外）：`hm-ui` 只依赖本 crate。

use serde::{Deserialize, Serialize};

use crate::bg::{BgBoardSnapVM, BgOfferKind, BgPoolMinionVM, SessionBgBucket};
use crate::deck_panel::PanelAlertVM;
use crate::presentation::UiText;

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`：`Option` 字段导出为 TS 可选字段）。
macro_rules! bg_panel_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/* ───────────────────────────── 枚举 ───────────────────────────── */

/// 置顶的一类（TS `'minion' | 'race'`）；商店 chip 的置顶命中也用它（随从本身被置顶 / 它的种族被置顶）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgPinKind {
    #[default]
    #[serde(rename = "minion")]
    Minion,
    #[serde(rename = "race")]
    Race,
}

/// `bg-pin` 的动作：翻转一项置顶 / 开关「记住置顶」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgPinOp {
    #[default]
    #[serde(rename = "toggle")]
    Toggle,
    #[serde(rename = "remember")]
    Remember,
}

/// 头部胶囊的种类（类名 `bg-sub-<kind>`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgSubChipKind {
    /// 回合（`game.turn` 折成游戏回合）
    #[default]
    #[serde(rename = "turn")]
    Turn,
    /// 我方酒馆等级
    #[serde(rename = "tier")]
    Tier,
    /// 当前金币
    #[serde(rename = "gold")]
    Gold,
    /// 本局神祇的实际攻击力 / 生命值
    #[serde(rename = "deity")]
    Deity,
}

/// 英雄名次 tile 的色档（类名 `bg-place <tone>`）：第 1 名 / 前四（Duo 前二）/ 其余。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgPlaceTone {
    #[serde(rename = "top1")]
    Top1,
    #[serde(rename = "top4")]
    Top4,
    #[default]
    #[serde(rename = "bottom")]
    Bottom,
}

/// 「上次战斗」一列取谁的盘面：`mine` = `bg.myCombatBoard`，`myTeammate` / `oppTeammate` = `bg.duoBoards.*.board`，
/// `opp` = [`BgLastCombatVM::opp_board`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub enum BgCombatSide {
    #[default]
    #[serde(rename = "mine")]
    Mine,
    #[serde(rename = "myTeammate")]
    MyTeammate,
    #[serde(rename = "opp")]
    Opp,
    #[serde(rename = "oppTeammate")]
    OppTeammate,
}

/* ───────────────────────────── 通用件 ───────────────────────────── */

bg_panel_contract! {
    /// 键值提示的一行（`setTipKv` 的 `[键, 值]`）。
    pub struct BgKvRowVM {
        pub key: UiText,
        pub value: UiText,
    }
}

bg_panel_contract! {
    /// 键值提示（`setTipKv(el, rows, title)`）；`rows` 为空时是只有标题的普通提示（`setTip(el, title)`）。
    pub struct BgKvTipVM {
        pub title: UiText,
        pub rows: Vec<BgKvRowVM>,
    }
}

bg_panel_contract! {
    /// 生效的置顶（TS `currentBgPins()` + `bgPinsRemembered()`）。
    pub struct BgPinsVM {
        /// 置顶随从（根 id：剥 CORE_ / VAN_ 与金色 _G），按置顶顺序
        pub minions: Vec<String>,
        /// 置顶种族（战棋部落口径：MECHANICAL 记成 MECH），按置顶顺序
        pub races: Vec<String>,
        /// 「记住置顶」开着：上面两份来自设置（跨局）；关着时来自宿主内存里的本局置顶
        pub remember: bool,
    }
}

bg_panel_contract! {
    /// 一枚种族 chip（部落条 / 随从池筛选条共用）。
    pub struct BgRaceChipVM {
        /// 种族原名（随从池筛选的取值）
        pub race: String,
        /// 显示名：`race.<race>`，字典里没有时写原名
        pub text: UiText,
        /// 该种族被置顶（随从池 chip 挂 `.pinned`；部落条恒 false）
        pub pinned: bool,
    }
}

/* ───────────────────────────── 头部 / 环境区 ───────────────────────────── */

bg_panel_contract! {
    /// 头部「回合 · 酒馆 · 金币」的一枚胶囊（TS `renderBgSub`，D2-30 #4）：缺哪项就不出哪一枚。
    pub struct BgSubChipVM {
        pub kind: BgSubChipKind,
        pub text: UiText,
        /// 保留优先级：放不下时从小的开始摘（回合 1 < 酒馆 2 < 金币 3）
        pub prio: i64,
    }
}

bg_panel_contract! {
    /// 部落条（TS `tribesForDisplay`）：权威的本局可用部落优先，否则按已见随从推导。
    pub struct BgTribesVM {
        /// 标签：权威 `bg.tribes`，推导 `bg.races`
        pub label: UiText,
        /// 推导口径的说明（`bg.racesApprox`），标签与整行都挂；权威口径缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
        /// 按已见随从推导（行挂 `.approx`）
        pub approx: bool,
        /// 部落 chips，按名字排序（白名单外的不出，`ALL` 不出）
        pub races: Vec<BgRaceChipVM>,
    }
}

bg_panel_contract! {
    /// 商店里的一张（TS `renderBgEnvRow` 商店段；与 `bg.shop` 逐下标对齐）。
    pub struct BgShopChipVM {
        pub card_id: String,
        pub name: String,
        /// 补齐「差一张三连」（挂 `.want`）
        pub want: bool,
        /// 置顶命中（挂 `.pinned`）：随从本身被置顶为 minion，它的种族被置顶为 race；都没有时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pin: Option<BgPinKind>,
        /// 提示：`bg.shopTriple` 与 `bg.pin.shopMinion` / `bg.pin.shopRace` 以 ` · ` 连接；都没有时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tip: Option<UiText>,
    }
}

bg_panel_contract! {
    /// 环境区（TS `renderBgEnvRow`）。异常 / 我方饰品 / 差一张三连三行的数据就是 `bg.anomaly` / `bg.myTrinkets` /
    /// `bg.triplesNear`（有就出、原样画），这里只放要判定 / 拼接的几项。
    pub struct BgEnvVM {
        /// 部落条；没有可显示的部落时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tribes: Option<BgTribesVM>,
        /// 商店 chips；空 = 商店行不出
        pub shop: Vec<BgShopChipVM>,
        /// 对手 MMR 一行（`bg.oppMmr`，只按昵称匹配上的套 `misc.withNote` 标疑似），` · ` 连接；无数据时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_mmr: Option<UiText>,
    }
}

bg_panel_contract! {
    /// 生命曲线行（TS `fillBgHpCurve`，D2-30 #4）：画布 100×28（preserveAspectRatio=none），点串按画布算好。
    pub struct BgHpCurveVM {
        /// 我方折线的 points
        pub mine_points: String,
        /// 对手折线的 points；任何一个回合都没有对手值时缺省（不画对手线、图例不出对手项）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_points: Option<String>,
        /// 图例「我方」项（`bg.myBoard` + 最新值）
        pub mine_legend: UiText,
        /// 图例「对手」项（`bg.oppBoard` + 最新的对手值）；没有对手线时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_legend: Option<UiText>,
        /// 键值表：标题 `bg.hpCurve`，最近 8 个回合 [回合标签, 「我方 / 对手」或「我方」]
        pub tip: BgKvTipVM,
    }
}

/* ───────────────────────────── 候选（英雄 / 饰品 / 黑暗赠礼） ───────────────────────────── */

bg_panel_contract! {
    /// 选人阶段候选的一行（TS `renderBgHeroPicks`；与 `bg.heroPicks` 逐下标对齐）。
    pub struct BgHeroPickRowVM {
        pub hero_card_id: String,
        pub name: String,
        /// 「场均 · 前四 · 冠军 · 样本」；没有云端场均时写 `bg.heroPickNoData`
        pub stat: UiText,
    }
}

bg_panel_contract! {
    /// 饰品 / 黑暗赠礼候选的一行（TS `renderBgOffer`；与 `bg.offer.candidates` 逐下标对齐）。
    pub struct BgOfferRowVM {
        pub card_id: String,
        /// 名字，同时是悬停全文（黑暗赠礼：`名字 · 礼品名`，礼品认不出写 `bg.offer.giftUnknown`）
        pub label: UiText,
        /// 云端一栏（关 / 无数据 / `Firestone · 场均 · 选取率 · 样本 · 样本少`）
        pub cloud: UiText,
        /// 本机一栏（没见过 / 不足 3 次只报次数 / `本机 · 场均 · 选取率 · 次数`）
        pub mine: UiText,
        /// 本机一栏没见过或不足 3 次（挂 `.low`）
        pub mine_low: bool,
    }
}

bg_panel_contract! {
    /// 饰品 / 黑暗赠礼选择时刻的候选块（TS `renderBgOffer`）：选择窗口关着（没有候选）时缺省。
    pub struct BgOfferPanelVM {
        pub kind: BgOfferKind,
        /// 标题：`bg.offer.trinket` / `bg.offer.darkGift`
        pub title: UiText,
        /// 标题提示：云统计开 = `bg.offer.hint{mmr,time}`，关 = `bg.offer.hintCloudOff`
        pub hint: UiText,
        pub rows: Vec<BgOfferRowVM>,
    }
}

/* ───────────────────────────── 英雄列表 ───────────────────────────── */

bg_panel_contract! {
    /// 名次 tile（第 1 名画星，其余画名次数字，数字读 `bg.heroes[i].place`）。
    pub struct BgPlaceVM {
        pub tone: BgPlaceTone,
        /// `matches.bgPlace{n}`
        pub tip: UiText,
    }
}

bg_panel_contract! {
    /// 酒馆等级胶囊的派生（等级数字读 `bg.heroes[i].techLevel`）。
    pub struct BgHeroTierVM {
        /// 最近一次升本的游戏回合（胶囊右侧小字）；没升过时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_up_round: Option<i64>,
        /// 提示：标题 `bg.tier{n}`；升过本时带全部历史 [`T<档>`, `bg.turnLabel{n}`]
        pub tip: BgKvTipVM,
    }
}

bg_panel_contract! {
    /// Firestone 公开场均胶囊（设置开启且有有限的场均时才有）。
    pub struct BgHeroCloudVM {
        /// `cloud.avgPlace{n: 两位小数}`
        pub text: UiText,
        /// 「前四 · 冠军 · 样本 · 切片」以 ` · ` 连接（前四 / 冠军只在有限数时出）
        pub tip: UiText,
    }
}

bg_panel_contract! {
    /// 交手阵容浮层里的一段历史（按回合倒序最近 3 次，只在交手 2 次以上时出）。
    pub struct BgRecentBoardVM {
        /// `bg.heroes[i].boards` 的下标
        pub index: i64,
        /// `bg.turnLabel{n: 游戏回合}`
        pub label: UiText,
    }
}

bg_panel_contract! {
    /// 悬停展开的交手阵容（TS 英雄行的 `.bg-last-board`）：既没有 `lastBoard` 也没有 `boards` 时缺省。
    pub struct BgHeroBoardVM {
        /// 最新一次阵容：缺省 = 画 `lastBoard`；有值 = 画 `boards[latest]`（lastBoard 为空时取回合最大的那份）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub latest: Option<i64>,
        /// 最近几次的历史（随从名以 ` · ` 连接，空盘写「—」）
        pub recent: Vec<BgRecentBoardVM>,
        /// 交手次数 `bg.encounters{n}`
        pub encounters: UiText,
    }
}

bg_panel_contract! {
    /// 英雄列表一行的派生（TS `renderBgMain` 英雄行段；与 `bg.heroes` 逐下标对齐）。
    pub struct BgHeroRowVM {
        pub hero_card_id: String,
        /// 名次 tile；名次未解析时缺省（不建 tile）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub place: Option<BgPlaceVM>,
        /// 血量文案：有护甲写 `生命+护甲`，否则只写生命
        pub hp_text: String,
        /// 有效生命（生命 + 护甲）低于 15（挂 `.low`）
        pub hp_low: bool,
        /// 酒馆等级胶囊；等级未知时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tier: Option<BgHeroTierVM>,
        /// 云端场均胶囊；没有有限的场均时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud: Option<BgHeroCloudVM>,
        /// 已获得饰品名（` · ` 连接），整行与名字的键值提示用（键 `bg.trinkets`，标题是英雄名）；没有时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub trinkets: Option<String>,
        /// 悬停展开的交手阵容
        #[serde(skip_serializing_if = "Option::is_none")]
        pub board: Option<BgHeroBoardVM>,
    }
}

/* ───────────────────────────── 上次战斗 / 今日战棋 ───────────────────────────── */

bg_panel_contract! {
    /// 「上次战斗」的一列（标题；盘面按 `side` 取）。
    pub struct BgCombatColumnVM {
        pub side: BgCombatSide,
        /// 列标题：`bg.myBoard` / `bg.myTeammateBoard · 英雄名` / `bg.oppBoard · 英雄名` / `bg.oppTeammateBoard · 英雄名`，
        /// 盘面带回合时再接 ` · bg.turnLabel{n}`
        pub title: UiText,
    }
}

bg_panel_contract! {
    /// 「上次战斗」区块（TS `renderBgLastCombatSection`）：我方与对手都没有盘面时整块缺省。
    pub struct BgLastCombatVM {
        /// 对手那一列的盘面（最近交手 → 下个对手 → 任一有盘英雄 → lastBoard）；都没有时缺省（列照出、写「—」）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_board: Option<BgBoardSnapVM>,
        /// 列，页面顺序：我方、我方队友、对手、对手队友（Duo 队友列只在有冻结盘面时出）
        pub columns: Vec<BgCombatColumnVM>,
    }
}

bg_panel_contract! {
    /// 今日战棋的一项（TS `bgSessionBits` 的一项）：行内 `fmt(labelKey, {n: value})`；键值表的键 = 文案模板去掉 `{n}` 与尾部 `×`。
    ///
    /// 「键 + 值」行的下发形状与卡组面板「今日」胶囊的 [`crate::deck_panel::SessionPillRowVM`] 统一（r13，NEW-r10-panels-02）：
    /// `labelKey` + `labelTemplate`（缺省 = 键值表的键直接 `t(labelKey)`；`true` = `labelKey` 是带 `{n}` 的行内短句，键值表的键
    /// 按 TS `tLabel` 裁剪）。本表四项都是短句，恒给 `true`。
    pub struct BgSessionMetricVM {
        /// 文案键：单人 `session.bgAvg` / `bgTop1` / `bgTop4` / `bgRating`，Duo `session.duoAvg` / `duoTop1` / `duoTop2` / `duoRating`
        pub label_key: String,
        /// 值（JS `String(n)`；段位变化带正号）
        pub value: String,
        /// 键文案是带 `{n}` 占位的行内短句：键值表的键去掉 `{n}` 与句尾的 `×` 再修剪（空串时回退原文；TS `overlayBg/session.ts`
        /// 的 `label`、`overlayHud.ts` 的 `tLabel`）；同 [`crate::deck_panel::SessionPillRowVM::label_template`]（r13 追加，恒 `true`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label_template: Option<bool>,
    }
}

bg_panel_contract! {
    /// 战棋面板顶部「今日战棋」一行（TS `renderBgSessionRecap`）：今日会话关着 / 今天没打战棋 / 该桶四项全缺时缺省（收起）。
    pub struct BgSessionLineVM {
        pub bucket: SessionBgBucket,
        /// 行内文案（有值的几项以 ` · ` 连接）
        pub text: UiText,
        /// 有值的几项（页面顺序），键值表逐行（标题 `session.title`）
        pub metrics: Vec<BgSessionMetricVM>,
        /// 名次分布（`1×2 · 3×1`），只进键值表（键 `session.bgPlaces`）；全 0 / 缺省时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub places: Option<String>,
    }
}

/* ───────────────────────────── 随从池 ───────────────────────────── */

bg_panel_contract! {
    /// 随从池「已置顶」分组的一行（TS `bgPoolPinnedMinions`：按置顶顺序，本局池里没有的跳过）。
    pub struct BgPoolPinnedVM {
        /// 该随从所在的酒馆等级（行的宝石）
        pub tier: i64,
        /// 池里的原 cardId
        pub card_id: String,
    }
}

bg_panel_contract! {
    /// 随从池的置顶 / 种族派生（TS `renderBgPoolSection`）；池本体（等级档 / 随从 / 余 n）仍是低频分片 `bgPool`。
    pub struct BgPoolPanelVM {
        /// 种族筛选 chips（池里出现过的种族原名，按名字排序；「全部」按钮不在内），`pinned` = 该种族被置顶
        pub races: Vec<BgRaceChipVM>,
        /// 「已置顶」分组；空 = 不出分组
        pub pinned: Vec<BgPoolPinnedVM>,
        /// 挂 `.pinned` 的随从行（随从本身或它的任一种族被置顶），池里的原 cardId、池序
        pub pinned_rows: Vec<String>,
        /// 图钉按钮按下态（随从本身被置顶），池里的原 cardId、池序
        pub pinned_minions: Vec<String>,
    }
}

/* ───────────────────────────── 整块 ───────────────────────────── */

bg_panel_contract! {
    /// 战棋面板（`AppState.bgPanel`，WASM 批 5 O-05）：本帧有战棋 VM 时宿主按 `bg` / `bgPool` / `session` / `game` /
    /// 设置 / 本局置顶算好下发，只发悬浮层类窗口。面板显不显示归 `AppState.overlay.panels.bg`。
    pub struct BgPanelVM {
        /// 头部胶囊（页面顺序：回合、酒馆、金币）
        pub sub: Vec<BgSubChipVM>,
        /// 金币胶囊的说明（金币 · 下回合额外 · 血宝石）；没有金币时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub gold_tip: Option<UiText>,
        /// 环境区；异常 / 饰品 / 部落 / 三连 / 血线 / 商店 / MMR 全无时缺省（整块不出）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub env: Option<BgEnvVM>,
        /// 生命曲线行；没有曲线时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hp_curve: Option<BgHpCurveVM>,
        /// 选人阶段候选表；没有候选时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_picks: Option<Vec<BgHeroPickRowVM>>,
        /// 饰品 / 黑暗赠礼候选块
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offer: Option<BgOfferPanelVM>,
        /// 英雄行（与 `bg.heroes` 逐下标对齐；英雄列表为空时渲染层画等待卡）
        pub heroes: Vec<BgHeroRowVM>,
        /// 「上次战斗」区块
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_combat: Option<BgLastCombatVM>,
        /// 「今日战棋」一行
        #[serde(skip_serializing_if = "Option::is_none")]
        pub session: Option<BgSessionLineVM>,
        /// 生效的置顶
        pub pins: BgPinsVM,
        /// 随从池的置顶 / 种族派生；本帧没有随从池时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pool: Option<BgPoolPanelVM>,
        /// 告警行（IR-F-07，TS `overlayBg.ts` `renderBgAlert`，`#bg-alert`）：「整局视图可能不可信」三条——本地玩家未解析（err）/
        /// 追赶丢事件（warn）/ 日志摄入异常（err），口径与卡组面板告警行的同名三条单源（`ingestAlertKeys`），已按紧要程度排好
        ///（渲染层同卡组面板：上行第一条、其余计入「+n」）；一条都没有时缺省 = 收起告警行（r13 追加，NEW-r10-panels-06）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub alerts: Option<Vec<PanelAlertVM>>,
    }
}

/* ───────────────────────────── `bg-pin`（类型化命令） ───────────────────────────── */

bg_panel_contract! {
    /// `bg-pin` 的入参（通道入参名 `payload`）：`toggle` 带 `kind` + `id`，`remember` 带 `on`；缺了回 `invalid`。
    pub struct BgPinRequest {
        pub op: BgPinOp,
        /// toggle：置顶哪一类
        #[serde(skip_serializing_if = "Option::is_none")]
        pub kind: Option<BgPinKind>,
        /// toggle：随从 cardId（金卡 / CORE_ 前缀按根 id 归一）或种族名（MECHANICAL 记成 MECH）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub id: Option<String>,
        /// remember：打开 / 关掉「记住置顶」
        #[serde(skip_serializing_if = "Option::is_none")]
        pub on: Option<bool>,
    }
}

bg_panel_contract! {
    /// `bg-pin` 的成功回包；失败走信封 `{ ok: false, error }`（`invalid` 入参不对 / `write` 设置没写成 / `forbidden` 越权）。
    pub struct BgPinReply {
        #[cfg_attr(feature = "ts-export", ts(type = "true"))]
        pub ok: bool,
        /// 这次之后生效的置顶：宿主写完后在设置串行闸内重读的「提交时快照」，与随后那一帧的 `bgPanel.pins` 同口径（同键被更晚
        /// 到达的写覆盖时即那次写的值，r13）
        pub pins: BgPinsVM,
        /// 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub apply_errors: Option<Vec<String>>,
    }
}

/* ───────────────────────────── 随从池筛选（`hm-ui` 直接调） ───────────────────────────── */

/// 随从池筛选的生效种族（TS `bgPoolSelectedRace` + CR-20 回落）：没选 / 选了「全部」（`ALL`）/ 选中的种族不在本局池里
/// （轮空：筛选跨局保留，上局选的种族这局可能没有）都回 `None`，即「全部」。
#[must_use]
pub fn bg_pool_effective_race<'a>(
    selected: Option<&'a str>,
    races: &[BgRaceChipVM],
) -> Option<&'a str> {
    let race = selected.filter(|r| !r.is_empty() && *r != "ALL")?;
    races
        .iter()
        .any(|chip| chip.race.as_str() == race)
        .then_some(race)
}

/// 一只随从是否留在当前筛选里（TS `bgPoolFilterMinions`）：`None`（全部）恒留；否则按种族原名精确比对（不归一，同 TS）。
#[must_use]
pub fn bg_pool_race_matches(minion: &BgPoolMinionVM, race: Option<&str>) -> bool {
    race.is_none_or(|r| minion.races.iter().any(|x| x.as_str() == r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chip(race: &str) -> BgRaceChipVM {
        BgRaceChipVM {
            race: race.to_string(),
            text: UiText::raw(race),
            pinned: false,
        }
    }

    /// overlayBgPoolDom「CR-20：上局选中的种族在新局轮空时回落『全部』」与对照用例的口径：选中的种族本局仍在时保持。
    #[test]
    fn effective_race_falls_back_to_all_when_absent() {
        let races = [chip("BEAST"), chip("DEMON")];
        assert_eq!(bg_pool_effective_race(Some("MURLOC"), &races), None);
        assert_eq!(bg_pool_effective_race(Some("BEAST"), &races), Some("BEAST"));
        assert_eq!(bg_pool_effective_race(Some("ALL"), &races), None);
        assert_eq!(bg_pool_effective_race(Some(""), &races), None);
        assert_eq!(bg_pool_effective_race(None, &races), None);
    }

    #[test]
    fn race_filter_matches_raw_names() {
        let minion = BgPoolMinionVM {
            card_id: "BG_X".to_string(),
            name: "x".to_string(),
            races: vec!["MECHANICAL".to_string(), "BEAST".to_string()],
            ..BgPoolMinionVM::default()
        };
        assert!(bg_pool_race_matches(&minion, None));
        assert!(bg_pool_race_matches(&minion, Some("BEAST")));
        assert!(
            !bg_pool_race_matches(&minion, Some("MECH")),
            "TS 按原名比对，不做部落归一"
        );
    }

    /// 线上字面量：枚举与 TS 渲染层读的字符串一致；可选字段缺省不写出；入参缺 `op` 不成立。
    #[test]
    fn wire_literals_and_request_shape() {
        assert_eq!(
            serde_json::to_value(BgPinKind::Race).expect("序列化"),
            "race"
        );
        assert_eq!(
            serde_json::to_value(BgCombatSide::OppTeammate).expect("序列化"),
            "oppTeammate"
        );
        assert_eq!(
            serde_json::to_value(BgPlaceTone::Top4).expect("序列化"),
            "top4"
        );
        assert_eq!(
            serde_json::to_value(BgSubChipKind::Gold).expect("序列化"),
            "gold"
        );
        let req: BgPinRequest =
            serde_json::from_value(json!({ "op": "toggle", "kind": "minion", "id": "BG_A_G" }))
                .expect("入参");
        assert_eq!(req.op, BgPinOp::Toggle);
        assert_eq!(req.kind, Some(BgPinKind::Minion));
        assert_eq!(req.id.as_deref(), Some("BG_A_G"));
        assert_eq!(req.on, None);
        let remember: BgPinRequest =
            serde_json::from_value(json!({ "op": "remember", "on": true })).expect("入参");
        assert_eq!(remember.on, Some(true));
        assert!(serde_json::from_value::<BgPinRequest>(json!({ "kind": "race" })).is_err());
        let panel = serde_json::to_value(BgPanelVM::default()).expect("序列化");
        assert!(panel.get("env").is_none(), "缺省的 env 不写出：{panel}");
        assert_eq!(panel["pins"]["remember"], json!(false));
        assert_eq!(panel["heroes"], json!([]));
    }
}
