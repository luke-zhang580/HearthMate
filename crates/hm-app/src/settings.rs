//! 设置读写、净化、版本迁移与密钥封装。
//!
//! # TS → Rust 对应
//!
//! | TS | Rust |
//! | --- | --- |
//! | `settingsSchema.SETTING_SCHEMA`（89 键 kind） | [`SETTING_SCHEMA`] |
//! | `settingsSchema.SETTING_NUM_RANGES` | [`SETTING_NUM_RANGES`] |
//! | `settingsSchema.SETTING_ENUM_VALUES` | [`setting_enum_values`] |
//! | `settingsSchema.sanitizeSettingsPatch` / `sanitizeStoredSettings` | [`sanitize_settings_patch`] / [`sanitize_stored_settings`] |
//! | `settingsSchema.sanitizeHsPath` / `shared/settingsMeta.hsPathShapeValid` | [`sanitize_hs_path`] / [`hs_path_shape_valid`] |
//! | `settingsSchema.redactSettings` / `SECRET_PLACEHOLDER` | [`redact_settings`] / [`SECRET_PLACEHOLDER`] |
//! | `settingsSchema.restrictSettingsPatchToOverlayKeys` | [`restrict_settings_patch_to_overlay_keys`] |
//! | `settingsSchema.settingsPatchIsGeometryOnly` 与各 `SETTINGS_*_KEYS` | [`settings_patch_is_geometry_only`] / 本模块同名常量 |
//! | `settingsSchema.autoLaunchLoginSettings` / `autoLaunchNeedsWrite` | [`auto_launch_login_settings`] / `auto_launch_needs_write`（hm-domain，只在测试里编） |
//! | `settingsMigrate.*` | [`migrate_stored_settings`] 及同名自由函数 |
//! | `settings.SettingsStore` | [`SettingsStore`] |
//! | `settings.ENCRYPTED_SECRET_PREFIX`（Electron safeStorage） | [`ENCRYPTED_SECRET_PREFIX`] + [`SecretStore`] |
//! | `i18n.normalizeLang` | [`normalize_lang`] |
//!
//! # 逐字节兼容
//!
//! 落盘体是 `{...futureUnknown, ...persisted}`，`persisted` 由 `AppSettings` 序列化而来
//! （camelCase、字段顺序 = `hm_core::types::AppSettings` 的声明顺序 = TS `defaultSettings()`
//! 的书写顺序）。读盘走「迁移 → 净化 → `{...defaults, ...clean}`」，和 TS 完全一致：
//!
//! - 未知键不丢：版本高于当前时进 `futureUnknown`，落盘时合并回去且不降版本号；
//! - 认识但值非法的键丢弃 → 回落默认值（不是回落到「上一次的值」，与 TS 同）；
//! - 读失败（文件在但读不动）时本次会话**拒绝一切落盘**，防止默认值覆盖用户设置。
//!
//! # 纯规则在 hm-domain
//!
//! schema、净化、迁移、脱敏与默认值（上表除 `SettingsStore` / `SecretStore` 以外的各行）在
//! [`hm_domain::settings_rules`]（WP-2C W2 / P2-1），本模块整体 `pub use` 转出，`crate::settings::…`
//! 路径不变；这里只剩落盘、密钥后端与 `SettingsStore`。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::types::{AppSettings, SecretIssueKind};
use serde_json::{Map, Value};

/// 设置页宿主元数据（M-08，WASM 批 3）：行 / 控件 / 依赖规则 / 普通模式排布，与本模块的 schema 同源。
pub mod ui_schema;

/* ─────────────────────── 纯规则（hm_domain::settings_rules） ─────────────────────── */

pub use hm_domain::settings_rules::*;

/// IPC 层设置补丁净化（TS `sanitizeSettingsPatch`）：[`hm_domain::settings_rules::sanitize_settings_patch`]
/// 外加超限 JSON 键记 `warn!`。同名本地项遮蔽上面的 glob 转出，`crate::settings::sanitize_settings_patch`
/// 走这里。
#[must_use]
pub fn sanitize_settings_patch(raw: &Value) -> Map<String, Value> {
    warn_oversized_json_settings(raw);
    hm_domain::settings_rules::sanitize_settings_patch(raw)
}

/// 磁盘设置加载的净化（TS `sanitizeStoredSettings`）：[`hm_domain::settings_rules::sanitize_stored_settings`]
/// 外加超限 JSON 键记 `warn!`（同上，遮蔽 glob 转出）。
#[must_use]
pub fn sanitize_stored_settings(raw: &Value) -> Map<String, Value> {
    warn_oversized_json_settings(raw);
    hm_domain::settings_rules::sanitize_stored_settings(raw)
}

/// JSON 文本键超过体积上限时只丢这一个键、补丁其余照写——记一条 `warn!`，不静默丢弃（IR-G1c-09）。
/// hm-domain 不依赖 tracing，判据在 [`hm_domain::settings_rules::oversized_json_settings`]。
fn warn_oversized_json_settings(raw: &Value) {
    for (key, max, len) in hm_domain::settings_rules::oversized_json_settings(raw) {
        tracing::warn!(
            "[settings] {key} 超过 {max} 字节上限（UTF-8，实为 {len} 字节），本次丢弃该键"
        );
    }
}

/* ─────────────────────────────── 密钥 ─────────────────────────────── */

/// 密钥后端。
///
/// Electron 版用 `safeStorage`（Windows 上是 DPAPI），密文带 `safeStorage:v1:` 前缀写在
/// settings.json 里。Rust 版改用**系统凭据管理器**（Windows Credential Manager，
/// 经 `keyring` crate），settings.json 里只留 `keyring:v1:` 占位。
///
/// 老文件的 `safeStorage:v1:` 密文**解不开**（DPAPI 密文能解，但那是 Electron 的封装格式，
/// 没有公开的解封装契约）。取舍：把它当作「密钥已丢失」，读成空串并在状态页提示用户重填；
/// **不删掉原值**——`persistedSecrets` 会把原始磁盘形态留着，用户没改动时原样写回，
/// 万一回退到 Electron 版还能用。见 [`SettingsStore::secret_migration_pending`]。
///
/// Linux 上没有凭据管理器依赖（不引 libsecret），走 [`FileSecretStore`] 文件回落，
/// 并在诊断里标注 `secrets=file-fallback`。**Linux 只是开发宿主，此路径不作生产承诺。**
pub trait SecretStore: std::fmt::Debug + Send + Sync {
    /// 后端名，进诊断包。
    fn backend(&self) -> &'static str;
    /// 读一个密钥。
    ///
    /// IR-D-06：`Ok(None)` 与 `Err` 是两回事——前者是「后端能查、条目确实不存在」
    /// （例如把备份恢复到另一台机器），后者是「后端本身查不动」（钥匙环被锁定等）。
    /// 旧实现把两者都折成 `None`，界面上看不出该不该提示用户重填。
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    /// 写一个密钥（空串等于删除）。失败返回 `Err`。
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
}

/// Windows 凭据管理器（`keyring`）：薄包装 [`crate::secrets::KeyringStore`]
/// （E1-10 / IR2-J-17：`keyring::Entry` 只在那一处构造，两套门面不再各写一份；Target Name 形态
/// `<key>.HearthMate` 见 [`crate::secrets::KEYRING_SERVICE`]）。
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct KeyringSecretStore;

#[cfg(windows)]
impl SecretStore for KeyringSecretStore {
    fn backend(&self) -> &'static str {
        "windows-credential-manager"
    }

    fn get(&self, key: &str) -> Result<Option<String>, String> {
        use crate::secrets::SecretStore as _;
        crate::secrets::KeyringStore.get(key).map_err(|e| {
            tracing::warn!("[settings] 读凭据失败 {key}: {e}");
            keyring_error_detail(e)
        })
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        use crate::secrets::SecretStore as _;
        let store = crate::secrets::KeyringStore;
        // 空串 = 删除（不存在视为成功，与旧实现同）
        if value.is_empty() {
            store.delete(key)
        } else {
            store.set(key, value)
        }
        .map_err(keyring_error_detail)
    }
}

/// 集成那一侧的密钥错误 → 设置这一侧的错误串（保持旧实现的文案：只要后端给的原因）。
#[cfg(windows)]
fn keyring_error_detail(e: crate::integration_error::IntegrationError) -> String {
    match e {
        crate::integration_error::IntegrationError::Secret { detail, .. } => detail,
        other => other.to_string(),
    }
}

/// Linux 开发宿主的回落：`<userData>/secrets.json`，**明文**。
///
/// 只为让 Linux 上的端到端能跑通；生产目标平台是 Windows，那条路走凭据管理器。
/// 文件实现与集成那一侧共用 [`crate::secrets::FileStore`]（E1-10）：同一个文件、
/// 同一把进程内互斥、`0600` 创建。旧实现自己走设置的原子写（按 umask 建文件），两套门面
/// 各自读改写同一个文件，并发时互相覆盖对方的键。
#[derive(Debug)]
pub struct FileSecretStore {
    inner: crate::secrets::FileStore,
}

impl FileSecretStore {
    #[must_use]
    pub fn new(user_data_dir: &Path) -> Self {
        FileSecretStore {
            inner: crate::secrets::FileStore::in_dir(user_data_dir),
        }
    }
}

impl SecretStore for FileSecretStore {
    fn backend(&self) -> &'static str {
        "file-fallback"
    }

    fn get(&self, key: &str) -> Result<Option<String>, String> {
        use crate::secrets::SecretStore as _;
        self.inner.get(key).map_err(|e| {
            tracing::warn!("[settings] 读密钥文件失败 {key}: {e}");
            e.to_string()
        })
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        use crate::secrets::SecretStore as _;
        if value.is_empty() {
            self.inner.delete(key)
        } else {
            self.inner.set(key, value)
        }
        .map_err(|e| e.to_string())
    }
}

/// 默认后端：Windows 用凭据管理器，其余平台文件回落。
#[must_use]
pub fn default_secret_store(user_data_dir: &Path) -> Box<dyn SecretStore> {
    #[cfg(windows)]
    {
        let _ = user_data_dir;
        Box::new(KeyringSecretStore)
    }
    #[cfg(not(windows))]
    {
        Box::new(FileSecretStore::new(user_data_dir))
    }
}

/* ─────────────────────────────── 原子写 ─────────────────────────────── */

/// 设置落盘（TS `fsSafe.writeJsonAtomic`）：走 `hm_data::fs::atomic` 的共享实现（CR-39）——
/// 临时文件名 `.<base>.<pid>.<hex>.tmp`、Windows 杀软 / 句柄占用时 rename 有限重试、
/// 失败清掉残留；启动时由 [`SettingsStore::load`] 清理别的进程留下的过期临时文件。
///
/// M6：设置**不** fsync（rename 仍是原子的，崩溃最坏回到上一份完整设置）；
/// 战绩 / 竞技场这类不可再生的记录仍走 fsync 档。
fn write_settings_file(file: &Path, body: &[u8]) -> std::io::Result<()> {
    hm_data::fs::write_file_atomic(file, body, hm_data::fs::AtomicWriteOptions::fast())
        .map_err(hm_data::fs::FsError::into_io)
}

/* ─────────────────────────────── Store ─────────────────────────────── */

/// 存档问题（TS `StoreIssue` 的子集；完整类型在 `hm_core::types`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsIssue {
    pub kind: &'static str,
    pub ts: i64,
    pub detail: Option<String>,
    pub backup: Option<String>,
}

/// `SettingsWrite::persist_payload` 的产物：落盘体 + 本次写成功的密钥磁盘形态 +
/// 此后凭据后端里确定存着的明文（AR-11 的「未变化不重写」判据）。
type PersistPayload = (
    Map<String, Value>,
    BTreeMap<String, String>,
    BTreeMap<String, String>,
);

/// `set` 失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// 读失败会话内一律拒写：原文件保持原样等待下次启动恢复
    #[error("{SETTINGS_LOAD_FAILED}")]
    LoadFailed,
    #[error("设置落盘失败：{0}")]
    Write(String),
}

/// 一次落盘成功后的密钥记账：`(next_secrets, next_synced)`——密钥的磁盘形态与确定在后端里的明文。
type WrittenSecrets = (BTreeMap<String, String>, BTreeMap<String, String>);

