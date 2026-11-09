//! 密钥存储：设置（`settings.rs`，`twitchOauth` / `obsPassword`）与集成（`integrations/{host,twitch_auth}.rs`）
//! 共用的后端 [`SecretStore`]，外加覆盖页 token 的装载与轮换。
//!
//! 分层归存储层，只向下引用基础设施层（错误类型 [`IntegrationError`] 所在的 [`crate::integration_error`]、`supervise`）
//! 与外部 crate。覆盖页 token 的纯判据（`TOKEN_HEX_LEN`、[`token_is_well_formed`]、
//! [`http_overlay_token_needs_persist`]）在 [`hm_domain::text`]；要随机数的 [`new_token`] /
//! [`normalize_or_new_token`] 在本模块。
//!
//! 需要长期保存的四个密钥：
//!
//! | 键 | 出处 | 内容 |
//! | --- | --- | --- |
//! | [`KEY_TWITCH_OAUTH`] | `settings.json` 的 `twitchOauth`（盘上只留 `keyring:v1:` 占位） | Twitch 聊天令牌 |
//! | [`KEY_TWITCH_REFRESH`] | —（Rust 版新增） | Device Code 授权拿到的 refresh token 与到期时刻（JSON；读写方 [`crate::integrations::twitch_auth`]） |
//! | [`KEY_OBS_PASSWORD`] | `settings.json` 的 `obsPassword`（同上） | obs-websocket 密码 |
//! | [`KEY_HTTP_OVERLAY_TOKEN`] | 独立文件 `http-overlay.token`（明文；不沿用，启动时删掉，见 [`remove_legacy_overlay_token_file`]） | 覆盖页访问 token |
//!
//! # 后端选择
//!
//! | 平台 | 后端 | 说明 |
//! | --- | --- | --- |
//! | Windows | `keyring` → **凭据管理器**（Credential Manager） | 目标平台，与 DPAPI 同一信任边界 |
//! | 其它（Linux 开发机） | [`FileStore`]：用户数据目录下 `secrets.json`，`0600` | **明文**，只为让开发机能跑通；见下 |
//!
//! Linux 上**刻意不接** `keyring` 的 secret-service：本项目的目标平台只有 Windows，
//! 而 secret-service 需要 DBus + 已解锁的钥匙环，无头开发机上必然失败并
//! 拖进十余个只在 Linux 有意义的依赖（`zbus-secret-service` / `num-bigint` / `aes` …）。
//! 因此非 Windows 一律走文件回落，并在打开时打一条 `warn!` 明示「明文落盘」。
//! 需要在 Linux 上真正加密时，打开 `keyring` 的 `sync-secret-service` 特性并把
//! [`open_default`] 的分支改掉即可——接口不用动。

use std::{collections::BTreeMap, path::PathBuf};

use hm_domain::text::{http_overlay_token_needs_persist, token_is_well_formed, TOKEN_HEX_LEN};

use crate::integration_error::IntegrationError;

/// Twitch 聊天令牌。
pub const KEY_TWITCH_OAUTH: &str = "twitchOauth";
/// Twitch Device Code 授权的续期记录（refresh token + 到期时刻 + 对应访问令牌的指纹，JSON）。
///
/// 只由 Device Code 授权模块（[`crate::integrations::twitch_auth`]）读写；不进 settings.json（不是设置键），卸载钩子照样删（`twitchRefresh.HearthMate`）。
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
/// （旧注释写成「前缀」/`HearthMate.<key>`，照它写的清理脚本删不到）。NSIS 卸载钩子按这个形态删凭据，
/// xtask 的源码锁（`xtask/src/locks/copy.rs`）核对两边一致。
pub const KEYRING_SERVICE: &str = "HearthMate";

/// 旧版留在 userData 下的明文覆盖页 token 文件；不沿用，启动时删掉（[`remove_legacy_overlay_token_file`]）。
pub(crate) const LEGACY_OVERLAY_TOKEN_FILE: &str = "http-overlay.token";

/// 文件回落后端的文件名。
pub const SECRETS_FILE_NAME: &str = "secrets.json";

