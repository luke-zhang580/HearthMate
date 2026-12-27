//! 引擎线程发布的只读快照。历史追赶期间对局部分保留最后的稳定值；卡组面板、今日战绩、
//! 卡库状态、追赶进度与实时诊断照常发布，追赶期间导入 / 清除卡组也立即可见。

/// 引擎侧 `hs`：actor 随完整帧一起发布，宿主只复制已发布的值。
#[derive(Debug, Clone, Default)]
pub struct EngineHsInput {
    pub scene: Option<String>,
    /// `hs.logIngestError` 的引擎那一份（watcher 降级 + 本局解析异常 + GAMEPLAY 无事件 + 竞技场积压）
    pub log_ingest_error: Option<String>,
    /// 同一组问题的结构化形态（`hs.logIngestIssues`）
    pub log_ingest_issues: Vec<hm_contract::types::IngestIssue>,
    pub mem_reader: Option<hm_contract::types::MemReaderVM>,
    pub catchup: Option<hm_contract::types::CatchupVM>,
}

impl EngineHsInput {
    pub(super) fn of(e: &crate::engine::Engine, now: i64) -> Self {
        EngineHsInput {
            scene: e.scene(),
            log_ingest_error: e.log_ingest_error_at(now),
            log_ingest_issues: e.log_ingest_issues_at(now),
            mem_reader: e.mem_reader().cloned(),
            catchup: e.catchup().cloned(),
        }
    }

    /// 读取最近一次发布值；未装配时全空。
    #[must_use]
    pub fn collect(host: &crate::engine_host::EngineHost) -> Self {
        host.snapshot().hs.clone()
    }
}

/// 帧的引擎侧输入：由 actor 一次采齐，不借用壳层状态。
///
/// 字段全公开：测试可以直接构造任意对局快照喂给 [`crate::app::compose_frame`]。
#[derive(Debug, Clone, Default)]
pub struct EngineFrameInput {
    /// 对局态快照（`Engine::state_snapshot`；`bgPool` 已取走、换成下面的分片）
    pub snapshot: hm_contract::types::AppState,
    /// 本地玩家 BattleTag（主播模式脱敏时保住「我」自己那一格）
    pub local_player_name: Option<String>,
    /// `bgPool` 分片（引擎按池身份记忆化）；`None` = 按 `snapshot.bg_pool` 的内容取指纹
    pub bg_pool_shard: Option<crate::state::ShardValue>,
    pub hs: EngineHsInput,
    /// 引擎手上的不可变卡库快照（对手传说组提示在锁外查卡面；未装配时 `None`）
    pub cards: Option<std::sync::Arc<hm_data::cards::CardsDb>>,
    pub(crate) rules: Option<std::sync::Arc<hm_core::rules::RuleSet>>,
    /// 采集这一刻之后的引擎修订号（与 [`crate::engine_host::EngineFacts::revision`] 同一计数）
    pub revision: u64,
    pub(crate) power_revision: u64,
    /// 本帧的随从池（与 `bg_pool_shard` 同一份，`Arc` 共享不复制）：帧装配算战棋面板的随从池派生用；
    /// 非战棋局 / 直接构造的输入为 `None`（后者退回 `snapshot.bg_pool`）
    pub bg_pool: Option<std::sync::Arc<hm_contract::bg::BgPoolVM>>,
    /// 宿主内存里的本局置顶（战棋会话 `BgSession.bg_session_pins`；`bg-pin` 写，战棋面板读）
    pub bg_session_pins: hm_core::bg::panel::BgPins,
    /// （我方, 对手）有法术的施放结果再也观测不到（`Tracker::spell_results_lost`）：
    /// 快照里不带，计数徽章据此不出只数成功施放的那几项
    pub spell_results_lost: (bool, bool),
    /// 本局历史的缺口（`Tracker::history_gap`）：快照里不带，计数徽章据此不出按事件累计的那些项
    pub history_gap: Option<hm_core::counters::badges::HistoryGap>,
    /// 追踪器明确说「不知道」的（计数器，侧）（`Tracker::unknown_counters`）：快照里不带，
    /// 计数徽章据此任何模式都不出这些项
    pub unknown_counters: Vec<hm_core::counters::badges::UnknownCounter>,
    /// 自动档按本局模式的可用卡池收起的（计数器，侧）（`Tracker::unreachable_counters`）：快照里不带，
    /// 计数徽章据此在该侧三态为 auto 时不出这些项
    pub unreachable_counters: Vec<hm_core::counters::badges::UnreachableCounter>,
    /// 客户端牌桌是否已出现（[`crate::engine::Engine::client_table`]）：留牌舞台的门。直接构造的输入为
    /// `Unknown`，不拦
    pub client_table: hm_core::overlay_vm::ClientTable,
    /// 局内鼠标悬停命中的敌方活跃奥秘球 `(1-based 序号, 在场奥秘总数)`。
    pub focused_secret_slot: Option<(usize, usize)>,
    /// （我方, 对手）是否存在可预览的星舰池（含发射台待发组件）。
    pub starship_pool: (bool, bool),
    /// 新增专用计数器快照与代表卡插画映射。
    pub extra_counters: hm_core::counters::ExtraCounters,
    /// 我方「已使用 / 其他」区条目。
    pub my_other: Vec<hm_contract::deck_panel::MyOtherCardVM>,
    /// 我方牌库实时费用修正。
    pub deck_live_costs: Vec<hm_contract::deck_panel::DeckLiveCostVM>,
    /// 战场随从登场序舞台槽位。
    pub board_stage: Option<hm_contract::deck_panel::BoardStageVM>,
    /// 奥秘候选职业与多奥秘槽位收窄元数据。
    pub secret_cand_meta: Vec<hm_contract::opp_panel::SecretCandMetaVM>,
    /// 局内发现候选在当前对局状态下已满足的主动条件 `(entity_id, reason)`。
    pub discover_conditions: Vec<(i64, hm_contract::presentation::UiText)>,
    /// 我方当前英雄技能卡号（竞技场局内优先查 `{class}-{heroPower}` 专属分表）。
    pub my_hero_power: Option<String>,
    /// 留牌确认或离开调度后用于悬浮层驻留期 / `persist` 模式重算筛选切片的初始起手快照。
    pub mulligan_linger_hand: Option<Vec<hm_contract::types::CardLiteVM>>,
}