/// 一次设置落盘作业（C1-06）：`Ctx` 锁内由 [`SettingsStore::stage_set`] /
/// [`SettingsStore::stage_flush`] 抄出内存形态，锁外 [`SettingsWrite::run`] 做 IO
/// （凭据管理器 + 原子写），结论交回 [`SettingsStore::finish_write`] 记账或回滚。
///
/// 此前 `set` / `flush` 整段在 `Ctx` 锁内写盘（ext4 上 p50 0.57 ms，Windows + 杀软 + 凭据管理器
/// 更久；托盘两处还在主线程上），穿透轮询 / 喂行 / 广播都排在它后面。
#[derive(Debug)]
pub struct SettingsWrite {
    file: PathBuf,
    secrets: Arc<dyn SecretStore>,
    data: Map<String, Value>,
    future_unknown: Map<String, Value>,
    /// 盘上 `counterModes` 里本构建不认识的计数器 id（IR-D-21）
    counter_modes_unknown: Map<String, Value>,
    persisted_secrets: BTreeMap<String, String>,
    dirty_secrets: BTreeMap<String, ()>,
    synced_secrets: BTreeMap<String, String>,
    load_failed: bool,
    /// `set` 作业的回滚点；`flush` 作业为 `None`
    rollback: Option<SetRollback>,
}

/// `set` 作业失败时的逐键回滚点。
#[derive(Debug)]
struct SetRollback {
    /// 补丁键 → (写入前的值, 本次写入的值)
    keys: Vec<(String, Option<Value>, Value)>,
    previous_dirty: BTreeMap<String, ()>,
    deferred_was_pending: bool,
}

/// [`SettingsWrite::run`] 的结论。
#[derive(Debug)]
pub struct SettingsWriteDone {
    /// 成功时是密钥记账（[`WrittenSecrets`]）
    result: Result<WrittenSecrets, SettingsError>,
    rollback: Option<SetRollback>,
    /// 这次落盘时的脏密钥（成功后只清这些）
    written_dirty: BTreeMap<String, ()>,
    /// 失败时：凭据后端已被本次改写、又没能补偿回去的密钥（IR-D-20）——记账时从同步缓存里
    /// 移除，下一次保存按内存值重写
    unsynced: Vec<String>,
}

impl SettingsWriteDone {
    /// 这次写成了没有（测试 / 诊断用）。
    #[must_use]
    pub fn ok(&self) -> bool {
        self.result.is_ok()
    }
}

impl SettingsWrite {
    /// 做 IO（**在 `Ctx` 锁外调**）：密钥进凭据管理器、`settings.json` 原子写。
    ///
    /// IR-D-20：密钥先进凭据后端、`settings.json` 后写。文件没写成（或第二个密钥写失败）时，
    /// 已经改写的后端条目按写入前确定存着的值补回去；补偿不了的交给记账从同步缓存里移除——
    /// 否则内存回滚到旧值、同步缓存也还是旧值，之后任何一次成功保存都判「后端里已是这个值」
    /// 而跳过重写，重启读到的是那个「没保存上」的新值。
    #[must_use]
    pub fn run(self) -> SettingsWriteDone {
        let mut touched = Vec::new();
        let result = self.persist(&mut touched);
        let unsynced = if result.is_err() {
            self.compensate_secrets(&touched)
        } else {
            Vec::new()
        };
        SettingsWriteDone {
            result,
            rollback: self.rollback,
            written_dirty: self.dirty_secrets,
            unsynced,
        }
    }

    fn persist(&self, touched: &mut Vec<String>) -> Result<WrittenSecrets, SettingsError> {
        if self.load_failed {
            return Err(SettingsError::LoadFailed);
        }
        #[cfg(test)]
        io_probe::note();
        let (body, next_secrets, next_synced) = self.persist_payload(touched)?;
        let text = serde_json::to_string_pretty(&Value::Object(body))
            .map_err(|e| SettingsError::Write(e.to_string()))?;
        write_settings_file(&self.file, text.as_bytes())
            .map_err(|e| SettingsError::Write(e.to_string()))?;
        Ok((next_secrets, next_synced))
    }

    /// 落盘失败后把本次改写过的凭据后端条目补回写入前的值（IR-D-20）。返回补偿不了的键。
    ///
    /// 写入前的值：同步缓存里有 → 那就是后端里确定存着的明文；缓存里没有、盘上也不是
    /// `keyring:v1:` 占位（空 / 明文 / Electron 密文）→ 写入前后端里没有这一项，删掉；
    /// 盘上是占位却不知道原值（加载时后端读失败）→ 补偿不了。
    fn compensate_secrets(&self, touched: &[String]) -> Vec<String> {
        let mut unsynced = Vec::new();
        for key in touched {
            let previous = match self.synced_secrets.get(key) {
                Some(v) => Some(v.as_str()),
                None if !self
                    .persisted_secrets
                    .get(key)
                    .is_some_and(|v| v.starts_with(KEYRING_SECRET_PREFIX)) =>
                {
                    Some("")
                }
                None => None,
            };
            match previous.map(|v| self.secrets.set(key, v)) {
                Some(Ok(())) => {}
                Some(Err(e)) => {
                    tracing::warn!("[settings] 落盘失败后补偿凭据失败 {key}：{e}");
                    unsynced.push(key.clone());
                }
                None => {
                    tracing::warn!("[settings] 落盘失败，凭据 {key} 写入前的值未知，下次保存重写");
                    unsynced.push(key.clone());
                }
            }
        }
        unsynced
    }

    /// 组装落盘内容：密钥搬进凭据管理器，文件里只留 `keyring:v1:<id>` 占位。
    ///
    /// AR-11：只有**值确实变了**（或盘上还不是 `keyring:v1:` 占位，需要迁移）的密钥才进后端；
    /// 已空又被清空一次的也不再删第二遍。`touched` 记下本次真的改写了后端的键（IR-D-20）。
    fn persist_payload(&self, touched: &mut Vec<String>) -> Result<PersistPayload, SettingsError> {
        let mut persisted = self.data.clone();
        let mut next_secrets = BTreeMap::new();
        let mut next_synced = self.synced_secrets.clone();
        for key in SECRET_KEYS {
            let plain = persisted
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let dirty = self.dirty_secrets.contains_key(key);
            let placeholder = format!("{KEYRING_SECRET_PREFIX}{key}");
            let on_disk = self.persisted_secrets.get(key).map(String::as_str);
            let disk_value = if plain.is_empty() {
                // 读不出来产生的运行时空值 ≠ 用户主动清空
                if dirty && on_disk.is_some_and(|v| !v.is_empty()) {
                    self.secrets.set(key, "").map_err(SettingsError::Write)?;
                    touched.push(key.to_string());
                    next_synced.remove(key);
                    String::new()
                } else if dirty {
                    // 盘上本来就是空：没有东西可删
                    String::new()
                } else {
                    on_disk.unwrap_or_default().to_string()
                }
            } else if on_disk == Some(placeholder.as_str())
                && self.synced_secrets.get(key) == Some(&plain)
            {
                // 后端里已经是这个值：不重写
                placeholder
            } else {
                match self.secrets.set(key, &plain) {
                    Ok(()) => {
                        touched.push(key.to_string());
                        next_synced.insert(key.to_string(), plain.clone());
                        placeholder
                    }
                    Err(e) if dirty => return Err(SettingsError::Write(e)),
                    Err(e) => {
                        // 用户没改这个密钥、后端又坏了：保留磁盘原样，别把它擦掉
                        tracing::warn!("[settings] 写凭据失败 {key}：{e}");
                        self.persisted_secrets.get(key).cloned().unwrap_or_default()
                    }
                }
            };
            persisted.insert(key.to_string(), Value::from(disk_value.clone()));
            next_secrets.insert(key.to_string(), disk_value);
        }
        let mut body = self.future_unknown.clone();
        for (k, v) in persisted {
            body.insert(k, v);
        }
        // IR-D-21：新版本加的计数器 id 原样写回
        merge_unknown_counter_modes(&mut body, &self.counter_modes_unknown);
        Ok((body, next_secrets, next_synced))
    }
}

/// 测试探针（C1-06）：落盘作业真正做 IO 的那一刻回调，测试据此断言「此刻不在 `Ctx` 锁内」。
#[cfg(test)]
pub(crate) mod io_probe {
    use std::cell::RefCell;

