//! 广播：总线钩子、串行帧、状态快照、渲染层就绪、竞技场与构筑的云输入、回合闪烁。

use super::*;

/// 把本模块的实现挂到总线上（bus 不反向依赖 app）：建帧用 [`serial_frame`]；[`crate::bus::flush_now`] 投完一帧后跑
/// `after_flush_now`；[`broadcast`] 去抖到点后刷新悬浮层显隐。
///
/// [`boot`] 在托管 `AppContext` 之前调，此后任何广播都落得到；重复调是空操作。
pub fn install_bus_hooks(app: &AppHandle) {
    crate::bus::register_serial_frame(serial_frame);
    crate::bus::register_flush_hooks(
        app,
        crate::bus::FlushHooks::<tauri::Wry> {
            after_flush: after_flush_now,
            after_broadcast: crate::overlay::update_overlay_visibility,
        },
    );
}

/// [`crate::bus::flush_now`] 投完一帧之后的上层副作用（总线的 `after_flush` 钩子）。
pub(super) fn after_flush_now(app: &AppHandle, ctx: &AppContext) {
    // 主窗原生标题栏跟皮肤的有效基底；明暗没变是空操作。
    crate::windows::sync_main_title_theme(app, ctx);
    // 网络任务仍在投递后启动；构筑上下文已在组帧前同步，首帧不会借用上一局的留牌率。
    let facts = ctx.engine().facts();
    crate::store_tasks::ensure_arena_class_stats(app, &facts);
    if !facts.in_game
        && facts
            .arena_choices
            .as_deref()
            .is_some_and(hm_data::arena_pick_score::is_arena_hero_choice)
    {
        crate::store_tasks::ensure_arena_hero_guides(app, ctx);
    }
    crate::store_tasks::ensure_cards_current(app);
    maybe_flash_turn(app);
}

/// 串行构建一帧。
///
/// 0. 取锁**之前**先把按版本号记忆化的两份重视图（竞技场轮次视图、查表面）建好
///    （[`crate::stores::Stores::prewarm_frame_memos`]）：版本号刚跳时的 O(轮次) /
///    O(活动集) 重建不再占着广播锁——早先 `get-state`、`renderer-ready` 补发与其它广播全排在它后面；
/// 1. 取广播锁——所有取 `seq` 的路径都在这把锁上排队；
/// 2. 克隆 actor 发布的完整对局快照（[`EngineFrameInput::collect`]），不等待引擎计算；
/// 3. 以同一引擎输入在锁内采数据面（`Ctx` 锁之外；第 0 步之后只剩记忆化命中。极少数「预热之后、取锁之前版本号又跳了」
///    的帧在锁内补建一次，保证「新 seq 不带旧数据面」）；
/// 4. 依次采设置与壳层字段（[`ShellFrameInput::collect`]），采齐后由广播器生成全局 `seq`；
/// 5. 两把锁外叠查表、脱敏、序列化（[`compose_frame`]）。
///
/// 引擎发布槽与 `Ctx` 是依次取的、不嵌套；两步都在广播锁内，所以 seq 的先后 = 采快照的先后 =
/// 投递的先后：seq 更大的帧，引擎修订号不会更小（`wiring_tests` 并发压测断言）。
///
/// 数据面必须在广播锁**之内**采：早先放在取锁之前，两次并发构建时先采数据的
/// 那一次可能后拿到锁、拿到更大的 seq——「新 seq 带旧数据面」（更旧的 `matchesRevision` /
/// `arenaRevision` / `hs.pendingMatchWrites`），渲染层按 revision 变化触发的重拉多跑一轮。
///
/// 返回时广播锁仍持着：调用方在锁内 `flush` / 投递，投递顺序因此也与 seq 同序。
pub fn serial_frame(ctx: &AppContext, want_dict: bool) -> SerialFrame<'_> {
    prewarm_frame_memos(ctx);
    let mut broadcaster = ctx.broadcaster();
    let engine = EngineFrameInput::collect(ctx.engine());
    if ctx.read_settings(|c| c.settings.flag("cloudStatsEnabled")) {
        let input = constructed_cloud_input(
            crate::state::ConstructedCloudKeys::from_snapshot(&engine.snapshot),
            engine.cards.as_deref(),
        );
        // 仅更新请求与内存投影，不执行 HTTP/磁盘；与本帧同序，不能延到投递后。
        ctx.stores()
            .schedule_constructed_refresh(input, hm_data::clock::system_now_ms());
    }
    let data = DataPlane::collect(ctx, &engine);
    let mut settings = ctx.frame_settings(want_dict);
    let i18n = std::sync::Arc::clone(&settings.i18n);
    let dict = settings.dict.take();
    let shell = ctx.with(|c| ShellFrameInput::collect(c, settings, &engine.hs, &data));
    let seq = broadcaster.next_seq();
    #[cfg(test)]
    let engine_revision = engine.revision;
    let frame = compose_frame(engine, shell, seq, &data);
    SerialFrame {
        broadcaster,
        frame,
        i18n,
        dict,
        #[cfg(test)]
        engine_revision,
    }
}

/// 在广播锁外预热按版本号记忆化的重视图；命中时只是比一次键。
///
/// **不得在广播锁 / 存储锁 / `Ctx` 锁内调**（里头要进 `Ctx` 读开关、再取存储锁构建）。
pub fn prewarm_frame_memos(ctx: &AppContext) {
    let cloud_enabled = ctx.read_settings(|c| c.settings.flag("cloudStatsEnabled"));
    ctx.stores().prewarm_frame_memos(cloud_enabled);
}

