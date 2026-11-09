//! 设置读写、净化与密钥封装。
//!
//! # 落盘与读盘
//!
//! 落盘体由 `AppSettings` 序列化而来（camelCase、字段顺序 = `hm_contract::types::AppSettings` 的声明顺序），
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

use hm_contract::types::{AppSettings, SecretIssueKind, StoreIssueKind};
use hm_domain::settings_rules::{
    couple_tray_patch, default_settings_map, redact_settings, stored_settings_version_is_current,
    KEYRING_SECRET_PREFIX, SECRET_KEYS, SETTINGS_LOAD_FAILED,
};
use serde_json::{Map, Value};

use crate::integration_error::IntegrationError;
use crate::secrets::SecretStore;

/* ─────────────────────── 纯规则（hm_domain::settings_rules） ─────────────────────── */

/// IPC 层设置补丁净化：[`hm_domain::settings_rules::sanitize_settings_patch`]
/// 外加超限 JSON 键记 `warn!`。
#[must_use]
pub fn sanitize_settings_patch(raw: &Value) -> Map<String, Value> {
    warn_oversized_json_settings(raw);
    hm_domain::settings_rules::sanitize_settings_patch(raw)
}

/// 磁盘设置加载的净化：[`hm_domain::settings_rules::sanitize_stored_settings`]
/// 外加超限 JSON 键记 `warn!`。
#[must_use]
pub fn sanitize_stored_settings(raw: &Value) -> Map<String, Value> {
    warn_oversized_json_settings(raw);
    hm_domain::settings_rules::sanitize_stored_settings(raw)
}

/// JSON 文本键超过体积上限时只丢这一个键、补丁其余照写——记一条 `warn!`，不静默丢弃。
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

/// 设置落盘：走 `hm_data::fs::atomic` 的共享实现——
/// 临时文件名 `.<base>.<pid>.<hex>.tmp`、Windows 杀软 / 句柄占用时 rename 有限重试、
/// 失败清掉残留；启动时由 [`SettingsStore::load`] 清理别的进程留下的过期临时文件。
///
/// 设置**不** fsync（rename 仍是原子的，崩溃最坏回到上一份完整设置）；
/// 战绩 / 竞技场这类不可再生的记录仍走 fsync 档。
fn write_settings_file(file: &Path, body: &[u8]) -> std::io::Result<()> {
    hm_data::fs::write_file_atomic(file, body, hm_data::fs::AtomicWriteOptions::fast())
        .map_err(hm_data::fs::FsError::into_io)
}

/* ─────────────────────────────── Store ─────────────────────────────── */

/// 存档问题（子集；完整类型在 `hm_contract::types`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsIssue {
    pub kind: StoreIssueKind,
    pub ts: i64,
    pub detail: Option<String>,
    pub error: Option<hm_contract::types::HostErrorVM>,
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
/// 此后凭据后端里确定存着的明文（「未变化不重写」的判据）。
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
    Write(hm_contract::types::HostErrorVM),
}

impl SettingsError {
    fn io(e: &std::io::Error) -> Self {
        Self::Write(hm_contract::types::HostErrorVM {
            kind: hm_core::err_kind::of_io(e),
            detail: e.to_string(),
        })
    }

    /// 判不出类别的失败（凭据后端、序列化、宿主上下文未装配）。
    pub(crate) fn other(detail: impl Into<String>) -> Self {
        Self::Write(hm_contract::types::HostErrorVM {
            kind: hm_core::err_kind::ErrKind::Other,
            detail: detail.into(),
        })
    }

    /// 存档问题那一份（类别 + 原文）。
    fn host_error(&self) -> hm_contract::types::HostErrorVM {
        match self {
            Self::Write(e) => e.clone(),
            Self::LoadFailed => hm_core::err_kind::other(SETTINGS_LOAD_FAILED),
        }
    }
}

/// 一次落盘成功后的密钥记账：`(next_secrets, next_synced)`——密钥的磁盘形态与确定在后端里的明文。
type WrittenSecrets = (BTreeMap<String, String>, BTreeMap<String, String>);

/// 一次设置落盘作业：设置内容锁内由 [`SettingsStore::stage_set`] /
/// [`SettingsStore::stage_flush`] 准备内存形态，内容锁外由 [`SettingsWrite::run`] 做 IO
/// （凭据管理器 + 原子写）；`SettingsIo` 串行化写入，再回内容锁内由
/// [`SettingsStore::finish_write`] 记账或回滚。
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
    /// 失败时：凭据后端已被本次改写、又没能补偿回去的密钥——记账时从同步缓存里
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
    /// 密钥先进凭据后端、`settings.json` 后写。文件没写成（或第二个密钥写失败）时，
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

    /// 落盘失败后把本次改写过的凭据后端条目补回写入前的值。返回补偿不了的键。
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
    /// 只有**值确实变了**（或盘上还不是本键的 `keyring:v1:` 占位）的密钥才进后端；
    /// 已空又被清空一次的也不再删第二遍。`touched` 记下本次真的改写了后端的键。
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

