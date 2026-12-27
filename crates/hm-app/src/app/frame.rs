//! 帧装配：壳层输入、compose_frame 与各面板 VM 的挂接、数据面采样、HsVM。

use super::*;

/// 用给定的引擎侧输入装一帧（`Ctx` 锁内调；引擎侧须在锁外先取好，见 [`EngineFrameInput::collect`]）。
/// 测试直接构造任意对局快照喂进来，不必再写假的 `TrackerLike`。
#[cfg(test)]
#[must_use]
pub fn build_frame_with(
    c: &ShellState,
    settings: crate::settings_state::FrameSettings,
    engine: EngineFrameInput,
    seq: i64,
    data: &DataPlane,
) -> crate::state::StateFrame {
    let shell = ShellFrameInput::collect(c, settings, &engine.hs, data);
    compose_frame(engine, shell, seq, data)
}

impl ShellFrameInput {
    /// 在壳层锁内调：只抄壳层字段；设置与引擎快照由调用方预先采齐。
    #[must_use]
    pub fn collect(
        c: &ShellState,
        settings: crate::settings_state::FrameSettings,
        engine: &EngineHsInput,
        data: &DataPlane,
    ) -> Self {
        ShellFrameInput {
            hs: build_hs_vm_with(c, &settings.hs, engine, data),
            mask: settings.mask,
            lang: settings.lang,
            settings: settings.shard,
            status_flags: settings.status_flags,
            page_settings: settings.page_settings,
            client_config_error: c.onboard.client_config_error.clone(),
            overlay_flags: settings.overlay_flags,
            trackers_in_background: crate::overlay::trackers_in_background(
                c,
                settings.overlay_hide_when_unfocused,
                settings.overlay_flags.overlay_preview,
            ),
        }
    }
}

/// 两侧输入 + 数据面 → 一帧（两把锁外做：叠查表、主播脱敏、热帧序列化）。
///
/// 对局态来自 [`crate::engine::Engine::state_snapshot`]（`hm_core::tracker`）；
/// 数据面（`cardsDb` / `cloud` / `metaStats` 三片 / 两个 revision / `hs` 里的竞技场与
/// 落库队列字段）由 [`crate::stores::Stores`] 提供，全部**按版本号记忆化**。
///
/// 分片直接带 revision 出来：`metaStats` / `metaStatsSources` / `cloud` 用存储层
/// 记忆化的版本号（键没变 → 同一个 `Arc<Value>`），`settings` 用 `SettingsStore` 的修订号
/// （脱敏副本按修订号记忆化）、`bgPool` 用引擎的池身份、`metaStatsSample` 用布尔值本身——
/// 都不再每帧克隆 + 序列化取指纹。热帧里不再夹着分片，广播时不必再拆一次。
///
/// 热帧**只序列化一次**：数据面按字段叠进同一份类型化 `AppState`，
/// 由 [`crate::state::hot_frame_body`] 直接写成 JSON；序列化时不持 `Ctx` 锁。
/// 只给部分窗口的字段（`scoped_fields`）单独序列化后按受众拼回：
/// `hot_json` 是全量，`views` 是各受众收的裁剪版（悬浮层 / 面板、没声明受众的主窗，以及声明了主窗投影的 hm-ui 主窗——
/// 后者只收 `hm_contract::ipc::MAIN_PROJECTION_KEYS`，分片同样只收表里的，见 [`crate::state`] 模块头「订阅时声明受众」）。
#[must_use]
pub fn compose_frame(
    engine: EngineFrameInput,
    shell: ShellFrameInput,
    seq: i64,
    data: &DataPlane,
) -> crate::state::StateFrame {
    use crate::state::ShardValue;
    let EngineFrameInput {
        mut snapshot,
        local_player_name,
        bg_pool_shard,
        bg_pool: pool_vm,
        bg_session_pins,
        cards,
        spell_results_lost,
        history_gap,
        unknown_counters,
        unreachable_counters,
        client_table,
        focused_secret_slot,
        starship_pool,
        extra_counters,
        my_other,
        deck_live_costs,
        board_stage,
        secret_cand_meta,
        discover_conditions,
        mulligan_linger_hand,
        power_revision,
        ..
    } = engine;
    // 构筑云统计的入参就取这一份快照（叠查表 / 脱敏之前取，与引擎口径逐字段相同）
    // 存储与云端数据在内容锁外采齐，这里叠入同一份快照。
    attach_store_lookups(&mut snapshot, &data.lookups);
    if let Some(discover) = &data.arena_discover {
        snapshot.discover = Some(discover.clone());
    }
    if let Some(discover) = snapshot.discover.as_mut() {
        let is_arena = hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref());
        let deck_base_wr = (!is_arena)
            .then(|| {
                snapshot.deck.as_ref().and_then(|d| {
                    let mut sum = 0.0;
                    let mut cnt = 0_i64;
                    for c in d.cards.iter().filter(|c| c.initial > 0) {
                        if let Some((w, _)) = data
                            .lookups
                            .discover_wr_of(&c.card_id)
                            .filter(|(w, _)| w.is_finite())
                        {
                            sum += w * (c.initial as f64);
                            cnt += c.initial;
                        }
                    }
                    (cnt > 0).then(|| sum / (cnt as f64))
                })
            })
            .flatten();
        for card in &mut discover.cards {
            if let Some((_, reason)) = discover_conditions
                .iter()
                .find(|(eid, _)| *eid == card.entity_id)
            {
                card.condition_ready = Some(reason.clone());
            }
            card.wr_delta = if is_arena {
                card.arena_drawn_delta
                    .filter(|d| d.is_finite())
                    .map(|d| (d * 10.0).round() / 10.0)
            } else {
                card.arena_drawn_delta.or_else(|| {
                    let wr = card.wr.filter(|w| w.is_finite())?;
                    let base = deck_base_wr?;
                    Some(((wr - base) * 10.0).round() / 10.0)
                })
            };
        }
    }
    // 对手传说组提示：本机表锁外取好，卡名取引擎手上的不可变卡库快照
    // compose_frame 不访问 Ctx，卡库由 EngineFrameInput 带入。
    attach_arena_package_hints(&mut snapshot, &data.arena_packages, cards.as_deref());
    // 查表叠完 oppMmr / playerName 后再脱敏，避免新叠入的身份绕过脱敏。
    if let Some((opponent, opponent_n)) = shell.mask {
        let labels = hm_domain::streamer::MaskLabels {
            opponent,
            opponent_n: Some(opponent_n),
            my_name: local_player_name,
        };
        hm_domain::streamer::mask_opponent_names(&mut snapshot, &labels);
    }
    // 引擎侧已按池身份给出分片；直接构造的输入（测试）按内容取指纹
    let bg_pool = snapshot.bg_pool.take();
    let bg_pool_shard = bg_pool_shard.unwrap_or_else(|| {
        ShardValue::by_content(serde_json::to_value(&bg_pool).expect("BgPoolVM 是契约结构体"))
    });
    // `hs` / `cardsDb` 由契约类型序列化：字段集就是 `HsVM` / `CardsDbVM` 的字段集
    snapshot.hs = shell.hs;
    // 数据面
    snapshot.cards_db = data.cards_db.clone();
    snapshot.matches_revision = data.matches_revision;
    snapshot.arena_revision = data.arena_revision;
    snapshot.deck_lib_revision =
        (data.lookups.deck_lib_revision > 0).then_some(data.lookups.deck_lib_revision);
    snapshot.lang = shell.lang;
    // 主窗壳的宿主 VM（健康汇总 / 竞技场上下文）与 `game.isArena`，读的都是本帧已叠好的字段
    attach_shell_vm(
        &mut snapshot,
        shell.status_flags,
        &shell.page_settings,
        shell.client_config_error.as_ref(),
        data,
    );
    // 悬浮层阶段机（场景 / 阶段标记 / 面板显隐 / 自动展开），读本帧已叠好的 `hs` / 对局态
    attach_overlay_vm(
        &mut snapshot,
        shell.overlay_flags,
        client_table,
        shell.trackers_in_background,
    );
    if let Some(overlay) = snapshot
        .overlay
        .as_mut()
        .filter(|vm| (snapshot.game.in_game || vm.settling) && snapshot.hs.catchup.is_none())
    {
        overlay.power_revision = Some(power_revision);
    }
    // 留牌贴牌舞台的逐格评分（门在上一步的 `overlay.panels.mulliganStage`），读 metaStats 分片与当前切片设置
    attach_mulligan_stage(
        &mut snapshot,
        mulligan_linger_hand.as_deref(),
        &shell.settings.1,
        data,
    );
    // 悬浮层计数徽章，读本帧 `counters` / `game` / `opp` / `deck` 与下发的那份设置分片
    attach_counter_badges(
        &mut snapshot,
        &shell.settings.1,
        CounterBadgeEngineFacts {
            spell_results_lost,
            history_gap,
            unknown: &unknown_counters,
            unreachable: &unreachable_counters,
            starship_pool,
            extra_counters: &extra_counters,
        },
    );
    // 竞技场选秀悬浮层的展示投影，读本帧 `hs` 的三选一 / 重抽 / 侧车与设置分片里的两个开关
    attach_arena_draft(
        &mut snapshot,
        &shell.settings.1,
        &data.arena_drafted,
        cards.as_deref(),
    );
    // 原型云端胜率（`opp.archetype.cloudWr`）与对手面板 VM——读脱敏之后的对手名、本帧
    // `opp` / `secrets` / `game`、云统计分片与下发的那份设置分片
    attach_opp_panel(
        &mut snapshot,
        &shell.settings.1,
        &data.cloud.value,
        focused_secret_slot,
        secret_cand_meta,
        cards.as_deref(),
    );
    // 构筑·卡组面板的逐行口径与面板级 VM，读本帧 `deck` / `opp` / `game` / `hs` / `session`、
    // 下发的设置分片与 meta / 云统计分片原值
    attach_deck_panel(&mut snapshot, &shell.settings.1, data);
    if let Some(dp) = snapshot.deck_panel.as_mut() {
        dp.vs_class = hm_data::state_view::vs_class_record_of(
            &data.lookups,
            snapshot.deck.as_ref().and_then(|d| d.code.as_deref()),
            snapshot.opp.klass.as_deref(),
        );
        dp.my_other = my_other;
        dp.live_costs = deck_live_costs;
        dp.board_stage = board_stage;
    }
    // 战棋面板，读本帧已叠好云端 / 榜单并已脱敏的 `bg`、引擎带出的随从池（直接构造的输入退回
    // `snapshot.bg_pool`）与本局置顶、下发的那份设置分片
    attach_bg_panel(
        &mut snapshot,
        pool_vm.as_deref().or(bg_pool.as_ref()),
        &bg_session_pins,
        &shell.settings.1,
    );
    // 只给部分窗口的字段先摘下：其余字段照旧只序列化一次，再按受众拼回
    let scoped = scoped_fields(&mut snapshot);
    // seq 不进热帧（去重指纹要剥掉它），i18n 字典另走 `i18n` 事件：`hot_frame_body` 跳过。顺手记下各顶层字段的
    // 区间：只收部分顶层键的受众（声明了主窗投影的 hm-ui 主窗）按区间挑字段，不再序列化一遍
    let body = crate::state::hot_frame_body(&snapshot).unwrap_or_else(|e| {
        tracing::warn!("[broadcast] 热帧序列化失败：{e}");
        crate::state::HotBody::empty()
    });
    let hot = crate::state::assemble_scoped(&body, &scoped);
    let (settings_rev, settings) = shell.settings;
    // 皮肤 VM 随设置一起是低频分片，按皮肤输入指纹记忆化（皮肤键没变不重算、不重发）；
    // 设置分片没换（同修订号、同一个 Arc）时连指纹都不算
    let skin_shard = data.skin.shard(settings_rev, &settings);
    crate::state::StateFrame::new(
        seq,
        hot,
        snapshot.lang,
        vec![
            ("settings", ShardValue::versioned(settings_rev, settings)),
            ("metaStats", data.meta.clone()),
            ("metaStatsSources", data.meta_sources.clone()),
            (
                "metaStatsSample",
                ShardValue::versioned(
                    u64::from(data.meta_sample),
                    std::sync::Arc::new(Value::from(data.meta_sample)),
                ),
            ),
            ("cloud", data.cloud.clone()),
            ("bgPool", bg_pool_shard),
            ("skin", skin_shard),
        ],
    )
}