    thread_local! {
        static PROBE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// 在本线程装一个探针（`None` 卸下）。
    pub(crate) fn set(probe: Option<Box<dyn Fn()>>) {
        PROBE.with(|p| *p.borrow_mut() = probe);
    }

    pub(super) fn note() {
        PROBE.with(|p| {
            if let Some(f) = p.borrow().as_ref() {
                f();
            }
        });
    }
}

/// 设置存储（TS `SettingsStore`）。
///
/// 内部状态是 `serde_json::Map`（保序，来自 workspace 的 `serde_json/preserve_order`），
/// 对外用 [`SettingsStore::typed`] 转成 [`AppSettings`]。这样「磁盘形状」与「业务类型」
/// 两件事各归各位：未知键、未来版本键都活在 Map 里，不会因为 Rust 结构体没有对应字段而丢。
#[derive(Debug)]
pub struct SettingsStore {
    file: PathBuf,
    data: Map<String, Value>,
    /// 凭据后端（`Arc`：落盘作业要在 `Ctx` 锁外用它，C1-06）
    secrets: Arc<dyn SecretStore>,
    /// 最近一次成功 / 原始磁盘形态；后端暂不可用时必须原样保留
    persisted_secrets: BTreeMap<String, String>,
    dirty_secrets: BTreeMap<String, ()>,
    /// 凭据后端里**确定**存着的明文（加载时读回的 / 本进程写成功的）。
    ///
    /// AR-11：保存时明文与这里一致、且磁盘占位已是 `keyring:v1:` 的密钥不再重写——
    /// 以前每次 `set`（含几何合并写的 flush）都把全部密钥重写一遍凭据管理器。
    synced_secrets: BTreeMap<String, String>,
    /// 未来版本文件里 sanitize 会丢掉的未知键；保存时原样写回
    future_unknown: Map<String, Value>,
    /// 盘上 `counterModes` 里本构建不认识的计数器 id；保存时并回（IR-D-21）
    counter_modes_unknown: Map<String, Value>,
    load_failed: bool,
    load_failed_at: Option<i64>,
    corrupt_backup: Option<String>,
    corrupt_at: Option<i64>,
    /// 坏档的细分原因（`invalid-utf8` = 有损读入，原文件仍在、留了副本）
    corrupt_detail: Option<&'static str>,
    initial_save_error: Option<String>,
    initial_save_error_at: Option<i64>,
    /// 盘上还留着 Electron safeStorage 密文（本实现解不开）
    secret_migration_pending: bool,
    /// 逐键的密钥缺失原因（IR-D-06）：`SECRET_KEYS` 里查得到值但用不了的才登记；
    /// 用户重填成功（[`SettingsStore::commit_written`]）即清掉。
    secret_issues: BTreeMap<String, SecretIssueKind>,
    /// 待写的合并结果（M6）
    deferred_pending: bool,
    /// 内存设置的修订号：内容每变一次（含回滚）递增（C1-08：`settings` 分片的版本号）
    revision: u64,
    /// 脱敏副本的记忆化：`(revision, 副本)`，见 [`SettingsStore::redacted_shard`]
    redacted_memo: Option<(u64, std::sync::Arc<Value>)>,
    /// U2：本会话里首启预览临时解锁期间有人显式写过 `clickThroughLocked`（托盘 / 热键 / 悬浮层锁定按钮 /
    /// 设置页），之后不再临时解锁、以落盘值为准。只在内存里，不落盘。见 [`SettingsStore::onboarding_preview_unlocked`]
    preview_unlock_released: bool,
    /// r15 R13：本会话里有人把 `overlayPreview` 写成开（且此后还没进过真实对局）。临时解锁只认「这一次运行里
    /// 真的开了预览」：`overlayPreview` 会落盘，重启后盘上的开不算数；真实对局开局即收回（[`SettingsStore::note_real_game`]）。
    /// 只在内存里，不落盘。
    preview_armed: bool,
    /// r15 R13：宿主最近一次报来的「真实对局进行中」（[`SettingsStore::note_real_game`]）；对局中不临时解锁。
    in_real_game: bool,
    /// 加载时 `settings.json` 是否不存在（全新安装 / 被清空重建）。
    ///
    /// IR-D-05：`data` 在 `load()` 里先铺 `default_settings_map()`（`lang` 非空）再叠盘上的值，
    /// 所以 `text("lang").is_empty()` 恒为假，靠它判断「要不要按系统 locale 落一次语言」
    /// 是死代码。改用这个在构造时就定死的标志。
    is_fresh: bool,
}

impl SettingsStore {
    /// 加载（或创建）`settings.json`。**永不 panic**：读不动就按默认值跑并拒写。
    ///
    /// 与 TS 构造函数一一对应：坏档备份 → 迁移 → 净化 → 密钥解封 → `{...defaults, ...clean}`
    /// →（首装 / 迁移 / 密钥迁移时）机会主义回写。
    #[must_use]
    pub fn load(file: PathBuf, secrets: Box<dyn SecretStore>, now_ms: i64) -> Self {
        // CR-39：上次崩溃在「写临时文件 → rename」之间留下的残留（别的进程、超过 1 h 的才删）
        if let Some(base) = file.file_name().and_then(|n| n.to_str()) {
            let _ = hm_data::fs::cleanup_stale_temp_files(
                file.parent().unwrap_or_else(|| Path::new(".")),
                &hm_data::fs::StaleTempOptions {
                    base_name: Some(base),
                    ..hm_data::fs::StaleTempOptions::default()
                },
            );
        }
        let fresh = !file.exists();
        let mut store = SettingsStore {
            file,
            data: Map::new(),
            secrets: Arc::from(secrets),
            persisted_secrets: BTreeMap::new(),
            dirty_secrets: BTreeMap::new(),
            synced_secrets: BTreeMap::new(),
            future_unknown: Map::new(),
            counter_modes_unknown: Map::new(),
            load_failed: false,
            load_failed_at: None,
            corrupt_backup: None,
            corrupt_at: None,
            corrupt_detail: None,
            initial_save_error: None,
            initial_save_error_at: None,
            secret_migration_pending: false,
            secret_issues: BTreeMap::new(),
            deferred_pending: false,
            revision: 1,
            redacted_memo: None,
            preview_unlock_released: false,
            preview_armed: false,
            in_real_game: false,
            is_fresh: fresh,
        };
        let loaded = store.read_json_object_safe(fresh, now_ms);
        let migrated = migrate_stored_settings(&loaded);
        if let Some(error) = &migrated.error {
            // 迁移表缺步（M-02）：hm-domain 不依赖 tracing，在这里记
            tracing::warn!("[settings] {error}");
        }
        let mut clean = sanitize_stored_settings(&Value::Object(migrated.data.clone()));

        // 密钥：盘上的形态记进 persistedSecrets，内存里放明文
        for key in SECRET_KEYS {
            let Some(value) = clean
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let value = value.to_string();
            store
                .persisted_secrets
                .insert(key.to_string(), value.clone());
            if let Some(id) = value.strip_prefix(KEYRING_SECRET_PREFIX) {
                if id != key {
                    // 占位指向别的条目（设置或备份被改过）：照读的话，下次保存会把那条凭据写进本键、覆盖真值
                    tracing::warn!("[settings] 凭据占位与键名不符，按缺失处理：{key}");
                    store
                        .secret_issues
                        .insert(key.to_string(), SecretIssueKind::Missing);
                    clean.insert(key.to_string(), Value::from(""));
                    continue;
                }
                match store.secrets.get(id) {
                    Ok(Some(plain)) if !plain.is_empty() => {
                        store.synced_secrets.insert(key.to_string(), plain.clone());
                        clean.insert(key.to_string(), Value::from(plain));
                    }
                    Ok(_) => {
                        // 占位还在，后端里却查不到这个条目（例如备份恢复到了另一台机器）
                        store
                            .secret_issues
                            .insert(key.to_string(), SecretIssueKind::Missing);
                        clean.insert(key.to_string(), Value::from(""));
                    }
                    Err(e) => {
                        // 后端本身读失败（钥匙环锁定等）：是否还在存不确定，不能当「用户没填过」处理
                        tracing::warn!("[settings] 读凭据失败 {key}: {e}");
                        store
                            .secret_issues
                            .insert(key.to_string(), SecretIssueKind::BackendError);
                        clean.insert(key.to_string(), Value::from(""));
                    }
                }
            } else if value.starts_with(ENCRYPTED_SECRET_PREFIX) {
                // Electron safeStorage 密文：本实现解不开，按「已丢失」处理（不删原值）
                store.secret_migration_pending = true;
                store
                    .secret_issues
                    .insert(key.to_string(), SecretIssueKind::ElectronCiphertext);
                clean.insert(key.to_string(), Value::from(""));
            }
            // 明文（safeStorage 不可用时的老形态）原样留在内存里，下次落盘自动搬进凭据管理器
        }

        let mut data = default_settings_map();
        // D-6（WP-3A）：首启口径只压在**全新安装**的出厂值上；已有文件（哪怕缺键）不受影响
        if fresh {
            for (k, v) in first_run_overrides() {
                data.insert(k, v);
            }
        }
        for (k, v) in clean {
            data.insert(k, v);
        }
        // r15 U3：读盘遗留的「不常驻 + 关窗最小化」（手改文件 / 回退旧构建再升级）同样纠正
        couple_tray_patch(&Map::new(), &mut data);
        data.insert("settingsVersion".to_string(), Value::from(migrated.version));
        store.data = data;
        // B4-18（D-14：R2 补充）：同版本的未知键也原样保留。本项目新增设置键不升版本，
        // 旧实现只在版本高于当前时保留——回退到旧构建后任何一次保存都删掉新版本加的键，
        // 再升级回来该项被重置。取迁移**之后**的数据：迁移改名 / 删除的旧键不会被写回来。
        store.future_unknown = if migrated.future {
            migrated.leftover
        } else {
            collect_unknown_settings(&migrated.data)
        };
        // IR-D-21：嵌套一层——`counterModes` 里新版本新增的计数器 id 同样保留
        store.counter_modes_unknown = collect_unknown_counter_modes(&migrated.data);

        // best-effort 回写：磁盘写不动时降级运行，而不是让应用起不来（P2-18）
        let needs_write = fresh || migrated.migrated || store.has_plaintext_secret();
        if needs_write && !store.load_failed {
            if let Err(e) = store.save() {
                store.initial_save_error = Some(e.to_string());
                store.initial_save_error_at = Some(now_ms);
                tracing::warn!("[settings] 首次回写失败，按内存运行：{e}");
            }
        }
        if store.load_failed {
            tracing::warn!("[settings] 读失败，按默认值运行且禁止落盘");
        }
        store
    }

    /// 坏档自动备份为 `.corrupt-<ts>` 并回退默认值（TS `readJsonObjectSafe` 语义）。
    fn read_json_object_safe(&mut self, fresh: bool, now_ms: i64) -> Map<String, Value> {
        if fresh {
            return Map::new();
        }
        // CR-31：按字节读 + 有损解码。GBK 记事本存过的文件以前在这里报 InvalidData，
        // 整个会话拒写设置（TS 是有损解码，属移植回归）。
        let read = match hm_data::fs::read_text_file_with_retry(&self.file) {
            Ok(read) => read,
            Err(e) => {
                self.load_failed = true;
                self.load_failed_at = Some(now_ms);
                tracing::warn!("[settings] 读 settings.json 失败：{e}");
                return Map::new();
            }
        };
        match serde_json::from_str::<Value>(&read.text) {
            Ok(Value::Object(m)) => {
                if read.lossy {
                    self.note_lossy_read(now_ms);
                }
                m
            }
            _ => {
                // CR-39：共享的 backup_corrupt——备份名与 TS 一致（`settings.json.corrupt-<ts>`，
                // 以前是 `settings.corrupt-<ts>`），且同一目标只留最新 5 份
                self.corrupt_at = Some(now_ms);
                match hm_data::fs::backup_corrupt(&self.file, &hm_data::clock::Clock::Fixed(now_ms))
                {
                    Some(backup) => {
                        self.corrupt_backup =
                            backup.file_name().map(|n| n.to_string_lossy().into_owned());
                    }
                    None => {
                        // 没有成功备份时内存是默认值、原文件仍在：后续 set() 必须拒写
                        tracing::warn!("[settings] 坏档备份失败");
                        self.load_failed = true;
                        self.load_failed_at = Some(now_ms);
                    }
                }
                Map::new()
            }
        }
    }

    /// 有损读入（非法 UTF-8）：原始字节复制留底，状态页记 `corrupt`；留底失败则本次拒写。
    fn note_lossy_read(&mut self, now_ms: i64) {
        self.corrupt_at = Some(now_ms);
        self.corrupt_detail = Some(hm_data::fs::INVALID_UTF8_DETAIL);
        match hm_data::fs::copy_corrupt(&self.file, &hm_data::clock::Clock::Fixed(now_ms)) {
            Some(backup) => {
                self.corrupt_backup = backup.file_name().map(|n| n.to_string_lossy().into_owned());
            }
            None => {
                tracing::warn!("[settings] 非 UTF-8 设置文件留底失败，本次会话拒写");
                self.load_failed = true;
                self.load_failed_at = Some(now_ms);
            }
        }
    }

    fn has_plaintext_secret(&self) -> bool {
        SECRET_KEYS.iter().any(|k| {
            self.data
                .get(*k)
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty())
                && !self
                    .persisted_secrets
                    .get(*k)
                    .is_some_and(|p| p.starts_with(KEYRING_SECRET_PREFIX))
        })
    }

    /// 当前设置的磁盘形状（含明文密钥）。
    #[must_use]
    pub fn raw(&self) -> &Map<String, Value> {
        &self.data
    }

    /// 转成业务类型。字段缺失 / 类型不符时回落 [`AppSettings::default`]（不应发生：
    /// `data` 是「默认值 + 净化过的磁盘值」）。
    #[must_use]
    pub fn typed(&self) -> AppSettings {
        serde_json::from_value(Value::Object(self.data.clone())).unwrap_or_else(|e| {
            tracing::error!("[settings] 内存设置无法转成 AppSettings：{e}");
            AppSettings::default()
        })
    }

    /// 读一个键（给托盘 / 热键这类只要一两个值的调用方）。
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    /// 读 bool 键；缺失 / 类型不符按 false。
    #[must_use]
    pub fn flag(&self, key: &str) -> bool {
        self.data.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// U2（外审 review-41c644fd，用户裁定 §10）：首启引导第 4 步预览悬浮层期间**临时解锁**穿透，好让新用户
    /// 拖动 / 调整面板（新装出厂锁定，D-6）。
    ///
    /// 条件：落盘值是锁定、引导未完成（`onboardingDone` 假）、总开关与预览都开着、本会话没有显式写过锁定键。
    /// r15 R13 再加两条：预览是**本次运行里**打开的（盘上遗留的 `overlayPreview: true` 不算，重启即收回），且此后
    /// 没进过真实对局、眼下也不在对局中（[`Self::note_real_game`]）——用户关掉引导卡没点「不再显示」、从状态页开着
    /// 预览进了对局，悬浮层不会一直解锁。
    /// **只在读侧生效、从不写盘**：预览关掉、引导完成或「不再显示」、总开关关掉，同一次写入之后条件即不成立，
    /// 恢复原锁定态；应用退出 / 崩溃 / 强退时盘上始终是原来的 `clickThroughLocked: true`，不会留成解锁。
    /// 读穿透的各处（窗口穿透下发、穿透轮询、悬浮层阶段机开关、状态页、托盘勾选、下发渲染层的设置分片）
    /// 一律经 [`SettingsStore::click_through_locked`]，两种悬浮层引擎（TS / WASM）读的都是分片里的生效值。
    #[must_use]
    pub fn onboarding_preview_unlocked(&self) -> bool {
        self.flag("clickThroughLocked")
            && !self.preview_unlock_released
            && !self.flag("onboardingDone")
            && self.flag("overlayEnabled")
            && self.flag("overlayPreview")
            && self.preview_armed
            && !self.in_real_game
    }

    /// r15 R13：宿主报「真实对局进行中」的电平（引擎发布的 `in_game`），可每拍重复调。开局（假 → 真）收回首启预览的
    /// 临时解锁：本次预览作废，要再解锁得重新打开预览；对局中即使开预览也不解锁。
    ///
    /// 返回生效锁定态（[`Self::click_through_locked`]）是否因此变了——变了调用方要重建托盘勾选、重发设置分片
    /// （这里已递增修订号）；穿透轮询每拍读生效值，自己会跟上。
    pub fn note_real_game(&mut self, in_game: bool) -> bool {
        if self.in_real_game == in_game {
            return false;
        }
        let before = self.click_through_locked();
        self.in_real_game = in_game;
        if in_game {
            self.preview_armed = false;
        }
        let changed = before != self.click_through_locked();
        if changed {
            self.touch();
        }
        changed
    }

    /// 生效的穿透锁定态：落盘的 `clickThroughLocked` 叠首启预览的临时解锁（[`Self::onboarding_preview_unlocked`]）。
    #[must_use]
    pub fn click_through_locked(&self) -> bool {
        self.flag("clickThroughLocked") && !self.onboarding_preview_unlocked()
    }

    /// 读字符串键。
    #[must_use]
    pub fn text(&self, key: &str) -> &str {
        self.data.get(key).and_then(Value::as_str).unwrap_or("")
    }

    /// 文件存在但读失败：本次会话拒写。
    #[must_use]
    pub fn read_failed(&self) -> bool {
        self.load_failed
    }

    /// 构造期回写失败的原因；成功 / 未发生回写时 `None`（P2-18）。
    #[must_use]
    pub fn persist_error(&self) -> Option<&str> {
        self.initial_save_error.as_deref()
    }

    /// 盘上仍有 Electron safeStorage 密文（本实现解不开，需用户重填）。
    #[must_use]
    pub fn secret_migration_pending(&self) -> bool {
        self.secret_migration_pending
    }

    /// `key`（`SECRET_KEYS` 之一）当前的缺失原因（IR-D-06）；密钥本来就没填过（或已可用）
    /// 时缺省。用户经 [`SettingsStore::set`] 成功重填后清除。
    #[must_use]
    pub fn secret_issue(&self, key: &str) -> Option<SecretIssueKind> {
        self.secret_issues.get(key).copied()
    }

    /// 加载时 `settings.json` 是否不存在（全新安装）；已有文件时恒为 false（IR-D-05）。
    #[must_use]
    pub fn fresh(&self) -> bool {
        self.is_fresh
    }

    /// 密钥后端名（进诊断包）。
    #[must_use]
    pub fn secret_backend(&self) -> &'static str {
        self.secrets.backend()
    }