/// 密钥后端（设置与集成共用）。
///
/// 三个方法都不 panic：后端不可用时返回 [`IntegrationError::Secret`]。集成按「密钥缺失」降级（对应集成
/// 不启动）；设置按 [`hm_contract::types::SecretIssueKind`] 区分「条目没了」与「后端读不动」。
pub trait SecretStore: std::fmt::Debug + Send + Sync {
    /// 读一个密钥；不存在返回 `Ok(None)`。
    ///
    /// `Ok(None)` 与 `Err` 是两回事：前者是后端能查、条目确实不存在（例如把备份恢复到另一台机器），
    /// 后者是后端本身查不动，条目是否还在不确定，不能当「用户没填过」处理。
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

    /// 后端名字（进诊断包：`windows-credential-manager` / `file-fallback`）。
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
    //! 这是 `keyring::Entry` 的**唯一**构造点，设置与集成共用。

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
/// 设置与集成各持一个实例（各自 [`open_default`]），读改写的是同一个 secrets.json：全程持进程内互斥
/// （`FILE_STORE_LOCK`），并发写各自的键不会互相覆盖；临时文件一创建就是 `0600`
/// （`OpenOptionsExt::mode`），不存在「先按 umask 建、再 chmod」的窗口。
#[derive(Debug, Clone)]
pub struct FileStore {
    path: PathBuf,
}

/// 文件回落的进程内互斥。叶子锁：持有期间只做本文件的读写。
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
            hm_data::fs::remove_file_logged(&tmp, "[secrets] 删除写失败留下的临时文件");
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
        "file-fallback"
    }
}

/// 内存后端：单测与「密钥库整体不可用」时的最后回落（进程退出即丢）。
#[derive(Debug, Default)]
pub struct MemoryStore {
    map: std::sync::Mutex<BTreeMap<String, String>>,
}

impl SecretStore for MemoryStore {
    // 毒化照用：这是密钥库整体不可用时的最后回落，旧实现锁一毒化就恒返回错误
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
    /// 写回失败的原因（此时 token 仍可用，调用方沿用内存值）
    pub persist_error: Option<String>,
    /// 读密钥库失败的原因（此时**不写回**，本会话用内存 token）
    pub read_error: Option<String>,
}

/// 生成 / 归一覆盖页 token：合法的 32 hex 转小写沿用，否则重新随机
/// （装载、按配置启动与轮换都走这一口径）。
#[must_use]
pub fn normalize_or_new_token(candidate: Option<&str>) -> String {
    match candidate {
        Some(t) if token_is_well_formed(t) => t.to_ascii_lowercase(),
        _ => new_token(),
    }
}

/// 新的随机覆盖页 token（16 字节 → 32 hex）。
#[must_use]
pub fn new_token() -> String {
    let bytes: [u8; 16] = rand::random();
    hex::encode(bytes)
}

/// 取出（必要时生成并落盘）覆盖页 token：从密钥库读（[`SecretStore::get`]），形状不合法就重新生成
/// （[`normalize_or_new_token`]），内容变了才写回（[`http_overlay_token_needs_persist`]）。
///
/// 取值优先级：密钥库里的合法 token → `in_memory`（本会话已在用的 token）→ 新生成。
///
/// **写回失败不换 token**：结果里带 `persist_error`，调用方把 token 留在内存，
/// 下次同步作为 `in_memory` 传回来——否则凭据管理器不可用时每次集成同步都换新 token，
/// OBS 地址跟着漂移。
///
/// **读失败不写回**：读报错时不知道库里有没有 token，按「没有」处理就会生成新 token
/// 并覆盖掉真实值（启动时凭据管理器临时读不出——服务刚起、被安全软件拦——主播的 OBS 浏览器源
/// 地址就此失效，还没有任何提示）。此时本会话用内存 token，结果带 `read_error`；只能新生成时置
/// `reset`，让状态页提示这次的地址对不上。
pub fn load_overlay_token(store: &dyn SecretStore, in_memory: Option<&str>) -> LoadedOverlayToken {
    let (stored, read_error) = match store.get(KEY_HTTP_OVERLAY_TOKEN) {
        Ok(v) => (v.filter(|s| !s.trim().is_empty()), None),
        Err(e) => {
            tracing::warn!(error = %e, "读取覆盖页 token 失败：本会话用内存 token，不写回密钥库");
            (None, Some(e.to_string()))
        }
    };
    let had_something = stored.is_some();
    let usable = stored
        .as_deref()
        .map(str::trim)
        .filter(|t| token_is_well_formed(t))
        .map(str::to_ascii_lowercase);
    let in_memory = in_memory.filter(|t| token_is_well_formed(t));

    // 内存里已有本会话的 token（上次写回失败）时不算重置：reset 在那一次已经报过。
    // 读失败时库里可能有 token、只是读不出：只要这次只能新生成，地址就对不上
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

/// [`remove_legacy_overlay_token_file`] 的结果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LegacyOverlayTokenFile {
    /// 旧文件里是一个形状合法的 token：用户 OBS 浏览器源地址里多半还是它。
    pub had_token: bool,
    /// 这次删掉了旧文件。
    pub removed: bool,
}

