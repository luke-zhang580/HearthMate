//! 悬浮层穿透 / 日志目录 / log.config / OBS 浏览器源 / 皮肤文件面。
//!
//! 对应 TS 的 `registerShellIpc` + `registerBgIpc` + `registerSkinIpc`。

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走 `reply::*` 的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<Value, ()>` 是纯粹的类型学噪声，显式豁免。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use serde_json::{json, Value};
use tauri::{AppHandle, Manager as _, State, Window};
use tauri_plugin_dialog::DialogExt as _;
use tauri_plugin_opener::OpenerExt as _;

use crate::context::AppContext;
use crate::guard;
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
/// [`crate::policy::overlay_ignore_from_request`]。
#[tauri::command]
pub async fn overlay_set_ignore(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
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
) -> Value {
    guard!(window, "overlay-set-ignore");
    // AR-01：矩形与穿透请求按上报顺序生效（见 `AppContext::overlay_serial`）
    let _serial = ctx.overlay_serial();
    let ignore = payload.as_ref().and_then(|p| p.get("ignore"));
    let rects = payload.as_ref().and_then(|p| p.get("rects"));
    let want_ignore = validate::parse_overlay_ignore(ignore);
    let parsed = validate::parse_overlay_rects(rects);
    // rects 缺省（只想改 ignore）时不清空已上报的矩形，避免一次调用把整层变成死穿透
    let has_rects = rects.is_some_and(Value::is_array);
    ctx.with(|c| {
        if has_rects {
            c.overlay_rects = parsed;
        }
    });
    crate::overlay::apply_overlay_ignore(&app, want_ignore);
    Value::Null
}

/// 通道 `open-logs-dir`：打开炉石日志目录。
///
/// 优先 watcher 已定位的目录；否则回退安装目录下的 `Logs` **子目录**（而非炉石根目录）。
#[tauri::command]
pub async fn open_logs_dir(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "open-logs-dir") {
        return Ok(denied);
    }
    // AR-01：读 Ctx + 逐个探测候选目录（磁盘）放阻塞线程池；锁内只取路径，探测在锁外
    crate::ipc::blocking(app, open_logs_dir_blocking).await
}

fn open_logs_dir_blocking(app: AppHandle) -> Value {
    let ctx = app.state::<AppContext>();
    let (watcher_dir, install_dir) =
        ctx.with(|c| (c.watcher_logs_dir.clone(), c.hs_install_dir.clone()));
    let dir = crate::hs_path::resolve_hs_logs_dir(watcher_dir.as_deref(), &install_dir, |p| {
        std::path::Path::new(p).exists()
    });
    if dir.is_empty() {
        // 没找到时给一句提示（TS 在主窗上弹 message box），然后回 { ok:false }（无 error 字段）
        let msg = ctx.with(|c| {
            c.i18n
                .t(
                    "hs.logsDirMissing",
                    "未找到炉石日志目录（Logs）。请先启动一次炉石传说。",
                )
                .to_string()
        });
        // 非阻塞：blocking_show 会把命令线程钉住
        app.dialog().message(msg).show(|_| {});
        return reply::open_dir_result(false, None);
    }
    let opened = app.opener().open_path(&dir, None::<&str>);
    match opened {
        Ok(()) => reply::open_dir_result(true, None),
        Err(e) => {
            tracing::warn!("[shell] 打开日志目录失败：{e}");
            reply::open_dir_result(false, Some("unavailable"))
        }
    }
}

/// 通道 `open-backups-dir`：确保并打开固定的 `userData/backups`。
///
/// 建目录或打开失败都与 Electron 统一返回 `{ ok:false, error:"unavailable" }`。
#[tauri::command]
pub async fn open_backups_dir(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "open-backups-dir") {
        return Ok(denied);
    }
    crate::ipc::blocking(app, |app| {
        let dir = hm_data::fs::backup::backups_dir(&app.state::<AppContext>().paths().user_data);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!("[shell] 创建备份目录失败：{e}");
            return reply::open_dir_result(false, Some("unavailable"));
        }
        match app
            .opener()
            .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        {
            Ok(()) => reply::open_dir_result(true, None),
            Err(e) => {
                tracing::warn!("[shell] 打开备份目录失败：{e}");
                reply::open_dir_result(false, Some("unavailable"))
            }
        }
    })
    .await
}

/// 通道 `recheck-log-config`：引导第 2 步「我已重启」、状态页「重试」「复制配置」。
///
/// 炉石退出时会重写 `log.config`，所以「改过 → 提示重启」的结论在玩家真重启后必须重算，
/// 不能只靠启动那一次。F2-01 起「需要重启」只按炉石进程创建时间与写入时间判定：这里先**当场
/// 探一次进程**（玩家刚重启，别等下一拍 2 s），再重跑自检；文件已合规不再等于「已生效」。
/// 返回形状是 `ipcOk()` 加 `changed`（= 仍需重启），另带 `path` / `config`（写入失败时
/// 「复制配置」给玩家手动粘贴用）。
#[tauri::command]
pub async fn recheck_log_config(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        recheck_log_config_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn recheck_log_config_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> Value {
    guard!(window, "recheck-log-config");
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
        crate::log_config::apply_hs_log_config(c, log_config, now);
        (c.log_config_changed, c.log_config_error.clone())
    });
    crate::app::broadcast(&app);
    let path =
        crate::log_config::local_app_data().map(|local| crate::log_config::log_config_path(&local));
    json!({
        "ok": true,
        "error": error,
        "changed": changed,
        "path": path,
        "config": crate::log_config::required_log_config_text(),
    })
}

/// 通道 `pick-hs-install-dir`：设置页安装目录行的「浏览…」（F2-05）。
///
/// 弹目录选择（起点 = 当前自定义路径或已解析的安装目录），按
/// [`crate::hs_path::resolve_custom_hs_path`] 校验：选中 `Hearthstone.exe` 或上一级目录会自动纠正；
/// 不合格回 `{ok:false, error:<原因码>, path}` 让设置页就地说明原因，**不写设置**；
/// 合格则写 `hsPath`、立即重解析安装目录并广播，回 `{ok:true, path}`。取消回 `error:"cancel"`。
#[tauri::command]
pub async fn pick_hs_install_dir(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "pick-hs-install-dir") {
        return Ok(denied);
    }
    let start = {
        let ctx = app.state::<AppContext>();
        ctx.with(|c| {
            let custom = c.settings.text("hsPath").trim().to_string();
            let dir = if custom.is_empty() {
                c.hs_install_dir.clone()
            } else {
                custom
            };
            (!dir.is_empty()).then(|| std::path::PathBuf::from(dir))
        })
    };
    let picked = crate::ipc::data::pick_folder_from(&app, start.as_deref()).await;
    let Some(picked) = picked else {
        return Ok(json!({ "ok": false, "error": "cancel" }));
    };
    let raw = picked.to_string_lossy().into_owned();
    crate::ipc::blocking(app, move |app| apply_picked_hs_dir(&app, &raw)).await
}

/// 「浏览…」选中之后：校验 → 写设置 → 重解析 → 广播（阻塞线程池里跑）。
fn apply_picked_hs_dir(app: &AppHandle, raw: &str) -> Value {
    let exists = |p: &str| std::path::Path::new(p).exists();
    let dir = match crate::hs_path::resolve_custom_hs_path(raw, &exists) {
        Ok(Some(dir)) => dir,
        Ok(None) => return json!({ "ok": false, "error": "cancel" }),
        Err(reject) => return json!({ "ok": false, "error": reject.code(), "path": raw }),
    };
    let ctx = app.state::<AppContext>();
    {
        // AR-01：设置写入依赖串行（与 set-setting 同一把闸）
        let _serial = ctx.settings_serial();
        let mut patch = serde_json::Map::new();
        patch.insert("hsPath".to_string(), Value::from(dir.clone()));
        let clean = crate::settings::sanitize_settings_patch(&Value::Object(patch));
        if clean.is_empty() {
            return json!({ "ok": false, "error": "shape", "path": raw });
        }
        if let Err(e) = ctx.write_settings(&clean) {
            tracing::warn!("[settings] 写入安装目录失败：{e}");
            return reply::write();
        }
    }
    crate::app::refresh_hs_install_dir(app);
    crate::app::broadcast(app);
    json!({ "ok": true, "error": null, "path": dir })
}

/// 构建期注入的提交号（build.rs `emit_build_info`；拿不到 git 时为 `unknown`）。
pub const BUILD_COMMIT: &str = env!("HM_BUILD_COMMIT");
/// 构建期注入的构建日期（UTC，YYYY-MM-DD）。
pub const BUILD_DATE: &str = env!("HM_BUILD_DATE");

/// 「关于」页要的一包信息（F2-14）：版本 / 构建 / 两个目录 / 发布源。纯函数，便于单测。
#[must_use]
pub fn about_info(paths: &crate::context::AppPaths, update_repo: &str) -> Value {
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "commit": BUILD_COMMIT,
        "buildDate": BUILD_DATE,
        "dataDir": paths.user_data.to_string_lossy(),
        "logsDir": paths.logs.to_string_lossy(),
        // IR-G3-04：LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 所在目录（见 app_dir_of 的
        // `licenses` 分支同一注释），关于页据此给出「许可证与第三方声明」的打开入口
        "licensesDir": paths
            .locales
            .parent()
            .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
        // 只在形状合法（owner/repo）时给出；未配置 = 空串，前端据此不出「检查更新」（D3）
        "updateRepo": if crate::update::update_source_configured(update_repo) { update_repo } else { "" },
    })
}

/// 通道 `get-about-info`：侧栏版本号 →「关于」（F2-14）。只读，不发网。
#[tauri::command]
pub async fn get_about_info(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "get-about-info") {
        return Ok(denied);
    }
    let ctx = app.state::<AppContext>();
    Ok(about_info(ctx.paths(), ctx.update_repo()))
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
) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "open-app-dir") {
        return Ok(denied);
    }
    crate::ipc::blocking(app, move |app| {
        let Some(dir) = app_dir_of(app.state::<AppContext>().paths(), kind.as_ref()) else {
            return reply::invalid();
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!("[shell] 创建目录失败：{e}");
            return reply::open_dir_result(false, Some("unavailable"));
        }
        match app
            .opener()
            .open_path(dir.to_string_lossy().into_owned(), None::<&str>)
        {
            Ok(()) => reply::open_dir_result(true, None),
            Err(e) => {
                tracing::warn!("[shell] 打开目录失败：{e}");
                reply::open_dir_result(false, Some("unavailable"))
            }
        }
    })
    .await
}

/// 通道 `get-http-overlay-url`：OBS 浏览器源完整地址（含随机 token）。
///
/// 有意**不进 state 广播**（token 会流向悬浮层窗口与状态截图），只在主窗按需获取。
/// 未启用 / 启动失败 / 尚未监听时返回 `null`。**返回裸 `string | null`，不是信封对象。**
#[tauri::command]
pub async fn get_http_overlay_url(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| get_http_overlay_url_blocking(app, window)).await
}

fn get_http_overlay_url_blocking(app: AppHandle, window: Window) -> Value {
    guard!(window, "get-http-overlay-url");
    crate::integrations::host::overlay_url(&app).map_or(Value::Null, Value::from)
}

/// 通道 `rotate-http-overlay-token`：`{ ok:true, url, error:null }` / `unavailable` / `write`。
#[tauri::command]
pub async fn rotate_http_overlay_token(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        rotate_http_overlay_token_blocking(app, window)
    })
    .await
}

fn rotate_http_overlay_token_blocking(app: AppHandle, window: Window) -> Value {
    guard!(window, "rotate-http-overlay-token");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let ctx = app.state::<AppContext>();
    let _serial = ctx.settings_serial();
    match crate::integrations::host::rotate_overlay_token(&app) {
        Ok(url) => {
            crate::app::broadcast(&app);
            json!({ "ok": true, "url": url, "error": null })
        }
        Err(code) => reply::err(code),
    }
}

/* ───────────────────────── 皮肤文件面（§7.1-3 / §7.4） ───────────────────────── */

/// 通道 `skin-pick-image`：选底图。
///
/// 底图**一律复制**到 `userData/skins/current/` 再回 `file://`：设置里永远不存用户原路径。
#[tauri::command]
pub async fn skin_pick_image(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "skin-pick-image") {
        return Ok(denied);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Image", &["png", "jpg", "jpeg", "webp"])
        .pick_file(move |p| {
            let _ = tx.send(p);
        });
    let Some(picked) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(reply::canceled());
    };
    // AR-01：复制底图（≤8 MB）+ 写设置 + 回收旧图都在阻塞线程池里，且与其它设置命令串行
    crate::ipc::blocking(app, move |app| skin_install_image(&app, &picked)).await
}