/// 测试探针：落盘作业真正做 IO 的那一刻回调，测试据此断言「此刻不在 `Ctx` 锁内」。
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

/// 设置存储。
///
/// 内部状态是 `serde_json::Map`（保序，来自 workspace 的 `serde_json/preserve_order`），
/// 对外用 [`SettingsStore::typed`] 转成 [`AppSettings`]。这样「磁盘形状」与「业务类型」
/// 两件事各归各位。
#[derive(Debug)]
pub struct SettingsStore {
    file: PathBuf,
    data: Map<String, Value>,
    /// 凭据后端（`Arc`：落盘作业要在 `Ctx` 锁外用它）
    secrets: Arc<dyn SecretStore>,
    /// 最近一次成功 / 原始磁盘形态；后端暂不可用时必须原样保留
    persisted_secrets: BTreeMap<String, String>,
    dirty_secrets: BTreeMap<String, ()>,
    /// 凭据后端里**确定**存着的明文（加载时读回的 / 本进程写成功的）。
    ///
    /// 保存时明文与这里一致、且磁盘占位已是 `keyring:v1:` 的密钥不再重写——
    /// 以前每次 `set`（含几何合并写的 flush）都把全部密钥重写一遍凭据管理器。
    synced_secrets: BTreeMap<String, String>,
    /// 读失败的时刻（文件在但读不动，或坏档没留住副本）；有值即本次会话拒写
    load_failed_at: Option<i64>,
    /// 读不动时系统给的失败（坏档没留住副本时没有）
    load_error: Option<hm_contract::types::HostErrorVM>,
    corrupt: Option<CorruptNote>,
    /// 最近一次落盘失败：`(时刻, 原因)`，下一次落盘成功即清
    persist_error: Option<(i64, hm_contract::types::HostErrorVM)>,
    /// 逐键的密钥缺失原因：`SECRET_KEYS` 里查得到值但用不了的才登记；
    /// 用户重填成功（[`SettingsStore::commit_written`]）即清掉。
    secret_issues: BTreeMap<String, SecretIssueKind>,
    /// 待写的合并结果
    deferred_pending: bool,
    /// 内存设置的修订号：内容每变一次（含回滚）递增（`settings` 分片的版本号）
    revision: u64,
    /// 脱敏副本的记忆化：`(revision, 副本)`，见 [`SettingsStore::redacted_shard`]
    redacted_memo: Option<(u64, std::sync::Arc<Value>)>,
    /// 本会话里首启预览临时解锁期间有人显式写过 `clickThroughLocked`（托盘 / 热键 / 悬浮层锁定按钮 /
    /// 设置页），之后不再临时解锁、以落盘值为准。只在内存里，不落盘。见 [`SettingsStore::onboarding_preview_unlocked`]
    preview_unlock_released: bool,
    /// 本会话里有人把 `overlayPreview` 写成开（且此后还没进过真实对局）。临时解锁只认「这一次运行里
    /// 真的开了预览」：`overlayPreview` 会落盘，重启后盘上的开不算数；真实对局开局即收回（[`SettingsStore::note_real_game`]）。
    /// 只在内存里，不落盘。
    preview_armed: bool,
    /// 宿主最近一次报来的「真实对局进行中」（[`SettingsStore::note_real_game`]）；对局中不临时解锁。
    in_real_game: bool,
    /// 加载时 `settings.json` 是否不存在（全新安装 / 被清空重建）。
    ///
    /// `data` 在 `load()` 里先铺 `default_settings_map()`（`lang` 非空）再叠盘上的值，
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
        // 上次崩溃在「写临时文件 → rename」之间留下的残留（别的进程、超过 1 h 的才删）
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
        // 读盘遗留的「不常驻 + 关窗最小化」（手改文件）同样纠正
        couple_tray_patch(&Map::new(), &mut data);
        store.data = data;

        // best-effort 回写：磁盘写不动时降级运行，而不是让应用起不来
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

