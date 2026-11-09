//! 原型命令的回包：原型对阵矩阵与原型库刷新（差异报告、应用、回退）。

use super::*;

/* ───────────── 原型对阵矩阵（`get-archetype-matrix`，原 `hm_data::archetypes::matrix` / `db`） ───────────── */

/// 当前生效的原型库文件来自哪里（界面如实显示来源，刷新后可撤销）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchetypeOrigin {
    /// 没有任何可用文件（库为空）。
    #[default]
    None,
    /// 随包 `data/archetypes.json`（人工策展）。
    Bundled,
    /// 用户目录里手工放的 `archetypes.json`。
    User,
    /// 用户目录里由应用内「刷新原型库」确认写入的文件（带 `_source` 标记）。
    Refreshed,
}

ipc_contract! {
    /// 对阵矩阵（`get-archetype-matrix` 的返回，裸对象）。
    pub struct ArchetypeMatrix {
        /// 列：我的卡组。
        pub decks: Vec<ArchetypeMatrixDeck>,
        /// 行：对手原型（按场次降序，「未识别」在最后）。
        pub rows: Vec<ArchetypeMatrixRow>,
        /// 进入统计的构筑 PvP 对局数。
        pub total: i64,
        /// 其中判出了原型的。
        pub identified: i64,
        /// 其中原型来自升级后一次性重判的。
        pub backfilled: i64,
        /// 统计范围：`active` / `all`（含归档）。
        pub scope: String,
        /// 当前原型库（界面写明来源与补丁号）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub library: Option<ArchetypeLibraryInfo>,
    }
}

ipc_contract! {
    /// 当前生效的原型库。
    pub struct ArchetypeLibraryInfo {
        pub origin: ArchetypeOrigin,
        /// 原型条目数。
        pub count: i64,
        /// 标注的补丁号（如 `36.6`）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub patch: Option<String>,
    }
}

ipc_contract! {
    /// 矩阵的一列（一套卡组，同牌表的多个卡组码已合并）。
    pub struct ArchetypeMatrixDeck {
        /// 牌表指纹（解不出时是卡组码原文；没有卡组码时是 `name:<卡组名>`；都没有为空串）。
        pub key: String,
        /// 最近一局用的卡组名。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        /// 我方职业（最近一局）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        /// 这套卡组在范围内的场次。
        pub games: i64,
        /// 「其他卡组」合并列。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub other: Option<bool>,
    }
}

ipc_contract! {
    /// 矩阵的一行（一个对手原型；`id` 为空串 = 未识别）。
    pub struct ArchetypeMatrixRow {
        pub id: String,
        /// 当前原型库里的名字；库里没有这个 id 时就是 id；未识别行为空串（界面给文案）。
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        /// 这一行合计。
        pub total: MatchSummaryBucket,
        /// 与 `decks` 逐列对齐。
        pub cells: Vec<MatchSummaryBucket>,
        /// 其中升级后重判的局数。
        pub backfilled: i64,
        /// 与 `cells` 逐格对齐的展示投影（胜率 / 色阶）。宿主恒给。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cell_views: Option<Vec<ArchetypeCellVM>>,
        /// 合计列的展示投影（同上）。宿主恒给。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub total_view: Option<ArchetypeCellVM>,
    }
}

/* ───────────── 原型库刷新（`refresh-archetypes`，原 `hm_data::archetypes::draft` / `refresh`） ───────────── */

/// 云端切片。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSlice {
    pub format: String,
    pub rank: String,
    pub time: String,
}

/// 将新增的一个原型（已转成正式条目的形状）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAddition {
    pub id: String,
    pub cloud_id: i64,
    pub klass: String,
    pub name: String,
    pub core_cards: Vec<DraftAdditionCard>,
    pub total_games: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winrate: Option<f64>,
    /// 因与同职业已有原型重叠而去掉的核心卡；没有时缺省、不写出。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_overlap: Option<Vec<String>>,
}

/// [`DraftAddition::core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAdditionCard {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub per_game: f64,
}