/// 一个受众字段的值 JSON（序列化失败按 `null` 下发并告警，同热帧的兜底口径）。
pub(super) fn scoped_json<T: serde::Serialize>(key: &str, value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|e| {
        tracing::warn!("[broadcast] 热帧字段 {key} 序列化失败：{e}");
        "null".to_string()
    })
}

/// 只发给部分窗口的顶层字段（按窗口裁剪；见 [`crate::state`] 模块头「按窗口裁剪」）：从快照上摘下、
/// 单独序列化，由 [`crate::state::assemble_scoped`] 按受众拼回热帧（按这里的顺序追加在末尾——与 `AppState` 末尾的
/// 字段序一致）。全量热帧（`get-state` / 事件回落 / 去重指纹）是各受众字段的并集；经每窗 Channel 收流的窗口只收
/// 自己那份。两类对称：
///
/// - 主窗专属：`status.page` / `status.onboarding`（状态页整页 + 首启引导，每帧 3–6 KB）——
///   悬浮层 / 独立面板的 `status` 只留 `health` / `arenaContext`；
/// - 悬浮层类专属（[`crate::state::ScopedField::overlay_only`]，主窗整键不带）：`overlay`、`arenaDraft`、
///   `counterBadges`、`oppPanel`、`deckPanel`、`bgPanel`。`arenaDraft` 只在选秀界面帧里有值，
///   `bgPanel` 只在有战棋 VM 的帧里有值。对手环境胜率仍放在 `opp.archetype.cloudWr`；
///   `deck` / `opp` 内的逐行信息不由这些面板字段裁剪，主窗卡组页仍读 `deck`。
///
/// 声明了主窗投影的订阅（[`crate::state::FrameAudience::MainProjection`]，hm-ui 主窗包）不靠这里逐键登记：
/// 它只收 `hm_contract::ipc::MAIN_PROJECTION_KEYS` 里的顶层键，这里的悬浮层类字段与热帧主体里的对局态 7 键（`secrets` /
/// `grave` / `board` / `counters` / `effects` / `discover` / `bg`）一并不收，`status` 收整份（同主窗）。主窗订阅没声明受众时
/// 收 [`crate::state::FrameAudience::Main`] 这一份。
///
/// 键名写线上名（camelCase），与契约的 serde 名一致（`frame_scoped_fields_*` 用例对拍）。
pub(super) fn scoped_fields(
    snapshot: &mut hm_contract::types::AppState,
) -> Vec<crate::state::ScopedField> {
    use crate::state::{FrameAudience, ScopedField};
    let mut out = Vec::new();
    if let Some(counters) = snapshot.counters.take() {
        // 徽章已经是宿主投影；悬浮层只额外读取血量胶囊的法力上限。
        let mana = serde_json::json!({
            "myMaxResources": counters.my_max_resources,
            "oppMaxResources": counters.opp_max_resources,
        });
        out.push(ScopedField {
            key: "counters",
            full: Some(scoped_json("counters", &counters)),
            views: vec![(FrameAudience::Overlay, Some(scoped_json("counters", &mana)))],
        });
    }
    if let Some(status) = snapshot.status.take() {
        let lite = scoped_json(
            "status",
            &OverlayStatus {
                health: &status.health,
                arena_context: status.arena_context,
            },
        );
        out.push(ScopedField {
            key: "status",
            full: Some(scoped_json("status", &status)),
            views: vec![(FrameAudience::Overlay, Some(lite))],
        });
    }
    out.push(ScopedField::overlay_only(
        "overlay",
        snapshot
            .overlay
            .take()
            .map(|vm| scoped_json("overlay", &vm)),
    ));
    // 悬浮层计数徽章同属悬浮层类：主窗帧不带
    out.push(ScopedField::overlay_only(
        "counterBadges",
        snapshot
            .counter_badges
            .take()
            .map(|badges| scoped_json("counterBadges", &badges)),
    ));
    // 竞技场选秀悬浮层同属悬浮层类：舞台与独立竞技场窗读，主窗帧不带
    out.push(ScopedField::overlay_only(
        "arenaDraft",
        snapshot
            .arena_draft
            .take()
            .map(|vm| scoped_json("arenaDraft", &vm)),
    ));
    // 对手面板同属悬浮层类：主窗不画对手面板
    out.push(ScopedField::overlay_only(
        "oppPanel",
        snapshot
            .opp_panel
            .take()
            .map(|panel| scoped_json("oppPanel", &panel)),
    ));
    // 构筑·卡组面板的面板级 VM（告警行 / 底栏胶囊）同属悬浮层类：主窗帧不带
    out.push(ScopedField::overlay_only(
        "deckPanel",
        snapshot
            .deck_panel
            .take()
            .map(|vm| scoped_json("deckPanel", &vm)),
    ));
    // 战棋面板同属悬浮层类：主窗帧不带；非战棋局本帧没有这个键
    out.push(ScopedField::overlay_only(
        "bgPanel",
        snapshot
            .bg_panel
            .take()
            .map(|panel| scoped_json("bgPanel", &panel)),
    ));
    out
}

/// 主窗壳的宿主 VM：`status`（状态页健康汇总 + 竞技场上下文，[`hm_domain::status`]）与
/// `game.isArena`。纯计算：`hs` / `cardsDb` / `game` 取本帧快照，`cloud` 两项读云统计分片原值
/// （`degraded` / `archetypesStale`，关着时分片是 `null`），「活动集里有竞技场局」
/// 读锁外查表面的战绩投影。
///
/// 同一次还给出状态页整页（`status.page`）与首启引导（`status.onboarding`）——额外读设置里那几项
/// （`page_settings`，壳层段在 `Ctx` 锁内抄好）、本帧的 `session` 与云统计分片的 `archetypesPatch`。全部是本帧
/// 已有字段的纯函数（不读时钟），内容不变时热帧去重照常生效。`client.config` 的失败原文同样由壳层段抄好，只进
/// 状态页那一行。
pub(super) fn attach_shell_vm(
    snapshot: &mut hm_contract::types::AppState,
    flags: hm_domain::status_input::StatusFlags,
    page_settings: &hm_domain::status_page::StatusPageSettings,
    client_config_error: Option<&hm_contract::types::HostErrorVM>,
    data: &DataPlane,
) {
    let cloud: &Value = &data.cloud.value;
    let cloud_flag = |key: &str| cloud.get(key).and_then(Value::as_bool).unwrap_or(false);
    let is_arena = hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref());
    snapshot.game.is_arena = is_arena.then_some(true);
    let status = hm_domain::status::status_vm(
        &hm_domain::status_input::StatusInput {
            hs: &snapshot.hs,
            cards_db: &snapshot.cards_db,
            game: &snapshot.game,
            flags,
            cloud_degraded: cloud_flag("degraded"),
            archetypes_stale: cloud_flag("archetypesStale"),
            archetypes_patch: cloud.get("archetypesPatch").and_then(Value::as_str),
            has_arena_match: data
                .lookups
                .matches
                .iter()
                .any(|m| hm_contract::game_type::is_arena_type(m.game_type.as_deref())),
            client_config_error,
        },
        &hm_domain::status_page::StatusPageExtras {
            settings: page_settings,
            session: snapshot.session.as_ref(),
        },
    );
    snapshot.status = Some(status);
}

