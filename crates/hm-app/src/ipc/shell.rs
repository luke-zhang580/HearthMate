//! 悬浮层穿透 / 日志目录 / log.config / OBS 浏览器源 / 皮肤文件面。
//!
//! 对应 TS 的 `registerShellIpc` + `registerBgIpc` + `registerSkinIpc`。
//!
//! WASM 批 0 ①（w0-typed-b）：18 条命令的回包全部类型化（契约 `hm_contract::ipc`，线上字节不变，
//! 本模块 `tests` 里的 `*_replies_match_the_hand_built_json` 逐条对拍改造前的 `json!` / `reply::*`）：
//!
//! | 通道 | 回包 |
//! | --- | --- |
//! | `overlay-set-ignore` | `IpcReply<()>`（成功 `null`） |
//! | `open-logs-dir` / `open-backups-dir` / `open-app-dir` | `IpcOpenResult` |
//! | `recheck-log-config` | `IpcReply<RecheckLogConfigReply>` |
//! | `pick-hs-install-dir` | `PickHsInstallDirReply`（成败同形） |
//! | `get-about-info` | `IpcReply<AboutInfo>` |
//! | `get-http-overlay-url` | `IpcReply<Option<String>>`（裸字符串或 `null`） |
//! | `rotate-http-overlay-token` | `IpcReply<RotateHttpOverlayTokenReply>` |
//! | `skin-pick-image` | `IpcReply<SkinPickImageReply>` |
//! | `skin-remove-image` / `skin-preset-delete` | `IpcResult` |
//! | `skin-export` | `IpcSavedPath` |
//! | `skin-import` | `IpcReply<SkinImportReply>` |
//! | `skin-preset-list` | `IpcReply<SkinPresetListReply>` |
//! | `skin-preset-save` / `skin-preset-select` | `IpcReply<SkinPresetSelectionReply>` |
//! | `skin-preset-rename` | `IpcReply<SkinPresetRenameReply>` |

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走回包里的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<_, ()>` 是纯粹的类型学噪声，显式豁免。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{
    AboutInfo, IpcErrorCode, IpcOpenResult, IpcReply, IpcResult, IpcSavedPath,
    PickHsInstallDirReply, RecheckLogConfigReply, RotateHttpOverlayTokenReply, SkinDraftInput,
    SkinDraftReply, SkinImportReply, SkinPickImageReply, SkinPresetListReply,
    SkinPresetRenameReply, SkinPresetSelectionReply,
};
use hm_contract::skin::MAX_SKIN_JSON_BYTES;
use hm_domain::ipc_validate;
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};
use tauri_plugin_opener::OpenerExt as _;

use crate::context::AppContext;
use crate::ipc::core::{
    settings_invoke_fingerprint, SKIN_PRESET_DELETE_COMMAND, SKIN_PRESET_SELECT_COMMAND,
    SKIN_REMOVE_IMAGE_COMMAND,
};
use crate::ipc::{reply, validate};

/// 通道 `overlay-set-ignore`：上报可交互矩形并请求穿透状态。
///
/// **入参已变**（见 [`crate::ipc`] 头注释）：`{ ignore: bool, rects?: [{x,y,w,h}] }`。
/// 整个对象是**一个**位置参数，因此形参名按前端登记面叫 `payload`
/// （`src/renderer/src/tauri/api.ts` 的 `IPC_ARG_NAMES['overlay-set-ignore'] = ['payload']`
/// ——那份表是唯一登记面，名字对不上 Tauri 就静默喂 `None`）。
///
/// `rects` 存进上下文，由 `overlay.rs` 的 60 fps 轮询做命中测试；`ignore` 仍是
/// 「前端请求的穿透状态」，与锁定态、Alt 临时交互态（D-12）一起过
/// [`hm_domain::policy::overlay_ignore_from_request`]。
#[tauri::command]
pub async fn overlay_set_ignore(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<()>, ()> {
    crate::ipc::blocking(app, move |app| {
        overlay_set_ignore_blocking(app.clone(), window, app.state::<AppContext>(), payload)
    })
    .await
}

fn overlay_set_ignore_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "overlay-set-ignore") {
        return IpcReply::Failed(denied);
    }
    // AR-01：矩形与穿透请求按上报顺序生效（见 `AppContext::overlay_serial`）
    let _serial = ctx.overlay_serial();
    let ignore = payload.as_ref().and_then(|p| p.get("ignore"));
    let rects = payload.as_ref().and_then(|p| p.get("rects"));
    let want_ignore = ipc_validate::parse_overlay_ignore(ignore);
    let parsed = ipc_validate::parse_overlay_rects(rects);
    // rects 缺省（只想改 ignore）时不清空已上报的矩形，避免一次调用把整层变成死穿透
    let has_rects = rects.is_some_and(Value::is_array);
    ctx.with(|c| {
        if has_rects {
            c.overlay_rects = parsed;
        }
    });
    crate::overlay::apply_overlay_ignore(&app, want_ignore);
    IpcReply::Data(())
}

/// 通道 `open-logs-dir`：打开炉石日志目录。
///
/// 优先 watcher 已定位的目录；否则回退安装目录下的 `Logs` **子目录**（而非炉石根目录）。
#[tauri::command]
pub async fn open_logs_dir(app: AppHandle, window: Window) -> Result<IpcOpenResult, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "open-logs-dir") {
        return Ok(open_failed(denied));
    }
    // AR-01：读 Ctx + 逐个探测候选目录（磁盘）放阻塞线程池；锁内只取路径，探测在锁外
    crate::ipc::blocking(app, open_logs_dir_blocking).await
}

/// `{ ok: false, error }` 信封 → 打开目录的回包（越权 `forbidden` / 入参非法 `invalid`）：`error` 有值，
/// 线上字节与信封相同。
fn open_failed(result: IpcResult) -> IpcOpenResult {
    IpcOpenResult {
        ok: result.ok,
        error: result.error,
    }
}

fn open_logs_dir_blocking(app: AppHandle) -> IpcOpenResult {
    let ctx = app.state::<AppContext>();
    let (watcher_dir, install_dir) =
        ctx.with(|c| (c.watcher_logs_dir.clone(), c.hs_install_dir.clone()));
    let dir = crate::hs_path::resolve_hs_logs_dir(watcher_dir.as_deref(), &install_dir, |p| {
        std::path::Path::new(p).exists()
    });
    if dir.is_empty() {
        // 没找到时给一句提示（TS 在主窗上弹 message box），然后回 { ok:false }（无 error 字段）
        let msg = ctx.read_settings(|c| {
            c.i18n
                .t(
                    "hs.logsDirMissing",
                    "未找到炉石日志目录（Logs）。请先启动一次炉石传说。",
                )
                .to_string()
        });
        // 非阻塞：blocking_show 会把命令线程钉住
        crate::ipc::dialog::message_dialog(&app, msg).show(|_| {});
        return reply::open_dir_result(false, None);
    }
    let opened = app.opener().open_path(&dir, None::<&str>);
    match opened {
        Ok(()) => reply::open_dir_result(true, None),
        Err(e) => {
            tracing::warn!("[shell] 打开日志目录失败：{e}");
            reply::open_dir_result(false, Some(IpcErrorCode::Unavailable))
        }
    }
}

/// 通道 `open-backups-dir`：确保并打开固定的 `userData/backups`。
///
/// 建目录或打开失败都与 Electron 统一返回 `{ ok:false, error:"unavailable" }`。
#[tauri::command]
pub async fn open_backups_dir(app: AppHandle, window: Window) -> Result<IpcOpenResult, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "open-backups-dir") {
        return Ok(open_failed(denied));
    }
    crate::ipc::blocking(app, |app| {
        let dir = hm_data::fs::backup::backups_dir(&app.state::<AppContext>().paths().user_data);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!("[shell] 创建备份目录失败：{e}");
            return reply::open_dir_result(false, Some(IpcErrorCode::Unavailable));
        }
        match app
            .opener()
            .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        {
            Ok(()) => reply::open_dir_result(true, None),
            Err(e) => {
                tracing::warn!("[shell] 打开备份目录失败：{e}");
                reply::open_dir_result(false, Some(IpcErrorCode::Unavailable))
            }
        }
    })
    .await
}

/// 通道 `recheck-log-config`：引导第 2 步「我已重启」、状态页「重试」「复制配置」。
///
/// 炉石退出时会重写 `log.config`，所以「改过 → 提示重启」的结论在玩家真重启后必须重算，
/// 不能只靠启动那一次。F2-01 起「需要重启」只按炉石进程创建时间与写入时间判定：这里先**当场
/// 探一次进程**（玩家刚重启，别等下一拍 2 s），再重跑自检（连同安装目录 `client.config` 的日志大小上限）；
/// 文件已合规不再等于「已生效」。
/// 返回形状是 `ipcOk()` 加 `changed`（= 仍需重启），另带 `path` / `config`（写入失败时
/// 「复制配置」给玩家手动粘贴用）。
#[tauri::command]
pub async fn recheck_log_config(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<RecheckLogConfigReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        recheck_log_config_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn recheck_log_config_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcReply<RecheckLogConfigReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "recheck-log-config") {
        return IpcReply::Failed(denied);
    }
    let smoke = ctx.smoke();
    let known = ctx.with(|c| c.onboard.hs_launch);
    let (pid, created_ms) = crate::app::probe_hs_launch(known);
    ctx.with(|c| {
        crate::app::note_hs_launch(c, pid, created_ms);
    });
    // log.config 读改写在 `Ctx` 锁外，结论回锁落账（C1-06）
    let log_config = crate::log_config::run_hs_log_config(smoke);
    let now = crate::logging::now_ms();
    let (changed, error) = ctx.with(|c| {
        crate::context::apply_hs_log_config(c, log_config, now);
        (
            c.log_config_changed,
            c.log_config_error.as_ref().map(|e| e.detail.clone()),
        )
    });
    // 安装目录的 client.config 随同一次重试重做（写不进去时状态页那一行据此更新）
    crate::app::refresh_client_config(&ctx, smoke, true);
    crate::bus::broadcast(&app);
    let path = crate::log_config::local_app_data()
        .map(|local| hm_domain::log_config_text::log_config_path(&local));
    IpcReply::Data(recheck_reply(changed, error, path))
}

/// `recheck-log-config` 的成功回包：字段序照抄原 `json!`（`ok`、`error`、`changed`、`path`、`config`），
/// `error` / `path` 没有时写 `null`。
fn recheck_reply(
    changed: bool,
    error: Option<String>,
    path: Option<String>,
) -> RecheckLogConfigReply {
    RecheckLogConfigReply {
        ok: true,
        error,
        changed,
        path,
        config: hm_domain::log_config_text::required_log_config_text(),
    }
}

/// 通道 `pick-hs-install-dir`：设置页安装目录行的「浏览…」（F2-05）。
///
/// 弹目录选择（起点 = 当前自定义路径或已解析的安装目录），按
/// [`crate::hs_path::resolve_custom_hs_path`] 校验：选中 `Hearthstone.exe` 或上一级目录会自动纠正；
/// 不合格回 `{ok:false, error:<原因码>, path}` 让设置页就地说明原因，**不写设置**；
/// 合格则写 `hsPath`、立即重解析安装目录并广播，回 `{ok:true, path}`。取消回 `error:"cancel"`。
#[tauri::command]
pub async fn pick_hs_install_dir(
    app: AppHandle,
    window: Window,
) -> Result<PickHsInstallDirReply, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "pick-hs-install-dir") {
        return Ok(PickHsInstallDirReply::from(denied));
    }
    let start = {
        let ctx = app.state::<AppContext>();
        let custom = ctx.read_settings(|c| c.settings.text("hsPath").trim().to_string());
        ctx.with(|c| {
            let dir = if custom.is_empty() {
                c.hs_install_dir.clone()
            } else {
                custom
            };
            (!dir.is_empty()).then(|| std::path::PathBuf::from(dir))
        })
    };
    let picked = crate::ipc::dialog::pick_folder_from(&app, start.as_deref()).await;
    let Some(picked) = picked else {
        return Ok(PickHsInstallDirReply::failed(IpcErrorCode::Cancel, None));
    };
    let raw = picked.to_string_lossy().into_owned();
    crate::ipc::blocking(app, move |app| apply_picked_hs_dir(&app, &raw)).await
}

/// 「浏览…」选中之后：校验 → 写设置 → 重解析 → 广播（阻塞线程池里跑）。
fn apply_picked_hs_dir(app: &AppHandle, raw: &str) -> PickHsInstallDirReply {
    let exists = |p: &str| std::path::Path::new(p).exists();
    let dir = match crate::hs_path::resolve_custom_hs_path(raw, &exists) {
        Ok(Some(dir)) => dir,
        Ok(None) => return PickHsInstallDirReply::failed(IpcErrorCode::Cancel, None),
        Err(reject) => return PickHsInstallDirReply::failed(reject.code(), Some(raw.to_string())),
    };
    let ctx = app.state::<AppContext>();
    {
        // AR-01：设置写入依赖串行（与 set-setting 同一把闸）
        let _serial = ctx.settings_serial();
        let mut patch = serde_json::Map::new();
        patch.insert("hsPath".to_string(), Value::from(dir.clone()));
        let clean = crate::settings::sanitize_settings_patch(&Value::Object(patch));
        if clean.is_empty() {
            return PickHsInstallDirReply::failed(IpcErrorCode::Shape, Some(raw.to_string()));
        }
        if let Err(e) = ctx.write_settings(&clean) {
            tracing::warn!("[settings] 写入安装目录失败：{e}");
            return PickHsInstallDirReply::failed(IpcErrorCode::Write, None);
        }
    }
    crate::app::refresh_hs_install_dir(app);
    crate::bus::broadcast(app);
    PickHsInstallDirReply::picked(dir)
}

/// 构建期注入的提交号（build.rs `emit_build_info`；拿不到 git 时为 `unknown`）。
pub const BUILD_COMMIT: &str = env!("HM_BUILD_COMMIT");
/// 构建期注入的构建日期（UTC，YYYY-MM-DD）。
pub const BUILD_DATE: &str = env!("HM_BUILD_DATE");

/// 「关于」页要的一包信息（F2-14）：版本 / 构建 / 两个目录 / 发布源。纯函数，便于单测。
///
/// WASM 批 0 ①（w0-typed-b）起回契约类型 `AboutInfo`（字段序与原 `json!` 相同，线上字节不变）。
#[must_use]
pub fn about_info(paths: &crate::context::AppPaths, update_repo: &str) -> AboutInfo {
    AboutInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        commit: BUILD_COMMIT.to_string(),
        build_date: BUILD_DATE.to_string(),
        data_dir: paths.user_data.to_string_lossy().into_owned(),
        logs_dir: paths.logs.to_string_lossy().into_owned(),
        // IR-G3-04：LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 所在目录（见 app_dir_of 的
        // `licenses` 分支同一注释），关于页据此给出「许可证与第三方声明」的打开入口
        licenses_dir: paths
            .locales
            .parent()
            .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
        // 只在形状合法（owner/repo）时给出；未配置 = 空串，前端据此不出「检查更新」（D3）
        update_repo: if crate::update::update_source_configured(update_repo) {
            update_repo.to_string()
        } else {
            String::new()
        },
    }
}

/// 通道 `get-about-info`：侧栏版本号 →「关于」（F2-14）。只读，不发网。
#[tauri::command]
pub async fn get_about_info(app: AppHandle, window: Window) -> Result<IpcReply<AboutInfo>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-about-info") {
        return Ok(IpcReply::Failed(denied));
    }
    let ctx = app.state::<AppContext>();
    Ok(IpcReply::Data(about_info(ctx.paths(), ctx.update_repo())))
}

/// `open-app-dir` 的目录种类（白名单：不接受任意路径，F2-14）。
///
/// IR-G3-04：新增 `licenses`——LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 随
/// `tauri.conf.json` 的 `bundle.resources` 与 `locales/` 装进同一个资源根目录
/// （`"../../LICENSE": "LICENSE"` 与 `"../../locales": "locales"` 都是资源根的直接子项，
/// 见该文件），所以 `paths.locales` 的父目录就是这三个文件所在的目录，不用新开一条路径解析。
#[must_use]
pub fn app_dir_of(
    paths: &crate::context::AppPaths,
    kind: Option<&Value>,
) -> Option<std::path::PathBuf> {
    match kind.and_then(Value::as_str) {
        Some("data") => Some(paths.user_data.clone()),
        Some("logs") => Some(paths.logs.clone()),
        Some("licenses") => paths.locales.parent().map(std::path::Path::to_path_buf),
        _ => None,
    }
}

/// 通道 `open-app-dir`：「关于」页打开数据目录 / 应用日志目录 / 许可证与第三方声明所在目录
/// （入参 `kind`: `data` | `logs` | `licenses`，`licenses` 为 IR-G3-04 新增）。
#[tauri::command]
pub async fn open_app_dir(
    app: AppHandle,
    window: Window,
    kind: Option<Value>,
) -> Result<IpcOpenResult, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "open-app-dir") {
        return Ok(open_failed(denied));
    }
    crate::ipc::blocking(app, move |app| {
        let Some(dir) = app_dir_of(app.state::<AppContext>().paths(), kind.as_ref()) else {
            return open_failed(IpcResult::failure(IpcErrorCode::Invalid));
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!("[shell] 创建目录失败：{e}");
            return reply::open_dir_result(false, Some(IpcErrorCode::Unavailable));
        }
        match app
            .opener()
            .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        {
            Ok(()) => reply::open_dir_result(true, None),
            Err(e) => {
                tracing::warn!("[shell] 打开目录失败：{e}");
                reply::open_dir_result(false, Some(IpcErrorCode::Unavailable))
            }
        }
    })
    .await
}

/// 通道 `get-http-overlay-url`：OBS 浏览器源完整地址（含随机 token）。
///
/// 有意**不进 state 广播**（token 会流向悬浮层窗口与状态截图），只在主窗按需获取。
/// 未启用 / 启动失败 / 尚未监听时返回 `null`。**返回裸 `string | null`，不是信封对象**
/// （`IpcReply<Option<String>>`：越权时才是 `forbidden` 信封）。
#[tauri::command]
pub async fn get_http_overlay_url(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<Option<String>>, ()> {
    crate::ipc::blocking(app, move |app| get_http_overlay_url_blocking(app, window)).await
}

fn get_http_overlay_url_blocking(app: AppHandle, window: Window) -> IpcReply<Option<String>> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-http-overlay-url") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(crate::integrations::host::overlay_url(&app))
}

/// 通道 `rotate-http-overlay-token`：`{ ok:true, url, error:null }` / `unavailable` / `write`。
#[tauri::command]
pub async fn rotate_http_overlay_token(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<RotateHttpOverlayTokenReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        rotate_http_overlay_token_blocking(app, window)
    })
    .await
}

fn rotate_http_overlay_token_blocking(
    app: AppHandle,
    window: Window,
) -> IpcReply<RotateHttpOverlayTokenReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "rotate-http-overlay-token") {
        return IpcReply::Failed(denied);
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let ctx = app.state::<AppContext>();
    let _serial = ctx.settings_serial();
    let rotated = crate::integrations::host::rotate_overlay_token(&app);
    if rotated.is_ok() {
        crate::bus::broadcast(&app);
    }
    rotate_reply(rotated)
}

/// 换 token 的结论 → 回包：成功 `{ ok: true, url, error: null }`（`url` 可为 `null`，恒写出）；失败是
/// `{ ok: false, error: <code> }` 信封（不带 `url`）。
fn rotate_reply(
    rotated: Result<Option<String>, IpcErrorCode>,
) -> IpcReply<RotateHttpOverlayTokenReply> {
    match rotated {
        Ok(url) => IpcReply::Data(RotateHttpOverlayTokenReply::rotated(url)),
        Err(code) => IpcReply::failed(code),
    }
}

/* ───────────────────────── 皮肤文件面（§7.1-3 / §7.4） ───────────────────────── */

/// 通道 `skin-pick-image`：选底图。
///
/// 底图**一律复制**到 `userData/skins/current/` 再回 `file://`：设置里永远不存用户原路径。
#[tauri::command]
pub async fn skin_pick_image(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<SkinPickImageReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-pick-image") {
        return Ok(IpcReply::Failed(denied));
    }
    // UI12：筛选项名跟界面语言走（JSON / CSV / PNG 是格式名，不译）；锁只在取词这一下
    let image_filter = app
        .state::<AppContext>()
        .read_settings(|c| skin_image_filter_name(&c.i18n));
    let Some(picked) =
        crate::ipc::dialog::pick_open_file(&app, image_filter, &SKIN_IMAGE_EXTS).await
    else {
        return Ok(IpcReply::failed(IpcErrorCode::Cancel));
    };
    // AR-01：复制底图（≤8 MB）+ 写设置 + 回收旧图都在阻塞线程池里，且与其它设置命令串行
    crate::ipc::blocking(app, move |app| skin_install_image(&app, &picked)).await
}