    /// 存档问题（TS `issues()`）。
    #[must_use]
    pub fn issues(&self) -> Vec<SettingsIssue> {
        let mut out = Vec::new();
        if self.corrupt_at.is_some() {
            out.push(SettingsIssue {
                kind: "corrupt",
                ts: self.corrupt_at.unwrap_or(0),
                detail: self.corrupt_detail.map(str::to_string),
                backup: self.corrupt_backup.clone(),
            });
        }
        if self.load_failed {
            out.push(SettingsIssue {
                kind: "read-error",
                ts: self.load_failed_at.unwrap_or(0),
                detail: Some(SETTINGS_LOAD_FAILED.to_string()),
                backup: None,
            });
        }
        if let Some(detail) = self.initial_save_error.clone() {
            out.push(SettingsIssue {
                kind: "persist-failed",
                ts: self.initial_save_error_at.unwrap_or(0),
                detail: Some(detail),
                backup: None,
            });
        }
        out
    }

    /// 同步写（TS `set`）：先把待写的几何补丁合并进去，失败回滚内存并返回 `Err`。
    ///
    /// 就地做 IO（启动期 / 测试用）。`Ctx` 里的设置一律走 [`crate::context::AppContext::write_settings`]：
    /// 锁内 [`SettingsStore::stage_set`]、锁外 [`SettingsWrite::run`]、回锁 [`SettingsStore::finish_write`]（C1-06）。
    ///
    /// # Errors
    ///
    /// 读失败会话拒写 / 凭据管理器或原子写失败（内存已回滚）。
    pub fn set(&mut self, patch: &Map<String, Value>) -> Result<(), SettingsError> {
        let done = self.stage_set(patch).run();
        self.finish_write(done, crate::logging::now_ms())
    }

    /// 锁内的那一半（C1-06）：补丁合进内存（含待写的几何合并结果），备好落盘作业。
    ///
    /// 不做 IO；作业交给 [`SettingsWrite::run`] 在 `Ctx` 锁外跑，结论再交回
    /// [`SettingsStore::finish_write`]（失败时按作业里记下的回滚点逐键回滚）。
    pub fn stage_set(&mut self, patch: &Map<String, Value>) -> SettingsWrite {
        let deferred_was_pending = self.deferred_pending;
        self.deferred_pending = false;
        let previous_dirty = self.dirty_secrets.clone();
        for key in SECRET_KEYS {
            if patch.contains_key(key) {
                self.dirty_secrets.insert(key.to_string(), ());
            }
        }
        // U2：临时解锁期间显式写锁定键 = 用户自己定了，此后按落盘值（写的是与落盘相同的 true 也算）
        if patch.contains_key("clickThroughLocked") && self.onboarding_preview_unlocked() {
            self.preview_unlock_released = true;
        }
        // r15 R13：本次运行里打开预览才算数（关掉即撤销；写失败回滚成关时条件里的 `overlayPreview` 自然不成立）
        if let Some(on) = patch.get("overlayPreview").and_then(Value::as_bool) {
            self.preview_armed = on;
        }
        let version = self.data.get("settingsVersion").cloned();
        let mut keys = Vec::with_capacity(patch.len());
        for (k, v) in patch {
            let before = self.data.insert(k.clone(), v.clone());
            keys.push((k.clone(), before, v.clone()));
        }
        if let Some(v) = version {
            self.data.insert("settingsVersion".to_string(), v);
        }
        self.touch();
        self.write_job(Some(SetRollback {
            keys,
            previous_dirty,
            deferred_was_pending,
        }))
    }

    /// 高频几何写入的合并入口（M6，TS `setDeferred`）：只改内存并置位待写。
    ///
    /// 真正的 400 ms 防抖定时器由调用方（`ipc::core`）起——丢掉最后一次面板位置无所谓，
    /// 卡住命令线程才是真问题。
    pub fn set_deferred(&mut self, patch: &Map<String, Value>) {
        if self.load_failed {
            return;
        }
        let version = self.data.get("settingsVersion").cloned();
        for (k, v) in patch {
            self.data.insert(k.clone(), v.clone());
        }
        if let Some(v) = version {
            self.data.insert("settingsVersion".to_string(), v);
        }
        self.touch();
        self.deferred_pending = true;
    }

    /// 有没有待写的合并结果。
    #[must_use]
    pub fn deferred_pending(&self) -> bool {
        self.deferred_pending
    }

    /// 退出 / 备份前把待写结果落盘；无待写时是空操作。失败记账并保留待写状态，供后续冲刷重试。
    ///
    /// B4-17：失败记下时刻（状态页不再显示 ts=0）、成功清掉错误（TS 异步合并写同口径）——
    /// 旧实现一次瞬时失败后「设置落盘失败」一直挂到下一次显式 `set`。
    ///
    /// 就地做 IO；`Ctx` 里的设置走 [`crate::context::AppContext::flush_settings`]（C1-06）。
    pub fn flush(&mut self) {
        self.flush_at(crate::logging::now_ms());
    }

    /// [`SettingsStore::flush`] 的可注入时刻版。
    pub fn flush_at(&mut self, now_ms: i64) {
        if let Some(job) = self.stage_flush() {
            let done = job.run();
            // 失败已在 finish_write 里记账（B4-17），这里没有别的可做
            let _ = self.finish_write(done, now_ms);
        }
    }

    /// 锁内的那一半（C1-06）：有待写的几何合并结果就备成落盘作业，没有返回 `None`。
    pub fn stage_flush(&mut self) -> Option<SettingsWrite> {
        if !self.deferred_pending {
            return None;
        }
        self.deferred_pending = false;
        Some(self.write_job(None))
    }

    /// 把此刻的内存形态抄进一份落盘作业（持锁时间只花在克隆上）。
    fn write_job(&self, rollback: Option<SetRollback>) -> SettingsWrite {
        SettingsWrite {
            file: self.file.clone(),
            secrets: Arc::clone(&self.secrets),
            data: self.data.clone(),
            future_unknown: self.future_unknown.clone(),
            counter_modes_unknown: self.counter_modes_unknown.clone(),
            persisted_secrets: self.persisted_secrets.clone(),
            dirty_secrets: self.dirty_secrets.clone(),
            synced_secrets: self.synced_secrets.clone(),
            load_failed: self.load_failed,
            rollback,
        }
    }

    /// 回锁记账（C1-06）：成功时记下密钥的磁盘形态、清掉这次写进去的脏标记与落盘错误；
    /// 失败时 `set` 作业逐键回滚内存（只回滚仍是本次写入值的键，作业在锁外期间别处改过的不动），
    /// `flush` 作业保留待写状态并记账，供下一次冲刷重试。返回这次写的结论。
    ///
    /// # Errors
    ///
    /// 作业的落盘失败原样返回。
    pub fn finish_write(
        &mut self,
        done: SettingsWriteDone,
        now_ms: i64,
    ) -> Result<(), SettingsError> {
        let SettingsWriteDone {
            result,
            rollback,
            written_dirty,
            unsynced,
        } = done;
        // IR-D-20：后端被改写又没能补偿的密钥，下一次保存必须按内存值重写
        for key in &unsynced {
            self.synced_secrets.remove(key);
        }
        match result {
            Ok(written) => {
                self.commit_written(written, &written_dirty);
                self.initial_save_error = None;
                self.initial_save_error_at = None;
                Ok(())
            }
            Err(e) => {
                match rollback {
                    Some(rb) => {
                        for (k, before, written) in rb.keys {
                            if self.data.get(&k) != Some(&written) {
                                continue;
                            }
                            match before {
                                Some(v) => {
                                    self.data.insert(k, v);
                                }
                                None => {
                                    self.data.shift_remove(&k);
                                }
                            }
                        }
                        self.dirty_secrets = rb.previous_dirty;
                        if rb.deferred_was_pending {
                            self.deferred_pending = true;
                        }
                        self.touch();
                    }
                    None => {
                        self.deferred_pending = true;
                        self.initial_save_error = Some(e.to_string());
                        self.initial_save_error_at = Some(now_ms);
                        tracing::warn!("[settings] flush 失败：{e}");
                    }
                }
                Err(e)
            }
        }
    }

    /// 成功落盘后的密钥记账。
    fn commit_written(
        &mut self,
        (next_secrets, next_synced): WrittenSecrets,
        written_dirty: &BTreeMap<String, ()>,
    ) {
        for (k, v) in next_secrets {
            self.persisted_secrets.insert(k, v);
        }
        self.synced_secrets = next_synced;
        // IR-D-06：用户在这次落盘里主动改过这个密钥（哪怕改成空串主动清空）就清掉缺失提示——
        // 旧的「缺失」是相对旧值说的，用户已经给出新答案，不该继续挂着过时的告警。
        for k in written_dirty.keys() {
            self.secret_issues.remove(k);
        }
        self.dirty_secrets
            .retain(|k, _| !written_dirty.contains_key(k));
    }

    /// 就地落盘（启动期的机会主义回写用）：失败不回滚、不记账，由调用方处理。
    fn save(&mut self) -> Result<(), SettingsError> {
        let done = self.write_job(None).run();
        // IR-D-20：后端被改写又没能补偿的密钥，下一次保存按内存值重写
        for key in &done.unsynced {
            self.synced_secrets.remove(key);
        }
        let written = done.result?;
        self.commit_written(written, &done.written_dirty);
        Ok(())
    }

    /// 下发给渲染层的设置（密钥脱敏）。
    #[must_use]
    pub fn redacted(&self) -> Value {
        redact_settings(Value::Object(self.data.clone()))
    }

    /// 内存设置的修订号：内容每变一次（含写失败回滚）递增。
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// `settings` 分片：`(revision, 脱敏副本)`，按 revision 记忆化（C1-08）。
    ///
    /// 旧实现每帧 [`SettingsStore::redacted`]（整份克隆 + 脱敏）再序列化取指纹，都在 `Ctx` 锁内；
    /// 现在设置没变时直接复用同一个 `Arc`，revision 就是分片版本号，JSON 由广播器按版本懒序列化。
    pub fn redacted_shard(&mut self) -> (u64, std::sync::Arc<Value>) {
        if let Some((rev, value)) = &self.redacted_memo {
            if *rev == self.revision {
                return (*rev, std::sync::Arc::clone(value));
            }
        }
        let mut value = self.redacted();
        // U2：分片里给生效值（两种悬浮层引擎都读 `settings.clickThroughLocked`）；条件只随设置写入变，
        // 每次写入都会递增 revision，记忆化照常成立
        if self.onboarding_preview_unlocked() {
            if let Some(obj) = value.as_object_mut() {
                obj.insert("clickThroughLocked".to_string(), Value::Bool(false));
            }
        }
        let value = std::sync::Arc::new(value);
        self.redacted_memo = Some((self.revision, std::sync::Arc::clone(&value)));
        (self.revision, value)
    }
}

/// 状态页 / 首启引导的设置读取口（WP-2C W3 / P3-1）：`StatusFlags::from_settings` 与
/// `StatusPageSettings::from_settings` 下沉到 hm-domain 后改为泛型 `S: SettingsView`，这里转调同名固有方法
/// （`click_through_locked` 是叠首启预览临时解锁后的生效值）。
impl hm_domain::status_input::SettingsView for SettingsStore {
    fn get(&self, key: &str) -> Option<&Value> {
        SettingsStore::get(self, key)
    }