/// 悬浮层阶段机（[`hm_core::overlay_vm`]）：`AppState.overlay`。纯计算，读本帧已叠好的
/// `hs`（场景 / 三选一 / SetDraftMode）、`game` / `deck` / `opp` / `bg`、引擎带出的客户端牌桌状态与壳层段抄好的
/// 设置开关；不读时钟，内容不变时热帧去重照常生效。
///
/// 选秀界面判定用竞技场域那一份（`hm_data::arena_pick_score::arena_draft_active` 与 `policy::overlay_scene_flags`
/// 第二项同义，输入取本帧 `hs.arenaOffer`），再按
/// `arena_draft_panel_visible` 扣掉对局中。窗口整扇显隐仍归 `policy` / `overlay.rs`，本 VM 只管窗口里的面板。
///
/// 帧按窗口裁剪（主窗不需要这一片）由帧组装 / 广播段决定，这里只负责叠上。
pub(super) fn attach_overlay_vm(
    snapshot: &mut hm_contract::types::AppState,
    flags: hm_core::overlay_vm::OverlayFlags,
    client_table: hm_core::overlay_vm::ClientTable,
    trackers_in_background: bool,
) {
    use hm_data::arena_pick_score::{arena_draft_active, arena_draft_panel_visible};
    let hs = &snapshot.hs;
    let drafting = arena_draft_active(
        hs.scene.as_deref(),
        hs.arena_offer.as_ref().map_or(0, |o| o.cards.len()),
        hs.arena_draft_mode.as_deref(),
    );
    let vm = hm_core::overlay_vm::overlay_vm(&hm_core::overlay_vm::OverlayInput {
        game: &snapshot.game,
        hs,
        deck: snapshot.deck.as_ref(),
        opp: &snapshot.opp,
        has_bg: snapshot.bg.is_some(),
        arena_draft_ui: arena_draft_panel_visible(drafting, snapshot.game.in_game),
        client_table,
        trackers_in_background,
        flags,
    });
    snapshot.overlay = Some(vm);
}

/// 留牌舞台整排无留牌率诊断（真机缺陷 #9）上次记过的候选（同一组只记一次）。
pub(super) static LAST_MULLIGAN_MISS: std::sync::Mutex<String> =
    std::sync::Mutex::new(String::new());

/// 留牌贴牌舞台的逐格评分（[`hm_core::overlay_stage::mulligan_stage_vm`]）：`AppState.overlay.mulligan`。
///
/// 只在 `overlay.panels.mulliganStage` 为真时给（门由 [`attach_overlay_vm`] 判好，这里不重判）。评分读的是下发给渲染层的
/// 同一组分片——`metaStats` / `metaStatsSources` / `metaStatsSample` 与云统计分片的 `constructed`（`aggregate` 定可信，
/// 整段给「留牌一句」的来源句）——所以要在数据面到手之后叠，不能放进对局态
/// VM。纯计算、不读时钟。
fn parse_mull_coin_filter(settings: &Value) -> hm_contract::types::MulliganCoinFilter {
    use hm_contract::types::MulliganCoinFilter;
    match settings.get("mulliganCoinFilter").and_then(Value::as_str) {
        Some("all") => MulliganCoinFilter::All,
        Some("play") => MulliganCoinFilter::Play,
        Some("coin") => MulliganCoinFilter::Coin,
        _ => MulliganCoinFilter::Auto,
    }
}

fn parse_mull_opp_filter(settings: &Value) -> hm_contract::types::MulliganOppFilter {
    use hm_contract::types::MulliganOppFilter;
    match settings.get("mulliganOppFilter").and_then(Value::as_str) {
        Some("all") => MulliganOppFilter::All,
        _ => MulliganOppFilter::Current,
    }
}

fn parse_mull_data_source(settings: &Value) -> hm_contract::types::MulliganDataSource {
    use hm_contract::types::MulliganDataSource;
    match settings.get("mulliganDataSource").and_then(Value::as_str) {
        Some("community") => MulliganDataSource::Community,
        Some("personal") => MulliganDataSource::Personal,
        _ => MulliganDataSource::Both,
    }
}

fn build_mulligan_filter_pills(
    is_arena: bool,
    settings: &Value,
    game: &hm_contract::types::GameVM,
    opp_cls: Option<&str>,
    coin_filter: hm_contract::types::MulliganCoinFilter,
    opp_filter: hm_contract::types::MulliganOppFilter,
    data_source: hm_contract::types::MulliganDataSource,
) -> Vec<hm_contract::overlay_stage::MulliganFilterPillVM> {
    use hm_contract::overlay_stage::MulliganFilterPillVM;
    use hm_contract::presentation::UiText;
    use hm_contract::types::{CoinPlay, MulliganCoinFilter, MulliganDataSource, MulliganOppFilter};

    let mut pills = Vec::with_capacity(5);
    if !is_arena {
        let (label, next) = match coin_filter {
            MulliganCoinFilter::Auto => {
                let lbl = match game.coin_play {
                    Some(CoinPlay::Play) => UiText::key("overlay.mullCoinAutoPlay"),
                    Some(CoinPlay::Coin) => UiText::key("overlay.mullCoinAutoCoin"),
                    None => UiText::key("overlay.mullCoinAuto"),
                };
                (lbl, "play")
            }
            MulliganCoinFilter::Play => (UiText::key("matches.filter.play"), "coin"),
            MulliganCoinFilter::Coin => (UiText::key("matches.filter.coin"), "all"),
            MulliganCoinFilter::All => (UiText::key("overlay.mullCoinAll"), "auto"),
        };
        pills.push(MulliganFilterPillVM {
            setting_key: "mulliganCoinFilter".to_owned(),
            next_value: next.to_owned(),
            label,
            active: (coin_filter != MulliganCoinFilter::Auto).then_some(true),
            tip: Some(UiText::key("overlay.mullCoinTip")),
        });
    }
    let clean_opp = opp_cls.filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("NEUTRAL"));
    let (opp_lbl, opp_next) = match (opp_filter, clean_opp) {
        (MulliganOppFilter::Current, Some(cls)) => (
            UiText::with_vars(
                "overlay.mullArenaVs",
                [(
                    "class",
                    UiText::key(format!("class.{}", cls.to_ascii_uppercase())),
                )],
            ),
            "all",
        ),
        (MulliganOppFilter::Current, None) => (UiText::key("overlay.mullOppCurrent"), "all"),
        (MulliganOppFilter::All, _) => (UiText::key("overlay.mullOppAll"), "current"),
    };
    pills.push(MulliganFilterPillVM {
        setting_key: "mulliganOppFilter".to_owned(),
        next_value: opp_next.to_owned(),
        label: opp_lbl,
        active: (opp_filter == MulliganOppFilter::All).then_some(true),
        tip: Some(UiText::key("overlay.mullOppTip")),
    });
    if is_arena {
        let cur_time = settings
            .get("arenaTimeSlice")
            .and_then(Value::as_str)
            .unwrap_or("last-patch");
        let (time_key, next_time) = match cur_time {
            "current-season" => ("slice.current-season", "past-7"),
            "past-7" => ("slice.past-7", "past-3"),
            "past-3" => ("slice.past-3", "last-patch"),
            "past-20" => ("slice.past-20", "last-patch"),
            _ => ("slice.last-patch", "current-season"),
        };
        pills.push(MulliganFilterPillVM {
            setting_key: "arenaTimeSlice".to_owned(),
            next_value: next_time.to_owned(),
            label: UiText::key(time_key),
            active: None,
            tip: Some(UiText::key("overlay.mullSliceTip")),
        });
    } else {
        let cur_rank = settings
            .get("constructedRank")
            .and_then(Value::as_str)
            .unwrap_or("legend-diamond");
        let (rank_key, next_rank) = if cur_rank == "legend" {
            ("slice.legend", "legend-diamond")
        } else {
            ("slice.legend-diamond", "legend")
        };
        pills.push(MulliganFilterPillVM {
            setting_key: "constructedRank".to_owned(),
            next_value: next_rank.to_owned(),
            label: UiText::key(rank_key),
            active: None,
            tip: Some(UiText::key("overlay.mullSliceTip")),
        });
        let cur_time = settings
            .get("constructedTime")
            .and_then(Value::as_str)
            .unwrap_or("last-patch");
        let (time_key, next_time) = match cur_time {
            "past-seven" => ("slice.past-seven", "past-three"),
            "past-three" => ("slice.past-three", "last-patch"),
            _ => ("slice.last-patch", "past-seven"),
        };
        pills.push(MulliganFilterPillVM {
            setting_key: "constructedTime".to_owned(),
            next_value: next_time.to_owned(),
            label: UiText::key(time_key),
            active: None,
            tip: Some(UiText::key("overlay.mullSliceTip")),
        });
    }
    if !is_arena {
        let (src_key, src_next) = match data_source {
            MulliganDataSource::Both => ("overlay.mullSourceBoth", "community"),
            MulliganDataSource::Community => ("overlay.mullSourceCommunity", "personal"),
            MulliganDataSource::Personal => ("overlay.mullSourcePersonal", "both"),
        };
        pills.push(MulliganFilterPillVM {
            setting_key: "mulliganDataSource".to_owned(),
            next_value: src_next.to_owned(),
            label: UiText::key(src_key),
            active: (data_source != MulliganDataSource::Both).then_some(true),
            tip: Some(UiText::key("overlay.mullSourceTip")),
        });
    }
    pills
}