/// `skin-pick-image` 选完图之后的落盘段。
fn skin_install_image(app: &AppHandle, picked: &std::path::Path) -> IpcReply<SkinPickImageReply> {
    let ctx = app.state::<AppContext>();
    let _serial = ctx.settings_serial();
    let Some(ext) = skin_image_ext(picked) else {
        return IpcReply::failed(IpcErrorCode::BadExt);
    };
    // 读不到大小（无权限 / 文件刚被删）也回 `empty`：界面按这个码出提示，原因只进日志
    let size = std::fs::metadata(picked).map_or_else(
        |e| {
            tracing::warn!("[skin] 读取底图大小失败：{e}");
            0
        },
        |m| m.len(),
    );
    if size == 0 {
        return IpcReply::failed(IpcErrorCode::Empty);
    }
    if size > SKIN_IMAGE_MAX_BYTES {
        return IpcReply::failed(IpcErrorCode::TooBig);
    }
    let current_dir = crate::paths::skins_dir(&ctx.paths().user_data).join("current");
    if let Err(e) = std::fs::create_dir_all(&current_dir) {
        tracing::warn!("[skin] 创建底图目录失败：{e}");
        return IpcReply::failed(IpcErrorCode::Write);
    }
    // 底图**一律复制**进 userData：设置里永远不存用户原路径
    let dest = current_dir.join(format!("bg-{:x}.{ext}", crate::logging::now_ms()));
    let bytes = match std::fs::read(picked) {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::warn!("[skin] 读取底图失败：{e}");
            return IpcReply::failed(IpcErrorCode::Write);
        }
    };
    if let Err(e) =
        hm_data::fs::write_file_atomic(&dest, &bytes, hm_data::fs::AtomicWriteOptions::fast())
    {
        tracing::warn!("[skin] 复制底图失败：{e}");
        return IpcReply::failed(IpcErrorCode::Write);
    }
    // C3-15：唯一的 file_url 实现（Windows 盘符带第三个斜杠：file:///C:/…）
    let url = crate::skin_presets::file_url(&dest);
    let mut patch = serde_json::Map::new();
    patch.insert("skinBgImage".to_string(), Value::from(url.clone()));
    patch.insert("skinBgMode".to_string(), Value::from("image"));
    if let Err(e) = ctx.write_settings(&patch) {
        tracing::warn!("[skin] 底图设置写入失败：{e}");
        // 设置没写成就把新文件收回去，免得目录里留一张没人引用的图
        hm_data::fs::remove_file_logged(&dest, "[skin] 收回没写进设置的底图");
        return IpcReply::failed(IpcErrorCode::Write);
    }
    cleanup_skins_except(&current_dir, Some(&dest));
    crate::bus::broadcast(app);
    // 成功返回 { ok:true, url }（**没有 error 字段**，与 TS 同）
    IpcReply::Data(SkinPickImageReply { ok: true, url })
}