/// 云端有、本地没有、但没法直接收录的原型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSkipped {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
    pub reason: DraftSkipReason,
}

/// [`DraftSkipped::reason`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DraftSkipReason {
    /// 明细没拉到（没有核心卡可用）。
    Detail,
    /// 核心卡多数职业推不出来（并列或全中立）。
    Class,
    /// 去掉与同职业已有原型重叠的牌后不足 `DRAFT_MIN_CORE_CARDS` 张（`hm_data::archetypes::draft`）。
    Cores,
    /// 拼出来的条目过不了加载器校验。
    Invalid,
}

/// 对账报告。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeDiffReport {
    /// 本地条目在云端 top 中找不到同名者——环境版本可能已翻篇。
    pub likely_stale: Vec<StaleLocal>,
    /// 云端 top 中本地没有的原型——候选新增。
    pub missing_locally: Vec<MissingLocal>,
    /// 本地 `coreCards` 里 HSJSON 查不到的 id——多半是笔误或已轮换。
    pub unknown_core_cards: Vec<UnknownCoreCard>,
}

/// [`ArchetypeDiffReport::likely_stale`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleLocal {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_en: Option<String>,
}

/// [`ArchetypeDiffReport::missing_locally`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingLocal {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
}

/// [`ArchetypeDiffReport::unknown_core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnknownCoreCard {
    pub archetype_id: String,
    pub card_id: String,
}

/// `refresh-archetypes { action: "draft" }` 的报告：草稿（`archetypes.draft.json`）去掉候选库本体
/// `library` 与 `_draft` / `_comment` 两个文件内标记，加 `ok: true`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshReport {
    /// 恒 `true`（渲染层按 `ok` 区分成功报告与失败信封）
    pub ok: bool,
    /// 候选库内容的摘要（确认时核对：界面看到的就是要写入的）。
    pub draft_id: String,
    pub generated_at: i64,
    pub source: String,
    pub slice: DraftSlice,
    /// 刷新前原型库标注的补丁号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_patch: Option<String>,
    /// 上游当前构筑补丁号（写进候选库的 `patch`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_patch: Option<String>,
    /// 刷新前的原型数。
    pub local_count: i64,
    /// 这次看了云端多少个原型。
    pub cloud_count: i64,
    pub report: ArchetypeDiffReport,
    pub additions: Vec<DraftAddition>,
    pub skipped: Vec<DraftSkipped>,
    /// 明细拉取失败的云端原型 id。
    pub detail_failures: Vec<i64>,
}

/// `refresh-archetypes { action: "apply" }` 成功：写入了几个新增原型、写入后的原型库条目数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshApplied {
    /// 恒 `true`
    pub ok: bool,
    pub added: i64,
    pub count: i64,
}

/// `refresh-archetypes { action: "revert" }` 成功：撤销后生效的原型库来源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshReverted {
    /// 恒 `true`
    pub ok: bool,
    pub origin: ArchetypeOrigin,
}

/// `refresh-archetypes` 的回包：三种动作各自的成功形状，或失败信封（`cloudDisabled` /
/// `cardsNotReady` / `fetchFailed` / `writeFailed` / `noDraft` / `stale` / `invalid` / `notRefreshed` /
/// `forbidden`）。`untagged`，线上字节即各变体本身。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[expect(
    clippy::large_enum_variant,
    reason = "一次性 IPC 回包，按值即发即弃；装箱只多一层间接，收益为零"
)]
pub enum ArchetypeRefreshReply {
    Report(ArchetypeRefreshReport),
    Applied(ArchetypeRefreshApplied),
    Reverted(ArchetypeRefreshReverted),
    Failed(IpcResult),
}

impl ArchetypeRefreshReply {
    /// `{ ok: false, error: <code> }`
    #[must_use]
    pub fn failed(code: IpcErrorCode) -> Self {
        Self::Failed(IpcResult::failure(code))
    }

    /// 是否成功（渲染层同样只看 `ok`）。
    #[must_use]
    pub fn is_ok(&self) -> bool {
        !matches!(self, Self::Failed(r) if !r.ok)
    }
}