/// `get-state` 的完整快照（含 i18n 字典），经同一条串行路径。
///
/// 不再按窗口记账：字典随快照给出，之后的换语言由全局 `i18n` 事件补上。
///
/// 全量：同 [`state_snapshot_for`] 的 [`crate::state::FrameAudience::Main`]，即没声明受众的 `get-state`。
#[must_use]
pub fn state_snapshot(ctx: &AppContext) -> Value {
    state_snapshot_for(ctx, crate::state::FrameAudience::Main)
}

/// 按受众出的 `get-state` 快照：热帧与分片按
/// [`crate::state::StateFrame::to_state_map_for`] 合回；字典不按受众裁，同状态流。
///
/// 只有主窗投影只带 `MAIN_PROJECTION_KEYS`。其余受众与 [`state_snapshot`] 同字节，`seq` 除外，因为每次取都会前进。
#[must_use]
pub fn state_snapshot_for(ctx: &AppContext, audience: crate::state::FrameAudience) -> Value {
    let mut sf = serial_frame(ctx, true);
    let mut state = sf.frame.to_state_map_for(audience);
    state.insert(
        "i18n".to_string(),
        sf.dict.take().unwrap_or_else(|| Value::Object(Map::new())),
    );
    Value::Object(state)
}

/// `renderer-ready`：给这一扇窗定向补发完整快照，经同一条串行路径。
///
/// 这扇窗订阅了状态流 Channel 就写进它的 Channel，否则走定向事件（[`dispatch_via`]）。
pub fn push_renderer_ready(app: &AppHandle, ctx: &AppContext, label: &str) {
    let mut sf = serial_frame(ctx, false);
    let emits = sf.broadcaster.on_renderer_ready(label, &sf.frame, &sf.i18n);
    dispatch_via(app, Some(ctx), &emits);
}

/// 从已经捕获的引擎输入派生三选一候选与场景，和帧中的 memReader 保持同一修订。
#[must_use]
pub fn arena_offer_input(engine: &EngineHsInput) -> crate::stores::ArenaOfferInput {
    let mem = engine.mem_reader.as_ref();
    crate::stores::ArenaOfferInput {
        choices: mem.and_then(|m| m.arena_choices.clone()),
        packages: mem.and_then(|m| m.arena_packages.clone()),
        package_popup: mem.and_then(|m| m.arena_package_popup.clone()),
        selected_mode: mem.and_then(|m| m.arena_selection_mode),
        scene: engine.scene.clone(),
    }
}

/// 构筑云统计的四项入参。
///
/// 前三项全在对局引擎里（`keys` 取自本帧快照）；`heroClass` 在对局外要回落到当前卡组的
/// 英雄 dbfId；查表也使用同一引擎发布的卡库快照。
pub(super) fn constructed_cloud_input(
    keys: crate::state::ConstructedCloudKeys,
    cards: Option<&hm_data::cards::CardsDb>,
) -> crate::stores::ConstructedInput {
    use hm_data::cloud::parse as cloud_parse;
    let hero_class = keys
        .my_class
        .clone()
        .filter(|k| !k.is_empty())
        .or_else(|| {
            keys.deck_hero_dbf
                .and_then(|dbf| cards?.get_by_dbf(dbf).and_then(|c| c.card_class.clone()))
        })
        .unwrap_or_default();
    crate::stores::ConstructedInput {
        preferred_card_ids: cloud_parse::constructed_deck_card_ids(&keys.deck_cards),
        deck_fingerprint: hm_core::deckstring::deck_list_fingerprint(keys.deck_code.as_deref()),
        mulligan: cloud_parse::constructed_mulligan_slice_from(
            keys.coin_play,
            keys.opp_class.as_deref(),
        ),
        format: cloud_parse::constructed_cloud_format(
            keys.in_game,
            keys.game_type.as_deref(),
            keys.format_type.as_deref(),
        ),
        hero_class,
    }
}

/// `inGame` 且 `myTurn` 从 false→true 时提醒。
///
/// 闪哪扇窗（[`hm_domain::policy::turn_flash_target`]）：主窗在任务栏上就闪主窗；出厂
/// 「关窗 = 收进托盘」时主窗没有任务栏按钮、闪了也看不见，改闪炉石窗口（玩家切回炉石即停）。
pub fn maybe_flash_turn(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    // 引擎已发布的事实；不在 `Ctx` 锁内等待引擎处理。
    let my_turn = ctx.engine().facts().my_turn;
    let notify = ctx.read_settings(|c| c.settings.flag("notifyTurnFlash"));
    let (should, hs_hwnd) = ctx.with(|c| {
        let should = hm_domain::policy::should_flash_turn(notify, my_turn, c.last_my_turn);
        c.last_my_turn = my_turn;
        (should, hs_window_handle(c))
    });
    if !should {
        return;
    }
    // 窗口 getter 在 `Ctx` 锁外问（要往返主线程）；最小化的主窗仍算「在任务栏上」
    let main_on_taskbar = crate::window_handles::main_window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    match hm_domain::policy::turn_flash_target(main_on_taskbar, hs_hwnd) {
        hm_domain::policy::TurnFlashTarget::Main => {
            if let Err(e) = crate::windows::set_main_taskbar_flashing(app, true) {
                tracing::warn!("[windows] 启动任务栏闪烁失败：{e}");
            }
        }
        hm_domain::policy::TurnFlashTarget::Hearthstone(hwnd) => {
            crate::windows::flash_window_handle(hwnd, true);
        }
        hm_domain::policy::TurnFlashTarget::Nothing => {
            tracing::debug!("[windows] 我方回合：主窗在托盘里且读不到炉石窗口，不闪");
        }
    }
}