/// 允许的底图扩展名（TS `SKIN_IMAGE_EXTS`）。
const SKIN_IMAGE_EXTS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// 底图体积上限（TS `SKIN_IMAGE_MAX_BYTES`）：与存预设同一个常量（E1-08）。
use crate::skin_presets::SKIN_IMAGE_MAX_BYTES;

fn skin_image_ext(path: &std::path::Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    SKIN_IMAGE_EXTS.contains(&ext.as_str()).then_some(ext)
}

/// 回收 `skins/current` 下除 `keep` 外的全部文件（A03）。
fn cleanup_skins_except(dir: &std::path::Path, keep: Option<&std::path::Path>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.is_some_and(|k| k == path) {
            continue;
        }
        hm_data::fs::remove_file_logged(&path, "[skin] 回收换下来的底图");
    }
}

/// 通道 `skin-remove-image`：移除底图并回收文件。成功返回 `{ ok:true, error:null }`（`IpcResult`）。
#[tauri::command]
pub async fn skin_remove_image(app: AppHandle, window: Window) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_remove_image_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn skin_remove_image_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcResult {
    // IR-D-17：先认领 invoke 到达序（被 ACL 拒掉的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SKIN_REMOVE_IMAGE_COMMAND,
        window.label(),
        None,
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-remove-image") {
        return denied;
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let mut patch = serde_json::Map::new();
    patch.insert("skinBgImage".to_string(), Value::from(""));
    patch.insert("skinBgMode".to_string(), Value::from("color"));
    if let Err(e) = ctx.write_settings_ordered(&mut patch, seq, false) {
        tracing::warn!("[skin] 移除底图的设置写入失败：{e}");
        return IpcResult::failure(IpcErrorCode::Write);
    }
    // 底图键已被更晚到达的写覆盖（例如随后又选了一张图）：那张图的文件归那次写，不能回收
    if patch.contains_key("skinBgImage") {
        cleanup_skins_except(
            &crate::paths::skins_dir(&ctx.paths().user_data).join("current"),
            None,
        );
    }
    crate::bus::broadcast(&app);
    IpcResult::flag(true)
}