pub(super) fn attach_mulligan_stage(
    snapshot: &mut hm_contract::types::AppState,
    mulligan_linger_hand: Option<&[hm_contract::types::CardLiteVM]>,
    settings: &Value,
    data: &DataPlane,
) {
    use hm_contract::types::{CoinPlay, MulliganCoinFilter, MulliganDataSource, MulliganOppFilter};

    let Some(overlay) = snapshot.overlay.as_mut() else {
        return;
    };
    let linger_enabled = settings
        .get("mulliganLingerMode")
        .and_then(Value::as_str)
        .is_none_or(|s| s != "off");
    let allow_linger = linger_enabled
        && snapshot.game.in_game
        && (snapshot.game.mulligan_submitted == Some(true) || mulligan_linger_hand.is_some())
        && !overlay.trackers_in_background
        && overlay.scene != hm_contract::overlay::OverlayScene::Wait
        && !overlay.panels.arena_stage
        && !overlay.panels.bg;
    if !overlay.panels.mulligan_stage && !allow_linger {
        return;
    }
    let hand = if overlay.panels.mulligan_stage {
        snapshot
            .deck
            .as_ref()
            .and_then(|d| d.mulligan_hand.as_deref())
            .or(mulligan_linger_hand)
            .unwrap_or_default()
    } else {
        mulligan_linger_hand
            .or_else(|| {
                snapshot
                    .deck
                    .as_ref()
                    .and_then(|d| d.mulligan_hand.as_deref())
            })
            .unwrap_or_default()
    };
    let coin_filter = parse_mull_coin_filter(settings);
    let opp_filter = parse_mull_opp_filter(settings);
    let is_arena = hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref());
    let data_source = if is_arena {
        MulliganDataSource::Community
    } else {
        parse_mull_data_source(settings)
    };
    let empty_arena = indexmap::IndexMap::new();
    let arena = is_arena.then(|| data.arena_mulligan.as_ref().unwrap_or(&empty_arena));
    let miss_key = if data_source == MulliganDataSource::Personal {
        None
    } else if data.cloud_stats_enabled == Some(false) {
        Some("overlay.mullMissDisabled")
    } else if is_arena {
        Some(if data.arena_mulligan.is_some() {
            "overlay.mullMissArenaCards"
        } else {
            "overlay.mullMissArenaCloud"
        })
    } else if data.constructed_mulligan_pending {
        Some("overlay.mullMissLoading")
    } else {
        None
    };
    let eff_coin: Option<bool> = match coin_filter {
        MulliganCoinFilter::Auto => snapshot.game.coin_play.map(|p| p == CoinPlay::Coin),
        MulliganCoinFilter::Play => Some(false),
        MulliganCoinFilter::Coin => Some(true),
        MulliganCoinFilter::All => None,
    };
    let eff_opp: Option<&str> = match opp_filter {
        MulliganOppFilter::Current => snapshot.opp.klass.as_deref(),
        MulliganOppFilter::All => None,
    };
    let resliced_constructed = (!is_arena)
        .then(|| {
            let raw = data.constructed_detail_raw.as_deref()?;
            let custom_filter =
                coin_filter != MulliganCoinFilter::Auto || opp_filter != MulliganOppFilter::Current;
            if !custom_filter {
                return None;
            }
            let coin_str = eff_coin.map(|c| if c { "coin" } else { "play" });
            let slice = hm_data::cloud::parse::constructed_mulligan_slice_from(coin_str, eff_opp);
            Some(hm_data::cloud::service::constructed_mulligan_observations_for_raw(raw, &slice))
        })
        .flatten();
    let constructed_observations = resliced_constructed
        .as_ref()
        .or(data.constructed_mulligan.as_deref());

    let mut all_card_ids: Vec<&str> = hand.iter().map(|c| c.card_id.as_str()).collect();
    if let Some(deck) = snapshot.deck.as_ref() {
        for c in &deck.cards {
            if !c.card_id.is_empty() && !all_card_ids.contains(&c.card_id.as_str()) {
                all_card_ids.push(c.card_id.as_str());
            }
        }
    }
    let personal = snapshot
        .deck
        .as_ref()
        .and_then(|d| d.code.as_deref())
        .and_then(|code| {
            data.lookups.personal_mulligan.for_opening_filtered(
                &snapshot.game,
                code,
                eff_opp,
                eff_coin,
                opp_filter == MulliganOppFilter::All,
                coin_filter != MulliganCoinFilter::Auto,
                all_card_ids.iter().copied(),
            )
        })
        .map(|rows| {
            use hm_contract::presentation::UiText;
            use hm_core::overlay_stage::PersonalMulliganStageStat;

            rows.into_iter()
                .map(|(id, (counts, scope, baseline_wr))| {
                    let opponent = scope.opponent.map_or_else(
                        || UiText::key("overlay.mullPersonalAllOpponents"),
                        |class| {
                            UiText::with_vars(
                                "overlay.mullArenaVs",
                                [("class", UiText::key(format!("class.{class}")))],
                            )
                        },
                    );
                    let order = UiText::key(match scope.coin {
                        Some(true) => "matches.filter.coin",
                        Some(false) => "matches.filter.play",
                        None => "overlay.mullPersonalBothOrders",
                    });
                    let source = UiText::join(
                        vec![UiText::key("overlay.mullPersonalDeck"), opponent, order],
                        " · ",
                    );
                    (
                        id,
                        PersonalMulliganStageStat {
                            offered: counts.offered,
                            kept: counts.kept,
                            kept_wins: counts.kept_wins,
                            kept_decided: counts.kept_decided,
                            baseline_wr,
                            source,
                        },
                    )
                })
                .collect::<indexmap::IndexMap<_, _>>()
        });
    let mull_in = hm_core::overlay_stage::MulliganStageInput {
        hand,
        meta: &data.meta.value,
        sources: &data.meta_sources.value,
        sample: data.meta_sample,
        // 「留牌一句」的云统计来源句读取本帧 cloud.constructed。
        cloud: Some(&*data.cloud.value),
        has_local: personal.is_some(),
        personal: personal.as_ref(),
        arena,
        constructed_observations,
        miss_key,
        data_source,
    };
    let mut mull_vm = hm_core::overlay_stage::mulligan_stage_vm(&mull_in);
    if let Some(vm) = mull_vm.as_mut() {
        if let Some(deck) = snapshot.deck.as_ref() {
            vm.deck = hm_core::overlay_stage::mulligan_deck_rows(deck, &mull_in);
        }
        vm.filters = build_mulligan_filter_pills(
            is_arena,
            settings,
            &snapshot.game,
            snapshot.opp.klass.as_deref(),
            coin_filter,
            opp_filter,
            data_source,
        );
        let is_aggregate = data
            .cloud
            .value
            .get("constructed")
            .and_then(|c| c.get("aggregate"))
            .and_then(Value::as_bool)
            == Some(true);
        let scope_base = (data_source != MulliganDataSource::Personal)
            .then(|| {
                arena
                    .and_then(|map| {
                        map.values()
                            .find_map(|r| {
                                (r.entry.mull_keep_sliced == Some(true)
                                    || r.entry.mull_wr_sliced == Some(true))
                                .then_some(r.baseline)
                                .flatten()
                            })
                            .or_else(|| map.values().find_map(|r| r.baseline))
                    })
                    .or_else(|| {
                        (!is_aggregate)
                            .then(|| {
                                constructed_observations.and_then(|map| {
                                    map.values()
                                        .find_map(|r| {
                                            (r.entry.mull_keep_sliced == Some(true)
                                                || r.entry.mull_wr_sliced == Some(true))
                                            .then_some(r.baseline)
                                            .flatten()
                                        })
                                        .or_else(|| map.values().find_map(|r| r.baseline))
                                })
                            })
                            .flatten()
                    })
            })
            .flatten();
        if let Some((base_wr, base_n)) = scope_base.filter(|&(_, n)| n > 0) {
            let wr_str = format!(
                "{}%",
                hm_contract::jsfmt::js_number_to_string(
                    hm_contract::jsfmt::js_round(base_wr * 10.0) / 10.0
                )
            );
            vm.sample_pill = Some(hm_contract::presentation::UiText::with_vars(
                "overlay.mullSampleSummary",
                [
                    (
                        "n",
                        hm_contract::presentation::UiText::raw(hm_contract::jsfmt::compact_count(
                            base_n as f64,
                        )),
                    ),
                    ("wr", hm_contract::presentation::UiText::raw(wr_str)),
                ],
            ));
        }
        use hm_contract::presentation::UiText;
        if is_arena {
            let cur_time = settings
                .get("arenaTimeSlice")
                .and_then(Value::as_str)
                .unwrap_or("last-patch");
            let time_key = match cur_time {
                "current-season" => "slice.current-season",
                "past-3" => "slice.past-3",
                "past-7" => "slice.past-7",
                "past-20" => "slice.past-20",
                _ => "slice.last-patch",
            };
            let mode_key = if snapshot.game.game_type.as_deref() == Some("GT_UNDERGROUND_ARENA") {
                "arena.seasonMode.underground"
            } else {
                "arena.seasonMode.normal"
            };
            let mut parts = vec![UiText::key(mode_key)];
            if let Some(opp_cls) = snapshot
                .opp
                .klass
                .as_deref()
                .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("NEUTRAL"))
            {
                parts.push(UiText::with_vars(
                    "overlay.mullArenaVs",
                    [(
                        "class",
                        UiText::key(format!("class.{}", opp_cls.to_ascii_uppercase())),
                    )],
                ));
            }
            parts.push(UiText::key(time_key));
            vm.slice = Some(UiText::join(parts, " · "));
            vm.slice_key = Some("arenaTimeSlice".to_owned());
            vm.slice_next = Some(
                if cur_time == "last-patch" {
                    "current-season"
                } else {
                    "last-patch"
                }
                .to_owned(),
            );
        } else {
            let cur_rank = settings
                .get("constructedRank")
                .and_then(Value::as_str)
                .unwrap_or("legend-diamond");
            let rank_key = if cur_rank == "legend" {
                "slice.legend"
            } else {
                "slice.legend-diamond"
            };
            let cur_time = settings
                .get("constructedTime")
                .and_then(Value::as_str)
                .unwrap_or("last-patch");
            let time_key = match cur_time {
                "past-seven" => "slice.past-seven",
                "past-three" => "slice.past-three",
                _ => "slice.last-patch",
            };
            let mut parts = vec![UiText::key(rank_key), UiText::key(time_key)];
            if let Some(opp_cls) = snapshot
                .opp
                .klass
                .as_deref()
                .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("NEUTRAL"))
            {
                parts.push(UiText::with_vars(
                    "overlay.mullArenaVs",
                    [(
                        "class",
                        UiText::key(format!("class.{}", opp_cls.to_ascii_uppercase())),
                    )],
                ));
            }
            vm.slice = Some(UiText::join(parts, " · "));
            vm.slice_key = Some("constructedRank".to_owned());
            vm.slice_next = Some(
                if cur_rank == "legend" {
                    "legend-diamond"
                } else {
                    "legend"
                }
                .to_owned(),
            );
        }
    }
    overlay.mulligan = mull_vm;
    // 真机缺陷 #9 诊断：整排无留牌率时记一次原因与云端构筑摘要（同一组候选只记一次，热帧不重复）
    let Some(miss) = overlay.mulligan.as_ref().and_then(|m| m.miss.as_ref()) else {
        return;
    };
    let ids: Vec<&str> = hand.iter().map(|c| c.card_id.as_str()).collect();
    let key = format!(
        "{}|{}|{miss:?}",
        snapshot.game.match_started_at.unwrap_or(0),
        ids.join(",")
    );
    let mut last = LAST_MULLIGAN_MISS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *last == key {
        return;
    }
    let constructed = data.cloud.value.get("constructed");
    let field = |k: &str| {
        constructed
            .and_then(|c| c.get(k))
            .map_or_else(|| "无".to_owned(), Value::to_string)
    };
    tracing::info!(
        "[overlay] 留牌舞台整排无留牌率（{miss:?}）：构筑摘要 环境 {} 聚合 {} 原型 {}，metaStats {} 条，候选 {ids:?}",
        field("format"),
        field("aggregate"),
        field("archetypeId"),
        data.meta.value.as_object().map_or(0, serde_json::Map::len)
    );
    *last = key;
}