    /// 首启引导第 4 步预览悬浮层期间**临时解锁**穿透（用户裁定），好让新用户
    /// 拖动 / 调整面板（新装出厂锁定）。
    ///
    /// 条件：落盘值是锁定、引导未完成（`onboardingDone` 假）、总开关与预览都开着、本会话没有显式写过锁定键。
    /// 另加两条：预览是**本次运行里**打开的（盘上遗留的 `overlayPreview: true` 不算，重启即收回），且此后
    /// 没进过真实对局、眼下也不在对局中（[`Self::note_real_game`]）——用户关掉引导卡没点「不再显示」、从状态页开着
    /// 预览进了对局，悬浮层不会一直解锁。
    /// **只在读侧生效、从不写盘**：预览关掉、引导完成或「不再显示」、总开关关掉，同一次写入之后条件即不成立，
    /// 恢复原锁定态；应用退出 / 崩溃 / 强退时盘上始终是原来的 `clickThroughLocked: true`，不会留成解锁。
    /// 读穿透的各处（窗口穿透下发、穿透轮询、悬浮层阶段机开关、状态页、托盘勾选、下发渲染层的设置分片）
    /// 一律经 [`SettingsStore::click_through_locked`]，悬浮层读的是分片里的生效值。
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

    /// 宿主报「真实对局进行中」的电平（引擎发布的 `in_game`），可每拍重复调。开局（假 → 真）收回首启预览的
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

    /// `key`（`SECRET_KEYS` 之一）当前的缺失原因；密钥本来就没填过（或已可用）
    /// 时缺省。用户经 [`SettingsStore::set`] 成功重填后清除。
    #[must_use]
    pub fn secret_issue(&self, key: &str) -> Option<SecretIssueKind> {
        self.secret_issues.get(key).copied()
    }

    /// 加载时 `settings.json` 是否不存在（全新安装）；已有文件时恒为 false。
    #[must_use]
    pub fn fresh(&self) -> bool {
        self.is_fresh
    }

    /// 密钥后端名（进诊断包）。
    #[must_use]
    pub fn secret_backend(&self) -> &'static str {
        self.secrets.backend()
    }

    /// 存档问题。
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

    /// 同步写：先把待写的几何补丁合并进去，失败回滚内存并返回 `Err`。
    ///
    /// 就地做 IO（启动期 / 测试用）。`Ctx` 里的设置一律走 [`crate::context::AppContext::write_settings`]：
    /// 锁内 [`SettingsStore::stage_set`]、锁外 [`SettingsWrite::run`]、回锁 [`SettingsStore::finish_write`]。
    ///
    /// # Errors
    ///
    /// 读失败会话拒写 / 凭据管理器或原子写失败（内存已回滚）。
    pub fn set(&mut self, patch: &Map<String, Value>) -> Result<(), SettingsError> {
        let done = self.stage_set(patch).run();
        self.finish_write(done, hm_data::clock::system_now_ms())
    }

    /// 锁内的那一半：补丁合进内存（含待写的几何合并结果），备好落盘作业。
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
        // 临时解锁期间显式写锁定键 = 用户自己定了，此后按落盘值（写的是与落盘相同的 true 也算）
        if patch.contains_key("clickThroughLocked") && self.onboarding_preview_unlocked() {
            self.preview_unlock_released = true;
        }
        // 本次运行里打开预览才算数（关掉即撤销；写失败回滚成关时条件里的 `overlayPreview` 自然不成立）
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

    /// 高频几何写入的合并入口：只改内存并置位待写。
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
    /// 失败记下时刻（状态页不再显示 ts=0）、成功清掉错误——
    /// 旧实现一次瞬时失败后「设置落盘失败」一直挂到下一次显式 `set`。
    ///
    /// 就地做 IO；`Ctx` 里的设置走 [`crate::context::AppContext::flush_settings`]。
    pub fn flush(&mut self) {
        self.flush_at(hm_data::clock::system_now_ms());
    }

    /// [`SettingsStore::flush`] 的可注入时刻版。
    pub fn flush_at(&mut self, now_ms: i64) {
        if let Some(job) = self.stage_flush() {
            let done = job.run();
            // 失败已在 finish_write 里记账，这里没有别的可做
            let _ = self.finish_write(done, now_ms);
        }
    }

    /// 锁内的那一半：有待写的几何合并结果就备成落盘作业，没有返回 `None`。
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

    /// 回锁记账：成功时记下密钥的磁盘形态、清掉这次写进去的脏标记与落盘错误；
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
        // 后端被改写又没能补偿的密钥，下一次保存必须按内存值重写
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
        // 用户在这次落盘里主动改过这个密钥（哪怕改成空串主动清空）就清掉缺失提示——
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
        // 后端被改写又没能补偿的密钥，下一次保存按内存值重写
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

    /// `settings` 分片：`(revision, 脱敏副本)`，按 revision 记忆化。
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
        // 分片里给生效值（悬浮层读 `settings.clickThroughLocked`）。设置写入会更新 revision；
        // `note_real_game` 引起生效锁定变化时也会更新 revision，因此撤销临时预览会使缓存失效。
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

/// 状态页 / 首启引导的设置读取口：`StatusFlags::from_settings` 与
/// `StatusPageSettings::from_settings` 在 hm-domain 里是泛型 `S: SettingsView`，这里转调同名固有方法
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
#[path = "settings_tests.rs"]
mod tests;