/// 通道 `skin-export`：把皮肤 JSON 存成文件。
#[tauri::command]
pub async fn skin_export(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcSavedPath, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-export") {
        return Ok(saved_path_failed(denied));
    }
    let Some(parsed) = ipc_validate::parse_skin_export_payload(payload.as_ref()) else {
        return Ok(saved_path_failed(IpcResult::failure(IpcErrorCode::Invalid)));
    };
    let default_name = if parsed.name.is_empty() {
        "hearthmate-skin.json".to_string()
    } else {
        format!("{}.json", parsed.name)
    };
    let Some(path) =
        crate::ipc::dialog::pick_save_file(&app, &default_name, "JSON", &["json"]).await
    else {
        return Ok(saved_path_failed(IpcResult::failure(IpcErrorCode::Cancel)));
    };
    let body = parsed.json;
    crate::ipc::blocking(app, move |_app| {
        let written = hm_data::fs::write_file_atomic(
            &path,
            body.as_bytes(),
            hm_data::fs::AtomicWriteOptions::fast(),
        )
        .map_err(hm_data::fs::FsError::into_io);
        if let Err(e) = &written {
            tracing::warn!("[skin] 导出失败：{e}");
        }
        skin_export_reply(&path, written)
    })
    .await
}

/// `skin-export` 写盘的结论 → 回包：成功 `{ ok: true, path }`；失败 `{ ok: false, error }`（错误码经
/// [`reply::caught_error`]，绝不回传原始 message）。
fn skin_export_reply(path: &std::path::Path, written: std::io::Result<()>) -> IpcSavedPath {
    match written {
        Ok(()) => IpcSavedPath {
            ok: true,
            path: Some(path.to_string_lossy().into_owned()),
            error: None,
        },
        Err(e) => saved_path_failed(IpcResult::failure(reply::caught_error(
            &e,
            IpcErrorCode::Write,
        ))),
    }
}

/// `{ ok: false, error }` 信封 → 存盘类回包（`path` 缺省，线上字节与信封相同）。
fn saved_path_failed(result: IpcResult) -> IpcSavedPath {
    IpcSavedPath {
        ok: result.ok,
        path: None,
        error: result.error,
    }
}

/// TS `isSkinImportName`：`*.hmskin.json` / `*.json`（大小写不敏感）。
fn is_skin_import_name(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".json"))
}

/// 通道 `skin-import`：读一个皮肤 JSON 文件。
#[tauri::command]
pub async fn skin_import(app: AppHandle, window: Window) -> Result<IpcReply<SkinImportReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-import") {
        return Ok(IpcReply::Failed(denied));
    }
    let Some(path) = crate::ipc::dialog::pick_open_file(&app, "JSON", &["json"]).await else {
        return Ok(IpcReply::failed(IpcErrorCode::Cancel));
    };
    crate::ipc::blocking(app, move |_app| skin_read_import(&path)).await
}

/// `skin-import` 选完文件之后的读盘段。
fn skin_read_import(path: &std::path::Path) -> IpcReply<SkinImportReply> {
    // 扩展名闸（TS `isSkinImportName`）：对话框的 filter 只是默认项，用户照样能手打文件名
    if !is_skin_import_name(path) {
        return IpcReply::failed(IpcErrorCode::BadData);
    }
    // 体积闸在**读之前**：用户在对话框里挑一个几百 MB 的 .json，先整读进内存再拒绝属于自伤
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_SKIN_JSON_BYTES as u64) {
        return IpcReply::failed(IpcErrorCode::BadData);
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return IpcReply::failed(reply::caught_error(&e, IpcErrorCode::Error)),
    };
    // 形状仍要验：metadata 读不到时不拦，这里兜住（UTF-8 字节数与 len 同口径）
    if text.len() > MAX_SKIN_JSON_BYTES {
        return IpcReply::failed(IpcErrorCode::BadData);
    }
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return IpcReply::failed(IpcErrorCode::BadData);
    };
    if !parsed.is_object() {
        return IpcReply::failed(IpcErrorCode::BadData);
    }
    // 语义校验（schemaVersion / 颜色白名单 / 图片来源 / 主播遮罩不透明）：WASM 批 3（M-08）起宿主与渲染层
    // 用同一份皮肤引擎（`hm_contract::skin`，[`crate::skin_vm::skin_import_issues`]）。R10-X1：语义不合格**不是**
    // `badData`——原文照回、原因随 `issues`，渲染层照修前（6fd4357b）把原文填进编辑框、逐条列 `skin.issue.*`、
    // 不落盘（它本来就只在本地 `validateSkin.ok` 时落盘，这道闸在 TS 出货期没有防御收益，只用来给出原因）
    let issues = crate::skin_vm::skin_import_issues(&text);
    if issues.is_empty() {
        IpcReply::Data(SkinImportReply::of(text))
    } else {
        IpcReply::Data(SkinImportReply::rejected(text, issues))
    }
}

/// 预设索引 → `skin-preset-list` 的成功回包。原写法先序列化索引再追加 `ok`，字段序因此是
/// `schemaVersion`、`presets`、`ok`（`SkinPresetListReply` 按这个顺序声明）。
fn preset_list_reply(index: crate::skin_presets::UserSkinIndex) -> SkinPresetListReply {
    SkinPresetListReply {
        schema_version: index.schema_version,
        presets: index.presets,
        ok: true,
        builtins: crate::skin_vm::draft_catalog(),
        default_thumb: crate::skin_vm::default_thumb(),
    }
}

/// 通道 `skin-evaluate-draft`：纯草稿求值，不读盘、不读取或修改现场设置。
#[tauri::command]
pub async fn skin_evaluate_draft(
    window: Window,
    payload: Option<Value>,
) -> IpcReply<SkinDraftReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-evaluate-draft") {
        return IpcReply::Failed(denied);
    }
    let Some(input) =
        validate::parse_payload::<SkinDraftInput>("skin-evaluate-draft", payload.as_ref())
    else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    IpcReply::Data(crate::skin_vm::evaluate_draft(input))
}