/// 悬浮层计数徽章（[`hm_core::counters::badges`]）：`AppState.counterBadges`，宿主每帧恒给
/// （计数器模块关着 / 本帧没有 `counters` 时为空表）。纯计算，读本帧已叠好的 `counters` / `game` / `opp` / `deck`
/// 与下发给渲染层的那份脱敏设置分片（`showCounters` / `counterModes` / `clickThroughLocked` 都不是密钥），
/// 以及引擎锁内带出的两侧「施放结果丢失」、本局历史缺口与「不知道」的计数（快照里都没有）；
/// 另有自动档按本局模式的可用卡池收起的计数（`Tracker::unreachable_counters`，快照里同样没有）；
/// 不读时钟，内容不变时热帧去重照常生效。渲染层的「+N」展开态是窗口里的会话记忆，不进宿主。
pub(super) struct CounterBadgeEngineFacts<'a> {
    pub spell_results_lost: (bool, bool),
    pub history_gap: Option<hm_core::counters::badges::HistoryGap>,
    pub unknown: &'a [hm_core::counters::badges::UnknownCounter],
    pub unreachable: &'a [hm_core::counters::badges::UnreachableCounter],
    pub starship_pool: (bool, bool),
    pub extra_counters: &'a hm_core::counters::ExtraCounters,
}

pub(super) fn attach_counter_badges(
    snapshot: &mut hm_contract::types::AppState,
    settings: &Value,
    facts: CounterBadgeEngineFacts<'_>,
) {
    use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
    let settings = BadgeSettings::from_settings_json(settings);
    let (mine_lost, opp_lost) = facts.spell_results_lost;
    let (mine_starship_pool, opp_starship_pool) = facts.starship_pool;
    let has_extra =
        !facts.extra_counters.icons.is_empty() || !facts.extra_counters.slots.is_empty();
    let mut input = BadgeInput::from_state(snapshot, &settings)
        .with_spell_results_lost(mine_lost, opp_lost)
        .with_history_gap(facts.history_gap)
        .with_unknown(facts.unknown)
        .with_unreachable(facts.unreachable)
        .with_starship_pool(mine_starship_pool, opp_starship_pool);
    if has_extra {
        input = input.with_extra_counters(facts.extra_counters);
    }
    let badges = counter_badges(&input);
    snapshot.counter_badges = Some(badges);
}

fn arena_drafted_runes(
    drafted: &[hm_contract::arena_draft::ArenaDraftedCardVM],
    cards: Option<&hm_data::cards::CardsDb>,
) -> Option<hm_contract::types::DeckRunes> {
    let db = cards?;
    let mut r = hm_contract::types::DeckRunes::default();
    for c in drafted {
        if let Some(rc) = db.get_by_alias(&c.card_id).and_then(|d| d.rune_cost) {
            r.blood = r.blood.max(rc.blood);
            r.frost = r.frost.max(rc.frost);
            r.unholy = r.unholy.max(rc.unholy);
        }
    }
    ((r.blood + r.frost + r.unholy) > 0).then_some(r)
}

/// 竞技场局外悬浮层。选秀读取当前选项与重抽参考，待战读取当前轮次的套牌。
pub(super) fn attach_arena_draft(
    snapshot: &mut hm_contract::types::AppState,
    settings: &Value,
    drafted: &[hm_contract::arena_draft::ArenaDraftedCardVM],
    cards: Option<&hm_data::cards::CardsDb>,
) {
    use hm_data::arena::draft_view::{arena_draft_vm, ArenaDraftInput};
    use hm_data::arena_pick_score::{arena_draft_active, arena_draft_panel_visible};
    let hs = &snapshot.hs;
    let drafting = arena_draft_active(
        hs.scene.as_deref(),
        hs.arena_offer.as_ref().map_or(0, |o| o.cards.len()),
        hs.arena_draft_mode.as_deref(),
    );
    let ready = hm_core::log::arena::arena_ready_deck(
        hs.scene.as_deref(),
        hs.arena_draft_mode.as_deref(),
        snapshot.game.in_game,
    );
    let runes = arena_drafted_runes(drafted, cards);
    if ready {
        snapshot.arena_draft = Some(hm_contract::arena_draft::ArenaDraftVM {
            list: hm_contract::arena_draft::ArenaDraftListVM {
                kind: hm_contract::arena_draft::ArenaDraftListKind::Ready,
                ..Default::default()
            },
            drafted: drafted.to_vec(),
            runes,
            ..Default::default()
        });
        return;
    }
    if !arena_draft_panel_visible(drafting, snapshot.game.in_game) {
        snapshot.arena_draft = None;
        return;
    }
    let flag = |key: &str| settings.get(key).and_then(Value::as_bool);
    let mut vm = arena_draft_vm(&ArenaDraftInput {
        offer: hs.arena_offer.as_ref(),
        redraft: hs.arena_redraft.as_ref(),
        mem_reader: hs.mem_reader.as_ref(),
        memory_reader_enabled: flag("memoryReaderEnabled") == Some(true),
        cloud_stats_enabled: flag("cloudStatsEnabled") != Some(false),
        cards,
    });
    vm.drafted = drafted.to_vec();
    vm.runes = runes;
    for w in &mut vm.stage.cards {
        let linked: i64 = drafted
            .iter()
            .filter(|d| {
                d.linked_options.iter().any(|id| id == &w.card_id)
                    || d.conditional_options.iter().any(|c| c.card_id == w.card_id)
            })
            .map(|d| d.count.max(1))
            .sum();
        if linked > 0 {
            w.synergy_count = Some(w.synergy_count.unwrap_or(0).max(linked));
        }
    }
    snapshot.arena_draft = Some(vm);
}