/// `skin-pick-image` 选完图之后的落盘段。
fn skin_install_image(app: &AppHandle, picked: &std::path::Path) -> Value {
    let ctx = app.state::<AppContext>();
    let _serial = ctx.settings_serial();
    let Some(ext) = skin_image_ext(picked) else {
        return reply::err("badExt");
    };
    let size = std::fs::metadata(picked).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return reply::err("empty");
    }
    if size > SKIN_IMAGE_MAX_BYTES {
        return reply::err("tooBig");
    }
    let current_dir = crate::paths::skins_dir(&ctx.paths().user_data).join("current");
    if std::fs::create_dir_all(&current_dir).is_err() {
        return reply::write();
    }
    // 底图**一律复制**进 userData：设置里永远不存用户原路径
    let dest = current_dir.join(format!("bg-{:x}.{ext}", crate::logging::now_ms()));
    let Ok(bytes) = std::fs::read(picked) else {
        return reply::write();
    };
    if hm_data::fs::write_file_atomic(&dest, &bytes, hm_data::fs::AtomicWriteOptions::fast())
        .is_err()
    {
        return reply::write();
    }
    // C3-15：唯一的 file_url 实现（Windows 盘符带第三个斜杠：file:///C:/…）
    let url = crate::skin_presets::file_url(&dest);
    let mut patch = serde_json::Map::new();
    patch.insert("skinBgImage".to_string(), Value::from(url.clone()));
    patch.insert("skinBgMode".to_string(), Value::from("image"));
    if ctx.write_settings(&patch).is_err() {
        // 设置没写成就把新文件收回去，免得目录里留一张没人引用的图
        let _ = std::fs::remove_file(&dest);
        return reply::write();
    }
    cleanup_skins_except(&current_dir, Some(&dest));
    crate::app::broadcast(app);
    // 成功返回 { ok:true, url }（**没有 error 字段**，与 TS 同）
    json!({ "ok": true, "url": url })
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
        let _ = std::fs::remove_file(&path);
    }
}