/// 选中的槽位 → `skin-preset-save` / `skin-preset-select` 的成功回包（同上：`preset`、`json`、`image`、`ok`）。
fn preset_selection_reply(
    selection: crate::skin_presets::UserSkinSelection,
) -> SkinPresetSelectionReply {
    SkinPresetSelectionReply {
        preset: selection.preset,
        json: selection.json,
        image: selection.image,
        ok: true,
    }
}

/// 选中预设的设置写入：按 `skin-preset-select` 认领到的 invoke 到达序（IR-D-17）。失败回要下发的信封
/// （`badData` 见 [`preset_select_patch`]；写盘失败 `write`）。
fn select_preset_settings(
    ctx: &State<'_, AppContext>,
    id: &str,
    selection: &crate::skin_presets::UserSkinSelection,
    seq: u64,
) -> Result<(), IpcResult> {
    let mut patch = preset_select_patch(id, selection)?;
    // `Ok(false)`：这些键都已被更晚到达的写覆盖——用户最后一次点击为准，不算失败
    ctx.write_settings_ordered(&mut patch, seq, false)
        .map(|_| ())
        .map_err(|e| {
            tracing::warn!("[skin] 选择预设的设置写入失败：{e}");
            IpcResult::failure(IpcErrorCode::Write)
        })
}

/// 选中预设要写的四个设置键（`skinPreset = custom:<id>` / `skinAdvancedJson` / `skinBgImage` / `skinBgMode`）。
///
/// P3-1：预设里的高级层皮肤 JSON 过与 `set-setting` 同一道宿主皮肤闸（[`crate::skin_vm::screen_skin_patch`]）。
/// 过不了就**整次不写**、回 `badData`——与 `set-setting`「摘掉坏键、其余照写」不同：选预设是一个整体，只写
/// `skinPreset = custom:<id>` 而高级层留着上一份，界面会显示一套不是这个预设的皮肤。正常路径不会触发（设置页
/// 另存预设前本地校验过），只有预设文件被手改、或旧版本留下的才会；TS 设置页对任何失败码都提示「选择预设失败」。
fn preset_select_patch(
    id: &str,
    selection: &crate::skin_presets::UserSkinSelection,
) -> Result<serde_json::Map<String, Value>, IpcResult> {
    let mut patch = serde_json::Map::new();
    patch.insert(
        "skinPreset".to_string(),
        Value::from(format!("custom:{id}")),
    );
    patch.insert(
        "skinAdvancedJson".to_string(),
        Value::from(selection.json.clone()),
    );
    patch.insert(
        "skinBgImage".to_string(),
        Value::from(selection.image.clone()),
    );
    patch.insert(
        "skinBgMode".to_string(),
        Value::from(if selection.image.is_empty() {
            "color"
        } else {
            "image"
        }),
    );
    if crate::skin_vm::screen_skin_patch(&mut patch).is_some() {
        return Err(IpcResult::failure(IpcErrorCode::BadData));
    }
    Ok(patch)
}

#[tauri::command]
pub async fn skin_preset_list(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<SkinPresetListReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_list_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn skin_preset_list_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcReply<SkinPresetListReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-preset-list") {
        return IpcReply::Failed(denied);
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    match crate::skin_presets::ensure_index(&ctx.paths().user_data) {
        Ok(index) => IpcReply::Data(preset_list_reply(index)),
        Err(e) => IpcReply::Failed(skin_error_reply("读取预设", &e)),
    }
}

/// `skin-preset-*` 的统一出口（TD-12）：任何 [`crate::skin_presets::SkinPresetError`]
/// 都回错误码 `write`（前端依赖），原因只进日志。
fn skin_error_reply(action: &str, e: &crate::skin_presets::SkinPresetError) -> IpcResult {
    tracing::warn!("[skin] {action}失败：{e}");
    IpcResult::failure(IpcErrorCode::Write)
}

#[tauri::command]
pub async fn skin_preset_save(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<SkinPresetSelectionReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_save_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn skin_preset_save_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<SkinPresetSelectionReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-preset-save") {
        return IpcReply::Failed(denied);
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(parsed) = ipc_validate::parse_user_skin_save_payload(payload.as_ref()) else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    match crate::skin_presets::save(
        &ctx.paths().user_data,
        parsed.id.as_deref(),
        &parsed.name,
        &parsed.json,
        &parsed.image,
        crate::logging::now_ms(),
    ) {
        Ok(selection) => IpcReply::Data(preset_selection_reply(selection)),
        Err(e) => IpcReply::Failed(skin_error_reply("保存预设", &e)),
    }
}

#[tauri::command]
pub async fn skin_preset_rename(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<SkinPresetRenameReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_rename_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn skin_preset_rename_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<SkinPresetRenameReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-preset-rename") {
        return IpcReply::Failed(denied);
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(parsed) = ipc_validate::parse_user_skin_rename_payload(payload.as_ref()) else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    match crate::skin_presets::rename(
        &ctx.paths().user_data,
        &parsed.id,
        &parsed.name,
        crate::logging::now_ms(),
    ) {
        Ok(preset) => IpcReply::Data(SkinPresetRenameReply::of(preset)),
        Err(e) => IpcReply::Failed(skin_error_reply("重命名预设", &e)),
    }
}

#[tauri::command]
pub async fn skin_preset_select(
    app: AppHandle,
    window: Window,
    id: Option<Value>,
) -> Result<IpcReply<SkinPresetSelectionReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_select_blocking(app.clone(), window, app.state::<AppContext>(), id)
    })
    .await
}

fn skin_preset_select_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    id: Option<Value>,
) -> IpcReply<SkinPresetSelectionReply> {
    // IR-D-17：先认领 invoke 到达序（被 ACL 拒掉的也认领）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SKIN_PRESET_SELECT_COMMAND,
        window.label(),
        id.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-preset-select") {
        return IpcReply::Failed(denied);
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(id) = ipc_validate::parse_user_skin_id(id.as_ref()) else {
        return IpcReply::failed(IpcErrorCode::Invalid);
    };
    match crate::skin_presets::read(&ctx.paths().user_data, &id) {
        Ok(selection) => {
            if let Err(failed) = select_preset_settings(&ctx, &id, &selection, seq) {
                return IpcReply::Failed(failed);
            }
            crate::bus::broadcast(&app);
            IpcReply::Data(preset_selection_reply(selection))
        }
        Err(e) => IpcReply::Failed(skin_error_reply("选择预设", &e)),
    }
}

#[tauri::command]
pub async fn skin_preset_delete(
    app: AppHandle,
    window: Window,
    id: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_delete_blocking(app.clone(), window, app.state::<AppContext>(), id)
    })
    .await
}

fn skin_preset_delete_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    id: Option<Value>,
) -> IpcResult {
    // IR-D-17：先认领 invoke 到达序（被 ACL 拒掉的也认领）；复位与回滚两次写都用这个号
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SKIN_PRESET_DELETE_COMMAND,
        window.label(),
        id.as_ref(),
    ));
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "skin-preset-delete") {
        return denied;
    }
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(id) = ipc_validate::parse_user_skin_id(id.as_ref()) else {
        return IpcResult::failure(IpcErrorCode::Invalid);
    };
    let selected = ctx.read_settings(|c| c.settings.text("skinPreset") == format!("custom:{id}"));
    let previous = selected.then(|| {
        ctx.read_settings(|c| {
            [
                ("skinPreset", c.settings.text("skinPreset").to_string()),
                (
                    "skinAdvancedJson",
                    c.settings.text("skinAdvancedJson").to_string(),
                ),
                ("skinBgImage", c.settings.text("skinBgImage").to_string()),
                ("skinBgMode", c.settings.text("skinBgMode").to_string()),
            ]
        })
    });
    if selected {
        let mut patch = serde_json::Map::from_iter([
            ("skinPreset".to_string(), Value::from("slate")),
            ("skinAdvancedJson".to_string(), Value::from("{}")),
            ("skinBgImage".to_string(), Value::from("")),
            ("skinBgMode".to_string(), Value::from("color")),
        ]);
        if let Err(e) = ctx.write_settings_ordered(&mut patch, seq, false) {
            tracing::warn!("[skin] 删除预设前复位皮肤设置失败：{e}");
            return IpcResult::failure(IpcErrorCode::Write);
        }
    }
    if let Err(e) =
        crate::skin_presets::delete(&ctx.paths().user_data, &id, crate::logging::now_ms())
    {
        if let Some(previous) = previous {
            // 同一个号回滚：期间更晚到达的写已经生效的键不动，只撤本命令写下的
            let mut patch = serde_json::Map::from_iter(
                previous
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), Value::from(v))),
            );
            if let Err(rollback) = ctx.write_settings_ordered(&mut patch, seq, false) {
                tracing::warn!("[skin] 删除失败后的设置回滚也失败：{rollback}");
            }
        }
        return skin_error_reply("删除预设", &e);
    }
    crate::bus::broadcast(&app);
    IpcResult::flag(true)
}