/// 构筑对手面板（[`hm_core::opp_panel`]）：先给对手原型叠云端环境胜率（`opp.archetype.cloudWr`，
/// 进热帧、各窗口都收），再算 `AppState.oppPanel`（宿主每帧恒给，只发悬浮层类窗口，见 [`scoped_fields`]）。
///
/// 纯计算，读本帧已叠好的 `opp`（历史交手已叠、对手名已按主播模式脱敏——所以必须在 `mask_opponent_names` 之后）、
/// `secrets` / `game`，云统计分片原值（`archetypes` / `constructed`，关着时分片是 `null`）与下发给
/// 渲染层的那份脱敏设置分片（`uiMode` / `show*` / `overlayPreview` 都不是密钥）；不读时钟，内容不变时热帧去重照常生效。
pub(super) fn attach_opp_panel(
    snapshot: &mut hm_contract::types::AppState,
    settings: &Value,
    cloud: &Value,
    focused_secret_slot: Option<(usize, usize)>,
    secret_cand_meta: Vec<hm_contract::opp_panel::SecretCandMetaVM>,
    cards: Option<&hm_data::cards::CardsDb>,
) {
    use hm_contract::opp_panel::{SecretCandMetaVM, DEMO_SECRETS};
    use hm_contract::types::UiText;
    use hm_core::deck_panel::IngestAlertFlags;
    use hm_core::opp_panel::{cloud_wr_of, opp_panel_vm, CloudSlice, OppPanelFlags, OppPanelInput};
    if let Some(archetype) = snapshot.opp.archetype.as_mut() {
        archetype.cloud_wr = cloud_wr_of(archetype, cloud);
    }
    let mut panel = opp_panel_vm(&OppPanelInput {
        opp: &snapshot.opp,
        secrets: snapshot.secrets.as_ref(),
        game: &snapshot.game,
        slice: CloudSlice::from_cloud_json(cloud),
        flags: OppPanelFlags::from_settings_json(settings),
        // `oppPanel.ingestAlerts`：读叠好的 `game` / `hs`（`attach_shell_vm` 之后才有 `hs.logIngestError`）
        ingest: IngestAlertFlags::of(&snapshot.game, &snapshot.hs),
    });
    if let Some(sec) = panel.secrets.as_mut() {
        if let Some((idx, total)) = focused_secret_slot {
            sec.filter_hint = Some(if total > 1 {
                UiText::with_vars(
                    "overlay.secretFocusing",
                    [
                        ("i", UiText::raw(idx.to_string())),
                        ("n", UiText::raw(total.to_string())),
                    ],
                )
            } else {
                UiText::key("overlay.secretFocusingSingle")
            });
        }
        sec.active_slots = if focused_secret_slot.is_some() {
            Some(1)
        } else {
            snapshot
                .secrets
                .as_ref()
                .map(|s| s.count)
                .filter(|&n| n > 0)
        };
        if sec.demo {
            sec.cand_meta = DEMO_SECRETS
                .iter()
                .map(|d| SecretCandMetaVM {
                    card_id: d.card_id.to_owned(),
                    card_class: cards
                        .and_then(|db| db.get_by_alias(d.card_id))
                        .and_then(|c| c.card_class.clone())
                        .or_else(|| Some("MAGE".to_owned())),
                    slot_hits: i64::from(d.possible),
                    narrowest_pool: 2,
                })
                .collect();
        } else if !secret_cand_meta.is_empty() {
            sec.cand_meta = secret_cand_meta;
        } else if let (Some(live), Some(db)) = (snapshot.secrets.as_ref(), cards) {
            sec.cand_meta = live
                .known
                .iter()
                .flatten()
                .map(|k| SecretCandMetaVM {
                    card_id: k.card_id.clone(),
                    card_class: db
                        .get_by_alias(&k.card_id)
                        .and_then(|c| c.card_class.clone()),
                    slot_hits: 1,
                    narrowest_pool: 1,
                })
                .chain(live.candidates.iter().map(|c| {
                    SecretCandMetaVM {
                        card_id: c.card_id.clone(),
                        card_class: db
                            .get_by_alias(&c.card_id)
                            .and_then(|card| card.card_class.clone()),
                        slot_hits: i64::from(c.possible),
                        narrowest_pool: 999,
                    }
                }))
                .collect();
        }
    }
    snapshot.opp_panel = Some(panel);
}

/// 悬浮层构筑·卡组面板（[`hm_core::deck_panel`]）：`deck` / `opp` 的逐行口径（抽牌概率、meta 胜率、
/// 联动、显示已抽过滤与灰显、牌库已知牌与手牌标签）与 `AppState.deckPanel`（告警行、底栏胶囊；宿主每帧恒给）。
///
/// 纯计算、锁外：设置读下发给渲染层的那份脱敏分片（四项开关都不是密钥）；meta 胜率按卡 id 在 `metaStats` /
/// `metaStatsSources` 分片原值里多键回查（只查本帧卡组行，不反序列化整张表），云统计来源句读 `cloud` 分片的
/// `constructed`。不读时钟，内容不变时热帧去重照常生效。必须在 `attach_shell_vm` 之后（读叠好的 `hs`）。
pub(super) fn attach_deck_panel(
    snapshot: &mut hm_contract::types::AppState,
    settings: &Value,
    data: &DataPlane,
) {
    use hm_core::deck_panel::{DeckPanelSettings, MetaTables};
    let meta = MetaTables {
        stats: Some(&*data.meta.value),
        sources: Some(&*data.meta_sources.value),
        sample: data.meta_sample,
        cloud: Some(&*data.cloud.value),
    };
    hm_core::deck_panel::attach_deck_panel(
        snapshot,
        DeckPanelSettings::from_settings_json(settings),
        &meta,
    );
}

/// 战棋面板（[`hm_core::bg::panel`]）：`AppState.bgPanel`，本帧有战棋 VM 时给（只发悬浮层类窗口）。
/// 读本帧已叠好云端场均 / 英雄候选 / 对手 MMR 并已脱敏的 `bg`、随从池、`session` / `game`、宿主内存里的本局置顶，以及
/// 下发给渲染层的那份脱敏设置分片（置顶三键 / 云统计开关 / 切片 / 今日会话开关都不是密钥）。纯计算、不读时钟，内容不变时
/// 热帧去重照常生效；渲染层的折叠 / 展开 / 种族筛选是窗口里的视图状态，不进宿主。
pub(super) fn attach_bg_panel(
    snapshot: &mut hm_contract::types::AppState,
    pool: Option<&hm_contract::bg::BgPoolVM>,
    session_pins: &hm_core::bg::panel::BgPins,
    settings: &Value,
) {
    use hm_core::bg::panel::{bg_panel_vm, BgPanelInput, BgPanelSettings};
    use hm_core::deck_panel::IngestAlertFlags;
    let settings = BgPanelSettings::from_settings_json(settings);
    let panel = snapshot.bg.as_ref().map(|bg| {
        bg_panel_vm(&BgPanelInput {
            bg,
            pool,
            session: snapshot.session.as_ref(),
            turn: snapshot.game.turn,
            game_type: snapshot.game.game_type.as_deref(),
            session_pins,
            settings: &settings,
            // 告警行读叠好的 `game` / `hs`（`attach_shell_vm` 之后才有 `hs.logIngestError`）
            ingest: IngestAlertFlags::of(&snapshot.game, &snapshot.hs),
        })
    });
    snapshot.bg_panel = panel;
}

/// 对手传说组提示：竞技场对局里按本机「传说 → 组卡」表叠 `opp.arenaPackageHints`。
///
/// 判定是 hm-data 的纯函数 [`hm_data::arena::packages::arena_package_hints`]；这里只取对手打出过的牌、
/// 查卡面。非竞技场对局 / 表为空 / 没有命中时不填（缺省）。
pub(super) fn attach_arena_package_hints(
    snapshot: &mut hm_contract::types::AppState,
    index: &hm_data::arena::packages::ArenaPackageIndex,
    cards: Option<&hm_data::cards::CardsDb>,
) {
    snapshot.opp.arena_package_hints = None;
    if snapshot
        .opp
        .arena_legendary_buckets
        .as_ref()
        .is_some_and(|v| !v.is_empty())
        || index.is_empty()
        || !hm_contract::game_type::is_arena_type(snapshot.game.game_type.as_deref())
        || snapshot.opp.played.is_empty()
    {
        return;
    }
    let played: Vec<&str> = snapshot
        .opp
        .played
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    let lookup = |id: &str| {
        let card = cards?.get(id)?;
        Some(hm_contract::types::CardLiteVM {
            card_id: id.to_string(),
            name: card.name.clone(),
            cost: card.cost,
            rarity: card.rarity.clone(),
            ..hm_contract::types::CardLiteVM::default()
        })
    };
    let hints = hm_data::arena::packages::arena_package_hints(index, &played, &lookup);
    if !hints.is_empty() {
        snapshot.opp.arena_package_hints = Some(hints);
    }
}

fn arena_class_overview(
    cloud: &hm_data::cloud::runtime::CloudState,
    mode: hm_contract::types::ArenaMode,
) -> Option<&indexmap::IndexMap<String, hm_data::cloud::parse::ArenaClassCloudStat>> {
    use hm_contract::types::ArenaMode;
    let (overview, time) = match mode {
        ArenaMode::Normal => (&cloud.arena_class_normal, &cloud.arena_class_normal_time),
        ArenaMode::Underground => (&cloud.arena_class_ug, &cloud.arena_class_ug_time),
    };
    overview
        .as_deref()
        .filter(|_| !time.is_empty() && *time == cloud.arena_class_time_slice)
}

pub(super) fn arena_match_meta(
    game: &hm_contract::types::GameVM,
    cloud: &hm_data::cloud::runtime::CloudState,
    cloud_enabled: bool,
    power_context: Option<String>,
) -> Option<crate::stores::ArenaMetaInput> {
    let mode = hm_data::arena::runs::arena_mode_from_game_type(game.game_type.as_deref())?;
    let predates_window = cloud.arena_class_time_slice == "last-patch"
        && game
            .match_started_at
            .zip(cloud.arena_patch_start_ms)
            .is_some_and(|(started, patch)| started < patch);
    Some(crate::stores::ArenaMetaInput {
        mode,
        hero_class: game.my_class.clone(),
        power_context,
        // Keep Arena mode in the frame so Constructed stats cannot fall through.
        cloud_enabled: cloud_enabled && !predates_window,
    })
}