/// 通道 `skin-remove-image`：移除底图并回收文件。成功返回 `{ ok:true, error:null }`。
#[tauri::command]
pub async fn skin_remove_image(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_remove_image_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn skin_remove_image_blocking(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    // IR-D-17：先认领 invoke 到达序（被 guard 拒掉的也认领，免得号一直挂在待认领表里）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SKIN_REMOVE_IMAGE_COMMAND,
        window.label(),
        None,
    ));
    guard!(window, "skin-remove-image");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let mut patch = serde_json::Map::new();
    patch.insert("skinBgImage".to_string(), Value::from(""));
    patch.insert("skinBgMode".to_string(), Value::from("color"));
    if ctx.write_settings_ordered(&mut patch, seq, false).is_err() {
        return reply::write();
    }
    // 底图键已被更晚到达的写覆盖（例如随后又选了一张图）：那张图的文件归那次写，不能回收
    if patch.contains_key("skinBgImage") {
        cleanup_skins_except(
            &crate::paths::skins_dir(&ctx.paths().user_data).join("current"),
            None,
        );
    }
    crate::app::broadcast(&app);
    reply::ok_flag(true)
}

/// 通道 `skin-export`：把皮肤 JSON 存成文件。
#[tauri::command]
pub async fn skin_export(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "skin-export") {
        return Ok(denied);
    }
    let Some(parsed) = validate::parse_skin_export_payload(payload.as_ref()) else {
        return Ok(reply::invalid());
    };
    let name = parsed["name"].as_str().unwrap_or("");
    let default_name = if name.is_empty() {
        "hearthmate-skin.json".to_string()
    } else {
        format!("{name}.json")
    };
    let Some(path) = super::data::pick_save_file(&app, &default_name, "JSON", &["json"]).await
    else {
        return Ok(reply::canceled());
    };
    let body = parsed["json"].as_str().unwrap_or("{}").to_string();
    crate::ipc::blocking(app, move |_app| {
        match hm_data::fs::write_file_atomic(
            &path,
            body.as_bytes(),
            hm_data::fs::AtomicWriteOptions::fast(),
        )
        .map_err(hm_data::fs::FsError::into_io)
        {
            Ok(()) => reply::saved_path(&path.to_string_lossy()),
            Err(e) => {
                tracing::warn!("[skin] 导出失败：{e}");
                reply::err(&reply::caught_error(&e, "write"))
            }
        }
    })
    .await
}