    fn flag(&self, key: &str) -> bool {
        SettingsStore::flag(self, key)
    }

    fn text(&self, key: &str) -> &str {
        SettingsStore::text(self, key)
    }

    fn click_through_locked(&self) -> bool {
        SettingsStore::click_through_locked(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        counter_modes_setting_value, couple_tray_patch, default_settings_map,
        sanitize_settings_patch, FileSecretStore, SecretIssueKind, SettingsStore,
        CURRENT_SETTINGS_VERSION, SECRET_PLACEHOLDER, SETTING_SCHEMA,
    };
    use serde_json::{json, Map, Value};

    fn patch(v: Value) -> Map<String, Value> {
        sanitize_settings_patch(&v)
    }

    /// 当前格式的像素位置：拖动 / 拉伸提交写的「像素 + 锚点」。
    fn anchored_pos(x: i64, y: i64) -> Value {
        json!({ "x": x, "y": y, "anchor": { "h": "left", "x": 0.25, "y": 0.5 } })
    }

    /// A10 白名单：凭据只有一个构造点（安全不变量，按整个 crate 扫描、不写死文件名；§3.1 建议日后挪 xtask / clippy `disallowed-methods`）。
    /// IR2-J-17：`keyring::Entry` 在 hm-app 里只有一个构造点（`secrets::KeyringStore`），
    /// 设置那一侧委托过去；两侧服务名同源。（原「Target Name 注释写对形态」的注释文本锁 A10 已删。）
    #[test]
    fn keyring_entries_are_built_in_one_place() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("读 src").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let needle = concat!("keyring::Entry", "::new(");
        let hits: Vec<String> = files
            .iter()
            .filter_map(|p| {
                let n = std::fs::read_to_string(p)
                    .expect("读源文件")
                    .matches(needle)
                    .count();
                (n > 0).then(|| format!("{}×{n}", p.display()))
            })
            .collect();
        assert_eq!(hits.len(), 1, "keyring::Entry 的构造点：{hits:?}");
        assert!(hits[0].contains("secrets.rs×1"), "{hits:?}");
        assert_eq!(
            crate::paths::PRODUCT_NAME,
            crate::secrets::KEYRING_SERVICE,
            "两侧服务名同源"
        );
    }

    /// WP-3A（D-7）：带锚点的位置经 IPC 写入 → 落盘 → 重启读回，`typed()` 拿得到同一个锚点；
    /// E-Q6：只有像素、没有锚点的位置读盘时整项非法，回落出厂哨兵，下次落盘写的也是哨兵。
    #[test]
    fn anchored_pos_survives_restart_and_pixel_only_pos_falls_back_to_sentinel() {
        use hm_core::types::{OverlayAnchor, OverlayAnchorEdge};
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            serde_json::to_string(&serde_json::json!({
                "settingsVersion": super::CURRENT_SETTINGS_VERSION,
                "overlayPosDeck": { "x": 1500, "y": 200 },
                "overlayPosOpp": { "x": 40, "y": 90 },
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let load = || {
            super::SettingsStore::load(
                file.clone(),
                Box::new(super::FileSecretStore::new(dir.path())),
                0,
            )
        };
        let mut store = load();
        let typed = store.typed();
        for pos in [&typed.overlay_pos_deck, &typed.overlay_pos_opp] {
            assert_eq!(
                (pos.x, pos.y, pos.anchor.as_ref()),
                (-1.0, -1.0, None),
                "只有像素：回落出厂哨兵"
            );
        }
        let patch = super::sanitize_settings_patch(&serde_json::json!({
            "overlayPosDeck": { "x": 1500, "y": 200, "anchor": { "h": "right", "x": 0.0729, "y": 0.18519 } },
        }));
        store.set(&patch).expect("写盘");
        let again = load();
        let typed = again.typed();
        assert_eq!(
            typed.overlay_pos_deck.anchor,
            Some(OverlayAnchor {
                h: OverlayAnchorEdge::Right,
                x: 0.0729,
                y: 0.18519,
            })
        );
        assert_eq!(
            (typed.overlay_pos_deck.x, typed.overlay_pos_deck.y),
            (1500.0, 200.0)
        );
        let on_disk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读回"))
                .expect("合法 JSON");
        let opp = &on_disk["overlayPosOpp"];
        assert_eq!(
            (opp["x"].as_f64(), opp["y"].as_f64(), opp.get("anchor")),
            (Some(-1.0), Some(-1.0), None),
            "只有像素的旧值不再写回：{opp}"
        );
    }

    /// 经 IPC 写进去的整数设置必须能被 `typed()` 读回来（引擎的追踪器靠它）。
    #[test]
    fn patched_integer_settings_survive_typed() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut store = super::SettingsStore::load(
            dir.path().join("settings.json"),
            Box::new(super::FileSecretStore::new(dir.path())),
            0,
        );
        let patch = super::sanitize_settings_patch(&serde_json::json!({
            "onboardingStep": 4,
            "httpOverlayPort": 9700,
            "overlayOpacity": 0.8,
        }));
        assert_eq!(patch["onboardingStep"], serde_json::json!(4));
        store.set(&patch).expect("写盘");
        let typed = store.typed();
        assert_eq!(typed.onboarding_step, 4);
        assert_eq!(typed.http_overlay_port, 9700);
        assert!((typed.overlay_opacity - 0.8).abs() < 1e-9);
        // 落盘字节也不能出现 `4.0`
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("读回");
        assert!(text.contains("\"onboardingStep\": 4"), "{text}");
    }

    /// E1-10：设置用的密钥文件回落（`FileSecretStore`）写出来必须是 0600。旧实现走设置的原子写
    /// （`File::create`，0666 去掉 umask，本机得 0664），把 0600 的 secrets.json 整个替换掉。
    #[cfg(unix)]
    #[test]
    fn settings_secret_file_is_owner_only() {
        use super::SecretStore as _;
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("临时目录");
        let store = FileSecretStore::new(dir.path());
        store.set("obsPassword", "pw").expect("写");
        let mode = std::fs::metadata(dir.path().join("secrets.json"))
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "secrets.json 必须是 0600，实得 {:o}",
            mode & 0o777
        );
        assert_eq!(
            store.get("obsPassword").expect("get").as_deref(),
            Some("pw")
        );
    }

    /// E1-10：设置与集成（覆盖页 token）两套门面读改写的是同一个 secrets.json：
    /// 共用一套文件实现与进程内互斥，并发写各自的键互不覆盖。
    #[test]
    fn settings_and_integration_secret_facades_do_not_clobber_each_other() {
        use super::SecretStore as _;
        use crate::secrets::{FileStore, SecretStore as _};
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().to_path_buf();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let a = {
            let (path, barrier) = (path.clone(), std::sync::Arc::clone(&barrier));
            std::thread::spawn(move || {
                let store = FileSecretStore::new(&path);
                barrier.wait();
                for i in 0..40 {
                    store.set(&format!("s{i}"), "x").expect("settings 写");
                }
            })
        };
        let b = {
            let (path, barrier) = (path.clone(), std::sync::Arc::clone(&barrier));
            std::thread::spawn(move || {
                let store = FileStore::in_dir(&path);
                barrier.wait();
                for i in 0..40 {
                    store.set(&format!("i{i}"), "y").expect("integrations 写");
                }
            })
        };
        a.join().expect("线程 a");
        b.join().expect("线程 b");
        let store = FileSecretStore::new(&path);
        for i in 0..40 {
            assert_eq!(
                store.get(&format!("s{i}")).unwrap().as_deref(),
                Some("x"),
                "s{i} 丢了"
            );
            assert_eq!(
                store.get(&format!("i{i}")).unwrap().as_deref(),
                Some("y"),
                "i{i} 丢了"
            );
        }
    }

    /// WP-4C（F1-05，R2）：老 settings.json 没有置顶三键 → 补默认（空表 / 不记住）；
    /// 写进去再重开原样读回。
    #[test]
    fn bg_pins_persist_and_old_files_default() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "lang": "zh-CN"
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        let typed = s.typed();
        assert!(typed.bg_pinned_minions.is_empty(), "老文件补默认空表");
        assert!(typed.bg_pinned_races.is_empty());
        assert!(!typed.bg_pins_remember, "缺省只在本局有效");
        s.set(&patch(json!({
            "bgPinsRemember": true,
            "bgPinnedMinions": ["BG_A", "BG_B"],
            "bgPinnedRaces": ["MECH"],
        })))
        .expect("写盘");
        let reopened = store_in(dir.path());
        let typed = reopened.typed();
        assert!(typed.bg_pins_remember);
        assert_eq!(
            typed.bg_pinned_minions,
            vec!["BG_A".to_string(), "BG_B".to_string()]
        );
        assert_eq!(typed.bg_pinned_races, vec!["MECH".to_string()]);
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("读回");
        let v: Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(v["bgPinnedMinions"], json!(["BG_A", "BG_B"]));
        assert_eq!(v["bgPinsRemember"], json!(true));
    }

    /* ───────────── SettingsStore 的文件行为 ───────────── */

    fn store_in(dir: &std::path::Path) -> SettingsStore {
        SettingsStore::load(
            dir.join("settings.json"),
            Box::new(FileSecretStore::new(dir)),
            1_700_000_000_000,
        )
    }

    /// r15 U3：托盘两项的四种组合。只有「不常驻 + 关窗最小化」非法，按补丁意图纠正。
    #[test]
    fn couple_tray_patch_fixes_only_the_hidden_window_without_tray_combo() {
        let run = |cur: Value, p: Value| {
            let Value::Object(cur) = cur else {
                unreachable!("夹具是对象")
            };
            let mut p = patch(p);
            couple_tray_patch(&cur, &mut p);
            p
        };
        // 1. 关常驻（关窗最小化原本开着）→ 补 minimizeToTray = false
        assert_eq!(
            run(
                json!({"trayResident": true, "minimizeToTray": true}),
                json!({"trayResident": false})
            ),
            patch(json!({"trayResident": false, "minimizeToTray": false}))
        );
        // 2. 不常驻时打开关窗最小化 → 跟着补 trayResident = true
        assert_eq!(
            run(
                json!({"trayResident": false, "minimizeToTray": false}),
                json!({"minimizeToTray": true})
            ),
            patch(json!({"trayResident": true, "minimizeToTray": true}))
        );
        // 3. 两键同在一个补丁且非法 → 以关常驻为准
        assert_eq!(
            run(
                json!({"trayResident": true, "minimizeToTray": true}),
                json!({"trayResident": false, "minimizeToTray": true})
            ),
            patch(json!({"trayResident": false, "minimizeToTray": false}))
        );
        // 4. 合法组合原样不动：常驻 + 退出、常驻 + 最小化、不常驻 + 退出、无关键
        for (cur, p) in [
            (
                json!({"trayResident": true, "minimizeToTray": true}),
                json!({"minimizeToTray": false}),
            ),
            (
                json!({"trayResident": true, "minimizeToTray": false}),
                json!({"minimizeToTray": true}),
            ),
            (
                json!({"trayResident": true, "minimizeToTray": false}),
                json!({"trayResident": false}),
            ),
            (
                json!({"trayResident": false, "minimizeToTray": false}),
                json!({"showGrave": false}),
            ),
        ] {
            let expected = patch(p.clone());
            assert_eq!(run(cur, p), expected, "合法组合不该被改");
        }
        // 两边都缺键按出厂值（都开）：只关常驻也要连带关关窗最小化
        assert_eq!(
            run(json!({}), json!({"trayResident": false})),
            patch(json!({"trayResident": false, "minimizeToTray": false}))
        );
    }

    /// r15 U3：读盘遗留的非法组合（手改文件 / 回退旧构建）加载时同样纠正，不出现无处可回的隐藏窗口。
    #[test]
    fn load_corrects_stored_tray_combo_without_resident_tray() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string_pretty(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "trayResident": false,
                "minimizeToTray": true,
                "startMinimized": true
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let s = store_in(dir.path());
        assert!(!s.flag("trayResident"), "用户关掉的常驻原样保留");
        assert!(
            !s.flag("minimizeToTray"),
            "无托盘时关窗最小化被纠正为 false"
        );
        assert!(
            s.flag("startMinimized"),
            "startMinimized 原值保留，运行期因关窗最小化为 false 不生效"
        );
    }