pub(super) fn arena_discover_stats(
    cloud: &hm_data::cloud::runtime::CloudState,
    input: &crate::stores::ArenaMetaInput,
    discover: &hm_contract::types::DiscoverVM,
) -> Option<hm_contract::types::DiscoverVM> {
    use hm_data::arena_pick_score::{arena_class_context, lookup_arena_stat};
    use hm_data::cloud::{
        parse::{arena_class_row, ARENA_MIN_WR_SAMPLE},
        runtime::ArenaClassTable,
    };

    let (class, global) = crate::stores::Stores::arena_stat_tables(cloud, input);
    class.or(global)?;
    let player_class = arena_class_context(input.hero_class.as_deref());
    let baseline = arena_class_row(
        arena_class_overview(cloud, input.mode),
        player_class.as_deref(),
    )
    .filter(|row| row.games >= ARENA_MIN_WR_SAMPLE)
    .map(|row| row.wr);
    let mut discover = discover.clone();
    for card in discover
        .cards
        .iter_mut()
        .filter(|card| card.assemble_half.is_none())
    {
        let drawn = |table: Option<&ArenaClassTable>| {
            let stat = lookup_arena_stat(table?, &card.card_id)?;
            let (wr, n) = (stat.drawn_wr?, stat.drawn_n?);
            ((0.0..=100.0).contains(&wr) && n.is_finite() && n >= ARENA_MIN_WR_SAMPLE)
                .then_some((wr, n as i64))
        };
        if let Some((wr, n)) = drawn(class) {
            card.wr = Some(wr);
            card.wr_n = Some(n);
            card.arena_drawn_delta = baseline.map(|base| wr - base);
        } else if let Some((wr, n)) = drawn(global) {
            card.wr = Some(wr);
            card.wr_n = Some(n);
            card.arena_drawn_global = Some(true);
        }
    }
    Some(discover)
}

pub(super) fn arena_mulligan_stats(
    cloud: &hm_data::cloud::runtime::CloudState,
    input: &crate::stores::ArenaMetaInput,
    opp: &hm_contract::types::OppVM,
    card_ids: &[String],
    opp_filter: hm_contract::types::MulliganOppFilter,
) -> Option<indexmap::IndexMap<String, hm_core::overlay_stage::ArenaMulliganStageStat>> {
    use hm_contract::presentation::UiText;
    use hm_contract::types::{ArenaMode, MetaStatEntry, MulliganOppFilter};
    use hm_core::overlay_stage::ArenaMulliganStageStat;
    use hm_data::arena_pick_score::{arena_class_context, lookup_arena_stat};
    use hm_data::cloud::parse::{arena_class_row, ARENA_MIN_WR_SAMPLE};

    let (class, global) = crate::stores::Stores::arena_stat_tables(cloud, input);
    class.or(global)?;
    let player_class = arena_class_context(input.hero_class.as_deref());
    let opponent_class = (opp_filter == MulliganOppFilter::Current)
        .then(|| arena_class_context(opp.klass.as_deref()))
        .flatten();
    let class_table = arena_class_overview(cloud, input.mode);
    let mode_key = match input.mode {
        ArenaMode::Normal => "arena.seasonMode.normal",
        ArenaMode::Underground => "arena.seasonMode.underground",
    };
    Some(
        card_ids
            .iter()
            .filter_map(|card_id| {
                let select = |table, player_class: Option<&str>| {
                    let row = lookup_arena_stat(table?, card_id)?;
                    let matchup = opponent_class
                        .as_deref()
                        .and_then(|opponent| row.mulligan_matchups.get(opponent));
                    let rates = matchup.or(row.mulligan.as_ref())?;
                    let scope = player_class.map_or_else(
                        || UiText::key("overlay.mullArenaAllClasses"),
                        |class| UiText::key(format!("class.{}", class.to_ascii_uppercase())),
                    );
                    let mut source = vec![UiText::raw("Firestone"), UiText::key(mode_key), scope];
                    if let Some(opponent) = opponent_class.as_ref().filter(|_| matchup.is_some()) {
                        source.push(UiText::with_vars(
                            "overlay.mullArenaVs",
                            [(
                                "class",
                                UiText::key(format!("class.{}", opponent.to_ascii_uppercase())),
                            )],
                        ));
                    }
                    // Compare only within the same mode, player class and opponent scope.
                    let baseline = arena_class_row(class_table, player_class).and_then(|base| {
                        if matchup.is_some() {
                            let vs = base.matchups.get(opponent_class.as_deref()?)?;
                            Some((100.0 * vs.wins / vs.games, vs.games as i64))
                        } else {
                            Some((base.wr, base.games as i64))
                        }
                    });
                    Some(ArenaMulliganStageStat {
                        entry: MetaStatEntry {
                            wr: row.drawn_wr,
                            wr_n: row.drawn_n.map(|n| n as i64),
                            mull_keep: Some(rates.keep_pct),
                            mull_keep_n: Some(rates.offered_n as i64),
                            mull_keep_reliable: Some(rates.offered_n >= ARENA_MIN_WR_SAMPLE),
                            mull_keep_sliced: matchup.is_some().then_some(true),
                            mull_wr: rates.opening_wr,
                            mull_wr_n: rates.opening_n.map(|n| n as i64),
                            ..MetaStatEntry::default()
                        },
                        source: UiText::join(source, " · "),
                        baseline,
                    })
                };
                let row =
                    select(class, player_class.as_deref()).or_else(|| select(global, None))?;
                Some((card_id.clone(), row))
            })
            .collect(),
    )
}

impl DataPlane {
    /// 在 `Ctx` 锁外采集数据面快照。
    ///
    /// 竞技场键与三选一候选来自本帧已经捕获的引擎输入，不另读其它修订的事实。
    #[must_use]
    pub fn collect(ctx: &AppContext, engine: &EngineFrameInput) -> Self {
        let (cloud_input, mull_opp_filter) = ctx.read_settings(|c| {
            let opp_f = if c.settings.text("mulliganOppFilter") == "all" {
                hm_contract::types::MulliganOppFilter::All
            } else {
                hm_contract::types::MulliganOppFilter::Current
            };
            (crate::stores::CloudShardInput::of(&c.settings), opp_f)
        });
        let cloud_enabled = cloud_input.enabled;
        let stores = ctx.stores();
        let cloud = stores.cloud_snapshot();
        let matches = stores.match_snapshot();
        let (cards_db, cards) = stores.cards_frame_view();
        let cards_revision = cards_db.revision;
        let arena_power_id = engine.my_hero_power.clone().or_else(|| {
            let my_cls = hm_data::arena_pick_score::arena_class_context(
                engine.snapshot.game.my_class.as_deref(),
            )?;
            let run = stores.arena().current()?;
            let run_cls = crate::stores::current_arena_hero_class(&stores)?;
            (hm_data::arena_pick_score::arena_class_context(Some(&run_cls)).as_deref()
                == Some(my_cls.as_str()))
            .then_some(run.hero_power_card_id)?
        });
        let arena_power_context = hm_data::arena::view::normalized_arena_hero_power_context(
            &cards,
            engine.snapshot.game.my_class.as_deref(),
            arena_power_id.as_deref(),
        );
        let arena_meta = arena_match_meta(
            &engine.snapshot.game,
            &cloud.state,
            cloud_enabled,
            arena_power_context,
        );
        let arena_view =
            stores.arena_runs_view_at(&cloud, &matches, cards_revision, &cards, cloud_enabled);
        let arena_draft_mode = stores.arena().draft_mode();
        let arena_offer = stores.build_arena_offer_at(
            &cloud,
            cards_revision,
            &cards,
            &arena_offer_input(&engine.hs),
            cloud_enabled,
        );
        let drafting = hm_data::arena_pick_score::arena_draft_active(
            engine.hs.scene.as_deref(),
            arena_offer.as_ref().map_or(0, |offer| offer.cards.len()),
            arena_draft_mode.as_deref(),
        );
        let ready = hm_core::log::arena::arena_ready_deck(
            engine.hs.scene.as_deref(),
            arena_draft_mode.as_deref(),
            engine.snapshot.game.in_game,
        );
        let arena_drafted = if ready || (drafting && !engine.snapshot.game.in_game) {
            stores.arena_drafted_cards_at(&crate::stores::ArenaDraftedCardsInput {
                cloud: &cloud,
                cards_revision,
                cards: &cards,
                offer: arena_offer.as_ref().filter(|_| !ready),
                selected_mode: engine
                    .hs
                    .mem_reader
                    .as_ref()
                    .and_then(|m| m.arena_selection_mode),
                rules: engine.rules.as_deref(),
                cloud_enabled,
            })
        } else {
            std::sync::Arc::default()
        };
        let updated_at = cloud.state.stats_updated_at.map(|v| v as i64);
        let fetched_at = cloud.state.stats_fetched_at.map(|v| v as i64);
        let stale_at = cloud.state.stats_stale_at.map(|v| v as i64);
        let arena_mulligan = arena_meta.as_ref().and_then(|input| {
            let ids = collect_arena_mulligan_card_ids(
                engine.mulligan_linger_hand.as_deref(),
                engine.snapshot.deck.as_ref(),
            );
            if ids.is_empty() {
                return None;
            }
            arena_mulligan_stats(
                &cloud.state,
                input,
                &engine.snapshot.opp,
                &ids,
                mull_opp_filter,
            )
        });
        let arena_discover = arena_meta.as_ref().and_then(|input| {
            arena_discover_stats(&cloud.state, input, engine.snapshot.discover.as_ref()?)
        });
        Self {
            cards_db,
            cloud: stores.cloud_shard_at(&cloud, &cloud_input),
            meta: stores.meta_shard_at(&cloud, arena_meta.as_ref()),
            meta_sources: stores.meta_sources_shard_at(&cloud, arena_meta.as_ref()),
            meta_sample: hm_data::meta::meta_stats_sample_flag(
                cloud.meta.is_empty(),
                cloud.meta.is_sample(),
            ),
            cloud_stats_enabled: Some(cloud_enabled),
            constructed_mulligan_pending: cloud_enabled
                && !cloud.state.constructed_loaded
                && !cloud.state.constructed_fetch_complete,
            constructed_mulligan: (cloud_enabled && !cloud.state.constructed_mulligan.is_empty())
                .then(|| std::sync::Arc::clone(&cloud.state.constructed_mulligan)),
            constructed_detail_raw: cloud_enabled
                .then(|| cloud.state.constructed_detail_raw.clone())
                .flatten(),
            arena_mulligan,
            arena_discover,
            matches_revision: matches.revision as i64,
            arena_revision: stores.arena_revision(),
            arena_season: arena_view.season_vm.clone(),
            arena_runs_total: arena_view.rows.len() as i64,
            pending_match_writes: stores.pending_match_writes_vm(),
            lost_matches: stores.lost_matches_vm(),
            arena_draft_mode,
            arena_offer,
            arena_drafted,
            cloud_stats_updated_at: updated_at,
            cloud_stats_fetched_at: fetched_at,
            cloud_stats_stale_at: stale_at,
            card_sets_degraded: cards.arena_sets_status().degraded,
            update_source_configured: crate::update::update_source_configured(ctx.update_repo()),
            store_issues: stores.store_issues(),
            loop_health: ctx.supervisor().vm(),
            shell: ctx.shell_plane(),
            restore_notice: stores.restore_notice_vm(),
            lookups: stores.state_lookups_at(&cloud, &matches),
            arena_deck_frame_stats: stores.arena_deck_frame_stats(),
            arena_redraft: stores
                .arena()
                .is_redrafting()
                .then(|| arena_view.redraft.clone())
                .flatten(),
            arena_packages: stores.arena_package_index(),
            net_health: stores.net_health_vm(),
            skin: std::sync::Arc::clone(ctx.skin_shards()),
        }
    }
}

