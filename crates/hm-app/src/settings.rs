//! 设置读写、净化与密钥封装。
//!
//! # TS → Rust 对应
//!
//! 除 `SettingsStore` 与两个净化入口外，右栏都在 [`hm_domain::settings_rules`]（下称 `rules`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `settingsSchema.SETTING_SCHEMA`（89 键 kind） | [`rules::SETTING_SCHEMA`](hm_domain::settings_rules::SETTING_SCHEMA) |
//! | `settingsSchema.SETTING_NUM_RANGES` | [`rules::SETTING_NUM_RANGES`](hm_domain::settings_rules::SETTING_NUM_RANGES) |
//! | `settingsSchema.SETTING_ENUM_VALUES` | [`rules::setting_enum_values`](hm_domain::settings_rules::setting_enum_values) |
//! | `settingsSchema.sanitizeSettingsPatch` / `sanitizeStoredSettings` | [`sanitize_settings_patch`] / [`sanitize_stored_settings`] |
//! | `settingsSchema.sanitizeHsPath` / `shared/settingsMeta.hsPathShapeValid` | [`rules::sanitize_hs_path`](hm_domain::settings_rules::sanitize_hs_path) / [`rules::hs_path_shape_valid`](hm_domain::settings_rules::hs_path_shape_valid) |
//! | `settingsSchema.redactSettings` / `SECRET_PLACEHOLDER` | [`rules::redact_settings`](hm_domain::settings_rules::redact_settings) / [`rules::SECRET_PLACEHOLDER`](hm_domain::settings_rules::SECRET_PLACEHOLDER) |
//! | `settingsSchema.restrictSettingsPatchToOverlayKeys` | [`rules::restrict_settings_patch_to_overlay_keys`](hm_domain::settings_rules::restrict_settings_patch_to_overlay_keys) |
//! | `settingsSchema.settingsPatchIsGeometryOnly` 与各 `SETTINGS_*_KEYS` | [`rules::settings_patch_is_geometry_only`](hm_domain::settings_rules::settings_patch_is_geometry_only) / `rules` 里的同名常量 |
//! | `settingsSchema.autoLaunchLoginSettings` | [`rules::auto_launch_login_settings`](hm_domain::settings_rules::auto_launch_login_settings) |
//! | `settings.SettingsStore` | [`SettingsStore`] |
//! | `i18n.normalizeLang` | [`rules::normalize_lang`](hm_domain::settings_rules::normalize_lang) |
//!
//! # 落盘与读盘
//!
//! 落盘体由 `AppSettings` 序列化而来（camelCase、字段顺序 = `hm_core::types::AppSettings` 的声明顺序），
//! 密钥只留 `keyring:v1:` 占位（真值在凭据后端，[`crate::secrets::SecretStore`]）。读盘走「版本校验 → 净化 →
//! `{...defaults, ...clean}`」，解析、形状检查与留底用 [`hm_data::fs::safe_json`] 的安全读：
//!
//! - 解析失败、根不是对象、`settingsVersion` 不是当前版本（含缺键）：整份按坏档处理——改名留底
//!   `settings.json.corrupt-<ts>`、按出厂值运行、状态页提示；
//! - 含非法 UTF-8 的当前版本文件有损读入，原始字节复制留底，状态页提示；
//! - 认识但值非法的键丢弃 → 回落默认值（不是回落到「上一次的值」）；不认识的键丢弃，下次落盘不再写出；
//! - 读失败（文件在但读不动）或坏档没留住副本时本次会话**拒绝一切落盘**，防止默认值覆盖用户设置。
//!
//! # 纯规则在 hm-domain
//!
//! schema、净化、脱敏与默认值（上表除 `SettingsStore` 以外的各行）在 [`hm_domain::settings_rules`]，调用方
//! 直接从那里引；这里只剩落盘与 `SettingsStore`，以及在两个净化入口外面加告警的同名包装，密钥后端在
//! [`crate::secrets`]。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::types::{AppSettings, SecretIssueKind, StoreIssueKind};
use hm_domain::settings_rules::{
    couple_tray_patch, default_settings_map, redact_settings, stored_settings_version_is_current,
    KEYRING_SECRET_PREFIX, SECRET_KEYS, SETTINGS_LOAD_FAILED,
};
use serde_json::{Map, Value};

use crate::integration_error::IntegrationError;
use crate::secrets::SecretStore;

/* ─────────────────────── 纯规则（hm_domain::settings_rules） ─────────────────────── */

/// IPC 层设置补丁净化（TS `sanitizeSettingsPatch`）：[`hm_domain::settings_rules::sanitize_settings_patch`]
/// 外加超限 JSON 键记 `warn!`。
#[must_use]
pub fn sanitize_settings_patch(raw: &Value) -> Map<String, Value> {
    warn_oversized_json_settings(raw);
    hm_domain::settings_rules::sanitize_settings_patch(raw)
}