/// 底图对话框的筛选项名（UI12）：跟界面语言走字典 `dialog.filter.image`，缺键回落中文。
pub(crate) fn skin_image_filter_name(i18n: &crate::context::I18n) -> String {
    i18n.t("dialog.filter.image", "图片").to_string()
}

#[cfg(test)]
mod tests {
    use super::is_skin_import_name;

    /// UI12（A10：源码锁换成行为）：底图对话框的筛选项名走字典（`dialog.filter.image`），不再写死英文；缺键回落中文。
    #[test]
    fn skin_image_filter_name_is_localized() {
        let mut i18n = crate::context::I18n::default();
        assert_eq!(super::skin_image_filter_name(&i18n), "图片");
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir_all(dir.path().join("locales")).expect("建目录");
        std::fs::write(
            dir.path().join("locales/en-US.json"),
            r#"{"dialog.filter.image":"Images"}"#,
        )
        .expect("写字典");
        i18n.load(&dir.path().join("locales"), "en-US");
        assert_eq!(super::skin_image_filter_name(&i18n), "Images");
    }
    use std::path::Path;

    /// TD-12：皮肤预设的任何失败在 IPC 边界都回错误码 `write`（前端依赖）。
    /// F2-14：关于页信息包——版本 / 构建 / 目录齐全；未配置发布源时 updateRepo 为空串（D3）。
    #[test]
    fn about_info_has_build_dirs_and_hides_unconfigured_repo() {
        let paths = crate::context::AppPaths::from_user_data(
            std::path::PathBuf::from("/tmp/hm-data"),
            std::path::PathBuf::from("/tmp/locales"),
        );
        let info = super::about_info(&paths, "");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert!(!info.commit.is_empty());
        let date = info.build_date.as_str();
        assert_eq!(date.len(), 10, "构建日期应是 YYYY-MM-DD：{date}");
        assert_eq!(info.data_dir, "/tmp/hm-data");
        assert!(info.logs_dir.starts_with("/tmp/hm-data"));
        assert_eq!(info.licenses_dir, "/tmp");
        assert_eq!(info.update_repo, "");
        assert_eq!(
            super::about_info(&paths, "owner/repo").update_repo,
            "owner/repo"
        );
        // open-app-dir 只认白名单三种（IR-G3-04 新增 licenses：locales 的父目录，
        // LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 与 locales/ 装在同一个资源根）
        assert_eq!(
            super::app_dir_of(&paths, Some(&serde_json::json!("data"))),
            Some(std::path::PathBuf::from("/tmp/hm-data"))
        );
        assert_eq!(
            super::app_dir_of(&paths, Some(&serde_json::json!("licenses"))),
            Some(std::path::PathBuf::from("/tmp"))
        );
        assert!(super::app_dir_of(&paths, Some(&serde_json::json!("../etc"))).is_none());
        assert!(super::app_dir_of(&paths, None).is_none());
    }

    #[test]
    fn skin_errors_reply_write_code() {
        let out =
            super::skin_error_reply("保存预设", &crate::skin_presets::SkinPresetError::NotFound);
        assert_eq!(wire(&out), r#"{"ok":false,"error":"write"}"#);
    }

    /// 对话框的 `add_filter` 只是默认筛选项，用户仍能手打任意文件名，扩展名闸不能省。
    #[test]
    fn skin_import_accepts_only_json_names() {
        assert!(is_skin_import_name(Path::new("/tmp/a.json")));
        assert!(is_skin_import_name(Path::new("/tmp/a.hmskin.json")));
        assert!(is_skin_import_name(Path::new("/tmp/A.JSON")));
        assert!(!is_skin_import_name(Path::new("/tmp/a.json.exe")));
        assert!(!is_skin_import_name(Path::new("/tmp/a.txt")));
        assert!(!is_skin_import_name(Path::new("/tmp")));
    }

    /// 打开日志 / 备份目录走 Rust 侧的 `tauri-plugin-opener`（不经 JS ACL），因此主窗
    /// capability 既不需要 opener 权限（EN-08 最小化），也不得残留已弃用的 shell 权限。
    #[test]
    fn main_capability_has_no_shell_or_opener_permission() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities/main.json");
        let text = std::fs::read_to_string(path).expect("读取主窗 capability");
        let json: serde_json::Value = serde_json::from_str(&text).expect("合法 capability JSON");
        let permissions = json["permissions"].as_array().expect("permissions");
        assert!(
            permissions.iter().all(|p| p
                .as_str()
                .is_some_and(|s| !s.starts_with("shell:") && !s.starts_with("opener:"))),
            "主窗 capability 不应下发 shell / opener 权限（Rust 侧直接调用插件）"
        );
    }

    /* ── 回包与手拼的 JSON 逐字节对拍 ── */

    use crate::ipc::reply;
    use hm_contract::ipc::{
        IpcErrorCode, IpcOpenResult, IpcReply, IpcResult, IpcSavedPath, PickHsInstallDirReply,
        RotateHttpOverlayTokenReply, SkinPickImageReply, SkinPresetRenameReply,
    };
    use serde_json::{json, Value};

