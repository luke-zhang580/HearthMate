//! 密钥存储（`archive/electron-ts:src/main/mainIntegrations.ts` 的 safeStorage 编解码段 → `keyring`）。
//!
//! WP-2C 分层归 L1 存储：W2 / P2-3（切法 B8）从 `src/integrations/secrets.rs` 整文件 `git mv` 到顶层，
//! 老路径 `crate::integrations::secrets::…` 经 `integrations/mod.rs` 的 `pub use` 垫片照常解析，
//! 调用方里 `integrations/{host,twitch_auth}.rs` 已由 W3 / P3-4 改到 `crate::secrets`，`settings.rs` 归 W3 / P3-1；
//! 两边合入后删垫片。
//! W3 / P3-4 切掉了本模块对 `integrations` 的两条出边：错误类型 [`IntegrationError`] 提到 L0 叶子
//! [`crate::integration_error`]；覆盖页 token 的四个函数里，纯判据（`TOKEN_HEX_LEN`、
//! [`token_is_well_formed`]、[`http_overlay_token_needs_persist`]）下沉到 [`hm_domain::text`]，
//! 要随机数的 [`new_token`] / [`normalize_or_new_token`] 搬进本模块（`http_overlay` 留 `pub use`）。
//! 此后本模块只向下引用 L0（`integration_error`、`supervise`）与外部 crate。
//!
//! 需要长期保存的四个密钥：
//!
//! | 键 | TS 出处 | 内容 |
//! | --- | --- | --- |
//! | [`KEY_TWITCH_OAUTH`] | `settings.json` 的 `twitchOauth`（`safeStorage:v1:` 前缀） | Twitch 聊天令牌 |
//! | [`KEY_TWITCH_REFRESH`] | —（Rust 版新增，外部审阅 U6） | Device Code 授权拿到的 refresh token 与到期时刻（JSON；读写方 [`crate::integrations::twitch_auth`]，U6） |
//! | [`KEY_OBS_PASSWORD`] | `settings.json` 的 `obsPassword`（同上） | obs-websocket 密码 |
//! | [`KEY_HTTP_OVERLAY_TOKEN`] | 独立文件 `http-overlay.token` | 覆盖页访问 token |
//!
//! # 后端选择
//!
//! | 平台 | 后端 | 说明 |
//! | --- | --- | --- |
//! | Windows | `keyring` → **凭据管理器**（Credential Manager） | 目标平台，与 Electron 的 DPAPI 同一信任边界 |
//! | 其它（Linux 开发机） | [`FileStore`]：用户数据目录下 `secrets.json`，`0600` | **明文**，只为让开发机能跑通；见下 |
//!
//! Linux 上**刻意不接** `keyring` 的 secret-service：本项目的目标平台只有 Windows
//! （规格 §0），而 secret-service 需要 DBus + 已解锁的钥匙环，无头开发机上必然失败并
//! 拖进十余个只在 Linux 有意义的依赖（`zbus-secret-service` / `num-bigint` / `aes` …）。
//! 因此非 Windows 一律走文件回落，并在打开时打一条 `warn!` 明示「明文落盘」。
//! 需要在 Linux 上真正加密时，打开 `keyring` 的 `sync-secret-service` 特性并把
//! [`open_default`] 的分支改掉即可——接口不用动。
//!
//! # 与 Electron 版的兼容性（重要）
//!
//! TS 版把密钥写在 `settings.json` 里，形如 `safeStorage:v1:<base64>`，密文由 Electron 的
//! `safeStorage.encryptString` 产生（Windows 上是 DPAPI + Chromium 自己的封装头）。
//! **Rust 侧解不开这些密文**：Electron 的封装格式不是公开契约，也没有对应的 Rust 实现。
//!
//! 因此迁移口径是：
//!
//! 1. 读设置时若值以 [`ENCRYPTED_SECRET_PREFIX`] 开头（[`is_encrypted_secret`]），
//!    **视为缺失**——不报错、不把密文当明文用；
//! 2. `twitchOauth` / `obsPassword` 缺失即对应集成不启动，设置页提示用户重新填一次；
//! 3. `httpOverlayToken` 缺失时重新生成，并置 `hs.httpOverlayTokenReset`（M-28 既有口径，
//!    状态页提示「旧的 OBS 浏览器源地址已失效，请重新复制」）——TS 版在跨机器恢复
//!    safeStorage 密文时走的就是这条路径，用户对它的表现已经熟悉。
//!
//! 这条口径由 [`decode_settings_secret`] 单点实现，设置加载（`settings.rs`）直接调用。