    #[test]
    fn fresh_install_writes_defaults_once() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = store_in(dir.path());
        assert!(!s.read_failed());
        assert!(s.persist_error().is_none());
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("已落盘");
        let v: Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(v["settingsVersion"], json!(CURRENT_SETTINGS_VERSION));
        assert_eq!(v["minimizeToTray"], json!(true), "2026-09-19 缺省翻到 true");
        assert_eq!(v["uiMode"], json!("normal"), "全新安装是普通模式");
    }

    /// D-6（WP-3A）：全新安装首启即锁定穿透；已有文件原样保留（R2），缺键的老文件回落出厂值。
    #[test]
    fn first_run_locks_click_through_but_existing_files_keep_their_value() {
        // 1. 全新安装：锁定，且随首次回写落盘（下次启动读的是用户值，不再算首启）
        let fresh = tempfile::tempdir().expect("临时目录");
        let s = store_in(fresh.path());
        assert!(s.flag("clickThroughLocked"), "D-6：首启默认锁定穿透");
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
        )
        .expect("合法 JSON");
        assert_eq!(on_disk["clickThroughLocked"], json!(true));
        let mut again = store_in(fresh.path());
        assert!(again.flag("clickThroughLocked"));
        // 用户解锁后重启：文件已存在，首启口径不得再次生效
        again
            .set(&patch(json!({"clickThroughLocked": false})))
            .expect("写盘");
        assert!(!store_in(fresh.path()).flag("clickThroughLocked"));

        // 2. 老用户显式 false：原样保留
        let old = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            old.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "clickThroughLocked": false,
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        assert!(
            !store_in(old.path()).flag("clickThroughLocked"),
            "R2：老用户的 false 不被首启口径覆盖"
        );

        // 3. 老文件缺这个键：不是新安装，回落出厂值 false
        let legacy = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            legacy.path().join("settings.json"),
            serde_json::to_string(&json!({"lang": "zh-CN", "overlayOpacity": 0.8}))
                .expect("序列化"),
        )
        .expect("写夹具");
        assert!(
            !store_in(legacy.path()).flag("clickThroughLocked"),
            "缺键的老文件不是新安装"
        );

        // 4. 出厂值本身不动（与 TS defaultSettings 对拍的冻结参照）
        assert_eq!(default_settings_map()["clickThroughLocked"], json!(false));
        assert_eq!(
            super::first_run_overrides().get("clickThroughLocked"),
            Some(&json!(true))
        );
    }

    /// U2：首启引导预览期间临时解锁——只改读侧（生效值 / 下发分片），盘上始终是锁定；预览关掉 / 引导完成 /
    /// 总开关关掉即恢复；重启（含崩溃 / 强退）后盘上仍是锁定；临时解锁期间显式写锁定键后以落盘值为准。
    #[test]
    fn onboarding_preview_unlocks_temporarily_without_touching_disk() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let disk = |d: &std::path::Path| -> Value {
            serde_json::from_str(&std::fs::read_to_string(d.join("settings.json")).expect("已落盘"))
                .expect("合法 JSON")
        };
        let shard_locked =
            |s: &mut SettingsStore| s.redacted_shard().1["clickThroughLocked"].clone();
        assert!(s.click_through_locked(), "新装锁定（D-6）");
        assert!(!s.flag("onboardingDone"));
        s.set(&patch(
            json!({"overlayEnabled": true, "overlayPreview": true}),
        ))
        .expect("写盘");
        assert!(s.onboarding_preview_unlocked());
        assert!(!s.click_through_locked(), "预览期间临时解锁");
        assert_eq!(shard_locked(&mut s), json!(false), "下发分片给生效值");
        assert!(s.flag("clickThroughLocked"), "落盘值不动");
        assert_eq!(disk(dir.path())["clickThroughLocked"], json!(true));
        // 强退 / 崩溃：不经任何收尾直接重读，盘上仍锁定；r15 R13：预览位还开着，但不是这次运行里打开的，不再临时解锁
        let reopened = store_in(dir.path());
        assert!(reopened.flag("clickThroughLocked"));
        assert!(reopened.flag("overlayPreview"), "预览位照常落盘");
        assert!(reopened.click_through_locked(), "重启收回临时解锁");
        // 关掉预览：恢复锁定
        s.set(&patch(json!({"overlayPreview": false})))
            .expect("写盘");
        assert!(s.click_through_locked());
        assert_eq!(shard_locked(&mut s), json!(true));
        // 引导完成 / 不再显示：即使预览还开着也恢复锁定
        s.set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        s.set(&patch(json!({"onboardingDone": true})))
            .expect("写盘");
        assert!(s.click_through_locked());
        // 总开关关掉同样恢复
        s.set(&patch(json!({"onboardingDone": false})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        assert!(s.click_through_locked());
        // 临时解锁期间显式锁定（值与落盘相同也算）：此后以落盘值为准，不再临时解锁
        s.set(&patch(json!({"overlayEnabled": true})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        s.set(&patch(json!({"clickThroughLocked": true})))
            .expect("写盘");
        assert!(s.click_through_locked(), "用户显式锁定生效");
        assert_eq!(shard_locked(&mut s), json!(true));
        // 老用户自己解过锁：不受影响
        s.set(&patch(json!({"clickThroughLocked": false})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        assert!(!s.onboarding_preview_unlocked());
    }

    /// r15 R13：临时解锁只在预览真的在进行时生效——重启后盘上遗留的预览位不算，要重新打开预览；真实对局开局即收回，
    /// 对局中开预览也不解锁，散局后要再打开一次预览。U2 原意不变：引导第 4 步打开预览就能拖。
    #[test]
    fn preview_unlock_ends_at_restart_and_real_game() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let shard_locked =
            |s: &mut SettingsStore| s.redacted_shard().1["clickThroughLocked"].clone();
        s.set(&patch(
            json!({"overlayEnabled": true, "overlayPreview": true}),
        ))
        .expect("写盘");
        assert!(!s.click_through_locked(), "引导第 4 步打开预览：临时解锁");
        assert!(!s.note_real_game(false), "电平没变是空操作");
        // 1. 应用重启：盘上预览位还开着，但不是本次运行打开的
        let mut reopened = store_in(dir.path());
        assert!(reopened.flag("overlayPreview"));
        assert!(reopened.click_through_locked(), "重启收回");
        assert_eq!(shard_locked(&mut reopened), json!(true));
        reopened
            .set(&patch(json!({"overlayPreview": false})))
            .expect("写盘");
        reopened
            .set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(
            !reopened.click_through_locked(),
            "重新打开预览即恢复临时解锁"
        );
        // 2. 真实对局开局：收回，分片跟着变
        assert_eq!(shard_locked(&mut s), json!(false));
        assert!(s.note_real_game(true), "开局收回，生效值变了");
        assert!(s.click_through_locked());
        assert_eq!(shard_locked(&mut s), json!(true), "修订号已递增，分片重算");
        assert!(!s.note_real_game(true), "对局中重复报不再算变化");
        // 对局中再开预览也不解锁
        s.set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(s.click_through_locked(), "对局中不临时解锁");
        // 3. 散局：开局前的那次预览已作废；对局中重新打开的那次在散局后生效
        assert!(s.note_real_game(false), "对局中开过预览：散局后生效");
        assert!(!s.click_through_locked());
        assert!(s.note_real_game(true));
        assert!(!s.note_real_game(false), "开局作废了预览，散局不恢复");
        assert!(s.click_through_locked());
        // 再打开一次预览才恢复；盘上始终锁定
        s.set(&patch(json!({"overlayPreview": false})))
            .expect("写盘");
        s.set(&patch(json!({"overlayPreview": true})))
            .expect("写盘");
        assert!(!s.click_through_locked());
        assert!(s.flag("clickThroughLocked"), "落盘值不动");
    }

    /// IR2-J-12：全新安装不注册任何全局热键（整层开关热键首启为空并随首次回写落盘）；已有文件里的
    /// 热键原样保留，缺键的老文件回落冻结出厂值 Alt+H（用户裁决：只影响新装，不做迁移清空）。
    #[test]
    fn fresh_install_has_no_global_hotkey_but_existing_files_keep_theirs() {
        // 1. 全新安装：七个热键全空，且落盘（下次启动读的是用户值）
        let fresh = tempfile::tempdir().expect("临时目录");
        let s = store_in(fresh.path());
        for key in super::SETTINGS_HOTKEY_KEYS {
            assert_eq!(s.text(key), "", "全新安装不该预设全局热键：{key}");
        }
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
        )
        .expect("合法 JSON");
        assert_eq!(on_disk["hotkeyToggleOverlay"], json!(""));
        let mut again = store_in(fresh.path());
        assert_eq!(again.text("hotkeyToggleOverlay"), "");
        // 用户自己录了热键：重启后照旧，首启口径不再生效
        again
            .set(&patch(json!({"hotkeyToggleOverlay": "Ctrl+Alt+H"})))
            .expect("写盘");
        assert_eq!(
            store_in(fresh.path()).text("hotkeyToggleOverlay"),
            "Ctrl+Alt+H"
        );

        // 2. 老用户已存的 Alt+H：原样保留，不做迁移清空
        let old = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            old.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "hotkeyToggleOverlay": "Alt+H",
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        assert_eq!(store_in(old.path()).text("hotkeyToggleOverlay"), "Alt+H");

        // 3. 缺键的老文件不是新安装：回落冻结出厂值（此前的行为）
        let legacy = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            legacy.path().join("settings.json"),
            serde_json::to_string(&json!({"lang": "zh-CN"})).expect("序列化"),
        )
        .expect("写夹具");
        assert_eq!(store_in(legacy.path()).text("hotkeyToggleOverlay"), "Alt+H");

        // 4. 冻结出厂值本身不动（与 TS defaultSettings 对拍）；首启口径里置空
        assert_eq!(
            default_settings_map()["hotkeyToggleOverlay"],
            json!("Alt+H")
        );
        assert_eq!(
            super::first_run_overrides().get("hotkeyToggleOverlay"),
            Some(&json!(""))
        );
    }

    /// IR-D-05：`fresh()` 必须按「加载时文件是否存在」定死，不能用 `text("lang").is_empty()`
    /// 代替——`data` 在 `load()` 里先铺 `default_settings_map()`（lang 非空），叠盘上的值后
    /// 那个判断恒为假，用它来判断「是不是全新安装」是死代码（app.rs 的 IR-D-05 修复正是踩了
    /// 这个坑）。
    #[test]
    fn fresh_reflects_whether_settings_file_existed_before_load() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = store_in(dir.path());
        assert!(s.fresh(), "settings.json 加载前不存在，必须是 fresh");
        assert!(
            !s.text("lang").is_empty(),
            "默认值铺底后 lang 永远非空——不能拿它判断是不是全新安装"
        );

        // load() 已经把默认值落盘；同一个文件再 load 一次就不该再是 fresh
        let s2 = store_in(dir.path());
        assert!(!s2.fresh(), "文件已存在，不该再被当成全新安装");
    }

    #[test]
    fn old_settings_file_keeps_every_known_key_and_future_unknowns() {
        let dir = tempfile::tempdir().expect("临时目录");
        // 老 v1 文件（无 settingsVersion），带一个我们不认识的键
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string_pretty(&json!({
                "lang": "en-US",
                "minimizeToTray": false,
                "overlayOpacity": 0.7,
                "hotkeyToggleOverlay": "Alt+H",
                "legacyOnlyKey": 42
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let s = store_in(dir.path());
        // 用户显式写过的值原样保留
        assert_eq!(s.text("lang"), "en-US");
        assert!(!s.flag("minimizeToTray"), "老用户的 false 不被新缺省覆盖");
        // r15 U3：不升版本，老文件缺 trayResident 就按出厂值常驻——托盘还在，关窗仍然退出
        assert!(
            s.flag("trayResident"),
            "老文件缺 trayResident 按出厂值 true"
        );
        assert_eq!(s.get("overlayOpacity"), Some(&json!(0.7)));
        // v1→v3 的副作用生效
        assert!(s.flag("onboardingDone"));
        assert_eq!(s.text("uiMode"), "expert");
        assert!(s.flag("cloudStatsEnabled"));
        // 新键补上默认值，一个不少
        assert_eq!(s.raw().len(), SETTING_SCHEMA.len());
        // 当前版本的未知键按 TS 口径丢弃（只有 future 文件才保留）
        assert!(!s.raw().contains_key("legacyOnlyKey"));
        assert!(s.typed().overlay_hide_when_unfocused);
    }

    #[test]
    fn future_version_file_is_not_downgraded() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({"settingsVersion": 99, "brandNewKey": {"a": 1}}))
                .expect("序列化"),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        assert_eq!(s.get("settingsVersion"), Some(&json!(99)));
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["settingsVersion"], json!(99), "不降版本");
        assert_eq!(v["brandNewKey"], json!({"a": 1}), "未知键写回去");
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reset() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
        let s = store_in(dir.path());
        assert!(!s.read_failed(), "备份成功后允许继续落盘");
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "corrupt")
            .expect("有 corrupt");
        assert!(issue.backup.is_some());
        let backups: Vec<_> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(s.text("uiMode"), "normal", "回落默认值");
    }

    #[test]
    fn invalid_utf8_file_is_read_lossily_backed_up_and_writable() {
        // CR-31：GBK 记事本存过的 settings.json 不能让整个会话拒写设置
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let mut body = br#"{"settingsVersion":3,"lang":"en-US","hsLogDir":"D:\\"#.to_vec();
        body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]); // GBK「设置」（不是合法 UTF-8）
        body.extend_from_slice(br#""}"#);
        std::fs::write(&file, &body).expect("写夹具");
        let mut s = store_in(dir.path());
        assert!(!s.read_failed(), "非法 UTF-8 走有损读，不是读失败");
        assert_eq!(s.text("lang"), "en-US", "其余键照读");
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "corrupt")
            .expect("记 issue");
        let backup = dir.path().join(issue.backup.expect("留底"));
        assert_eq!(
            std::fs::read(&backup).expect("读留底"),
            body,
            "原始字节留底"
        );
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("仍可写");
    }

    #[test]
    fn corrupt_backup_uses_ts_naming_and_is_pruned() {
        // CR-39：坏档备份名与 TS 一致（`settings.json.corrupt-<ts>`），且只留最新 5 份
        let dir = tempfile::tempdir().expect("临时目录");
        for ts in 1..=6 {
            std::fs::write(dir.path().join(format!("settings.json.corrupt-{ts}")), "{")
                .expect("旧备份");
        }
        std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
        let s = store_in(dir.path());
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "corrupt")
            .expect("有 corrupt");
        assert_eq!(
            issue.backup.as_deref(),
            Some("settings.json.corrupt-1700000000000")
        );
        let backups: Vec<String> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("settings.json.corrupt-"))
            .collect();
        assert_eq!(backups.len(), 5, "{backups:?}");
    }

    #[test]
    fn stale_temp_files_from_crashed_writes_are_cleaned() {
        // CR-39：共享原子写的临时文件残留（别的进程、超过 1 h）启动时清掉
        let dir = tempfile::tempdir().expect("临时目录");
        let stale = dir.path().join(".settings.json.99999999.deadbeef.tmp");
        std::fs::write(&stale, "{").expect("残留");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .and_then(|f| f.set_modified(old))
            .expect("改 mtime");
        let _s = store_in(dir.path());
        assert!(!stale.exists(), "残留临时文件应被清理");
    }

    #[test]
    fn secrets_go_to_the_store_not_the_json() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        s.set(&patch(json!({"twitchOauth": "oauth:abcdef"})))
            .expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["twitchOauth"], json!("keyring:v1:twitchOauth"));
        assert!(
            !v.to_string().contains("oauth:abcdef"),
            "明文不得落到 settings.json"
        );
        // 重新加载：从密钥后端读回明文
        let again = store_in(dir.path());
        assert_eq!(again.text("twitchOauth"), "oauth:abcdef");
        // 下发给渲染层的是占位符
        assert_eq!(again.redacted()["twitchOauth"], json!(SECRET_PLACEHOLDER));
    }

    #[test]
    fn electron_safe_storage_ciphertext_is_flagged_not_destroyed() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": 3,
                "obsPassword": "safeStorage:v1:QUJD"
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        assert!(s.secret_migration_pending());
        assert_eq!(s.text("obsPassword"), "", "解不开就按丢失处理");
        // IR-D-06：不能只有一个笼统的全局标志位——界面得知道具体是哪个键、为什么不可用
        assert_eq!(
            s.secret_issue("obsPassword"),
            Some(SecretIssueKind::ElectronCiphertext),
            "要逐键标出「Electron 密文解不开」，而不是静默清空又不给理由"
        );
        // 用户没碰这个密钥时，磁盘上的老密文原样留着（回退 Electron 版还能用）
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["obsPassword"], json!("safeStorage:v1:QUJD"));
        // 用户重填成功后要清掉缺失提示（IR-D-06 验收项）
        s.set(&patch(json!({"obsPassword": "new-pw"})))
            .expect("写盘");
        assert_eq!(
            s.secret_issue("obsPassword"),
            None,
            "重填成功后缺失提示要清掉，不能一直挂着过时的告警"
        );
    }

    /// IR-D-06：`Ok(None)`（占位还在、条目不存在）与 `Err`（后端读失败）是两回事——
    /// 前者多半是备份恢复到了另一台机器，后者是钥匙环被锁定这类暂时性故障，界面文案不同。
    /// 旧实现把两者都折成 `None`（见 `SecretStore::get` 的旧签名），完全分不清。
    #[derive(Debug, Default)]
    struct FlakySecretStore {
        /// 读这些键时返回 `Err`（模拟后端本身查不动）；其余键返回 `Ok(None)`（模拟条目不存在）
        erroring: std::collections::BTreeSet<&'static str>,
    }

    impl super::SecretStore for FlakySecretStore {
        fn backend(&self) -> &'static str {
            "flaky"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            if self.erroring.contains(key) {
                Err("keyring locked".to_string())
            } else {
                Ok(None)
            }
        }
        fn set(&self, _key: &str, _value: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn secret_issue_distinguishes_missing_entry_from_backend_error() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "obsPassword": "keyring:v1:obsPassword",
                "twitchOauth": "keyring:v1:twitchOauth",
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let mut erroring = std::collections::BTreeSet::new();
        erroring.insert("twitchOauth");
        let s = SettingsStore::load(
            dir.path().join("settings.json"),
            Box::new(FlakySecretStore { erroring }),
            1_700_000_000_000,
        );
        assert_eq!(s.text("obsPassword"), "", "两种情况现状都读成空串");
        assert_eq!(s.text("twitchOauth"), "");
        assert_eq!(
            s.secret_issue("obsPassword"),
            Some(SecretIssueKind::Missing),
            "后端能查、条目确实不存在"
        );
        assert_eq!(
            s.secret_issue("twitchOauth"),
            Some(SecretIssueKind::BackendError),
            "后端本身查不动，不能当「用户没填过」处理"
        );
    }

    /// 设置侧后端：共享一份 [`crate::secrets::MemoryStore`]，并记下读过哪些条目。
    #[derive(Debug, Clone, Default)]
    struct SharedMemorySecrets {
        inner: std::sync::Arc<crate::secrets::MemoryStore>,
        reads: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl super::SecretStore for SharedMemorySecrets {
        fn backend(&self) -> &'static str {
            "memory"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            use crate::secrets::SecretStore as _;
            self.reads.lock().expect("未中毒").push(key.to_string());
            self.inner.get(key).map_err(|e| e.to_string())
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            use crate::secrets::SecretStore as _;
            if value.is_empty() {
                self.inner.delete(key)
            } else {
                self.inner.set(key, value)
            }
            .map_err(|e| e.to_string())
        }
    }

    /// SEC-1：`obsPassword` 的占位被改成 `keyring:v1:twitchOauth`（恢复了一份被改过的备份）。只认 id 等于本键名的
    /// 占位：交叉占位登记缺失、不去读那条凭据，保存后两条凭据都不变。旧实现读到 Twitch 令牌，保存时写进
    /// `obsPassword`，真实的 OBS 密码被永久覆盖。
    #[test]
    fn cross_key_keyring_placeholder_is_missing_and_never_copied() {
        use crate::secrets::SecretStore as _;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let secrets = SharedMemorySecrets::default();
        secrets.inner.set("obsPassword", "obs-real").expect("预置");
        secrets
            .inner
            .set("twitchOauth", "oauth:twitch-real")
            .expect("预置");
        let backend = |key: &str| secrets.inner.get(key).expect("内存后端");
        for twitch_on_disk in [None, Some("keyring:v1:twitchOauth")] {
            let mut body = json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "obsPassword": "keyring:v1:twitchOauth",
            });
            if let Some(placeholder) = twitch_on_disk {
                body["twitchOauth"] = json!(placeholder);
            }
            std::fs::write(&file, body.to_string()).expect("写夹具");
            secrets.reads.lock().expect("未中毒").clear();
            let mut s =
                SettingsStore::load(file.clone(), Box::new(secrets.clone()), 1_700_000_000_000);
            assert_eq!(s.text("obsPassword"), "", "{twitch_on_disk:?}");
            assert_eq!(
                s.secret_issue("obsPassword"),
                Some(SecretIssueKind::Missing),
                "{twitch_on_disk:?}"
            );
            let reads = secrets.reads.lock().expect("未中毒").clone();
            let own: Vec<String> = twitch_on_disk
                .map(|_| "twitchOauth".into())
                .into_iter()
                .collect();
            assert_eq!(reads, own, "只按本键自己的占位读凭据");
            if twitch_on_disk.is_some() {
                assert_eq!(s.text("twitchOauth"), "oauth:twitch-real");
                assert_eq!(s.secret_issue("twitchOauth"), None);
            }
            s.save().expect("写盘");
            assert_eq!(backend("obsPassword").as_deref(), Some("obs-real"));
            assert_eq!(backend("twitchOauth").as_deref(), Some("oauth:twitch-real"));
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
            assert_eq!(
                v["obsPassword"],
                json!("keyring:v1:twitchOauth"),
                "用户没碰这一项，磁盘形态原样保留"
            );

            // 用户重填：写本键、换成本键的占位、清掉缺失提示，另一条凭据不动
            s.set(&patch(json!({"obsPassword": "obs-new"})))
                .expect("写盘");
            assert_eq!(backend("obsPassword").as_deref(), Some("obs-new"));
            assert_eq!(backend("twitchOauth").as_deref(), Some("oauth:twitch-real"));
            assert_eq!(s.secret_issue("obsPassword"), None);
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
            assert_eq!(v["obsPassword"], json!("keyring:v1:obsPassword"));
            secrets.inner.set("obsPassword", "obs-real").expect("复原");
        }
    }

    #[test]
    fn deferred_writes_merge_until_flush() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let before = std::fs::read_to_string(dir.path().join("settings.json")).expect("读");
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(9, 9)})));
        assert!(s.deferred_pending());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
            before,
            "合并期间不落盘"
        );
        s.flush();
        assert!(!s.deferred_pending());
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        // 整值落成整数（与 TS 的 settings.json 逐字节兼容）
        assert_eq!(v["overlayPosDeck"], anchored_pos(9, 9));
        // 显式 set 会先把待写的合并进去：拖完面板立刻改语言，两个都要在
        s.set_deferred(&patch(json!({"overlayPosOpp": anchored_pos(1, 1)})));
        s.set(&patch(json!({"lang": "en-US"}))).expect("写盘");
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["lang"], json!("en-US"));
        assert_eq!(v["overlayPosOpp"], anchored_pos(1, 1));
    }

    /// B4-17：几何合并写失败要记时刻（状态页不再显示 ts=0），下一次成功要清掉错误——
    /// 旧实现一次瞬时失败后「设置落盘失败」一直挂到下一次显式 `set`。
    #[test]
    fn deferred_flush_failure_is_timestamped_and_cleared_on_success() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let file = dir.path().join("settings.json");
        std::fs::remove_file(&file).expect("删");
        std::fs::create_dir(&file).expect("占位目录：rename 必失败");
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
        s.flush_at(42);
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == "persist-failed")
            .expect("记落盘失败");
        assert_eq!(issue.ts, 42);
        std::fs::remove_dir(&file).expect("移除占位");
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(5, 6)})));
        s.flush_at(43);
        assert!(
            s.issues().iter().all(|i| i.kind != "persist-failed"),
            "成功后清掉错误：{:?}",
            s.issues()
        );
    }

    #[test]
    fn failed_deferred_flush_retries_without_another_edit() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let file = dir.path().join("settings.json");
        std::fs::remove_file(&file).expect("移除旧文件");
        std::fs::create_dir(&file).expect("占位目录使原子替换失败");
        let geometry = anchored_pos(31, 47);
        s.set_deferred(&patch(json!({"overlayPosDeck": geometry})));
        s.flush_at(42);
        assert!(s.deferred_pending(), "失败的几何仍须由下一次 Flush 重试");
        assert!(s.issues().iter().any(|i| i.kind == "persist-failed"));

        std::fs::remove_dir(&file).expect("解除写入故障");
        // 没有另一条 set/set_deferred：备份或退出再次 Flush 就应写出此前的值。
        s.flush_at(43);
        assert!(!s.deferred_pending());
        assert!(s.issues().iter().all(|i| i.kind != "persist-failed"));
        let reopened = store_in(dir.path());
        assert_eq!(reopened.get("overlayPosDeck"), Some(&geometry));
    }

    /// B4-18（D-14：R2 补充）：同版本的未知键原样保留——新版本加的设置键不升版本号，
    /// 回退到旧构建（或与归档 Electron 构建来回切）后任何一次保存都不能把它们删掉。
    #[test]
    fn same_version_unknown_keys_survive_a_save_by_an_older_build() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            json!({
                "settingsVersion": super::CURRENT_SETTINGS_VERSION,
                "lang": "zh-CN",
                "keyFromANewerBuild": { "a": 1 },
            })
            .to_string(),
        )
        .expect("写");
        let mut s = store_in(dir.path());
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
        assert_eq!(v["keyFromANewerBuild"], json!({ "a": 1 }), "未知键原样写回");
        assert_eq!(v["showGrave"], json!(false));
        assert!(
            s.redacted().get("keyFromANewerBuild").is_none(),
            "未知键不下发给渲染层"
        );
    }

    /// D-5（R2）：旧 settings.json 里的 `showBgSim` 照常读得进来——不影响其余键、不下发给渲染层，
    /// 而且下一次保存**不**把它当同版本未知键写回（D-14 的例外，见 `RETIRED_SETTING_KEYS`）。
    /// 老 v1 文件与 future 版本文件同样丢弃。
    #[test]
    fn retired_show_bg_sim_is_read_then_dropped() {
        for version in [None, Some(super::CURRENT_SETTINGS_VERSION), Some(99)] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("settings.json");
            let mut body = json!({
                "lang": "en-US",
                "showBgSim": false,
                "showBgPanel": false,
                "keyFromANewerBuild": 1,
            });
            if let Some(v) = version {
                body["settingsVersion"] = json!(v);
            }
            std::fs::write(&file, body.to_string()).expect("写");
            let mut s = store_in(dir.path());
            assert!(!s.read_failed(), "{version:?}：旧文件照常读");
            assert_eq!(s.text("lang"), "en-US", "{version:?}：其余键不受影响");
            assert!(!s.flag("showBgPanel"), "{version:?}：用户的 false 保留");
            assert!(
                !s.raw().contains_key("showBgSim"),
                "{version:?}：不进内存设置"
            );
            assert!(
                s.redacted().get("showBgSim").is_none(),
                "{version:?}：不下发给渲染层"
            );
            s.set(&patch(json!({"showGrave": false}))).expect("写盘");
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
            assert!(v.get("showBgSim").is_none(), "{version:?}：保存后不写回");
            assert_eq!(
                v["keyFromANewerBuild"],
                json!(1),
                "{version:?}：别的未知键照旧保留"
            );
        }
    }

    /// 数凭据后端写入次数的 [`FileSecretStore`] 包装（AR-11）。
    #[derive(Debug)]
    struct CountingSecrets {
        inner: FileSecretStore,
        writes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl super::SecretStore for CountingSecrets {
        fn backend(&self) -> &'static str {
            "counting"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.set(key, value)
        }
    }

    fn counting_store_in(
        dir: &std::path::Path,
    ) -> (
        SettingsStore,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let writes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let store = SettingsStore::load(
            dir.join("settings.json"),
            Box::new(CountingSecrets {
                inner: FileSecretStore::new(dir),
                writes: std::sync::Arc::clone(&writes),
            }),
            1_700_000_000_000,
        );
        (store, writes)
    }

    /// AR-11：保存设置只写 dirty 且值确实变了的密钥。以前每次 `set`（含几何合并写的 flush）
    /// 都把两个密钥整份重写进凭据管理器——Windows 上每次都是一次 `CredWriteW`，还在 `Ctx` 锁内。
    #[test]
    fn saving_settings_only_rewrites_changed_secrets() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().expect("临时目录");
        {
            let (mut s, _) = counting_store_in(dir.path());
            s.set(&patch(
                json!({"twitchOauth": "oauth:abc", "obsPassword": "pw"}),
            ))
            .expect("写盘");
        }
        // 重新加载：两个密钥都在凭据后端里
        let (mut s, writes) = counting_store_in(dir.path());
        assert_eq!(s.text("twitchOauth"), "oauth:abc");
        assert_eq!(writes.load(SeqCst), 0, "加载不写凭据");

        // 1. 与密钥无关的补丁：一次都不该写
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 0, "非密钥补丁重写了凭据");
        // 几何合并写的 flush 同理
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
        s.flush();
        assert_eq!(writes.load(SeqCst), 0, "几何 flush 重写了凭据");

        // 2. 密钥在补丁里但值没变：不写
        s.set(&patch(json!({"twitchOauth": "oauth:abc"})))
            .expect("写盘");
        assert_eq!(writes.load(SeqCst), 0, "值没变的密钥被重写");

        // 3. 真的变了：只写那一个
        s.set(&patch(json!({"twitchOauth": "oauth:new"})))
            .expect("写盘");
        assert_eq!(writes.load(SeqCst), 1);
        // 4. 清空：删一次；再清一次（已经是空）不再动后端
        s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 2);
        s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 2, "已空的密钥又删了一遍");

        // 落盘形态与读回都不受影响
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["twitchOauth"], json!("keyring:v1:twitchOauth"));
        assert_eq!(v["obsPassword"], json!(""));
        drop(s);
        let (again, _) = counting_store_in(dir.path());
        assert_eq!(again.text("twitchOauth"), "oauth:new");
        assert_eq!(again.text("obsPassword"), "");
    }

    /// IR-D-20：密钥先进凭据后端、`settings.json` 后写。文件写失败时后端要补回写入前的值——
    /// 旧实现不补偿：内存回滚到旧值、同步缓存也还是旧值，之后任何一次成功保存都判「后端里已是
    /// 这个值」而跳过重写，重启读到的是那条「保存失败」的新令牌。清空密钥同理。
    #[test]
    fn failed_settings_write_restores_the_secret_backend() {
        use super::SecretStore as _;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        {
            let mut s = store_in(dir.path());
            s.set(&patch(
                json!({"twitchOauth": "oauth:old", "obsPassword": "pw"}),
            ))
            .expect("写盘");
            // settings.json 被同名目录占住：原子写的 rename 必失败
            std::fs::remove_file(&file).expect("删文件");
            std::fs::create_dir(&file).expect("占位目录");
            assert!(s.set(&patch(json!({"twitchOauth": "oauth:new"}))).is_err());
            assert!(
                s.set(&patch(json!({"obsPassword": ""}))).is_err(),
                "清空也失败"
            );
            let backend = FileSecretStore::new(dir.path());
            assert_eq!(
                backend.get("twitchOauth").expect("读后端").as_deref(),
                Some("oauth:old"),
                "写失败后后端要补回旧值"
            );
            assert_eq!(
                backend.get("obsPassword").expect("读后端").as_deref(),
                Some("pw"),
                "清空失败后后端要补回旧值"
            );
            assert_eq!(s.text("twitchOauth"), "oauth:old", "内存已回滚");
            std::fs::remove_dir(&file).expect("移除占位");
            // 之后别的设置保存成功
            s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        }
        let again = store_in(dir.path());
        assert_eq!(
            again.text("twitchOauth"),
            "oauth:old",
            "重启读到的是保存成功的值"
        );
        assert_eq!(again.text("obsPassword"), "pw");
    }

    /// 补偿写也失败的后端：第 `fail_from` 次起的 `set` 一律失败（IR-D-20）。
    #[derive(Debug)]
    struct FlakySecrets {
        inner: FileSecretStore,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        fail_from: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl super::SecretStore for FlakySecrets {
        fn backend(&self) -> &'static str {
            "flaky"
        }
        fn get(&self, key: &str) -> Result<Option<String>, String> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            use std::sync::atomic::Ordering::SeqCst;
            let n = self.calls.fetch_add(1, SeqCst) + 1;
            if n >= self.fail_from.load(SeqCst) {
                return Err(format!("第 {n} 次写被拒"));
            }
            self.inner.set(key, value)
        }
    }

    /// IR-D-20 的兜底：补偿写也失败时，把这个密钥从同步缓存里移除，下一次成功保存按内存值重写。
    #[test]
    fn uncompensated_secret_is_rewritten_by_the_next_save() {
        use std::sync::atomic::Ordering::SeqCst;
        use std::sync::Arc;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fail_from = Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
        let mut s = SettingsStore::load(
            file.clone(),
            Box::new(FlakySecrets {
                inner: FileSecretStore::new(dir.path()),
                calls: Arc::clone(&calls),
                fail_from: Arc::clone(&fail_from),
            }),
            1_700_000_000_000,
        );
        s.set(&patch(json!({"twitchOauth": "oauth:old"})))
            .expect("写盘");
        std::fs::remove_file(&file).expect("删文件");
        std::fs::create_dir(&file).expect("占位目录");
        // 下一次写（新令牌）成功进后端，紧跟着的补偿写被拒
        fail_from.store(calls.load(SeqCst) + 2, SeqCst);
        assert!(s.set(&patch(json!({"twitchOauth": "oauth:new"}))).is_err());
        fail_from.store(usize::MAX, SeqCst);
        std::fs::remove_dir(&file).expect("移除占位");
        let before = calls.load(SeqCst);
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(
            calls.load(SeqCst),
            before + 1,
            "同步缓存已作废：按内存值重写一次"
        );
        drop(s);
        let again = store_in(dir.path());
        assert_eq!(again.text("twitchOauth"), "oauth:old");
    }

    /// IR-D-21（R2）：`counterModes` 里新版本新增的计数器 id，旧构建保存时原样写回。旧实现
    /// 只保住了顶层未知键：用户在新版里把某个新计数器设成 never，回退到旧版保存一次再升级回来，
    /// 该项被重置为 auto。未知 id 不进内存、不下发渲染层；本构建认识的 id 以内存值为准。
    #[test]
    fn unknown_counter_ids_survive_a_save_by_an_older_build() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let known = counter_modes_setting_value(&json!({}))
            .expect("对象")
            .as_object()
            .expect("对象")
            .keys()
            .next()
            .expect("至少一项")
            .clone();
        std::fs::write(
            &file,
            json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "counterModes": {
                    &known: {"mine": "never", "opp": "always"},
                    "futureCounter": {"mine": "never", "opp": "auto"},
                },
            })
            .to_string(),
        )
        .expect("写夹具");
        let read_back = || -> Value {
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json")
        };
        let mut s = store_in(dir.path());
        assert!(
            s.raw()["counterModes"].get("futureCounter").is_none(),
            "未知 id 不进内存"
        );
        assert!(s.redacted()["counterModes"].get("futureCounter").is_none());
        assert_eq!(
            s.raw()["counterModes"][&known],
            json!({"mine": "never", "opp": "always"})
        );

        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        let v = read_back();
        assert_eq!(
            v["counterModes"]["futureCounter"],
            json!({"mine": "never", "opp": "auto"}),
            "旧构建保存一次，新版本的计数器 id 仍在"
        );
        assert_eq!(
            v["counterModes"][&known],
            json!({"mine": "never", "opp": "always"})
        );

        // 在旧构建里改了认识的 id：以内存值为准，未知 id 照旧保留
        s.set(&patch(
            json!({"counterModes": { &known: {"mine": "auto", "opp": "auto"} }}),
        ))
        .expect("写盘");
        let v = read_back();
        assert_eq!(
            v["counterModes"][&known],
            json!({"mine": "auto", "opp": "auto"})
        );
        assert_eq!(
            v["counterModes"]["futureCounter"],
            json!({"mine": "never", "opp": "auto"})
        );

        // 再加载、再保存（往返）
        drop(s);
        let mut again = store_in(dir.path());
        again.set(&patch(json!({"showGrave": true}))).expect("写盘");
        assert_eq!(
            read_back()["counterModes"]["futureCounter"],
            json!({"mine": "never", "opp": "auto"})
        );
    }

    /// AR-11 的反面：盘上还是明文（老形态）时，第一次保存必须把它搬进凭据后端。
    #[test]
    fn plaintext_secret_on_disk_is_still_migrated_once() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string(&json!({"settingsVersion": 3, "obsPassword": "plain"}))
                .expect("序列化"),
        )
        .expect("写夹具");
        let (mut s, writes) = counting_store_in(dir.path());
        assert_eq!(writes.load(SeqCst), 1, "加载时的机会主义回写要迁明文");
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 1, "迁过之后不再重写");
    }
}
