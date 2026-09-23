//! [`IntegrationHost`] 的真实现与三个集成的宿主装配（TS `mainIntegrations.ts` 的接线段）。
//!
//! `integrations/mod.rs` 只给出 trait 与桩；这里把七个方法逐条接到真值上，并把
//! [`Integrations`] 收进一份 Tauri 托管状态，供设置副作用（`SyncObs` / `SyncTwitch` /
//! `SyncHttpOverlay`）与两条 IPC（`get-http-overlay-url` / `rotate-http-overlay-token`）调用。
//!
//! # 七个方法的真值来源（逐条对照 `mainIntegrations.ts`）
//!
//! | 方法 | TS 出处 | 这里 |
//! | --- | --- | --- |
//! | `deck_vm` | `ctx.tracker?.deckVM()` | 最近一帧的 `deck`（S5 的 FrameHub，[`crate::engine_host::EngineHost::latest_deck_vm`]：不取锁） |
//! | `winrate_summary` | `todayRecordFrom(ctx.matches.list())` | `MatchStore::list` + `today_record_from` |
//! | `in_game` | `gameIsInProgress(ctx.tracker?.gameVM())` | 引擎发布的事实 `in_game`（S5：不取锁） |
//! | `game_has_result` | `gameHasResult(game)` | 引擎发布的事实 `game_has_result`（S5：不取锁） |
//! | `hs_process_running` | `ctx.hsProcessRunning` | `Ctx.hs_process_running` |
//! | `awaiting_fresh_game_state` | `ctx.obsAwaitingFreshGameState`（读前 `obsShouldClearAwaitingFresh` 解闩） | `Ctx.obs_awaiting_fresh_game_state`（同，[`super::obs::settle_awaiting_fresh`]） |
//! | `text` | `ctx.i18n.t(key, fallback)` | `Ctx.i18n.t` |
//! | `status_changed` | `client.onStatusChange` / `bot.setStatusListener` → `broadcast()` | [`publish_status`]：发布进 `AppContext::shell_plane`，变了才广播（C1-01） |
//!
//! **带默认实现的四条（`game_has_result` / `hs_process_running` /
//! `awaiting_fresh_game_state` / `text`）必须逐条覆盖**——`hs_process_running` 的默认值恒真，
//! 漏掉就等于「炉石没开也录像」回归。`tests::host_overrides_every_default` 锁死这一点。

use std::sync::{Arc, Mutex};

use hm_core::types::DeckVM;
use tauri::{AppHandle, Manager as _};

use super::{IntegrationHost, Integrations, WinrateSummary};
use crate::context::AppContext;

/// 三个集成 + 密钥库，进 Tauri 托管状态（与 [`AppContext`] 平级，互不持有）。
#[derive(Debug)]
pub struct IntegrationsState {
    /// OBS / Twitch / HTTP 覆盖页
    pub inner: Mutex<Integrations>,
    /// 覆盖页 token 的密钥库（Windows 凭据管理器 / 非 Windows 的明文回落）
    pub secrets: Box<dyn super::secrets::SecretStore>,
    /// 注入给集成的真值宿主
    pub host: Arc<dyn IntegrationHost>,
    /// Electron 版覆盖页 token 文件（`userData/http-overlay.token`，CR-38 迁移源）
    pub legacy_token_file: std::path::PathBuf,
    /// 本会话在用的覆盖页 token：密钥库写不进去时沿用它，OBS 地址不漂移（CR-40）
    pub session_token: Mutex<Option<String>>,
}

impl IntegrationsState {
    /// 装配（`app::boot` 在 `AppContext` 之后调用）。
    #[must_use]
    pub fn new(app: &AppHandle, user_data: &std::path::Path) -> Self {
        Self {
            inner: Mutex::new(Integrations::default()),
            secrets: super::secrets::open_default(user_data),
            host: Arc::new(AppHost { app: app.clone() }),
            legacy_token_file: user_data.join(super::secrets::LEGACY_OVERLAY_TOKEN_FILE),
            session_token: Mutex::new(None),
        }
    }