    /// 线上字节（Tauri 回包即 `serde_json::to_string` 的结果）。
    fn wire<T: serde::Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    /// 回包与手拼的 JSON 逐字节相同，且能按回包类型读回成同一个值（往返）。
    fn same_wire<T>(typed: &T, old: &Value)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let bytes = wire(typed);
        assert_eq!(bytes, wire(old));
        let back: T = serde_json::from_str(&bytes).expect("读回");
        assert_eq!(&back, typed, "{bytes}");
    }

    /// 失败信封 `{ ok: false, error: <code> }`。
    fn failure(code: IpcErrorCode) -> Value {
        json!({ "ok": false, "error": code.as_str() })
    }

    /// `overlay-set-ignore`（成功 `null`）与 `get-http-overlay-url`（裸 `string | null`）。
    #[test]
    fn bare_replies_match_the_hand_built_json() {
        same_wire(&IpcReply::<()>::Data(()), &Value::Null);
        same_wire(
            &IpcReply::<()>::failed(IpcErrorCode::Forbidden),
            &failure(IpcErrorCode::Forbidden),
        );
        let url = "http://127.0.0.1:9700/?token=0123456789abcdef";
        same_wire(&IpcReply::Data(Some(url.to_string())), &Value::from(url));
        same_wire(&IpcReply::<Option<String>>::Data(None), &Value::Null);
        same_wire(
            &IpcReply::<Option<String>>::failed(IpcErrorCode::Forbidden),
            &failure(IpcErrorCode::Forbidden),
        );
    }

    /// `open-logs-dir` / `open-backups-dir` / `open-app-dir`：三态 + 入参非法 + 越权。
    #[test]
    fn open_dir_replies_match_the_hand_built_json() {
        same_wire(&reply::open_dir_result(true, None), &json!({ "ok": true }));
        same_wire(
            &reply::open_dir_result(false, None),
            &json!({ "ok": false }),
        );
        same_wire(
            &reply::open_dir_result(false, Some(IpcErrorCode::Unavailable)),
            &json!({ "ok": false, "error": "unavailable" }),
        );
        same_wire::<IpcOpenResult>(
            &super::open_failed(IpcResult::failure(IpcErrorCode::Invalid)),
            &failure(IpcErrorCode::Invalid),
        );
        same_wire::<IpcOpenResult>(
            &super::open_failed(IpcResult::failure(IpcErrorCode::Forbidden)),
            &failure(IpcErrorCode::Forbidden),
        );
    }

    /// `recheck-log-config`：`error` / `path` 没有时写 `null`，字段序 `ok`、`error`、`changed`、`path`、`config`。
    #[test]
    fn recheck_log_config_replies_match_the_hand_built_json() {
        let config = hm_domain::log_config_text::required_log_config_text();
        for (changed, error, path) in [
            (false, None, None),
            (
                true,
                Some("denied".to_string()),
                Some(hm_domain::log_config_text::log_config_path(
                    "C:\\Users\\u\\AppData\\Local",
                )),
            ),
        ] {
            let old = json!({
                "ok": true,
                "error": error,
                "changed": changed,
                "path": path,
                "config": config,
            });
            same_wire(
                &IpcReply::Data(super::recheck_reply(changed, error, path)),
                &old,
            );
        }
        same_wire(
            &IpcReply::<hm_contract::ipc::RecheckLogConfigReply>::failed(IpcErrorCode::Forbidden),
            &failure(IpcErrorCode::Forbidden),
        );
    }

    /// `pick-hs-install-dir`：取消 / 不合格（带原始路径）/ 写设置失败 / 越权 / 成功（带写入的目录）。
    #[test]
    fn pick_hs_install_dir_replies_match_the_hand_built_json() {
        let raw = "D:\\Games\\Hearthstone\\Hearthstone.exe";
        let dir = "D:\\Games\\Hearthstone";
        same_wire(
            &PickHsInstallDirReply::failed(IpcErrorCode::Cancel, None),
            &json!({ "ok": false, "error": "cancel" }),
        );
        for reject in [
            crate::hs_path::HsPathReject::Shape,
            crate::hs_path::HsPathReject::Missing,
            crate::hs_path::HsPathReject::NotHearthstone,
        ] {
            same_wire(
                &PickHsInstallDirReply::failed(reject.code(), Some(raw.to_string())),
                &json!({ "ok": false, "error": reject.code().as_str(), "path": raw }),
            );
        }
        same_wire(
            &PickHsInstallDirReply::failed(IpcErrorCode::Shape, Some(raw.to_string())),
            &json!({ "ok": false, "error": "shape", "path": raw }),
        );
        same_wire(
            &PickHsInstallDirReply::failed(IpcErrorCode::Write, None),
            &failure(IpcErrorCode::Write),
        );
        same_wire(
            &PickHsInstallDirReply::from(IpcResult::failure(IpcErrorCode::Forbidden)),
            &failure(IpcErrorCode::Forbidden),
        );
        same_wire(
            &PickHsInstallDirReply::picked(dir.to_string()),
            &json!({ "ok": true, "error": null, "path": dir }),
        );
    }

    /// `get-about-info`：与改造前的 `json!` 逐字节相同（发布源配置 / 未配置两种）。
    #[test]
    fn about_info_replies_match_the_hand_built_json() {
        let paths = crate::context::AppPaths::from_user_data(
            std::path::PathBuf::from("/tmp/hm-data"),
            std::path::PathBuf::from("/tmp/locales"),
        );
        for update_repo in ["", "owner/repo", "not a repo"] {
            let old = json!({
                "version": env!("CARGO_PKG_VERSION"),
                "commit": super::BUILD_COMMIT,
                "buildDate": super::BUILD_DATE,
                "dataDir": paths.user_data.to_string_lossy(),
                "logsDir": paths.logs.to_string_lossy(),
                "licensesDir": paths
                    .locales
                    .parent()
                    .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
                "updateRepo": if crate::update::update_source_configured(update_repo) { update_repo } else { "" },
            });
            same_wire(
                &IpcReply::Data(super::about_info(&paths, update_repo)),
                &old,
            );
        }
        same_wire(
            &IpcReply::<hm_contract::ipc::AboutInfo>::failed(IpcErrorCode::Forbidden),
            &failure(IpcErrorCode::Forbidden),
        );
    }

    /// `rotate-http-overlay-token`：成功 `url` 恒写出（服务未监听时 `null`）；失败是信封（不带 `url`）。
    #[test]
    fn rotate_token_replies_match_the_hand_built_json() {
        let url = Some("http://127.0.0.1:9700/?token=fedcba9876543210".to_string());
        same_wire(
            &super::rotate_reply(Ok(url.clone())),
            &json!({ "ok": true, "url": url, "error": null }),
        );
        let none: Option<String> = None;
        same_wire(
            &super::rotate_reply(Ok(None)),
            &json!({ "ok": true, "url": none, "error": null }),
        );
        // 失败信封只核写出：`RotateHttpOverlayTokenReply` 除 `ok` 外全是 Option，读回会先落到 Data（见契约文档）
        for code in [IpcErrorCode::Unavailable, IpcErrorCode::Write] {
            assert_eq!(wire(&super::rotate_reply(Err(code))), wire(&failure(code)));
        }
        assert_eq!(
            wire(&IpcReply::<RotateHttpOverlayTokenReply>::failed(
                IpcErrorCode::Forbidden
            )),
            wire(&failure(IpcErrorCode::Forbidden))
        );
    }

    /// `skin-pick-image` / `skin-remove-image` / `skin-export` / `skin-preset-delete` 的各出口。
    #[test]
    fn skin_file_replies_match_the_hand_built_json() {
        let url = "file:///C:/Users/u/AppData/Roaming/HearthMate/skins/current/bg-1a2b.png";
        same_wire(
            &IpcReply::Data(SkinPickImageReply {
                ok: true,
                url: url.to_string(),
            }),
            &json!({ "ok": true, "url": url }),
        );
        same_wire(
            &IpcReply::<SkinPickImageReply>::failed(IpcErrorCode::Cancel),
            &json!({ "ok": false, "error": "cancel" }),
        );
        for code in [
            IpcErrorCode::BadExt,
            IpcErrorCode::Empty,
            IpcErrorCode::TooBig,
        ] {
            same_wire(
                &IpcReply::<SkinPickImageReply>::failed(code),
                &failure(code),
            );
        }
        same_wire(
            &IpcReply::<SkinPickImageReply>::failed(IpcErrorCode::Write),
            &failure(IpcErrorCode::Write),
        );
        // skin-remove-image / skin-preset-delete：成功 `{ ok: true, error: null }`，失败 write / invalid
        same_wire(
            &IpcResult::flag(true),
            &json!({ "ok": true, "error": null }),
        );
        same_wire(
            &IpcResult::failure(IpcErrorCode::Write),
            &failure(IpcErrorCode::Write),
        );
        same_wire(
            &IpcResult::failure(IpcErrorCode::Invalid),
            &failure(IpcErrorCode::Invalid),
        );
        // skin-export：成功带 path；取消 / 入参非法 / 越权 / 写盘失败（错误码经 caught_error）
        let path = std::path::Path::new("/tmp/hm-skin.json");
        same_wire(
            &super::skin_export_reply(path, Ok(())),
            &json!({ "ok": true, "path": path.to_string_lossy() }),
        );
        for code in [
            IpcErrorCode::Cancel,
            IpcErrorCode::Invalid,
            IpcErrorCode::Forbidden,
        ] {
            same_wire::<IpcSavedPath>(
                &super::saved_path_failed(IpcResult::failure(code)),
                &failure(code),
            );
        }
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let old = failure(reply::caught_error(&denied, IpcErrorCode::Write));
        same_wire(&super::skin_export_reply(path, Err(denied)), &old);
        let leaky = std::io::Error::other("failed to write /home/u/secret/path.json");
        let old = failure(reply::caught_error(&leaky, IpcErrorCode::Write));
        same_wire(&super::skin_export_reply(path, Err(leaky)), &old);
    }

    /// `skin-import` 走真实读盘段：成功带原文；扩展名 / 体积 / 非对象都是 `badData`；读不到回 errno 码。
    #[test]
    fn skin_import_replies_match_the_hand_built_json() {
        let dir = tempfile::tempdir().expect("临时目录");
        let ok_path = dir.path().join("night.hmskin.json");
        let text = "{\n  \"schemaVersion\": 1,\n  \"name\": \"夜\"\n}";
        std::fs::write(&ok_path, text).expect("写样本");
        same_wire(
            &super::skin_read_import(&ok_path),
            &json!({ "ok": true, "error": null, "json": text }),
        );
        let array = dir.path().join("array.json");
        std::fs::write(&array, "[1, 2]").expect("写样本");
        same_wire(
            &super::skin_read_import(&array),
            &json!({ "ok": false, "error": "badData" }),
        );
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{ not json").expect("写样本");
        same_wire(
            &super::skin_read_import(&broken),
            &json!({ "ok": false, "error": "badData" }),
        );
        let txt = dir.path().join("skin.txt");
        std::fs::write(&txt, "{}").expect("写样本");
        same_wire(
            &super::skin_read_import(&txt),
            &json!({ "ok": false, "error": "badData" }),
        );
        let big = dir.path().join("big.json");
        let huge = format!("{{\"pad\": \"{}\"}}", "x".repeat(70 * 1024));
        std::fs::write(&big, huge).expect("写样本");
        same_wire(
            &super::skin_read_import(&big),
            &json!({ "ok": false, "error": "badData" }),
        );
        // 体积闸按字节、上限本身仍收
        let max = hm_contract::skin::MAX_SKIN_JSON_BYTES;
        let sized = |bytes: usize| format!("{{\"pad\": \"{}\"}}", "x".repeat(bytes - 11));
        let at_cap = dir.path().join("at-cap.json");
        std::fs::write(&at_cap, sized(max)).expect("写样本");
        assert_eq!(
            serde_json::to_value(super::skin_read_import(&at_cap)).expect("序列化")["ok"],
            json!(true)
        );
        let over_cap = dir.path().join("over-cap.json");
        std::fs::write(&over_cap, sized(max + 1)).expect("写样本");
        same_wire(
            &super::skin_read_import(&over_cap),
            &json!({ "ok": false, "error": "badData" }),
        );
        // R10-X1：形状对、语义不对（颜色白名单 / schemaVersion）**不是** `badData`——原文照回（渲染层照修前填进编辑框），
        // 宿主皮肤闸的原因随 `issues`（码 + 变量，与 TS validateSkin 的 errors 同口径）
        let evil = dir.path().join("evil.hmskin.json");
        let evil_text = r#"{"surface":{"baseColor":"url(http://evil/x.png)"}}"#;
        std::fs::write(&evil, evil_text).expect("写样本");
        same_wire(
            &super::skin_read_import(&evil),
            &json!({
                "ok": true,
                "error": null,
                "json": evil_text,
                "issues": [{ "code": "badColor", "params": { "path": "surface.baseColor" } }],
            }),
        );
        let future = dir.path().join("future.json");
        std::fs::write(&future, r#"{"schemaVersion":2}"#).expect("写样本");
        same_wire(
            &super::skin_read_import(&future),
            &json!({
                "ok": true,
                "error": null,
                "json": r#"{"schemaVersion":2}"#,
                // 数参按 f64 写出（`2.0`），JS 读进来就是 2
                "issues": [{ "code": "schemaVersionTooNew", "params": { "v": 2.0, "max": 1.0 } }],
            }),
        );
        // 成对颜色只有一侧合法：宿主两档基底任一 ok 即收下（渲染层按当前基底校验，放行的一定收）——不带 issues
        let one_side = dir.path().join("one-side.json");
        let one_side_text = r##"{"surface":{"baseColor":{"light":"#fafafa","dark":"url(x)"}}}"##;
        std::fs::write(&one_side, one_side_text).expect("写样本");
        same_wire(
            &super::skin_read_import(&one_side),
            &json!({ "ok": true, "error": null, "json": one_side_text }),
        );
        let missing = dir.path().join("missing.json");
        same_wire(
            &super::skin_read_import(&missing),
            &failure(IpcErrorCode::NotFound),
        );
    }

    /// P3-1：`skin-preset-select` 的补丁过与 `set-setting` 同一道宿主皮肤闸——预设里的高级层过不了就整次不写、回
    /// `badData`（不只摘那一键：选预设是一个整体）；过得了（含 `{}` / 成对颜色一侧合法）照常四键齐写。
    #[test]
    fn preset_select_patch_goes_through_the_skin_gate() {
        let preset = crate::skin_presets::UserSkinPreset {
            id: "a1b2c3".into(),
            name: "夜间".into(),
            created_at: 1,
            updated_at: 2,
        };
        let selection = |json: &str, image: &str| crate::skin_presets::UserSkinSelection {
            preset: preset.clone(),
            json: json.into(),
            image: image.into(),
        };
        let ok = super::preset_select_patch("a1b2c3", &selection("{}", "")).expect("合格的预设");
        assert_eq!(
            Value::Object(ok),
            json!({
                "skinPreset": "custom:a1b2c3",
                "skinAdvancedJson": "{}",
                "skinBgImage": "",
                "skinBgMode": "color",
            })
        );
        let image = "file:///C:/Users/u/skins/a1b2c3/bg.png";
        let one_side = r##"{"surface":{"baseColor":{"light":"#fafafa","dark":"url(x)"}}}"##;
        let ok = super::preset_select_patch("a1b2c3", &selection(one_side, image))
            .expect("成对颜色一侧合法：任一档基底 ok 即放行");
        assert_eq!(ok.get("skinAdvancedJson"), Some(&json!(one_side)));
        assert_eq!(ok.get("skinBgMode"), Some(&json!("image")));
        for bad in [
            r#"{"schemaVersion":2}"#,
            r#"{"overlay":{"maskBg":"rgba(0,0,0,.5)"}}"#,
            r#"{"surface":{"image":{"src":"https://evil/x.png"}}}"#,
        ] {
            assert_eq!(
                super::preset_select_patch("a1b2c3", &selection(bad, "")),
                Err(IpcResult::failure(IpcErrorCode::BadData)),
                "{bad}"
            );
        }
    }

    /// `skin-preset-list` / `-save` / `-select` / `-rename`：与改造前「先序列化再追加 `ok`」的写法逐字节相同。
    #[test]
    fn skin_preset_replies_match_the_hand_built_json() {
        /// 改造前的 `preset_reply`（原样照抄，只在这里做对拍）。
        fn old_preset_reply<T: serde::Serialize>(value: &T) -> Value {
            let mut out = serde_json::to_value(value)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            out.insert("ok".to_string(), Value::Bool(true));
            Value::Object(out)
        }
        let preset = crate::skin_presets::UserSkinPreset {
            id: "a1b2c3".into(),
            name: "夜间".into(),
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_100_000,
        };
        let index = crate::skin_presets::UserSkinIndex {
            schema_version: 1,
            presets: vec![preset.clone()],
        };
        let mut expected = old_preset_reply(&index);
        expected["builtins"] = serde_json::to_value(crate::skin_vm::draft_catalog()).unwrap();
        expected["defaultThumb"] = serde_json::to_value(crate::skin_vm::default_thumb()).unwrap();
        same_wire(&IpcReply::Data(super::preset_list_reply(index)), &expected);
        for image in ["", "file:///C:/Users/u/skins/a1b2c3/bg.png"] {
            let selection = crate::skin_presets::UserSkinSelection {
                preset: preset.clone(),
                json: "{\n  \"schemaVersion\": 1\n}".into(),
                image: image.into(),
            };
            same_wire(
                &IpcReply::Data(super::preset_selection_reply(selection.clone())),
                &old_preset_reply(&selection),
            );
        }
        same_wire(
            &IpcReply::Data(SkinPresetRenameReply::of(preset.clone())),
            &json!({ "ok": true, "preset": preset }),
        );
        same_wire(
            &IpcReply::<SkinPresetRenameReply>::Failed(super::skin_error_reply(
                "重命名预设",
                &crate::skin_presets::SkinPresetError::NotFound,
            )),
            &failure(IpcErrorCode::Write),
        );
        same_wire(
            &IpcReply::<SkinPresetRenameReply>::failed(IpcErrorCode::Invalid),
            &failure(IpcErrorCode::Invalid),
        );
    }
}