impl EngineFrameInput {
    /// 克隆最近一次完整发布（快照 + `bgPool` 分片 + `hs` + BattleTag + 本局置顶）。
    /// 未装配时是空快照。
    #[must_use]
    pub fn collect(host: &crate::engine_host::EngineHost) -> Self {
        (*host.snapshot()).clone()
    }

    pub(super) fn of(e: &mut crate::engine::Engine, revision: u64, now: i64) -> Self {
        let mut snapshot = e.state_snapshot();
        let bg_pool = snapshot.bg_pool.take().map(std::sync::Arc::new);
        let bg_pool_shard = Some(e.bg_pool_shard(bg_pool.as_deref()));
        let discover_conditions = snapshot
            .discover
            .as_ref()
            .map(|d| {
                d.cards
                    .iter()
                    .filter_map(|c| {
                        Some((c.entity_id, e.tracker().condition_met_reason(&c.card_id)?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            local_player_name: e.local_player_name(),
            hs: EngineHsInput::of(e, now),
            cards: Some(e.cards()),
            rules: Some(e.rules()),
            snapshot,
            bg_pool_shard,
            bg_pool,
            bg_session_pins: e.tracker().bg.bg_session_pins.clone(),
            spell_results_lost: (
                e.tracker().spell_results_lost(true),
                e.tracker().spell_results_lost(false),
            ),
            history_gap: e.tracker().history_gap(),
            unknown_counters: e.tracker().unknown_counters(),
            unreachable_counters: e.tracker().unreachable_counters(),
            client_table: e.client_table(),
            focused_secret_slot: e.focused_secret_slot(),
            starship_pool: (
                e.tracker().has_starship_pool(true),
                e.tracker().has_starship_pool(false),
            ),
            extra_counters: e.tracker().extra_counters(),
            my_other: e.tracker().my_other_cards_vm(),
            deck_live_costs: e.tracker().deck_live_costs(),
            board_stage: e.tracker().board_stage_vm(),
            secret_cand_meta: e.focused_secret_cand_meta(),
            discover_conditions,
            my_hero_power: e.my_hero_power_card_id(),
            mulligan_linger_hand: e.tracker().mulligan_linger_hand(),
            revision,
            power_revision: e.power_revision(),
        }
    }
}