/// 皮肤 JSON 体积上限，与 `shared/skin.ts` 的 `MAX_SKIN_JSON_BYTES` 同值。
const SKIN_JSON_MAX_BYTES: u64 = 64 * 1024;

/// TS `isSkinImportName`：`*.hmskin.json` / `*.json`（大小写不敏感）。
fn is_skin_import_name(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".json"))
}

/// 通道 `skin-import`：读一个皮肤 JSON 文件。
#[tauri::command]
pub async fn skin_import(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "skin-import") {
        return Ok(denied);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("JSON", &["json"])
        .pick_file(move |p| {
            let _ = tx.send(p);
        });
    let Some(path) = rx.await.ok().flatten().and_then(|p| p.into_path().ok()) else {
        return Ok(reply::canceled());
    };
    crate::ipc::blocking(app, move |_app| skin_read_import(&path)).await
}

/// `skin-import` 选完文件之后的读盘段。
fn skin_read_import(path: &std::path::Path) -> Value {
    // 扩展名闸（TS `isSkinImportName`）：对话框的 filter 只是默认项，用户照样能手打文件名
    if !is_skin_import_name(path) {
        return reply::bad_data();
    }
    // 体积闸在**读之前**（TS 侧是 `fs.statSync(src).size > 64 * 1024`）：用户在对话框里
    // 挑一个几百 MB 的 .json，先整读进内存再拒绝属于自伤
    if std::fs::metadata(path).is_ok_and(|m| m.len() > SKIN_JSON_MAX_BYTES) {
        return reply::bad_data();
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return reply::err(&reply::caught_error(&e, "error")),
    };
    // 形状仍要验：metadata 读不到时不拦，这里兜住（UTF-8 字节数与 len 同口径）
    if text.len() as u64 > SKIN_JSON_MAX_BYTES {
        return reply::bad_data();
    }
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return reply::bad_data();
    };
    if !parsed.is_object() {
        return reply::bad_data();
    }
    // 语义校验（schemaVersion / 颜色白名单 / 对比度兜底）在渲染层的 `validateSkin` 做，
    // 导入按钮拿到 json 之后立刻 `validateAdvanced(true)`；TS 主进程这条路径同样只验形状。
    json!({ "ok": true, "error": null, "json": text })
}

