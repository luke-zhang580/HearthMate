//! 壳与设置命令的回包：整份状态快照、关于、日志配置重查、选择炉石安装目录、轮换 HTTP 悬浮层令牌。

use super::*;

/* ═══════════════ 壳 / 设置 / 皮肤 / 桥命令的回包 ═══════════════
 * 通用结果使用 IpcResult / IpcApplied / IpcOpenResult / IpcSavedPath；其余成功形状在此定义。
 * 字段顺序、显式 null 与缺省字段由各类型及序列化测试约束。失败信封通过 IpcReply::Failed 返回。
 */

/// `get-state` 的回包：一帧完整的 [`crate::types::AppState`]（含 `i18n` 字典）。
///
/// 宿主不在命令里把快照「反序列化成 `AppState` 再写出」：快照与广播走同一条串行路径，由热帧
/// JSON 与各分片预先序列化好的值拼成，键序是 `seq`、热帧键（`AppState` 声明序）、分片键
/// （`STATE_SHARD_KEYS` 序）、`i18n`——与结构体声明序不同，整帧往返一次还要多付一遍反序列化。所以这里
/// 原样携带那棵 JSON 树（`transparent`：线上字节就是它本身）。形状仍以 `AppState` 为准：hm-app 的
/// `get_state_snapshot_is_wire_transparent_and_app_state_shaped` 用例锁住「顶层键集与 `AppState` 相同」。
///
/// 读侧（WASM 前端）直接按 `IpcReply<AppState>` 反序列化（键序无关；本类型接受任意对象，读不出失败信封）。
/// 渲染层按 `AppState` 解码完整状态。
///
/// 例外是声明了 [`STATE_STREAM_AUDIENCE_MAIN`] 的 `get-state`：回的是子集，只有
/// [`MAIN_PROJECTION_KEYS`] 与 `i18n`，按主窗投影读（hm-ui 的 `MainState`），不能按 `AppState` 读。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppStateSnapshot(pub serde_json::Map<String, serde_json::Value>);

ipc_contract! {
    /// `get-about-info` 的回包：版本 / 构建 / 两个目录 / 许可证目录 / 发布源。全是字符串、恒写出；
    /// 越权时是 `forbidden` 信封（[`IpcReply::Failed`]）。
    pub struct AboutInfo {
        pub version: String,
        /// 构建期注入的提交号；拿不到 git 时为 `unknown`
        pub commit: String,
        /// 构建日期（UTC，`YYYY-MM-DD`）
        pub build_date: String,
        pub data_dir: String,
        pub logs_dir: String,
        /// LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 所在目录；解析不出时为空串
        pub licenses_dir: String,
        /// 形状合法（`owner/repo`）的发布源；未配置为空串
        pub update_repo: String,
    }
}

ipc_contract! {
    /// `recheck-log-config` 成功：当场探一次炉石进程、重跑 log.config 自检后的结论。字段序为
    /// `ok`、`error`、`changed`、`path`、`config`。失败只有越权信封（[`IpcReply::Failed`]）。
    pub struct RecheckLogConfigReply {
        /// 恒 `true`
        pub ok: bool,
        /// log.config 写入失败的原因；没有时 `null`（恒写出）
        pub error: Option<String>,
        /// 炉石仍需重启（进程创建早于写入）
        pub changed: bool,
        /// log.config 的路径；取不到 `%LOCALAPPDATA%` 时 `null`（恒写出）
        pub path: Option<String>,
        /// 所需的最小配置全文（写入失败时「复制配置」给玩家手动粘贴）
        pub config: String,
    }
}

ipc_contract! {
    /// `pick-hs-install-dir` 的回包，成败同一个形状：成功 `{ ok: true, error: null, path: <目录> }`；
    /// 取消 `{ ok: false, error: "cancel" }`；不合格 `{ ok: false, error: <原因码>, path: <选中的原始路径> }`
    /// （`shape` / `missing` / `notHs`）；写设置失败 `write`、越权 `forbidden`（都不带 `path`）。
    pub struct PickHsInstallDirReply {
        pub ok: bool,
        /// 失败原因码；成功时 `null`（恒写出）
        pub error: Option<String>,
        /// 成功时是写进设置的目录；不合格时是选中的原始路径；其余缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
    }
}

impl PickHsInstallDirReply {
    /// `{ ok: true, error: null, path }`
    #[must_use]
    pub fn picked(path: String) -> Self {
        Self {
            ok: true,
            error: None,
            path: Some(path),
        }
    }

    /// `{ ok: false, error: <code> }`，不合格时再带 `path`
    #[must_use]
    pub fn failed(code: IpcErrorCode, path: Option<String>) -> Self {
        Self {
            ok: false,
            error: Some(code.into()),
            path,
        }
    }
}

impl From<IpcResult> for PickHsInstallDirReply {
    /// `{ ok, error }` 信封原样搬过来（`path` 缺省，线上字节相同）。
    fn from(result: IpcResult) -> Self {
        Self {
            ok: result.ok,
            error: result.error,
            path: None,
        }
    }
}

ipc_contract! {
    /// `rotate-http-overlay-token` 成功：`{ ok: true, url, error: null }`——`url` 恒写出，HTTP 覆盖页还没在
    /// 监听时是 `null`。失败（`unavailable` / `write` / `forbidden`）走 [`IpcReply::Failed`]（不带 `url`）。
    ///
    /// 读侧注意：本类型除 `ok` 外全是 `Option`，`IpcReply<Self>` 读失败信封时会先按 `Data` 读成
    /// `{ ok: false, url: None, error: Some(code) }`（不是 `Failed`）——按 `ok` 判定，结论相同。
    pub struct RotateHttpOverlayTokenReply {
        /// 恒 `true`
        pub ok: bool,
        /// 换 token 之后的完整地址；服务尚未监听时 `null`（恒写出）
        pub url: Option<String>,
        /// 恒 `null`（恒写出）
        pub error: Option<String>,
    }
}

impl RotateHttpOverlayTokenReply {
    /// `{ ok: true, url, error: null }`
    #[must_use]
    pub fn rotated(url: Option<String>) -> Self {
        Self {
            ok: true,
            url,
            error: None,
        }
    }
}