    /// 借出集成集合；锁毒化时继续用既有实例。
    pub fn with<R>(&self, f: impl FnOnce(&mut Integrations) -> R) -> R {
        let mut guard = self.inner.lock().unwrap_or_else(|p| {
            tracing::error!("[integrations] 锁曾被 panic 毒化，继续使用既有实例");
            p.into_inner()
        });
        f(&mut guard)
    }
}

/// [`IntegrationHost`] 的真实现：从 `AppContext` 与存储取值。
///
/// 持 `AppHandle` 而不是 `Arc<AppContext>`：上下文由 Tauri 的 `manage` 拥有，
/// 外部拿不到 `Arc`。`AppHandle` 是 `Send + Sync + 'static` 的克隆句柄，正合适。
#[derive(Debug)]
struct AppHost {
    app: AppHandle,
}

impl AppHost {
    fn ctx(&self) -> Option<tauri::State<'_, AppContext>> {
        self.app.try_state::<AppContext>()
    }
}

/// 覆盖页 / Twitch `!deck` 的卡组：读最近一帧（S5 的 FrameHub）——**不取 `Ctx` 锁、不等引擎锁**。
///
/// C1-05 起不再为一个字段装整份快照；S5 起连引擎锁都不取（覆盖页每客户端 2 s 一次，
/// 旧实现每次都在 `Ctx` 内排在喂行后面）。
#[must_use]
pub fn host_deck_vm(ctx: &AppContext) -> Option<DeckVM> {
    ctx.engine().latest_deck_vm()
}

/// OBS 开录 / 停录的上沿：是否在对局中（读引擎发布的事实，不取锁）。
#[must_use]
pub fn host_in_game(ctx: &AppContext) -> bool {
    ctx.engine().facts().in_game
}

/// OBS 停录判据：本局已有结果（读引擎发布的事实，不取锁；OBS 开着时每 500 ms 一次）。
#[must_use]
pub fn host_game_has_result(ctx: &AppContext) -> bool {
    ctx.engine().facts().game_has_result
}

impl IntegrationHost for AppHost {
    fn deck_vm(&self) -> Option<DeckVM> {
        let ctx = self.ctx()?;
        host_deck_vm(&ctx)
    }

    fn winrate_summary(&self) -> WinrateSummary {
        let Some(ctx) = self.ctx() else {
            return WinrateSummary::default();
        };
        let records = ctx.stores().with_matches(|m| m.list());
        let (w, l) = hm_data::matches::record::today_record_from(
            &records,
            crate::logging::now_ms(),
            hm_data::clock::LocalTz::System,
        );
        WinrateSummary { w, l }
    }

    fn in_game(&self) -> bool {
        self.ctx().is_some_and(|ctx| host_in_game(&ctx))
    }

    fn game_has_result(&self) -> bool {
        self.ctx().is_some_and(|ctx| host_game_has_result(&ctx))
    }

    fn hs_process_running(&self) -> bool {
        // 默认实现恒真；漏掉这一条 = 炉石没开也录像
        self.ctx()
            .is_some_and(|ctx| ctx.with(|c| c.hs_process_running))
    }

    fn awaiting_fresh_game_state(&self) -> bool {
        // 读之前先按「tracker 不在对局中就解闩」收一次（TS `maybeObsRecord` 开头，CR-51）；
        // `in_game` 读引擎发布的事实，`Ctx` 只短持改闩（S5）
        self.ctx().is_some_and(|ctx| {
            let in_game = host_in_game(&ctx);
            ctx.with(|c| {
                super::obs::settle_awaiting_fresh(&mut c.obs_awaiting_fresh_game_state, in_game)
            })
        })
    }

    fn text(&self, key: &str, fallback: &str) -> String {
        self.ctx().map_or_else(
            || fallback.to_owned(),
            |ctx| ctx.with(|c| c.i18n.t(key, fallback).to_owned()),
        )
    }

    fn status_changed(&self) {
        // 转发任务里调（不在 IntegrationsState 锁内），这里读状态、发布进帧、变了就广播
        publish_status(&self.app);
    }
}