use std::{collections::BTreeMap, path::PathBuf};

use hm_domain::text::{http_overlay_token_needs_persist, token_is_well_formed};

use crate::integration_error::IntegrationError;

/// Twitch 聊天令牌。
pub const KEY_TWITCH_OAUTH: &str = "twitchOauth";
/// Twitch Device Code 授权的续期记录（refresh token + 到期时刻 + 对应访问令牌的指纹，JSON）。
///
/// 只由 Device Code 授权模块（`integrations::twitch_auth`，待建）读写；不进 settings.json（不是设置键），卸载钩子照样删（`twitchRefresh.HearthMate`）。
pub const KEY_TWITCH_REFRESH: &str = "twitchRefresh";
/// obs-websocket 密码。
pub const KEY_OBS_PASSWORD: &str = "obsPassword";
/// OBS 浏览器源访问 token。
pub const KEY_HTTP_OVERLAY_TOKEN: &str = "httpOverlayToken";

/// 所有登记在册的密钥键（用于诊断导出时的「有 / 无」列举，绝不导出值）。
pub const ALL_SECRET_KEYS: &[&str] = &[
    KEY_TWITCH_OAUTH,
    KEY_TWITCH_REFRESH,
    KEY_OBS_PASSWORD,
    KEY_HTTP_OVERLAY_TOKEN,
];

/// 凭据管理器里的服务名。Windows 凭据的 Target Name 是 **`<键名>.<服务名>`**（keyring 3 windows-native：
/// `format!("{user}.{service}")`，user = 键名），即 `twitchOauth.HearthMate` 这种**后缀**形态
/// （IR2-J-17：旧注释写成「前缀」/`HearthMate.<key>`，照它写的清理脚本删不到）。NSIS 卸载钩子与
/// `installerHardening.test.ts` 按这个形态核对。
pub const KEYRING_SERVICE: &str = "HearthMate";

/// Electron `safeStorage` 密文的前缀（`archive/electron-ts:src/main/settings.ts:17`）。
pub const ENCRYPTED_SECRET_PREFIX: &str = "safeStorage:v1:";

/// Electron 版覆盖页 token 的独立文件（`userData/http-overlay.token`，CR-38 迁移源）。
pub const LEGACY_OVERLAY_TOKEN_FILE: &str = "http-overlay.token";

/// 文件回落后端的文件名。
pub const SECRETS_FILE_NAME: &str = "secrets.json";

/// 值是否为 Electron safeStorage 密文（Rust 侧解不开）。
#[must_use]
pub fn is_encrypted_secret(value: &str) -> bool {
    value.starts_with(ENCRYPTED_SECRET_PREFIX)
}

/// 从 `settings.json` 里读出的密钥值 → 可用的明文。
///
/// Electron 密文（`safeStorage:v1:…`）一律返回 `None`（视为缺失，见模块头），
/// 旧明文与 Rust 版自己写的明文原样返回；空串也算缺失。
#[must_use]
pub fn decode_settings_secret(raw: &str) -> Option<&str> {
    if raw.is_empty() || is_encrypted_secret(raw) {
        return None;
    }
    Some(raw)
}

/// 密钥后端。
///
/// 三个方法都不 panic：后端不可用时返回 [`IntegrationError::Secret`]，
/// 调用方按「密钥缺失」降级（对应集成不启动）。
pub trait SecretStore: std::fmt::Debug + Send + Sync {
    /// 读一个密钥；不存在返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 后端读失败（钥匙环锁定、文件损坏等）。
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError>;

    /// 写一个密钥（覆盖）。
    ///
    /// # Errors
    ///
    /// 后端写失败。
    fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError>;

    /// 删一个密钥；不存在视为成功。
    ///
    /// # Errors
    ///
    /// 后端删除失败。
    fn delete(&self, key: &str) -> Result<(), IntegrationError>;