/// 删掉旧版留在 `user_data` 下的明文覆盖页 token 文件（`http-overlay.token`）。
///
/// 删之前只看里面是不是一个 token（[`LegacyOverlayTokenFile::had_token`]），不沿用它：明文落过盘，现役 token 由
/// 密钥库另行生成，调用方据此提示旧地址已失效。文件不存在什么也不做；删不掉记一条 warn，下次启动再删（届时照样报）。
pub fn remove_legacy_overlay_token_file(user_data: &std::path::Path) -> LegacyOverlayTokenFile {
    use std::io::Read as _;

    // 给旧文件的首尾空白留出余量，再多读一字节来拒绝截断后的合法前缀。
    const MAX_TOKEN_FILE_BYTES: usize = TOKEN_HEX_LEN + 32;
    let file = user_data.join(LEGACY_OVERLAY_TOKEN_FILE);
    let mut bytes = Vec::with_capacity(MAX_TOKEN_FILE_BYTES + 1);
    let had_token = std::fs::metadata(&file)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= MAX_TOKEN_FILE_BYTES as u64)
        && std::fs::File::open(&file)
            .and_then(|file| {
                file.take((MAX_TOKEN_FILE_BYTES + 1) as u64)
                    .read_to_end(&mut bytes)
            })
            .is_ok()
        && bytes.len() <= MAX_TOKEN_FILE_BYTES
        && std::str::from_utf8(&bytes).is_ok_and(|text| token_is_well_formed(text.trim()));
    let removed = match std::fs::remove_file(&file) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            tracing::warn!(
                path = %file.display(),
                error = %e,
                "删除旧版明文覆盖页 token 文件失败，下次启动再试"
            );
            false
        }
    };
    LegacyOverlayTokenFile { had_token, removed }
}

#[cfg(test)]
mod tests {
    use super::{
        load_overlay_token, remove_legacy_overlay_token_file, rotate_overlay_token, FileStore,
        LegacyOverlayTokenFile, MemoryStore, SecretStore, ALL_SECRET_KEYS, KEY_HTTP_OVERLAY_TOKEN,
        KEY_OBS_PASSWORD, KEY_TWITCH_OAUTH,
    };
    use super::{IntegrationError, LEGACY_OVERLAY_TOKEN_FILE};
    use hm_domain::text::token_is_well_formed;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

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
        assert_eq!(store.backend(), "file-fallback");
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

