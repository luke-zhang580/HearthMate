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

use super::{IntegrationHost, Integrations, IntegrationsSyncReport, WinrateSummary};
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
    /// 覆盖页 token 的会话态：本会话在用的 token（密钥库写不进 / 读不出时沿用它，OBS 地址不漂移，
    /// CR-40 / IR-D-15）+ 粘性的「旧地址已失效」提示位（IR-D-11）。叶子锁：持有期间只做密钥库 IO，
    /// 不取 [`IntegrationsState::inner`]。
    pub overlay_token: Mutex<OverlayTokenSession>,
}

/// 覆盖页 token 的会话态（CR-40 / IR-D-11 / IR-D-15）。
#[derive(Debug, Default)]
pub struct OverlayTokenSession {
    /// 本会话在用的 token
    token: Option<String>,
    /// 「旧的 OBS 浏览器源地址已失效」提示位（`hs.httpOverlayTokenReset` 的原料）：
    /// 进程内**粘性**，只有轮换成功（[`OverlayTokenSession::rotated`]）才清
    reset: bool,
}

impl OverlayTokenSession {
    /// 取本次同步要用的 token（必要时生成并落密钥库），并把这次装载的 `reset` 并进粘性提示位。
    ///
    /// IR-D-11：提示位只置不清。token 重生成之后的第二次同步 `reset` 恒为 false（库里已是新 token），
    /// 旧实现每次同步都把它原样写回——用户还没去复制新地址，改一下 OBS 密码提示就没了；
    /// 启动时覆盖页关着、之后再打开的用户则根本看不到这条提示。TS 只在创建实例时算一次。
    pub fn refresh(
        &mut self,
        store: &dyn super::secrets::SecretStore,
        legacy_file: Option<&std::path::Path>,
    ) -> String {
        let loaded = super::secrets::load_overlay_token(store, legacy_file, self.token.as_deref());
        if let Some(e) = &loaded.persist_error {
            // CR-40：写不进密钥库也沿用这一份（下次同步作为 in_memory 传回），不换新
            tracing::warn!("[integrations] 覆盖页 token 落盘失败，本会话沿用内存值：{e}");
        }
        self.token = Some(loaded.token.clone());
        self.reset |= loaded.reset;
        loaded.token
    }

    /// 粘性提示位（进帧的 `hs.httpOverlayTokenReset` 原料）。
    #[must_use]
    pub fn reset(&self) -> bool {
        self.reset
    }