    /// 后端名字（诊断用）。
    fn backend(&self) -> &'static str;
}

fn secret_err(op: &'static str, detail: impl std::fmt::Display) -> IntegrationError {
    IntegrationError::Secret {
        op,
        detail: detail.to_string(),
    }
}

/* ═════════════════════════════ Windows 凭据管理器 ═════════════════════════════ */

#[cfg(windows)]
mod keyring_store {
    //! `keyring` 后端。Windows 上落在凭据管理器（Generic Credential，
    //! Target Name = `<key>.HearthMate`，见 [`super::KEYRING_SERVICE`]）。
    //!
    //! 这是 `keyring::Entry` 的**唯一**构造点（E1-10 / IR2-J-17）：设置那一侧的
    //! `crate::settings::KeyringSecretStore` 也委托到这里。

    use super::{secret_err, IntegrationError, SecretStore, KEYRING_SERVICE};

    /// Windows 凭据管理器后端。
    #[derive(Debug, Default)]
    pub struct KeyringStore;

    impl KeyringStore {
        fn entry(key: &str) -> Result<keyring::Entry, IntegrationError> {
            keyring::Entry::new(KEYRING_SERVICE, key).map_err(|e| secret_err("open", e))
        }
    }

    impl SecretStore for KeyringStore {
        fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
            match Self::entry(key)?.get_password() {
                Ok(v) => Ok(Some(v)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(secret_err("get", e)),
            }
        }

        fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
            Self::entry(key)?
                .set_password(value)
                .map_err(|e| secret_err("set", e))
        }

        fn delete(&self, key: &str) -> Result<(), IntegrationError> {
            match Self::entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(secret_err("delete", e)),
            }
        }

        fn backend(&self) -> &'static str {
            "windows-credential-manager"
        }
    }
}

#[cfg(windows)]
pub use keyring_store::KeyringStore;

/* ═══════════════════════════════ 文件回落后端 ═══════════════════════════════ */

/// 明文文件后端：用户数据目录下 [`SECRETS_FILE_NAME`]，Unix 上权限 `0600`。
///
/// **只用于非 Windows 的开发机**。每次读写都重新过一遍文件，没有内存缓存——
/// 密钥的读写频率是「设置变更时一次」，不值得为它引入缓存一致性问题。
///
/// 这是 secrets.json 的**唯一**文件实现（E1-10）：设置那一侧的
/// [`crate::settings::FileSecretStore`] 也委托到这里。读改写全程持进程内互斥
/// （[`FILE_STORE_LOCK`]），两个门面并发写各自的键不会互相覆盖；临时文件一创建就是 `0600`
/// （`OpenOptionsExt::mode`），不存在「先按 umask 建、再 chmod」的窗口。
#[derive(Debug, Clone)]
pub struct FileStore {
    path: PathBuf,
}