/// `AppState.hs`（状态页的数据源，类型化 `HsVM`）：`Ctx` 的壳层字段、引擎那四项（锁外先取好）
/// 与数据面合成。
///
/// 在 `Ctx` 锁内调，引擎那四项由调用方在引擎锁内先取好（[`EngineHsInput::collect`]，不得在 `Ctx` 锁内取）：
/// 生产两个调用点 [`ShellFrameInput::collect`]（帧）与诊断快照都按此顺序采集。
///
/// **结构体字面量逐字段写全、不用 `..Default::default()`**：`HsVM` 新增字段时这里编译不过，
/// 装配方必须为新增字段明确提供来源，避免在手拼 Map 时静默遗漏。
#[must_use]
pub fn build_hs_vm_with(
    c: &ShellState,
    settings: &crate::settings_state::HsSettings,
    engine: &EngineHsInput,
    data: &DataPlane,
) -> hm_contract::types::HsVM {
    // 存档问题先取四个存储，再追加 settings。
    let mut issues = data.store_issues.clone();
    issues.extend(settings.issues.clone());
    let integrations =
        data.shell
            .integrations
            .hs_fields(crate::integrations::IntegrationsEnabled {
                obs: settings.obs_enabled,
                twitch: settings.twitch_enabled,
                http_overlay: settings.http_overlay_enabled,
            });
    let obs_secret_issue = settings.obs_secret_issue;
    let twitch_secret_issue = settings.twitch_secret_issue;
    // ── 引擎侧的四项（`engine`，引擎锁内先取好）──
    // `arenaDraftMode` 取数据面的存储视图：引擎解析的 SetDraftMode 经
    // Stores::on_arena_event 写入该视图，视图还包含历史。
    hm_contract::types::HsVM {
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        hs_path: Some(c.hs_install_dir.clone()).filter(|s| !s.is_empty()),
        logs_dir: c.watcher_logs_dir.clone(),
        scene: engine.scene.clone(),
        process_running: c.hs_process_running,
        process_detection_error: c.hs_process_detection_error.then_some(true),
        log_config_changed: c.log_config_changed.then_some(true),
        log_config_error: c.log_config_error.clone(),
        // `hm_core::log::tail::log_ingest_error_text(watcher 降级, 本局解析异常)`；
        // 引擎未装配时退回 `Ctx` 上那份（占位写入点）
        log_ingest_error: engine
            .log_ingest_error
            .clone()
            .or_else(|| c.log_ingest_error.clone()),
        // 常驻循环健康度：状态页据 restarts 露出「追踪线程已重启 N 次」
        loop_health: Some(data.loop_health.clone()),
        update_available: c.update_available.clone(),
        update_check_error: c.update_check_error.clone(),
        update_source_configured: data.update_source_configured,
        auto_launch_error: c.auto_launch_error.clone(),
        pending_match_writes: data.pending_match_writes.clone(),
        lost_matches: data.lost_matches.clone(),
        store_issues: (!issues.is_empty()).then_some(issues),
        obs_connected: integrations.obs_connected,
        obs_foreign_recording: integrations.obs_foreign_recording,
        obs_auth_error: integrations.obs_auth_error,
        obs_secret_issue,
        // 独立卡组面板存活状态直接下发，不套集成开关；未开面板就是 false。
        extra_deck_window_ready: Some(data.shell.extra_deck_window_ready),
        twitch_connected: integrations.twitch_connected,
        twitch_auth_error: integrations.twitch_auth_error,
        twitch_secret_issue,
        obs_remote_blocked: integrations.obs_remote_blocked,
        http_overlay_ready: integrations.http_overlay_ready,
        http_overlay_error: integrations.http_overlay_error,
        http_overlay_token_reset: integrations.http_overlay_token_reset,
        cloud_stats_updated_at: data.cloud_stats_updated_at,
        cloud_stats_fetched_at: data.cloud_stats_fetched_at,
        cloud_stats_stale_at: data.cloud_stats_stale_at,
        mem_reader: engine
            .mem_reader
            .as_ref()
            .map(|m| with_arena_deck_frame_stats(m, data.arena_deck_frame_stats.clone())),
        hs_window: c.hs_window_vm.clone(),
        arena_runs_total: (data.arena_runs_total > 0).then_some(data.arena_runs_total),
        arena_season: Some(data.arena_season.clone()),
        arena_offer: data.arena_offer.clone(),
        arena_draft_mode: data.arena_draft_mode.clone(),
        card_sets_degraded: data.card_sets_degraded.then_some(true),
        catchup: engine.catchup.clone(),
        // 炉石在跑却没有输出对局日志
        logs_silent: c.onboard.hs_logs_silent.then_some(true),
        // 设置里的自定义安装目录没被采用的原因码
        hs_path_rejected: c.onboard.hs_path_reject.map(|r| r.code().into()),
        // 本次启动「从备份恢复」的换入结论（渲染层首帧 toast 一次）
        restore_notice: data.restore_notice.clone(),
        // 地下竞技场输后重抽的整副排序
        arena_redraft: data.arena_redraft.clone(),
        // 离线快照模式 / 国服官网卡库兜底不可用（状态页「网络」行）
        net_health: data.net_health.clone(),
        // 日志摄入故障的结构化形态（渲染层按 i18n 拼句，诊断串只进悬停）
        log_ingest_issues: (!engine.log_ingest_issues.is_empty())
            .then(|| engine.log_ingest_issues.clone()),
        // 注册失败的全部热键（设置页挂到各自那一行）
        hotkey_register_failures: (!c.hotkey_register_failures.is_empty())
            .then(|| c.hotkey_register_failures.clone()),
    }
}

fn collect_arena_mulligan_card_ids(
    linger: Option<&[hm_contract::types::CardLiteVM]>,
    deck: Option<&hm_contract::types::DeckVM>,
) -> Vec<String> {
    let mut seen = indexmap::IndexSet::<String>::new();
    if let Some(linger) = linger {
        for c in linger {
            if !c.card_id.is_empty() {
                seen.insert(c.card_id.clone());
            }
        }
    }
    if let Some(deck) = deck {
        if let Some(hand) = deck.mulligan_hand.as_deref() {
            for c in hand {
                if !c.card_id.is_empty() {
                    seen.insert(c.card_id.clone());
                }
            }
        }
        for c in &deck.cards {
            if !c.card_id.is_empty() {
                seen.insert(c.card_id.clone());
            }
        }
    }
    seen.into_iter().collect()
}

#[cfg(test)]
mod r14_tests {
    use super::collect_arena_mulligan_card_ids;
    use hm_contract::types::{CardLiteVM, CardVM, DeckVM};

    #[test]
    fn arena_mulligan_card_ids_preserve_linger_when_deck_or_mulligan_hand_empty() {
        let linger = vec![
            CardLiteVM {
                card_id: "LINGER_ONLY".into(),
                ..Default::default()
            },
            CardLiteVM {
                card_id: "SHARED_CARD".into(),
                ..Default::default()
            },
        ];
        // Deck unbound (None): linger cards still collected for Arena mulligan stats!
        assert_eq!(
            collect_arena_mulligan_card_ids(Some(&linger), None),
            vec!["LINGER_ONLY".to_owned(), "SHARED_CARD".to_owned()]
        );
        // Deck bound with mulligan_hand=None after submission: merges linger + deck.cards uniquely.
        let deck = DeckVM {
            mulligan_hand: None,
            cards: vec![
                CardVM {
                    card_id: "SHARED_CARD".into(),
                    ..Default::default()
                },
                CardVM {
                    card_id: "DECK_ONLY".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            collect_arena_mulligan_card_ids(Some(&linger), Some(&deck)),
            vec![
                "LINGER_ONLY".to_owned(),
                "SHARED_CARD".to_owned(),
                "DECK_ONLY".to_owned(),
            ]
        );
    }
}