/// 磁盘设置加载的净化（TS `sanitizeStoredSettings`）：[`hm_domain::settings_rules::sanitize_stored_settings`]
/// 外加超限 JSON 键记 `warn!`。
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

/// 写一个密钥：空串是用户清空，删掉凭据后端里的条目（不存在视为成功）。
fn write_secret(store: &dyn SecretStore, key: &str, value: &str) -> Result<(), IntegrationError> {
    if value.is_empty() {
        store.delete(key)
    } else {
        store.set(key, value)
    }
}

/// 凭据后端的错误 → [`SettingsError::Write`] 的原因（用户看得到）：只要后端给的原因。
fn secret_error_detail(e: IntegrationError) -> String {
    match e {
        IntegrationError::Secret { detail, .. } => detail,
        other => other.to_string(),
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
    pub kind: StoreIssueKind,
    pub ts: i64,
    pub detail: Option<String>,
    pub error: Option<hm_core::types::HostErrorVM>,
    pub backup: Option<String>,
}

/// 加载时发现的坏档。
#[derive(Debug)]
struct CorruptNote {
    at: i64,
    /// 留底的文件名；`None` = 没留住副本（本次会话随之拒写）
    backup: Option<String>,
    /// 细分原因（`invalid-utf8` = 有损读入，原文件仍在、留了副本）
    detail: Option<&'static str>,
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
    /// 没写成：类别在源头判定（回包短因据此取），原文只进日志
    #[error("设置落盘失败：{}", .0.detail)]
    Write(hm_core::types::HostErrorVM),
}

impl SettingsError {
    fn io(e: &std::io::Error) -> Self {
        Self::Write(hm_core::types::HostErrorVM {
            kind: hm_core::err_kind::of_io(e),
            detail: e.to_string(),
        })
    }

    /// 判不出类别的失败（凭据后端、序列化、宿主上下文未装配）。
    pub(crate) fn other(detail: impl Into<String>) -> Self {
        Self::Write(hm_core::types::HostErrorVM {
            kind: hm_core::err_kind::ErrKind::Other,
            detail: detail.into(),
        })
    }

    /// 存档问题那一份（类别 + 原文）。
    fn host_error(&self) -> hm_core::types::HostErrorVM {
        match self {
            Self::Write(e) => e.clone(),
            Self::LoadFailed => hm_core::err_kind::other(SETTINGS_LOAD_FAILED),
        }
    }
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
            .map_err(|e| SettingsError::other(e.to_string()))?;
        write_settings_file(&self.file, text.as_bytes()).map_err(|e| SettingsError::io(&e))?;
        Ok((next_secrets, next_synced))
    }

    /// 落盘失败后把本次改写过的凭据后端条目补回写入前的值（IR-D-20）。返回补偿不了的键。
    ///
    /// 写入前的值：同步缓存里有 → 那就是后端里确定存着的明文；缓存里没有、盘上是空的
    /// → 写入前后端里没有这一项，删掉；盘上是占位却不知道原值（加载时后端读失败）→ 补偿不了。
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
            match previous.map(|v| write_secret(self.secrets.as_ref(), key, v)) {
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
    /// AR-11：只有**值确实变了**（或盘上还不是本键的 `keyring:v1:` 占位）的密钥才进后端；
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
                    write_secret(self.secrets.as_ref(), key, "")
                        .map_err(|e| SettingsError::other(secret_error_detail(e)))?;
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
                match write_secret(self.secrets.as_ref(), key, &plain) {
                    Ok(()) => {
                        touched.push(key.to_string());
                        next_synced.insert(key.to_string(), plain.clone());
                        placeholder
                    }
                    Err(e) if dirty => return Err(SettingsError::other(secret_error_detail(e))),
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
        Ok((persisted, next_secrets, next_synced))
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
/// 两件事各归各位。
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
    /// 读失败的时刻（文件在但读不动，或坏档没留住副本）；有值即本次会话拒写
    load_failed_at: Option<i64>,
    /// 读不动时系统给的失败（坏档没留住副本时没有）
    load_error: Option<hm_core::types::HostErrorVM>,
    corrupt: Option<CorruptNote>,
    /// 最近一次落盘失败：`(时刻, 原因)`，下一次落盘成功即清
    persist_error: Option<(i64, hm_core::types::HostErrorVM)>,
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
    /// 坏档备份（含版本不是当前版本）→ 净化 → 按占位读凭据 → `{...defaults, ...clean}` → 全新安装时回写一次。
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
            load_failed_at: None,
            load_error: None,
            corrupt: None,
            persist_error: None,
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
        let mut clean = sanitize_stored_settings(&Value::Object(loaded));

        // 密钥：净化后只剩空串与 `keyring:v1:` 占位；占位记进 persistedSecrets，内存里放明文
        for key in SECRET_KEYS {
            let Some(value) = clean.get(key).and_then(Value::as_str).map(str::to_string) else {
                continue;
            };
            let Some(id) = value.strip_prefix(KEYRING_SECRET_PREFIX) else {
                continue;
            };
            store
                .persisted_secrets
                .insert(key.to_string(), value.clone());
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
        }

        let mut data = default_settings_map();
        for (k, v) in clean {
            data.insert(k, v);
        }
        // r15 U3：读盘遗留的「不常驻 + 关窗最小化」（手改文件）同样纠正
        couple_tray_patch(&Map::new(), &mut data);
        store.data = data;

        // best-effort 回写：磁盘写不动时降级运行，而不是让应用起不来（P2-18）
        if fresh {
            if let Err(e) = store.save() {
                store.persist_error = Some((now_ms, e.host_error()));
                tracing::warn!("[settings] 首次回写失败，按内存运行：{e}");
            }
        }
        if store.read_failed() {
            tracing::warn!("[settings] 读失败，按默认值运行且禁止落盘");
        }
        store
    }

    /// 读盘（[`hm_data::fs::safe_json::read_json_object_safe_with`]）：`settingsVersion` 不是当前版本的文件（含缺键）
    /// 与解析失败、根不是对象一样是坏档，改名留底 `settings.json.corrupt-<ts>` 并回退默认值；含非法 UTF-8 的当前版本
    /// 文件有损读入、复制留底。读不动或没留住副本时本次会话拒写：内存是默认值（或替换字符），原文件是唯一的一份。
    fn read_json_object_safe(&mut self, fresh: bool, now_ms: i64) -> Map<String, Value> {
        if fresh {
            return Map::new();
        }
        let read = hm_data::fs::safe_json::read_json_object_safe_with(
            &self.file,
            &hm_data::clock::Clock::Fixed(now_ms),
            stored_settings_version_is_current,
        );
        if let Some(e) = read.read_error {
            self.load_failed_at = Some(now_ms);
            self.load_error = Some(hm_core::err_kind::io_error(&e));
            tracing::warn!("[settings] 读 settings.json 失败：{e}");
        }
        if let Some(info) = read.corrupt {
            let lossy = info.kind == hm_data::fs::JsonCorruptKind::Encoding;
            let backup = match info.backup {
                Some(backup) => backup.file_name().map(|n| n.to_string_lossy().into_owned()),
                None => {
                    if lossy {
                        tracing::warn!("[settings] 非 UTF-8 设置文件留底失败，本次会话拒写");
                    } else {
                        tracing::warn!("[settings] 坏档备份失败");
                    }
                    self.load_failed_at = Some(now_ms);
                    None
                }
            };
            self.corrupt = Some(CorruptNote {
                at: now_ms,
                backup,
                detail: lossy.then_some(hm_data::fs::INVALID_UTF8_DETAIL),
            });
        }
        read.value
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
        self.load_failed_at.is_some()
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
        if let Some(corrupt) = &self.corrupt {
            out.push(SettingsIssue {
                kind: StoreIssueKind::Corrupt,
                ts: corrupt.at,
                detail: corrupt.detail.map(str::to_string),
                error: None,
                backup: corrupt.backup.clone(),
            });
        }
        if let Some(at) = self.load_failed_at {
            out.push(SettingsIssue {
                kind: StoreIssueKind::ReadError,
                ts: at,
                detail: Some(SETTINGS_LOAD_FAILED.to_string()),
                error: self.load_error.clone(),
                backup: None,
            });
        }
        if let Some((at, error)) = &self.persist_error {
            out.push(SettingsIssue {
                kind: StoreIssueKind::PersistFailed,
                ts: *at,
                detail: None,
                error: Some(error.clone()),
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
        if self.read_failed() {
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
    #[cfg(test)]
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
            persisted_secrets: self.persisted_secrets.clone(),
            dirty_secrets: self.dirty_secrets.clone(),
            synced_secrets: self.synced_secrets.clone(),
            load_failed: self.read_failed(),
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
                self.persist_error = None;
                Ok(())
            }
            Err(e) => {
                match rollback {
                    Some(rb) => {
                        let keys: Vec<&str> = rb.keys.iter().map(|(k, ..)| k.as_str()).collect();
                        tracing::warn!("[settings] 落盘失败，回滚本次写入的键 {keys:?}：{e}");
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
                        self.persist_error = Some((now_ms, e.host_error()));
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
    use super::{sanitize_settings_patch, SecretIssueKind, SettingsStore, StoreIssueKind};
    use crate::integration_error::IntegrationError;
    use crate::secrets::{FileStore, SecretStore};
    use hm_domain::settings_rules::{
        counter_modes_setting_value, couple_tray_patch, default_settings_map,
        CURRENT_SETTINGS_VERSION, SECRET_PLACEHOLDER, SETTINGS_HOTKEY_KEYS, SETTINGS_LOAD_FAILED,
        SETTING_SCHEMA,
    };
    use serde_json::{json, Map, Value};

    fn patch(v: Value) -> Map<String, Value> {
        sanitize_settings_patch(&v)
    }

    /// 当前格式的像素位置：拖动 / 拉伸提交写的「像素 + 锚点」。
    fn anchored_pos(x: i64, y: i64) -> Value {
        json!({ "x": x, "y": y, "anchor": { "h": "left", "x": 0.25, "y": 0.5 } })
    }

    /// 凭据只有一个构造点（安全不变量，按整个 crate 扫描、不写死文件名）：`keyring::Entry` 只在
    /// `secrets::KeyringStore` 里构造，设置与集成共用它；服务名与产品名同源。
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
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "overlayPosDeck": { "x": 1500, "y": 200 },
                "overlayPosOpp": { "x": 40, "y": 90 },
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let load =
            || super::SettingsStore::load(file.clone(), Box::new(FileStore::in_dir(dir.path())), 0);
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
            Box::new(FileStore::in_dir(dir.path())),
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

    /// WP-4C（F1-05）：settings.json 没有置顶三键 → 补默认（空表 / 不记住）；写进去再重开原样读回。
    #[test]
    fn bg_pins_persist_and_missing_keys_default() {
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
        assert!(typed.bg_pinned_minions.is_empty(), "缺键补默认空表");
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
            Box::new(FileStore::in_dir(dir)),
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

    /// r15 U3：读盘遗留的非法组合（手改文件）加载时同样纠正，不出现无处可回的隐藏窗口。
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
        assert!(s.issues().is_empty());
        let text = std::fs::read_to_string(dir.path().join("settings.json")).expect("已落盘");
        let v: Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(v["settingsVersion"], json!(CURRENT_SETTINGS_VERSION));
        assert_eq!(v["minimizeToTray"], json!(true), "2026-09-19 缺省翻到 true");
        assert_eq!(v["uiMode"], json!("normal"), "全新安装是普通模式");
    }

    /// 出厂即锁定穿透：全新安装锁定并随首次回写落盘；已有文件里的值原样保留，缺这一键时回落出厂值（锁定）。
    #[test]
    fn click_through_is_locked_by_default_but_existing_files_keep_their_value() {
        assert_eq!(default_settings_map()["clickThroughLocked"], json!(true));

        // 1. 全新安装：锁定，且随首次回写落盘
        let fresh = tempfile::tempdir().expect("临时目录");
        let s = store_in(fresh.path());
        assert!(s.flag("clickThroughLocked"), "全新安装默认锁定穿透");
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
        )
        .expect("合法 JSON");
        assert_eq!(on_disk["clickThroughLocked"], json!(true));
        let mut again = store_in(fresh.path());
        assert!(again.flag("clickThroughLocked"));
        // 用户解锁后重启：读的是盘上的用户值
        again
            .set(&patch(json!({"clickThroughLocked": false})))
            .expect("写盘");
        assert!(!store_in(fresh.path()).flag("clickThroughLocked"));

        // 2. 已有文件里显式的 false：原样保留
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
            "已有文件里的 false 不被出厂值覆盖"
        );

        // 3. 已有文件缺这个键：回落出厂值，锁定
        let missing = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            missing.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "lang": "zh-CN",
                "overlayOpacity": 0.8,
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        let s = store_in(missing.path());
        assert!(s.issues().is_empty(), "{:?}", s.issues());
        assert!(s.flag("clickThroughLocked"), "缺键回落出厂值");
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

    /// 出厂不设任何全局热键：全新安装七个热键全空并随首次回写落盘；已有文件里的热键原样保留，缺这一键时
    /// 回落出厂值（空）。
    #[test]
    fn no_global_hotkey_by_default_but_existing_files_keep_theirs() {
        let defaults = default_settings_map();
        for key in SETTINGS_HOTKEY_KEYS {
            assert_eq!(defaults[key], json!(""), "出厂不该预设全局热键：{key}");
        }

        // 1. 全新安装：七个热键全空，且落盘
        let fresh = tempfile::tempdir().expect("临时目录");
        let s = store_in(fresh.path());
        for key in SETTINGS_HOTKEY_KEYS {
            assert_eq!(s.text(key), "", "全新安装不该预设全局热键：{key}");
        }
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(fresh.path().join("settings.json")).expect("已落盘"),
        )
        .expect("合法 JSON");
        assert_eq!(on_disk["hotkeyToggleOverlay"], json!(""));
        let mut again = store_in(fresh.path());
        assert_eq!(again.text("hotkeyToggleOverlay"), "");
        // 用户自己录了热键：重启后照旧
        again
            .set(&patch(json!({"hotkeyToggleOverlay": "Ctrl+Alt+H"})))
            .expect("写盘");
        assert_eq!(
            store_in(fresh.path()).text("hotkeyToggleOverlay"),
            "Ctrl+Alt+H"
        );

        // 2. 已有文件里的 Alt+H：原样保留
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

        // 3. 已有文件缺这一键：回落出厂值（空）
        let missing = tempfile::tempdir().expect("临时目录");
        std::fs::write(
            missing.path().join("settings.json"),
            serde_json::to_string(&json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "lang": "zh-CN",
            }))
            .expect("序列化"),
        )
        .expect("写夹具");
        assert_eq!(store_in(missing.path()).text("hotkeyToggleOverlay"), "");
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

    /// 不是当前版本的文件（没有 `settingsVersion`、旧版本、未来版本、版本不是整数）整份按坏档处理：改名留底、状态页记
    /// corrupt、按出厂值运行且照常可写；下次落盘是当前版本的出厂值加这次的改动，原文件里的键一个不带。
    #[test]
    fn settings_file_not_at_current_version_is_backed_up_and_reset() {
        for version in [None, Some(json!(2)), Some(json!(99)), Some(json!("3"))] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("settings.json");
            let mut body = json!({
                "lang": "en-US",
                "uiMode": "expert",
                "minimizeToTray": false,
                "keyFromAnotherBuild": 1,
            });
            if let Some(v) = &version {
                body["settingsVersion"] = v.clone();
            }
            let text = body.to_string();
            std::fs::write(&file, &text).expect("写夹具");
            let mut s = store_in(dir.path());
            assert!(!s.read_failed(), "{version:?}：留底成功后照常可写");
            let issue = s
                .issues()
                .into_iter()
                .find(|i| i.kind == StoreIssueKind::Corrupt)
                .unwrap_or_else(|| panic!("{version:?}：没按坏档记 corrupt"));
            let backup = dir.path().join(issue.backup.expect("留底"));
            assert_eq!(
                std::fs::read_to_string(&backup).expect("读留底"),
                text,
                "{version:?}"
            );
            assert!(!file.exists(), "{version:?}：原文件已改名留底");
            assert_eq!(s.raw().len(), SETTING_SCHEMA.len(), "{version:?}");
            assert_eq!(s.text("lang"), "zh-CN", "{version:?}：按出厂值运行");
            assert_eq!(s.text("uiMode"), "normal", "{version:?}");
            assert!(s.flag("minimizeToTray"), "{version:?}");
            assert!(!s.flag("onboardingDone"), "{version:?}");
            s.set(&patch(json!({"showGrave": false}))).expect("写盘");
            let v: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("json");
            assert_eq!(
                v["settingsVersion"],
                json!(CURRENT_SETTINGS_VERSION),
                "{version:?}"
            );
            assert_eq!(v["lang"], json!("zh-CN"), "{version:?}");
            assert_eq!(v["showGrave"], json!(false), "{version:?}");
            assert!(v.get("keyFromAnotherBuild").is_none(), "{version:?}");
        }
    }

    /// 不认识的键（含退役的设置键）与 `counterModes` 里不认识的计数器 id：读盘时丢弃、不下发，下次落盘不再写出；
    /// 认识的计数器 id 照常读写。
    #[test]
    fn unknown_keys_and_counter_ids_are_dropped_on_save() {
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
                "keyFromAnotherBuild": { "a": 1 },
                "showBgSim": false,
                "overlayEngine": "wasm",
                "counterModes": {
                    &known: {"mine": "never", "opp": "always"},
                    "futureCounter": {"mine": "never", "opp": "auto"},
                },
            })
            .to_string(),
        )
        .expect("写夹具");
        let unknown = ["keyFromAnotherBuild", "showBgSim", "overlayEngine"];
        let mut s = store_in(dir.path());
        for key in unknown {
            assert!(!s.raw().contains_key(key), "{key} 不进内存");
            assert!(s.redacted().get(key).is_none(), "{key} 不下发");
        }
        assert!(s.raw()["counterModes"].get("futureCounter").is_none());
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读回")).expect("json");
        for key in unknown {
            assert!(v.get(key).is_none(), "{key} 不写回");
        }
        assert!(
            v["counterModes"].get("futureCounter").is_none(),
            "不认识的计数器 id 不写回"
        );
        assert_eq!(
            v["counterModes"][&known],
            json!({"mine": "never", "opp": "always"})
        );
        assert_eq!(v["showGrave"], json!(false));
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
            .find(|i| i.kind == StoreIssueKind::Corrupt)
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
            .find(|i| i.kind == StoreIssueKind::Corrupt)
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

    /// 根不是对象（null、数组、字符串、数字）：与解析失败一样整份改名留底、按出厂值运行，照常可写。
    #[test]
    fn non_object_root_is_backed_up_and_reset() {
        for text in ["null", "[]", r#""x""#, "3"] {
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("settings.json");
            std::fs::write(&file, text).expect("写夹具");
            let s = store_in(dir.path());
            assert!(!s.read_failed(), "{text}");
            let issue = s
                .issues()
                .into_iter()
                .find(|i| i.kind == StoreIssueKind::Corrupt)
                .unwrap_or_else(|| panic!("{text}：没按坏档记 corrupt"));
            assert_eq!(issue.ts, 1_700_000_000_000, "{text}");
            let backup = dir.path().join(issue.backup.expect("留底"));
            assert_eq!(
                std::fs::read_to_string(&backup).expect("读留底"),
                text,
                "{text}"
            );
            assert!(!file.exists(), "{text}：原文件已改名让位");
            assert_eq!(s.raw().len(), SETTING_SCHEMA.len(), "{text}");
        }
    }

    /// 非法 UTF-8 且版本不是当前版本：整份按坏档改名留底（原始字节在备份里），不按有损读入记 `invalid-utf8`。
    #[test]
    fn lossy_file_at_wrong_version_is_renamed_like_any_corrupt_file() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let mut body = br#"{"settingsVersion":2,"lang":"en-US","hsPath":"D:\\"#.to_vec();
        body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]);
        body.extend_from_slice(br#""}"#);
        std::fs::write(&file, &body).expect("写夹具");
        let s = store_in(dir.path());
        assert!(!s.read_failed());
        let issue = s
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .expect("记 corrupt");
        assert_eq!(issue.detail, None, "不按有损读入记");
        let backup = dir.path().join(issue.backup.expect("留底"));
        assert_eq!(std::fs::read(&backup).expect("读留底"), body);
        assert!(!file.exists(), "原文件已改名让位");
        assert_eq!(s.text("lang"), "zh-CN", "按出厂值运行");
    }

    /// 文件在但读不动（同名目录占住）：按出厂值运行，状态页只记 read-error（时刻是加载时刻），
    /// 本次会话一律拒写，原样留着等下次启动。
    #[test]
    fn unreadable_settings_file_refuses_writes_for_the_session() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::create_dir(&file).expect("同名目录占位");
        let mut s = store_in(dir.path());
        assert!(s.read_failed());
        assert!(!s.fresh(), "文件在，不是全新安装");
        let issues = s.issues();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].kind, StoreIssueKind::ReadError);
        assert_eq!(issues[0].ts, 1_700_000_000_000);
        assert_eq!(issues[0].detail.as_deref(), Some(SETTINGS_LOAD_FAILED));
        assert_eq!(s.text("uiMode"), "normal", "按出厂值运行");
        assert!(matches!(
            s.set(&patch(json!({"showGrave": false}))),
            Err(super::SettingsError::LoadFailed)
        ));
        assert!(file.is_dir(), "原样留着");
        let others: Vec<_> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "settings.json")
            .collect();
        assert!(others.is_empty(), "读失败不留底：{others:?}");
    }

    /// 坏档改名留底失败（备份名被同名目录占住）：原文件原样留着、按出厂值运行，状态页记 corrupt（无备份）与
    /// read-error，本次会话拒写——内存是出厂值，写盘会盖掉唯一的一份原文件。
    #[test]
    fn corrupt_file_whose_backup_fails_refuses_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(&file, "{ not json").expect("写夹具");
        std::fs::create_dir(dir.path().join("settings.json.corrupt-1700000000000"))
            .expect("占住备份名");
        let mut s = store_in(dir.path());
        assert!(s.read_failed());
        let issues = s.issues();
        let corrupt = issues
            .iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .expect("记 corrupt");
        assert_eq!(
            (
                corrupt.ts,
                corrupt.backup.as_deref(),
                corrupt.detail.as_deref()
            ),
            (1_700_000_000_000, None, None)
        );
        assert!(
            issues
                .iter()
                .any(|i| i.kind == StoreIssueKind::ReadError && i.ts == 1_700_000_000_000),
            "{issues:?}"
        );
        assert_eq!(s.text("uiMode"), "normal", "按出厂值运行");
        assert!(matches!(
            s.set(&patch(json!({"showGrave": false}))),
            Err(super::SettingsError::LoadFailed)
        ));
        assert_eq!(
            std::fs::read_to_string(&file).expect("原文件还在"),
            "{ not json"
        );
    }

    /// 有损读入（非法 UTF-8）留底失败：其余键照读，状态页记 corrupt（`invalid-utf8`、无备份）与 read-error，
    /// 本次会话拒写——之后落盘写的是替换字符，原始字节又没留住。
    #[test]
    fn lossy_file_whose_copy_fails_refuses_writes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let mut body = br#"{"settingsVersion":3,"lang":"en-US","hsPath":"D:\\"#.to_vec();
        body.extend_from_slice(&[0xc9, 0xe8, 0xd6, 0xc3]);
        body.extend_from_slice(br#""}"#);
        std::fs::write(&file, &body).expect("写夹具");
        std::fs::create_dir(dir.path().join("settings.json.corrupt-1700000000000"))
            .expect("占住备份名");
        let mut s = store_in(dir.path());
        assert!(s.read_failed());
        assert_eq!(s.text("lang"), "en-US", "其余键照读");
        let issues = s.issues();
        let corrupt = issues
            .iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .expect("记 corrupt");
        assert_eq!(
            (
                corrupt.ts,
                corrupt.backup.as_deref(),
                corrupt.detail.as_deref()
            ),
            (1_700_000_000_000, None, Some("invalid-utf8"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.kind == StoreIssueKind::ReadError && i.ts == 1_700_000_000_000),
            "{issues:?}"
        );
        assert!(matches!(
            s.set(&patch(json!({"showGrave": false}))),
            Err(super::SettingsError::LoadFailed)
        ));
        assert_eq!(std::fs::read(&file).expect("原文件还在"), body);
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
            .find(|i| i.kind == StoreIssueKind::Corrupt)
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

    /// 盘上的密钥值只认空串与 `keyring:v1:` 占位：`safeStorage:v1:` 密文按非法值丢弃、回落空串，不登记缺失原因；
    /// 下次落盘写的是空串。
    #[test]
    fn ciphertext_secret_on_disk_falls_back_to_empty() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            json!({
                "settingsVersion": CURRENT_SETTINGS_VERSION,
                "obsPassword": "safeStorage:v1:QUJD"
            })
            .to_string(),
        )
        .expect("写夹具");
        let mut s = store_in(dir.path());
        assert_eq!(s.text("obsPassword"), "");
        assert_eq!(s.secret_issue("obsPassword"), None);
        s.set(&patch(json!({"overlayEnabled": false})))
            .expect("写盘");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
        assert_eq!(v["obsPassword"], json!(""));
    }

    /// 盘上的明文密钥同样是非法值：不当密码用、不搬进凭据后端，下次落盘写空串。
    #[test]
    fn plaintext_secret_on_disk_is_dropped_not_migrated() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        std::fs::write(
            &file,
            json!({"settingsVersion": CURRENT_SETTINGS_VERSION, "obsPassword": "plain"})
                .to_string(),
        )
        .expect("写夹具");
        let (mut s, writes) = counting_store_in(dir.path());
        assert_eq!(s.text("obsPassword"), "", "明文不当密码用");
        assert_eq!(s.secret_issue("obsPassword"), None);
        s.set(&patch(json!({"showGrave": false}))).expect("写盘");
        assert_eq!(writes.load(SeqCst), 0, "明文不进凭据后端");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("读")).expect("json");
        assert_eq!(v["obsPassword"], json!(""));
    }

    /// `Ok(None)`（占位还在、条目不存在）与 `Err`（后端读失败）是两回事——
    /// 前者多半是备份恢复到了另一台机器，后者是钥匙环被锁定这类暂时性故障，界面文案不同。
    #[derive(Debug, Default)]
    struct FlakySecretStore {
        /// 读这些键时返回 `Err`（模拟后端本身查不动）；其余键返回 `Ok(None)`（模拟条目不存在）
        erroring: std::collections::BTreeSet<&'static str>,
    }

    impl SecretStore for FlakySecretStore {
        fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
            if self.erroring.contains(key) {
                Err(IntegrationError::Secret {
                    op: "get",
                    detail: "keyring locked".to_string(),
                })
            } else {
                Ok(None)
            }
        }
        fn set(&self, _key: &str, _value: &str) -> Result<(), IntegrationError> {
            Ok(())
        }
        fn delete(&self, _key: &str) -> Result<(), IntegrationError> {
            Ok(())
        }
        fn backend(&self) -> &'static str {
            "flaky"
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

    /// 共享一份 [`crate::secrets::MemoryStore`] 的后端，并记下读过哪些条目。
    #[derive(Debug, Clone, Default)]
    struct SharedMemorySecrets {
        inner: std::sync::Arc<crate::secrets::MemoryStore>,
        reads: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl SecretStore for SharedMemorySecrets {
        fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
            self.reads.lock().expect("未中毒").push(key.to_string());
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
            self.inner.set(key, value)
        }
        fn delete(&self, key: &str) -> Result<(), IntegrationError> {
            self.inner.delete(key)
        }
        fn backend(&self) -> &'static str {
            "memory"
        }
    }

    /// SEC-1：`obsPassword` 的占位被改成 `keyring:v1:twitchOauth`（恢复了一份被改过的备份）。只认 id 等于本键名的
    /// 占位：交叉占位登记缺失、不去读那条凭据，保存后两条凭据都不变。旧实现读到 Twitch 令牌，保存时写进
    /// `obsPassword`，真实的 OBS 密码被永久覆盖。
    #[test]
    fn cross_key_keyring_placeholder_is_missing_and_never_copied() {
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

    /// 用户清空密钥 = 删掉凭据后端里的条目（不是写进一个空串），盘上写空串。
    #[test]
    fn clearing_a_secret_deletes_the_backend_entry() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        s.set(&patch(json!({"obsPassword": "pw"}))).expect("写盘");
        s.set(&patch(json!({"obsPassword": ""}))).expect("写盘");
        let backend = FileStore::in_dir(dir.path());
        assert_eq!(backend.get("obsPassword").expect("读后端"), None);
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("settings.json")).expect("读"),
        )
        .expect("合法 JSON");
        assert_eq!(v["obsPassword"], json!(""));
    }

    /// 诊断包里的密钥后端名：文件回落叫 `file-fallback`（Windows 是 `windows-credential-manager`）。
    #[test]
    fn file_backend_is_reported_as_file_fallback() {
        let dir = tempfile::tempdir().expect("临时目录");
        assert_eq!(store_in(dir.path()).secret_backend(), "file-fallback");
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
            .find(|i| i.kind == StoreIssueKind::PersistFailed)
            .expect("记落盘失败");
        assert_eq!(issue.ts, 42);
        std::fs::remove_dir(&file).expect("移除占位");
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(5, 6)})));
        s.flush_at(43);
        assert!(
            s.issues()
                .iter()
                .all(|i| i.kind != StoreIssueKind::PersistFailed),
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
        assert!(s
            .issues()
            .iter()
            .any(|i| i.kind == StoreIssueKind::PersistFailed));

        std::fs::remove_dir(&file).expect("解除写入故障");
        // 没有另一条 set/set_deferred：备份或退出再次 Flush 就应写出此前的值。
        s.flush_at(43);
        assert!(!s.deferred_pending());
        assert!(s
            .issues()
            .iter()
            .all(|i| i.kind != StoreIssueKind::PersistFailed));
        let reopened = store_in(dir.path());
        assert_eq!(reopened.get("overlayPosDeck"), Some(&geometry));
    }

    /// 设置的三种存档问题经 `HsSettings` 进状态页：`store` 恒为 `settings`，`kind` 的线上字符串逐一锁住。
    #[test]
    fn settings_issues_reach_the_status_page_with_contract_kinds() {
        let wire = |s: &SettingsStore| -> Vec<(Value, Value)> {
            crate::settings_state::HsSettings::of(s)
                .issues
                .iter()
                .map(|i| {
                    let v = serde_json::to_value(i).expect("序列化");
                    (v["store"].clone(), v["kind"].clone())
                })
                .collect()
        };
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::write(dir.path().join("settings.json"), "{ not json").expect("写夹具");
        std::fs::create_dir(dir.path().join("settings.json.corrupt-1700000000000"))
            .expect("占住备份名");
        assert_eq!(
            wire(&store_in(dir.path())),
            [
                (json!("settings"), json!("corrupt")),
                (json!("settings"), json!("read-error")),
            ]
        );

        let dir = tempfile::tempdir().expect("临时目录");
        let mut s = store_in(dir.path());
        let file = dir.path().join("settings.json");
        std::fs::remove_file(&file).expect("删");
        std::fs::create_dir(&file).expect("占位目录：rename 必失败");
        s.set_deferred(&patch(json!({"overlayPosDeck": anchored_pos(3, 4)})));
        s.flush_at(42);
        assert_eq!(wire(&s), [(json!("settings"), json!("persist-failed"))]);
    }

    /// 数凭据后端写入次数（写与删都算）的 [`FileStore`] 包装。
    #[derive(Debug)]
    struct CountingSecrets {
        inner: FileStore,
        writes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl CountingSecrets {
        fn count(&self) {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl SecretStore for CountingSecrets {
        fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
            self.count();
            self.inner.set(key, value)
        }
        fn delete(&self, key: &str) -> Result<(), IntegrationError> {
            self.count();
            self.inner.delete(key)
        }
        fn backend(&self) -> &'static str {
            "counting"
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
                inner: FileStore::in_dir(dir),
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
            let backend = FileStore::in_dir(dir.path());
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

    /// 补偿写也失败的后端：第 `fail_from` 次起的写（含删）一律失败。
    #[derive(Debug)]
    struct FlakySecrets {
        inner: FileStore,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        fail_from: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl FlakySecrets {
        fn admit(&self) -> Result<(), IntegrationError> {
            use std::sync::atomic::Ordering::SeqCst;
            let n = self.calls.fetch_add(1, SeqCst) + 1;
            if n >= self.fail_from.load(SeqCst) {
                return Err(IntegrationError::Secret {
                    op: "set",
                    detail: format!("第 {n} 次写被拒"),
                });
            }
            Ok(())
        }
    }

    impl SecretStore for FlakySecrets {
        fn get(&self, key: &str) -> Result<Option<String>, IntegrationError> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), IntegrationError> {
            self.admit()?;
            self.inner.set(key, value)
        }
        fn delete(&self, key: &str) -> Result<(), IntegrationError> {
            self.admit()?;
            self.inner.delete(key)
        }
        fn backend(&self) -> &'static str {
            "flaky"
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
                inner: FileStore::in_dir(dir.path()),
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
}