/// 文件回落的进程内互斥（E1-10）。叶子锁：持有期间只做本文件的读写。
static FILE_STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn file_store_lock() -> std::sync::MutexGuard<'static, ()> {
    FILE_STORE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl FileStore {
    /// 指定文件路径。
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// 用户数据目录下的默认位置。
    #[must_use]
    pub fn in_dir(dir: &std::path::Path) -> Self {
        Self::new(dir.join(SECRETS_FILE_NAME))
    }

    fn load(&self) -> Result<BTreeMap<String, String>, IntegrationError> {
        match std::fs::read_to_string(&self.path) {
            Ok(s) => serde_json::from_str(&s).map_err(|e| secret_err("get", e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(secret_err("get", e)),
        }
    }

    /// 原子写 + `0600`：同目录临时文件**创建时**就是 0600，写完 fsync 再 rename。调用方持锁。
    fn store(&self, map: &BTreeMap<String, String>) -> Result<(), IntegrationError> {
        use std::io::Write as _;
        let body = serde_json::to_string_pretty(map).map_err(|e| secret_err("set", e))?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| secret_err("set", e))?;
        }
        let tmp = self.path.with_file_name(format!(
            ".{SECRETS_FILE_NAME}.{}.{:x}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let written = (|| {
            let mut file = owner_only_create(&tmp)?;
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &self.path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written.map_err(|e| secret_err("set", e))
    }

    /// 读改写一个键（`None` = 删除），全程持进程内互斥。返回是否真的改了文件。
    fn update(&self, key: &str, value: Option<&str>) -> Result<bool, IntegrationError> {
        let _guard = file_store_lock();
        let mut map = self.load()?;
        let changed = match value {
            Some(v) => map.insert(key.to_owned(), v.to_owned()).as_deref() != Some(v),
            None => map.remove(key).is_some(),
        };
        if changed {
            self.store(&map)?;
        }
        Ok(changed)
    }
}

/// 新建只有属主可读写的文件（Unix `0600`，创建即生效；其它平台普通新建——
/// Windows 走凭据管理器，不会到这里）。`create_new`：临时文件名带 pid + 纳秒，撞名即报错。
fn owner_only_create(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    opts.open(path)
}

impl SecretStore for FileStore {
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
        let _guard = file_store_lock();
        Ok(self.load()?.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
        self.update(key, Some(value)).map(|_| ())
    }

    fn delete(&self, key: &str) -> Result<(), IntegrationError> {
        self.update(key, None).map(|_| ())
    }

    fn backend(&self) -> &'static str {
        "plaintext-file"
    }
}

/// 内存后端：单测与「密钥库整体不可用」时的最后回落（进程退出即丢）。
#[derive(Debug, Default)]
pub struct MemoryStore {
    map: std::sync::Mutex<BTreeMap<String, String>>,
}

impl SecretStore for MemoryStore {
    // 毒化照用（IR2-J-09）：这是密钥库整体不可用时的最后回落，旧实现锁一毒化就恒返回错误
    fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
        Ok(crate::supervise::lock_recover(&self.map)
            .0
            .get(key)
            .cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
        crate::supervise::lock_recover(&self.map)
            .0
            .insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), IntegrationError> {
        crate::supervise::lock_recover(&self.map).0.remove(key);
        Ok(())
    }

    fn backend(&self) -> &'static str {
        "memory"
    }
}

/// 按平台选后端：Windows → 凭据管理器；其它 → 用户数据目录下的明文文件。
///
/// `dir` 是用户数据目录（[`crate::paths::user_data_dir`]）。
#[must_use]
pub fn open_default(dir: &std::path::Path) -> Box<dyn SecretStore> {
    #[cfg(windows)]
    {
        let _ = dir;
        Box::new(KeyringStore)
    }
    #[cfg(not(windows))]
    {
        tracing::warn!(
            path = %dir.join(SECRETS_FILE_NAME).display(),
            "非 Windows 平台：密钥以明文存放（开发机口径，见 secrets 模块头）"
        );
        Box::new(FileStore::in_dir(dir))
    }
}

/* ═════════════════════════════ 覆盖页 token 的装载 ═════════════════════════════ */

/// 覆盖页 token 的装载结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedOverlayToken {
    /// 可用的 token（32 hex 小写）
    pub token: String,
    /// 是否是「曾有过但读不回来、本次重新生成的」（→ `hs.httpOverlayTokenReset`）
    pub reset: bool,
    /// 本次是否写回了密钥库
    pub persisted: bool,
    /// 写回失败的原因（CR-40：此时 token 仍可用，调用方沿用内存值）
    pub persist_error: Option<String>,
    /// 读密钥库失败的原因（IR-D-15：此时**不写回**，本会话用内存 token）
    pub read_error: Option<String>,
}

/// 生成 / 归一覆盖页 token：合法的 32 hex 转小写沿用，否则重新随机
/// （`httpOverlay.ts:403` 构造函数与 `421 rotateToken` 同一口径）。
///
/// WP-2C W3 / P3-4 自 `integrations/http_overlay.rs` 搬来（那边留 `pub use`）。
#[must_use]
pub fn normalize_or_new_token(candidate: Option<&str>) -> String {
    match candidate {
        Some(t) if token_is_well_formed(t) => t.to_ascii_lowercase(),
        _ => new_token(),
    }
}

/// 新的随机覆盖页 token（16 字节 → 32 hex）。
///
/// WP-2C W3 / P3-4 自 `integrations/http_overlay.rs` 搬来（那边留 `pub use`）。
#[must_use]
pub fn new_token() -> String {
    let bytes: [u8; 16] = rand::random();
    hex::encode(bytes)
}