    /// 设置与集成各持一个 [`FileStore`]、读改写同一个 secrets.json：进程内互斥保证并发写各自的键互不覆盖。
    #[test]
    fn concurrent_file_stores_do_not_clobber_each_other() {
        let dir = tempfile::tempdir().expect("临时目录");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let writers: Vec<_> = [("s", "x"), ("i", "y")]
            .into_iter()
            .map(|(prefix, value)| {
                let (path, barrier) = (dir.path().to_path_buf(), std::sync::Arc::clone(&barrier));
                std::thread::spawn(move || {
                    let store = FileStore::in_dir(&path);
                    barrier.wait();
                    for i in 0..40 {
                        store.set(&format!("{prefix}{i}"), value).expect("写");
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().expect("写线程");
        }
        let store = FileStore::in_dir(dir.path());
        for i in 0..40 {
            for (prefix, value) in [("s", "x"), ("i", "y")] {
                assert_eq!(
                    store.get(&format!("{prefix}{i}")).expect("读").as_deref(),
                    Some(value),
                    "{prefix}{i} 丢了"
                );
            }
        }
    }

    /// 首次启动：没有 token → 生成并落盘，不算 reset。
    #[test]
    fn overlay_token_first_run() {
        let store = MemoryStore::default();
        let loaded = load_overlay_token(&store, None);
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
        let loaded = load_overlay_token(&store, None);
        assert_eq!(loaded.token, TOKEN);
        assert!(!loaded.reset);
        assert!(!loaded.persisted, "内容没变就不该写盘");
    }

    /// 库里的值形状不合法 → 重新生成、写回并置 reset（曾有 token 却读不回来，提示地址失效）。
    #[test]
    fn overlay_token_reset_on_malformed() {
        let store = MemoryStore::default();
        store.set(KEY_HTTP_OVERLAY_TOKEN, "nope").expect("预置");
        let loaded = load_overlay_token(&store, None);
        assert!(token_is_well_formed(&loaded.token));
        assert!(loaded.reset, "曾有 token 却读不回来必须提示地址失效");
        assert!(loaded.persisted);
    }

    /// 大写形态的合法 token 转小写沿用，不算重置。
    #[test]
    fn overlay_token_uppercase_is_normalized() {
        let store = MemoryStore::default();
        store
            .set(KEY_HTTP_OVERLAY_TOKEN, &TOKEN.to_uppercase())
            .expect("预置");
        let loaded = load_overlay_token(&store, None);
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

    /// 读密钥库报错时不能按「没有」处理去生成新 token 并写回——那会覆盖掉真实 token，
    /// 主播的 OBS 浏览器源地址失效且没有任何提示。读失败：不写回、本会话用内存 token、置 reset。
    #[test]
    fn read_failure_never_overwrites_the_stored_token() {
        let store = UnreadableStore::default();
        let loaded = load_overlay_token(&store, None);
        assert!(
            store.writes.lock().expect("记账锁").is_empty(),
            "读失败时不得写回（会覆盖真实 token）"
        );
        assert!(token_is_well_formed(&loaded.token));
        assert!(loaded.reset, "这次只能新生成，地址对不上要提示");
        assert!(!loaded.persisted);
        assert!(loaded.read_error.is_some());
        // 同一会话的下一次同步仍读不出：沿用内存 token，不写回、不重复提示
        let again = load_overlay_token(&store, Some(&loaded.token));
        assert_eq!(again.token, loaded.token, "同一会话 token 不得漂移");
        assert!(!again.reset);
        assert!(store.writes.lock().expect("记账锁").is_empty());
    }

    /// 旧版的明文 `http-overlay.token` 不沿用：存在就删掉，并报里面是不是一个 token（形状不对的不算）；
    /// 不存在什么也不做；删不掉（这里用同名目录占位）只记 warn，原样留着，不 panic。
    #[test]
    fn legacy_plaintext_token_file_is_deleted() {
        let dir = tempfile::tempdir().expect("临时目录");
        let legacy = dir.path().join(LEGACY_OVERLAY_TOKEN_FILE);
        for ending in ["", "\n", "\r\n"] {
            std::fs::write(&legacy, format!("{TOKEN}{ending}")).expect("旧文件");
            assert_eq!(
                remove_legacy_overlay_token_file(dir.path()),
                LegacyOverlayTokenFile {
                    had_token: true,
                    removed: true
                }
            );
            assert!(!legacy.exists(), "明文 token 文件必须删掉");
        }
        assert_eq!(
            remove_legacy_overlay_token_file(dir.path()),
            LegacyOverlayTokenFile::default(),
            "不存在时什么也不做"
        );
        let oversized = format!("{TOKEN}{}", " ".repeat(4096));
        for invalid in [b"not-a-token".as_slice(), b"\xff", oversized.as_bytes()] {
            std::fs::write(&legacy, invalid).expect("旧文件");
            assert_eq!(
                remove_legacy_overlay_token_file(dir.path()),
                LegacyOverlayTokenFile {
                    had_token: false,
                    removed: true
                }
            );
            assert!(!legacy.exists(), "不合规的旧文件也必须删掉");
        }
        std::fs::create_dir(&legacy).expect("同名目录占位");
        assert_eq!(
            remove_legacy_overlay_token_file(dir.path()),
            LegacyOverlayTokenFile::default()
        );
        assert!(legacy.is_dir(), "删不掉时原样留着");
    }

    /// 密钥库写失败时沿用内存里那份 token，而不是每次同步都换新（OBS 地址漂移）。
    #[test]
    fn persist_failure_keeps_in_memory_token() {
        let store = ReadOnlyStore::default();
        let first = load_overlay_token(&store, None);
        assert!(first.persist_error.is_some());
        assert!(token_is_well_formed(&first.token));
        let second = load_overlay_token(&store, Some(&first.token));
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