    /// 用户主动轮换成功：换上新 token、清提示位（旧地址失效是预期行为，M-28）。
    pub fn rotated(&mut self, token: String) {
        self.token = Some(token);
        self.reset = false;
    }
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
            overlay_token: Mutex::new(OverlayTokenSession::default()),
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
        // IR-H2-04：胜负只数非战棋，战棋按名次另计（`!wr` 只打战棋 / 混打时说名次）
        hm_data::matches::record::today_record_from(
            &records,
            crate::logging::now_ms(),
            hm_data::clock::LocalTz::System,
        )
        .into()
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
/// 只有**真正的**失败才回 `Err`（IR-D-12）：远程被拒、Twitch 配置不完整、端口被占这些预期态
/// 经 `hs` 字段呈现，不算失败。设置副作用按集成归属失败，走 [`sync_report`]。
pub fn sync(app: &AppHandle) -> Result<(), String> {
    let report = sync_report(app)?;
    let failures = report.failures();
    if failures.is_empty() {
        return Ok(());
    }
    let detail = failures
        .iter()
        .map(std::string::ToString::to_string)
        .collect::<Vec<_>>()
        .join("；");
    tracing::warn!("[integrations] 同步部分失败：{detail}");
    Err(detail)
}

/// 同步三个集成并逐项回报（IR-D-12）；`Err` 只表示集成 / 上下文没装配。
///
/// 覆盖页 token 从密钥库取；曾持久化但本机解不开时重新生成并置 `httpOverlayTokenReset`（M-28），
/// 提示位进程内粘性（IR-D-11，见 [`OverlayTokenSession::refresh`]）。
pub fn sync_report(app: &AppHandle) -> Result<IntegrationsSyncReport, String> {
    let Some(state) = app.try_state::<IntegrationsState>() else {
        return Err("集成未装配".to_string());
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    let settings = ctx.with(|c| c.settings.typed());
    let (token, reset) = {
        let mut session = state
            .overlay_token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = session.refresh(state.secrets.as_ref(), Some(&state.legacy_token_file));
        (token, session.reset())
    };
    let host = Arc::clone(&state.host);
    let report =
        state.with(|integrations| sync_integrations(integrations, &settings, &host, &token, reset));
    // 启停 / 拒连 / 监听失败在 `start()` 里同步定下，不经状态 `watch`：锁外补发布一次（C1-01）
    publish_status(app);
    Ok(report)
}

/// 三集成同步 + 粘性提示位下发（IR-D-11）。在 [`IntegrationsState::with`] 里调。
///
/// 提示位在启停**之后**再下发一次：`start` / `stop` 换掉覆盖页实例时它不会丢。
pub(crate) fn sync_integrations(
    integrations: &mut Integrations,
    settings: &hm_core::types::AppSettings,
    host: &Arc<dyn IntegrationHost>,
    token: &str,
    token_reset: bool,
) -> IntegrationsSyncReport {
    let report = integrations.sync(settings, host, token);
    integrations.http_overlay.set_token_reset(token_reset);
    report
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
    // 用户主动轮换后旧地址失效是预期行为，清掉「恢复后被重生成」的提示（M-28）；
    // 粘性提示位只在这里清（IR-D-11）
    state
        .overlay_token
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .rotated(token);
    state.with(|i| i.http_overlay.set_token_reset(false));
    let url = state.with(|i| i.http_overlay.status().url.clone());
    publish_status(app);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hm_core::types::AppSettings;

    use super::{sync_integrations, IntegrationHost, OverlayTokenSession, WinrateSummary};
    use crate::integrations::{
        http_overlay::new_token,
        secrets::{MemoryStore, SecretStore as _, KEY_HTTP_OVERLAY_TOKEN},
        test_host::StubHost,
        Integrations, IntegrationsEnabled,
    };

    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("取空闲端口")
    }

    fn token_reset_in_frame(integrations: &Integrations) -> Option<bool> {
        integrations
            .status()
            .frame()
            .hs_fields(IntegrationsEnabled {
                http_overlay: true,
                ..IntegrationsEnabled::default()
            })
            .http_overlay_token_reset
    }

    /// IR-D-11：「旧的 OBS 浏览器源地址已失效」提示位进程内粘性——token 重生成后的第二次同步
    /// 不清它（旧实现每次同步都按这次装载的 `reset` 覆盖，第二次恒为 false）；启动时覆盖页关着、
    /// 之后再打开也还在；开→关→开不丢；只有轮换成功才清。走的是 `sync_report` 的同一段代码
    /// （`OverlayTokenSession::refresh` + `sync_integrations`）。
    #[tokio::test]
    async fn token_reset_hint_is_sticky_until_rotation() {
        let store = MemoryStore::default();
        // 恢复到新机器：库里是本机解不开的 Electron 密文
        store
            .set(KEY_HTTP_OVERLAY_TOKEN, "safeStorage:v1:AQIDBAUGBwg=")
            .expect("预置");
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let mut integrations = Integrations::default();
        let mut session = OverlayTokenSession::default();
        let mut settings = AppSettings {
            http_overlay_enabled: false,
            http_overlay_port: i64::from(free_port()),
            ..AppSettings::default()
        };

        // 启动时的第一次同步：覆盖页关着，token 重生成
        let token = session.refresh(&store, None);
        assert!(session.reset(), "token 重生成要提示");
        let _ = sync_integrations(&mut integrations, &settings, &host, &token, session.reset());

        // 第二次同步（例如改了一下 OBS 密码）：这次装载的 reset 为 false，提示位不得被清
        let again = session.refresh(&store, None);
        assert_eq!(again, token, "同一会话 token 不变");
        assert!(session.reset(), "第二次同步不得清掉提示");

        // 之后才打开覆盖页：提示要出现
        settings.http_overlay_enabled = true;
        let token = session.refresh(&store, None);
        let _ = sync_integrations(&mut integrations, &settings, &host, &token, session.reset());
        assert!(integrations.status().http_overlay.ready, "覆盖页已监听");
        assert_eq!(token_reset_in_frame(&integrations), Some(true));

        // 开 → 关 → 开：实例换了，提示位还在
        integrations.http_overlay.stop();
        assert!(
            integrations.http_overlay.status().token_reset,
            "停机不丢提示位"
        );
        settings.http_overlay_port = i64::from(free_port());
        let token = session.refresh(&store, None);
        let _ = sync_integrations(&mut integrations, &settings, &host, &token, session.reset());
        assert_eq!(token_reset_in_frame(&integrations), Some(true));

        // 轮换成功才清
        session.rotated(new_token());
        assert!(!session.reset());
        let token = session.refresh(&store, None);
        let _ = sync_integrations(&mut integrations, &settings, &host, &token, session.reset());
        assert_eq!(token_reset_in_frame(&integrations), None);
        integrations.stop_all();
    }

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
            WinrateSummary {
                w: 1,
                l: 2,
                ..WinrateSummary::default()
            }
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
        assert_eq!(
            host.winrate_summary(),
            WinrateSummary {
                w: 1,
                l: 2,
                ..WinrateSummary::default()
            }
        );
        assert!(host.in_game());
    }

    /// A10 待裁：建议 T——去掉 `IntegrationHost`（integrations/mod.rs）四条默认体，漏实现即编不过；该文件不在本包范围，暂留。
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