/// 取出（必要时生成并落盘）覆盖页 token。
///
/// 对应 TS `mainIntegrations.ts:212 syncHttpOverlay` 的前半段：
///
/// | TS 分支 | 这里 |
/// | --- | --- |
/// | 读 `http-overlay.token` 文件 | [`SecretStore::get`]；密钥库里没有时回读 `legacy_file`（CR-38） |
/// | `safeStorage:v1:` 密文解不开 → 重新生成 + `httpOverlayTokenReset` | 同（Electron 密文一律解不开，见模块头） |
/// | 形状不合法 → 重新生成 | [`normalize_or_new_token`] |
/// | 内容变了才写盘 | [`http_overlay_token_needs_persist`] |
///
/// 取值优先级：密钥库里的合法 token → Electron 版旧文件 `userData/http-overlay.token`
/// 里的合法明文（CR-38：迁进密钥库沿用，老用户 OBS 浏览器源地址不变；旧文件原样保留，
/// 回退旧版本仍可用）→ `in_memory`（本会话已在用的 token）→ 新生成。
///
/// **写回失败不换 token**（CR-40）：结果里带 `persist_error`，调用方把 token 留在内存，
/// 下次同步作为 `in_memory` 传回来——否则凭据管理器不可用时每次集成同步都换新 token，
/// OBS 地址跟着漂移。
///
/// **读失败不写回**（IR-D-15）：读报错时不知道库里有没有 token，按「没有」处理就会生成新 token
/// 并覆盖掉真实值（启动时凭据管理器临时读不出——服务刚起、被安全软件拦——主播的 OBS 浏览器源
/// 地址就此失效，还没有任何提示）。此时本会话用内存 token（旧文件里有合法 token 就沿用它），
/// 结果带 `read_error`；只能新生成时置 `reset`，让状态页提示这次的地址对不上。
pub fn load_overlay_token(
    store: &dyn SecretStore,
    legacy_file: Option<&std::path::Path>,
    in_memory: Option<&str>,
) -> LoadedOverlayToken {
    let usable_of = |raw: Option<&str>| {
        raw.map(str::trim)
            .and_then(decode_settings_secret)
            .filter(|t| token_is_well_formed(t))
            .map(str::to_ascii_lowercase)
    };

    let (stored, read_error) = match store.get(KEY_HTTP_OVERLAY_TOKEN) {
        Ok(v) => (v.filter(|s| !s.trim().is_empty()), None),
        Err(e) => {
            tracing::warn!(error = %e, "读取覆盖页 token 失败：本会话用内存 token，不写回密钥库");
            (None, Some(e.to_string()))
        }
    };
    // 密钥库里没有 → Electron 版的独立文件（TS `httpOverlayPersistedToken` = trim 后的正文）
    let legacy = if stored.is_none() {
        legacy_file
            .and_then(|f| std::fs::read(f).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let had_something = stored.is_some() || legacy.is_some();
    let usable = usable_of(stored.as_deref()).or_else(|| usable_of(legacy.as_deref()));
    let in_memory = in_memory.filter(|t| token_is_well_formed(t));

    // 内存里已有本会话的 token（上次写回失败）时不算重置：reset 在那一次已经报过。
    // 读失败（IR-D-15）时库里可能有 token、只是读不出：只要这次只能新生成，地址就对不上
    let fresh = usable.is_none() && in_memory.is_none();
    let reset = fresh && (had_something || read_error.is_some());
    let token = normalize_or_new_token(usable.as_deref().or(in_memory));
    let mut persisted = false;
    let mut persist_error = None;
    if read_error.is_none()
        && http_overlay_token_needs_persist(true, stored.as_deref().unwrap_or_default(), &token)
    {
        match store.set(KEY_HTTP_OVERLAY_TOKEN, &token) {
            Ok(()) => persisted = true,
            Err(e) => {
                tracing::warn!(error = %e, "覆盖页 token 写回密钥库失败，本会话沿用内存值");
                persist_error = Some(e.to_string());
            }
        }
    }
    LoadedOverlayToken {
        token,
        reset,
        persisted,
        persist_error,
        read_error,
    }
}

/// 轮换覆盖页 token 并落盘（`rotate-http-overlay-token` 命令的存储侧）。
///
/// # Errors
///
/// 写密钥库失败。
pub fn rotate_overlay_token(store: &dyn SecretStore) -> Result<String, IntegrationError> {
    let token = new_token();
    store.set(KEY_HTTP_OVERLAY_TOKEN, &token)?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::{
        decode_settings_secret, is_encrypted_secret, load_overlay_token, rotate_overlay_token,
        FileStore, MemoryStore, SecretStore, ALL_SECRET_KEYS, ENCRYPTED_SECRET_PREFIX,
        KEY_HTTP_OVERLAY_TOKEN, KEY_OBS_PASSWORD, KEY_TWITCH_OAUTH,
    };
    use super::{IntegrationError, LEGACY_OVERLAY_TOKEN_FILE};
    use hm_domain::text::token_is_well_formed;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn electron_ciphertext_is_treated_as_missing() {
        assert!(is_encrypted_secret("safeStorage:v1:AQID"));
        assert!(!is_encrypted_secret("plain"));
        // 解不开的密文一律视为缺失，不能把密文当明文用
        assert_eq!(decode_settings_secret("safeStorage:v1:AQID"), None);
        assert_eq!(decode_settings_secret(""), None);
        assert_eq!(decode_settings_secret("oauth:abc"), Some("oauth:abc"));
        assert_eq!(ENCRYPTED_SECRET_PREFIX, "safeStorage:v1:");
    }

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryStore::default();
        assert_eq!(s.backend(), "memory");
        assert_eq!(s.get(KEY_TWITCH_OAUTH).expect("get"), None);
        s.set(KEY_TWITCH_OAUTH, "oauth:abc").expect("set");
        assert_eq!(
            s.get(KEY_TWITCH_OAUTH).expect("get").as_deref(),
            Some("oauth:abc")
        );
        s.set(KEY_TWITCH_OAUTH, "oauth:def").expect("覆盖");
        assert_eq!(
            s.get(KEY_TWITCH_OAUTH).expect("get").as_deref(),
            Some("oauth:def")
        );
        s.delete(KEY_TWITCH_OAUTH).expect("delete");
        assert_eq!(s.get(KEY_TWITCH_OAUTH).expect("get"), None);
        // 删不存在的键视为成功
        s.delete(KEY_OBS_PASSWORD).expect("删不存在");
        assert_eq!(ALL_SECRET_KEYS.len(), 4);
    }

    #[test]
    fn file_store_round_trip_and_permissions() {
        let dir = std::env::temp_dir().join(format!("hm-secrets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建目录");
        let store = FileStore::in_dir(&dir);
        assert_eq!(store.backend(), "plaintext-file");
        // 文件不存在时读出 None 而不是报错
        assert_eq!(store.get(KEY_OBS_PASSWORD).expect("get"), None);
        store.set(KEY_OBS_PASSWORD, "pw").expect("set");
        store.set(KEY_TWITCH_OAUTH, "oauth:abc").expect("set");
        assert_eq!(
            store.get(KEY_OBS_PASSWORD).expect("get").as_deref(),
            Some("pw")
        );
        // 换一个实例读同一个文件（跨进程语义）
        let reopened = FileStore::in_dir(&dir);
        assert_eq!(
            reopened.get(KEY_TWITCH_OAUTH).expect("get").as_deref(),
            Some("oauth:abc")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.join(super::SECRETS_FILE_NAME))
                .expect("stat")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "密钥文件必须是 0600");
        }
        store.delete(KEY_OBS_PASSWORD).expect("delete");
        assert_eq!(store.get(KEY_OBS_PASSWORD).expect("get"), None);
        assert_eq!(
            store.get(KEY_TWITCH_OAUTH).expect("get").as_deref(),
            Some("oauth:abc"),
            "删一个不应影响另一个"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 首次启动：没有 token → 生成并落盘，不算 reset。
    #[test]
    fn overlay_token_first_run() {
        let store = MemoryStore::default();
        let loaded = load_overlay_token(&store, None, None);
        assert!(token_is_well_formed(&loaded.token));
        assert!(!loaded.reset, "第一次没有 token 不算重置");
        assert!(loaded.persisted);
        assert_eq!(
            store.get(KEY_HTTP_OVERLAY_TOKEN).expect("get").as_deref(),
            Some(loaded.token.as_str())
        );
    }

    /// 二次启动：token 稳定，不重复打盘。
    #[test]
    fn overlay_token_is_stable() {
        let store = MemoryStore::default();
        store.set(KEY_HTTP_OVERLAY_TOKEN, TOKEN).expect("预置");
        let loaded = load_overlay_token(&store, None, None);
        assert_eq!(loaded.token, TOKEN);
        assert!(!loaded.reset);
        assert!(!loaded.persisted, "内容没变就不该写盘");
    }

    /// 跨机器恢复的 Electron 密文 → 重新生成并置 reset（M-28）。
    #[test]
    fn overlay_token_reset_on_unreadable_ciphertext() {
        let store = MemoryStore::default();
        store
            .set(KEY_HTTP_OVERLAY_TOKEN, "safeStorage:v1:AQIDBAUGBwg=")
            .expect("预置");
        let loaded = load_overlay_token(&store, None, None);
        assert!(token_is_well_formed(&loaded.token));
        assert!(loaded.reset, "曾有 token 却读不回来必须提示地址失效");
        assert!(loaded.persisted);
        assert_ne!(loaded.token, "safeStorage:v1:AQIDBAUGBwg=");
    }

    /// 形状不合法的旧值同样重新生成并置 reset。
    #[test]
    fn overlay_token_reset_on_malformed() {
        let store = MemoryStore::default();
        store.set(KEY_HTTP_OVERLAY_TOKEN, "nope").expect("预置");
        let loaded = load_overlay_token(&store, None, None);
        assert!(token_is_well_formed(&loaded.token));
        assert!(loaded.reset);
    }

    /// 大写形态的合法 token 转小写沿用，不算重置。
    #[test]
    fn overlay_token_uppercase_is_normalized() {
        let store = MemoryStore::default();
        store
            .set(KEY_HTTP_OVERLAY_TOKEN, &TOKEN.to_uppercase())
            .expect("预置");
        let loaded = load_overlay_token(&store, None, None);
        assert_eq!(loaded.token, TOKEN);
        assert!(!loaded.reset);
        assert!(loaded.persisted, "大小写归一后要写回");
    }

    /// 写永远失败的后端（模拟凭据管理器不可用）。
    #[derive(Debug, Default)]
    struct ReadOnlyStore(MemoryStore);

    impl SecretStore for ReadOnlyStore {
        fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
            self.0.get(key)
        }
        fn set(&self, _key: &str, _value: &str) -> Result<(), IntegrationError> {
            Err(IntegrationError::Secret {
                op: "set",
                detail: "locked".into(),
            })
        }
        fn delete(&self, key: &str) -> Result<(), IntegrationError> {
            self.0.delete(key)
        }
        fn backend(&self) -> &'static str {
            "read-only"
        }
    }

    /// 读永远失败、写只记账的后端（模拟启动时凭据管理器临时读不出：服务刚起、被安全软件拦）。
    #[derive(Debug, Default)]
    struct UnreadableStore {
        writes: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl SecretStore for UnreadableStore {
        fn get(&self, _key: &str) -> Result<Option<String>, IntegrationError> {
            Err(IntegrationError::Secret {
                op: "get",
                detail: "credential manager busy".into(),
            })
        }
        fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
            self.writes
                .lock()
                .expect("记账锁")
                .push((key.to_owned(), value.to_owned()));
            Ok(())
        }
        fn delete(&self, _key: &str) -> Result<(), IntegrationError> {
            Ok(())
        }
        fn backend(&self) -> &'static str {
            "unreadable"
        }
    }

    /// IR-D-15：读密钥库报错时不能按「没有」处理去生成新 token 并写回——那会覆盖掉真实 token，
    /// 主播的 OBS 浏览器源地址失效且没有任何提示。读失败：不写回、本会话用内存 token、置 reset。
    #[test]
    fn read_failure_never_overwrites_the_stored_token() {
        let store = UnreadableStore::default();
        let loaded = load_overlay_token(&store, None, None);
        assert!(
            store.writes.lock().expect("记账锁").is_empty(),
            "读失败时不得写回（会覆盖真实 token）"
        );
        assert!(token_is_well_formed(&loaded.token));
        assert!(loaded.reset, "这次只能新生成，地址对不上要提示");
        assert!(!loaded.persisted);
        assert!(loaded.read_error.is_some());
        // 同一会话的下一次同步仍读不出：沿用内存 token，不写回、不重复提示
        let again = load_overlay_token(&store, None, Some(&loaded.token));
        assert_eq!(again.token, loaded.token, "同一会话 token 不得漂移");
        assert!(!again.reset);
        assert!(store.writes.lock().expect("记账锁").is_empty());
        // Electron 版旧文件里有合法 token：沿用（地址不变），不提示、也不写回
        let dir = tempfile::tempdir().expect("临时目录");
        let legacy = dir.path().join(LEGACY_OVERLAY_TOKEN_FILE);
        std::fs::write(&legacy, format!("{TOKEN}\n")).expect("旧文件");
        let from_legacy = load_overlay_token(&store, Some(&legacy), None);
        assert_eq!(from_legacy.token, TOKEN);
        assert!(!from_legacy.reset);
        assert!(store.writes.lock().expect("记账锁").is_empty());
    }

    /// CR-38：Electron 版的 `http-overlay.token`（明文）要迁进密钥库沿用，OBS 地址不变。
    #[test]
    fn legacy_plaintext_token_file_is_migrated() {
        let dir = tempfile::tempdir().expect("临时目录");
        let legacy = dir.path().join(LEGACY_OVERLAY_TOKEN_FILE);
        std::fs::write(&legacy, format!("{TOKEN}\n")).expect("旧文件");
        let store = MemoryStore::default();
        let loaded = load_overlay_token(&store, Some(&legacy), None);
        assert_eq!(loaded.token, TOKEN, "沿用旧 token");
        assert!(!loaded.reset);
        assert!(loaded.persisted);
        assert_eq!(
            store.get(KEY_HTTP_OVERLAY_TOKEN).expect("get").as_deref(),
            Some(TOKEN)
        );
        // 已迁入后以密钥库为准，旧文件不再影响
        std::fs::write(&legacy, "ffffffffffffffffffffffffffffffff\n").expect("改旧文件");
        let again = load_overlay_token(&store, Some(&legacy), None);
        assert_eq!(again.token, TOKEN);
        assert!(!again.persisted);
    }

    /// CR-38：旧文件是 safeStorage 密文（解不开）→ 新 token + reset 提示旧地址失效。
    #[test]
    fn legacy_ciphertext_token_file_flags_reset() {
        let dir = tempfile::tempdir().expect("临时目录");
        let legacy = dir.path().join(LEGACY_OVERLAY_TOKEN_FILE);
        std::fs::write(&legacy, "safeStorage:v1:AQIDBAUGBwg=\n").expect("旧文件");
        let store = MemoryStore::default();
        let loaded = load_overlay_token(&store, Some(&legacy), None);
        assert!(token_is_well_formed(&loaded.token));
        assert!(loaded.reset, "旧地址失效必须提示");
    }

    /// CR-40：密钥库写失败时沿用内存里那份 token，而不是每次同步都换新（OBS 地址漂移）。
    #[test]
    fn persist_failure_keeps_in_memory_token() {
        let store = ReadOnlyStore::default();
        let first = load_overlay_token(&store, None, None);
        assert!(first.persist_error.is_some());
        assert!(token_is_well_formed(&first.token));
        let second = load_overlay_token(&store, None, Some(&first.token));
        assert_eq!(second.token, first.token, "同一会话内 token 不得漂移");
        assert!(second.persist_error.is_some(), "仍标记落盘失败");
        assert!(!second.reset);
    }

    #[test]
    fn rotate_writes_new_token() {
        let store = MemoryStore::default();
        store.set(KEY_HTTP_OVERLAY_TOKEN, TOKEN).expect("预置");
        let next = rotate_overlay_token(&store).expect("轮换");
        assert!(token_is_well_formed(&next));
        assert_ne!(next, TOKEN);
        assert_eq!(
            store.get(KEY_HTTP_OVERLAY_TOKEN).expect("get").as_deref(),
            Some(next.as_str())
        );
    }
}