fn preset_reply<T: serde::Serialize>(value: &T) -> Value {
    let mut out = serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    out.insert("ok".to_string(), Value::Bool(true));
    Value::Object(out)
}

/// 选中预设的设置写入：按 `skin-preset-select` 认领到的 invoke 到达序（IR-D-17）。
fn select_preset_settings(
    ctx: &State<'_, AppContext>,
    id: &str,
    selection: &crate::skin_presets::UserSkinSelection,
    seq: u64,
) -> Result<(), ()> {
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
    // `Ok(false)`：这些键都已被更晚到达的写覆盖——用户最后一次点击为准，不算失败
    ctx.write_settings_ordered(&mut patch, seq, false)
        .map(|_| ())
        .map_err(|_| ())
}

#[tauri::command]
pub async fn skin_preset_list(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_list_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn skin_preset_list_blocking(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "skin-preset-list");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let (preset, json, image) = ctx.with(|c| {
        (
            c.settings.text("skinPreset").to_string(),
            c.settings.text("skinAdvancedJson").to_string(),
            c.settings.text("skinBgImage").to_string(),
        )
    });
    match crate::skin_presets::ensure_index(
        &ctx.paths().user_data,
        &preset,
        &json,
        &image,
        crate::logging::now_ms(),
    ) {
        Ok(index) => preset_reply(&index),
        Err(e) => skin_error_reply("读取预设", &e),
    }
}

/// `skin-preset-*` 的统一出口（TD-12）：任何 [`crate::skin_presets::SkinPresetError`]
/// 都回错误码 `write`（前端依赖），原因只进日志。
fn skin_error_reply(action: &str, e: &crate::skin_presets::SkinPresetError) -> Value {
    tracing::warn!("[skin] {action}失败：{e}");
    reply::write()
}

#[tauri::command]
pub async fn skin_preset_save(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_save_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn skin_preset_save_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "skin-preset-save");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(parsed) = validate::parse_user_skin_save_payload(payload.as_ref()) else {
        return reply::invalid();
    };
    let id = parsed.get("id").and_then(Value::as_str);
    let name = parsed["name"].as_str().unwrap_or("");
    let body = parsed["json"].as_str().unwrap_or("{}");
    let image = parsed["image"].as_str().unwrap_or("");
    match crate::skin_presets::save(
        &ctx.paths().user_data,
        id,
        name,
        body,
        image,
        crate::logging::now_ms(),
    ) {
        Ok(selection) => preset_reply(&selection),
        Err(e) => skin_error_reply("保存预设", &e),
    }
}