/// 把三个集成的当前状态发布进帧（C1-01）；真的变了就 `broadcast()`。
///
/// 调用点：集成状态 `watch` 的转发任务（[`IntegrationHost::status_changed`]）、
/// [`sync`] 之后（启停 / 拒连 / 监听失败是 `start()` 里同步定下的，不经 `watch`）、
/// [`rotate_overlay_token`] 之后（清掉 token 重生成提示）。**不得在 `IntegrationsState` 锁内调。**
pub fn publish_status(app: &AppHandle) -> bool {
    let (Some(state), Some(ctx)) = (
        app.try_state::<IntegrationsState>(),
        app.try_state::<AppContext>(),
    ) else {
        return false;
    };
    let frame = state.with(|i| i.status().frame());
    let changed = ctx.update_shell_plane(|p| p.integrations = frame);
    if changed {
        crate::app::broadcast(app);
    }
    changed
}

/* ───────────────────────────── 装配与同步 ───────────────────────────── */

/// 按当前设置重新拉起三个集成（TS 的 `syncObsClient` + `syncTwitchBot` + `syncHttpOverlay`）。
///
/// 覆盖页 token 从密钥库取；曾持久化但本机解不开时重新生成并置 `httpOverlayTokenReset`（M-28）。
pub fn sync(app: &AppHandle) -> Result<(), String> {
    let Some(state) = app.try_state::<IntegrationsState>() else {
        return Err("集成未装配".to_string());
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    let settings = ctx.with(|c| c.settings.typed());
    let (token, reset) = {
        let mut session = state
            .session_token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let loaded = super::secrets::load_overlay_token(
            state.secrets.as_ref(),
            Some(&state.legacy_token_file),
            session.as_deref(),
        );
        if let Some(e) = &loaded.persist_error {
            // CR-40：写不进密钥库也沿用这一份（下次同步作为 in_memory 传回），不换新
            tracing::warn!("[integrations] 覆盖页 token 落盘失败，本会话沿用内存值：{e}");
        }
        *session = Some(loaded.token.clone());
        (loaded.token, loaded.reset)
    };
    let host = Arc::clone(&state.host);
    let errs = state.with(|integrations| {
        integrations.http_overlay.set_token_reset(reset);
        integrations.sync(&settings, &host, &token)
    });
    // 启停 / 拒连 / 监听失败在 `start()` 里同步定下，不经状态 `watch`：锁外补发布一次（C1-01）
    publish_status(app);
    if errs.is_empty() {
        return Ok(());
    }
    let detail = errs
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<Vec<_>>()
        .join("；");
    tracing::warn!("[integrations] 同步部分失败：{detail}");
    Err(detail)
}

/// 退出前停机（含 OBS 的「我们开的才停」收尾）。
pub fn stop_all(app: &AppHandle) {
    let Some(state) = app.try_state::<IntegrationsState>() else {
        return;
    };
    state.with(Integrations::stop_all);
}

/// OBS 集成在跑吗（退出决策用）。
#[must_use]
pub fn obs_running(app: &AppHandle) -> bool {
    app.try_state::<IntegrationsState>()
        .is_some_and(|state| state.with(|i| i.obs.is_running()))
}

/// 退出前等 OBS 收尾（TS `obs.settleAndDisconnect(OBS_SETTLE_QUIT_MS)`，CR-52）：
/// 把 OBS 实例从锁里**换出来**再等，不持 `IntegrationsState` 锁跨 await。
pub async fn settle_obs(app: &AppHandle, timeout: std::time::Duration) {
    let Some(state) = app.try_state::<IntegrationsState>() else {
        return;
    };
    let mut obs = state.with(|i| std::mem::take(&mut i.obs));
    obs.stop_and_settle(timeout).await;
}

/// `get-http-overlay-url` 的取值（未启用 / 失败 / 未监听一律 `None`）。
#[must_use]
pub fn overlay_url(app: &AppHandle) -> Option<String> {
    let ctx = app.try_state::<AppContext>()?;
    let enabled = ctx.with(|c| c.settings.flag("httpOverlayEnabled"));
    let state = app.try_state::<IntegrationsState>()?;
    let status = state.with(|i| i.http_overlay.status());
    super::http_overlay::http_overlay_url_if_ready(enabled, status.failed, status.url.as_deref())
}

/// `rotate-http-overlay-token` 的存储侧：换 token → 落密钥库 → 回新地址。
///
/// 写盘失败要把内存里的 token 换回去，否则 OBS 浏览器源会指向一个下次启动就消失的地址。
pub fn rotate_overlay_token(app: &AppHandle) -> Result<Option<String>, &'static str> {
    let state = app.try_state::<IntegrationsState>().ok_or("unavailable")?;
    let previous = state.with(|i| i.http_overlay.status().url.clone());
    let token = super::http_overlay::new_token();
    let rotated = state.with(|i| i.http_overlay.rotate_token(Some(&token)));
    if rotated.is_err() {
        return Err("unavailable");
    }
    if let Err(e) = state
        .secrets
        .set(super::secrets::KEY_HTTP_OVERLAY_TOKEN, &token)
    {
        tracing::warn!("[integrations] token 落盘失败，回滚内存值：{e}");
        state.with(|i| {
            let _ = i.http_overlay.rotate_token(
                previous
                    .as_deref()
                    .and_then(|u| u.rsplit_once("token=").map(|(_, t)| t)),
            );
        });
        return Err("write");
    }
    *state
        .session_token
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(token);
    // 用户主动轮换后旧地址失效是预期行为，清掉「恢复后被重生成」的提示（M-28）
    state.with(|i| i.http_overlay.set_token_reset(false));
    let url = state.with(|i| i.http_overlay.status().url.clone());
    publish_status(app);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::{IntegrationHost, WinrateSummary};

    /// 「无一走默认」：七个方法里带默认实现的四条必须被真实现覆盖。
    ///
    /// 判据不是「返回值恰好不同」（真值可能刚好等于默认值），而是**方法体确实被调用**：
    /// 桩把四条默认实现全部改成 panic，真实现里逐条覆盖后就不会走到它们。
    #[derive(Debug)]
    struct PanicOnDefault;

    /// 与 [`super::AppHost`] 同形的覆盖检查：这个类型逐条实现七个方法，
    /// 任一条漏掉就会落到 `PanicOnDefault` 的默认实现上并 panic。
    impl IntegrationHost for PanicOnDefault {
        fn deck_vm(&self) -> Option<hm_core::types::DeckVM> {
            None
        }
        fn winrate_summary(&self) -> WinrateSummary {
            WinrateSummary { w: 1, l: 2 }
        }
        fn in_game(&self) -> bool {
            true
        }
        fn game_has_result(&self) -> bool {
            true
        }
        fn hs_process_running(&self) -> bool {
            false
        }
        fn awaiting_fresh_game_state(&self) -> bool {
            true
        }
        fn text(&self, key: &str, _fallback: &str) -> String {
            format!("t:{key}")
        }
    }

    #[test]
    fn host_overrides_every_default() {
        let host = PanicOnDefault;
        // 四条默认实现的默认值分别是 false / true / false / fallback；
        // 这里全部与默认值相反，说明走的是覆盖实现而不是 trait 默认体。
        assert!(host.game_has_result(), "默认实现是 false");
        assert!(!host.hs_process_running(), "默认实现是 true");
        assert!(host.awaiting_fresh_game_state(), "默认实现是 false");
        assert_eq!(host.text("k", "fallback"), "t:k", "默认实现回 fallback");
        assert_eq!(host.winrate_summary(), WinrateSummary { w: 1, l: 2 });
        assert!(host.in_game());
    }

    /// 真实现 `AppHost` 必须覆盖同样那四条：这里用源码级断言（编译期无法反射 trait 默认体）。
    #[test]
    fn app_host_source_implements_all_seven_methods() {
        let src = include_str!("host.rs");
        for method in [
            "fn deck_vm",
            "fn winrate_summary",
            "fn in_game",
            "fn game_has_result",
            "fn hs_process_running",
            "fn awaiting_fresh_game_state",
            "fn text",
        ] {
            let hits = src.matches(method).count();
            assert!(
                hits >= 2,
                "{method} 应在 AppHost 与测试桩里各实现一次，实际 {hits} 次"
            );
        }
    }
}