#[tauri::command]
pub async fn skin_preset_rename(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        skin_preset_rename_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn skin_preset_rename_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "skin-preset-rename");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(parsed) = validate::parse_user_skin_rename_payload(payload.as_ref()) else {
        return reply::invalid();
    };
    match crate::skin_presets::rename(
        &ctx.paths().user_data,
        parsed["id"].as_str().unwrap_or(""),
        parsed["name"].as_str().unwrap_or(""),
        crate::logging::now_ms(),
    ) {
        Ok(preset) => json!({ "ok": true, "preset": preset }),
        Err(e) => skin_error_reply("重命名预设", &e),
    }
}

#[tauri::command]
pub async fn skin_preset_select(
    app: AppHandle,
    window: Window,
    id: Option<Value>,
) -> Result<Value, ()> {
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
) -> Value {
    // IR-D-17：先认领 invoke 到达序（被 guard 拒掉的也认领）
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SKIN_PRESET_SELECT_COMMAND,
        window.label(),
        id.as_ref(),
    ));
    guard!(window, "skin-preset-select");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(id) = validate::parse_user_skin_id(id.as_ref()) else {
        return reply::invalid();
    };
    match crate::skin_presets::read(&ctx.paths().user_data, &id) {
        Ok(selection) => {
            if select_preset_settings(&ctx, &id, &selection, seq).is_err() {
                return reply::write();
            }
            crate::app::broadcast(&app);
            preset_reply(&selection)
        }
        Err(e) => skin_error_reply("选择预设", &e),
    }
}

#[tauri::command]
pub async fn skin_preset_delete(
    app: AppHandle,
    window: Window,
    id: Option<Value>,
) -> Result<Value, ()> {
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
) -> Value {
    // IR-D-17：先认领 invoke 到达序（被 guard 拒掉的也认领）；复位与回滚两次写都用这个号
    let seq = ctx.settings_order().claim(&settings_invoke_fingerprint(
        SKIN_PRESET_DELETE_COMMAND,
        window.label(),
        id.as_ref(),
    ));
    guard!(window, "skin-preset-delete");
    // AR-01：依赖串行（见 `AppContext::settings_serial`）
    let _serial = ctx.settings_serial();
    let Some(id) = validate::parse_user_skin_id(id.as_ref()) else {
        return reply::invalid();
    };
    let selected = ctx.with(|c| c.settings.text("skinPreset") == format!("custom:{id}"));
    let previous = selected.then(|| {
        ctx.with(|c| {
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
        if ctx.write_settings_ordered(&mut patch, seq, false).is_err() {
            return reply::write();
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
            if ctx.write_settings_ordered(&mut patch, seq, false).is_err() {
                tracing::warn!("[skin] 删除失败后的设置回滚也失败");
            }
        }
        return skin_error_reply("删除预设", &e);
    }
    crate::app::broadcast(&app);
    reply::ok_flag(true)
}

#[cfg(test)]
mod tests {
    use super::is_skin_import_name;

    /// C3-15：`file://` 只有一份实现（`skin_presets::file_url`，带 Windows 盘符的第三个斜杠）。
    /// 旧的 shell.rs 私有副本少那个斜杠，写出 `file://C:/…`，读设置时被当 UNC 丢掉。
    #[test]
    fn skin_image_urls_come_from_the_single_file_url() {
        let src = include_str!("shell.rs");
        // needle 里是真换行：只匹配行首的函数定义，不会匹配到本断言自己的字面量
        assert!(
            !src.contains("\nfn file_url("),
            "shell.rs 不得再有私有 file_url"
        );
        assert!(src.contains("crate::skin_presets::file_url(&dest)"));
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
        assert_eq!(
            info["version"],
            serde_json::json!(env!("CARGO_PKG_VERSION"))
        );
        assert!(!info["commit"].as_str().unwrap_or("").is_empty());
        let date = info["buildDate"].as_str().unwrap_or("");
        assert_eq!(date.len(), 10, "构建日期应是 YYYY-MM-DD：{date}");
        assert_eq!(info["dataDir"], serde_json::json!("/tmp/hm-data"));
        assert!(info["logsDir"]
            .as_str()
            .unwrap_or("")
            .starts_with("/tmp/hm-data"));
        assert_eq!(info["licensesDir"], serde_json::json!("/tmp"));
        assert_eq!(info["updateRepo"], serde_json::json!(""));
        assert_eq!(
            super::about_info(&paths, "owner/repo")["updateRepo"],
            serde_json::json!("owner/repo")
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
        assert_eq!(out, serde_json::json!({ "ok": false, "error": "write" }));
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
}
