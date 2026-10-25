//! 设置状态、到达序与持久化提交。壳层不拥有 SettingsStore，也不在窗口状态锁下准备或完成写盘。
use crate::lock_order::{LockRank, OrderedMutex, Ranked};
use crate::settings::SettingsStore;
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

/// 字符串资源（TS `i18n.I18n`）：读 `locales/<lang>.json`，随 `i18n` 事件下发。
#[derive(Debug, Default)]
pub struct I18n {
    lang: String,
    dict: Map<String, Value>,
    /// 字典的 JSON（载入时序列化一次，`i18n` 事件直接用，AR-06）
    json: Option<std::sync::Arc<str>>,
}

impl I18n {
    /// 读某语言的字典（**做 IO**：在 设置内容 锁外调，读好再整份换进去，C1-06）。
    ///
    /// `lang` 必须已过 [`crate::settings::normalize_lang`]（它参与文件名拼接，白名单是防路径
    /// 穿越的唯一屏障；这里再过一遍）。
    #[must_use]
    pub fn read(dir: &std::path::Path, lang: &str) -> Self {
        let lang = crate::settings::normalize_lang(Some(&Value::from(lang)));
        let dict = std::fs::read_to_string(dir.join(format!("{lang}.json")))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_else(|| {
                tracing::warn!("[i18n] 读不到 {lang}.json，按空字典运行");
                Map::new()
            });
        let json = serde_json::to_string(&dict).ok().map(std::sync::Arc::from);
        I18n {
            lang: lang.to_string(),
            dict,
            json,
        }
    }

    /// 就地载入某语言的字典（启动期 / 测试用；设置内容 里的切语言走 [`I18n::read`] + 换入）。
    pub fn load(&mut self, dir: &std::path::Path, lang: &str) {
        *self = Self::read(dir, lang);
    }

    /// 取一条文案；缺失时回落到 `fallback`（TS `t(key, fallback)`）。
    #[must_use]
    pub fn t<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.dict
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(fallback)
    }

    /// 整本字典（`get-state` 的完整快照里带这一份）。
    #[must_use]
    pub fn all(&self) -> Value {
        Value::Object(self.dict.clone())
    }

    /// 整本字典的 JSON（随 `i18n` 事件下发；载入时已序列化好，每帧不再克隆 + 序列化）。
    #[must_use]
    pub fn json(&self) -> std::sync::Arc<str> {
        self.json
            .clone()
            .unwrap_or_else(|| std::sync::Arc::from("{}"))
    }

    #[must_use]
    pub fn lang(&self) -> &str {
        &self.lang
    }
}

/// 设置写入的到达序（A2-09）。
///
/// 命令异步化（AR-01）之后，`set-setting` 的命令体跑在阻塞线程池里：tokio 任务的起跑顺序、
/// `spawn_blocking` 的到达顺序、`settings_serial`（std Mutex，Windows 上是 SRWLOCK）的放行顺序
/// 都不等于 invoke 顺序。同一个键连写两次（勾选后又取消、连点色点）时旧值可能后落盘。
///
/// 做法：invoke 包装层（`lib.rs` 的 `invoke_handler`，**主线程上按到达顺序**执行）给设置类命令
/// 领号（[`SettingsSequencer::issue`]）；命令体按「命令 + 窗口 + 参数」指纹认领自己的号
/// （[`SettingsSequencer::claim`]），写入时丢掉同键上已被更晚到达的写覆盖过的值
/// （[`crate::context::AppContext::write_settings_ordered`]）。指纹相同的调用内容完全一样、可以互换，
/// 所以同指纹取最早的号即可。
///
/// 这把锁是**叶子锁**：可以在 设置内容 锁内取，持有期间不取任何别的锁。
#[derive(Debug, Default)]
pub struct SettingsSequencer {
    inner: Mutex<SequencerState>,
}

#[derive(Debug, Default)]
struct SequencerState {
    next: u64,
    /// 已领号、命令体尚未认领的调用（指纹, 序号），按到达顺序
    pending: VecDeque<(String, u64)>,
    /// 每个设置键最近一次生效写入的到达序号
    applied: HashMap<String, u64>,
    /// 唯一落盘作业及被它暂时挡住的旧几何值；落盘闸保证最多一路在途。
    writing: Option<u64>,
    deferred: HashMap<String, (u64, Value)>,
}

impl SettingsSequencer {
    /// 待认领表的上限：命令体没跑到认领那一步（极少见）的号不会无限堆积。
    pub const PENDING_CAP: usize = 256;

    fn state(&self) -> MutexGuard<'_, SequencerState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn bump(st: &mut SequencerState) -> u64 {
        st.next += 1;
        st.next
    }

    /// invoke 包装层领号（主线程，按到达顺序）。
    pub fn issue(&self, fingerprint: String) -> u64 {
        let mut st = self.state();
        let seq = Self::bump(&mut st);
        if st.pending.len() >= Self::PENDING_CAP {
            st.pending.pop_front();
        }
        st.pending.push_back((fingerprint, seq));
        seq
    }

    /// 命令体认领自己的号：同指纹里最早的那一个；没领过就现领一个（= 此刻到达）。
    pub fn claim(&self, fingerprint: &str) -> u64 {
        let mut st = self.state();
        if let Some(pos) = st.pending.iter().position(|(f, _)| f == fingerprint) {
            if let Some((_, seq)) = st.pending.remove(pos) {
                return seq;
            }
        }
        Self::bump(&mut st)
    }

    /// 非 IPC 的写（托盘 / 热键 / 窗口事件）：此刻到达。
    pub fn fresh(&self) -> u64 {
        Self::bump(&mut self.state())
    }

    /// 剔除补丁里已被更晚到达的写覆盖过的键。
    pub fn drop_stale(&self, patch: &mut Map<String, Value>, seq: u64) {
        let st = self.state();
        patch.retain(|k, _| st.applied.get(k).is_none_or(|&last| last <= seq));
    }

    fn defer_stale(&self, patch: &mut Map<String, Value>, seq: u64) -> bool {
        let mut st = self.state();
        let mut pending = false;
        patch.retain(|key, value| {
            let Some(last) = st.applied.get(key).copied().filter(|last| *last > seq) else {
                return true;
            };
            if st.writing == Some(last)
                && st.deferred.get(key).is_none_or(|(saved, _)| *saved < seq)
            {
                st.deferred.insert(key.clone(), (seq, value.clone()));
                pending = true;
            }
            false
        });
        pending
    }

    /// 记下这些键在 `seq` 生效，并交回记之前的水位（C1-06）。
    ///
    /// 写盘挪到 设置内容 锁外之后，「剔除 → 改内存 → 记账」仍须在同一次 设置内容 持锁内完成（A2-09：
    /// 两条并发的写不能交错），而写盘结论要等锁外 IO 回来才知道——所以先记账，写盘失败再
    /// [`SettingsSequencer::finish_applied`] 撤销。
    pub fn mark_applied_undoable<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a String>,
        seq: u64,
    ) -> Vec<(String, Option<u64>)> {
        let mut st = self.state();
        st.writing = Some(seq);
        let mut before = Vec::new();
        for k in keys {
            before.push((k.clone(), st.applied.get(k).copied()));
            let slot = st.applied.entry(k.clone()).or_insert(seq);
            *slot = (*slot).max(seq);
        }
        before
    }

    /// 撤销 [`SettingsSequencer::mark_applied_undoable`]（写盘失败、内存已回滚）：只撤水位仍是
    /// `seq` 的键——期间更晚到达的写已经生效的不动。
    fn finish_applied(
        &self,
        before: Vec<(String, Option<u64>)>,
        seq: u64,
        succeeded: bool,
    ) -> Map<String, Value> {
        let mut st = self.state();
        st.writing = None;
        let deferred = std::mem::take(&mut st.deferred);
        if succeeded {
            return Map::new();
        }
        for (k, prev) in before {
            if st.applied.get(&k) != Some(&seq) {
                continue;
            }
            match prev {
                Some(v) => {
                    st.applied.insert(k, v);
                }
                None => {
                    st.applied.remove(&k);
                }
            }
        }
        let mut replay = Map::new();
        for (key, (saved_seq, value)) in deferred {
            if st.applied.get(&key).is_none_or(|last| *last < saved_seq) {
                st.applied.insert(key.clone(), saved_seq);
                replay.insert(key, value);
            }
        }
        replay
    }

    /// 记下这些键在 `seq` 生效（只在真的写成之后调）。
    pub fn mark_applied<'a>(&self, keys: impl IntoIterator<Item = &'a String>, seq: u64) {
        let mut st = self.state();
        for k in keys {
            let slot = st.applied.entry(k.clone()).or_insert(seq);
            *slot = (*slot).max(seq);
        }
    }
}

/// 只读访问内容；可变访问仅在本服务的提交方法内。
#[derive(Debug)]
pub struct SettingsContent {
    pub settings: SettingsStore,
    pub i18n: Arc<I18n>,
}

#[derive(Debug)]
pub struct SettingsState {
    content: OrderedMutex<SettingsContent>,
    serial: OrderedMutex<()>,
    io: OrderedMutex<()>,
    order: SettingsSequencer,
}
impl SettingsState {
    pub fn new(settings: SettingsStore, i18n: I18n) -> Self {
        Self {
            content: OrderedMutex::new(
                LockRank::Settings,
                SettingsContent {
                    settings,
                    i18n: Arc::new(i18n),
                },
            ),
            serial: OrderedMutex::new(LockRank::SettingsSerial, ()),
            io: OrderedMutex::new(LockRank::SettingsIo, ()),
            order: SettingsSequencer::default(),
        }
    }
    pub fn read<R>(&self, f: impl FnOnce(&SettingsContent) -> R) -> R {
        f(&self.content.lock())
    }
    fn mutate<R>(&self, f: impl FnOnce(&mut SettingsContent) -> R) -> R {
        f(&mut self.content.lock())
    }
    pub fn serial(&self) -> Ranked<MutexGuard<'_, ()>> {
        self.serial.lock()
    }
    pub fn order(&self) -> &SettingsSequencer {
        &self.order
    }
    pub fn replace_i18n(&self, i18n: I18n) {
        self.mutate(|c| c.i18n = Arc::new(i18n));
    }
    pub fn note_real_game(&self, in_game: bool) -> bool {
        self.mutate(|c| c.settings.note_real_game(in_game))
    }
    pub fn frame(&self, want_dict: bool) -> FrameSettings {
        self.mutate(|c| FrameSettings::of(&mut c.settings, &c.i18n, want_dict))
    }
    pub fn redacted_shard(&self) -> (u64, Arc<Value>) {
        self.mutate(|c| c.settings.redacted_shard())
    }
    #[cfg(test)]
    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(&mut SettingsContent) -> R) -> R {
        self.mutate(f)
    }
    #[cfg(test)]
    pub(crate) fn io(&self) -> Ranked<MutexGuard<'_, ()>> {
        self.io.lock()
    }
    #[cfg(test)]
    pub(crate) fn serial_held(&self) -> bool {
        self.serial.is_held()
    }
    #[cfg(test)]
    pub(crate) fn content_held(&self) -> bool {
        self.content.is_held()
    }
    fn finish_settings_write(
        &self,
        done: crate::settings::SettingsWriteDone,
        before: Vec<(String, Option<u64>)>,
        seq: u64,
    ) -> Result<(), crate::settings::SettingsError> {
        let now = crate::logging::now_ms();
        self.mutate(|c| {
            // 后到几何即使与本次写入同值，也有独立到达序；回滚不能只按值相等撤掉它。
            let newer: Map<String, Value> = {
                let order = self.order.state();
                before
                    .iter()
                    .filter(|(key, _)| order.applied.get(key).is_some_and(|last| *last > seq))
                    .filter_map(|(key, _)| {
                        c.settings
                            .get(key)
                            .cloned()
                            .map(|value| (key.clone(), value))
                    })
                    .collect()
            };
            let result = c.settings.finish_write(done, now);
            let mut replay = self.order.finish_applied(before, seq, result.is_ok());
            if result.is_err() {
                replay.extend(newer);
            }
            if !replay.is_empty() {
                c.settings.set_deferred(&replay);
            }
            result
        })
    }

    /// 写一份设置补丁（C1-06）：设置内容 锁内只合并内存、备作业，文件 / 凭据 IO 在锁外。
    ///
    /// 按「此刻到达」领号并记账（IR-D-17）：不在 invoke 包装层领号的写入（面板几何、
    /// `pick-hs-install-dir` / `skin-pick-image` 这类带文件对话框的命令、`overlay-hint-shown` 计数）
    /// 以前直接写、不记账——更早到达、命令体却排在后面的同键 `set-setting` 不会被
    /// [`SettingsSequencer::drop_stale`] 剔除，会把这次写盖回去。号在落盘闸内领：同为「此刻到达」
    /// 的写按落盘顺序递增，互相不剔除。
    ///
    /// # Errors
    ///
    /// 设置落盘失败（内存已逐键回滚，记账已撤销）。
    pub fn write_settings(
        &self,
        patch: &Map<String, Value>,
    ) -> Result<(), crate::settings::SettingsError> {
        let order = &self.order;
        let _io = self.io.lock();
        let seq = order.fresh();
        let (job, before) = self.mutate(|c| {
            let job = c.settings.stage_set(patch);
            (job, order.mark_applied_undoable(patch.keys(), seq))
        });
        let done = job.run();
        self.finish_settings_write(done, before, seq)
    }

    /// 把待写的几何合并结果落盘（无待写时成功空操作）：IO 在设置内容锁外。
    ///
    /// # Errors
    ///
    /// 落盘失败原样返回，同时保留待写状态和错误记录，供下一次冲刷重试。
    pub fn flush_settings(&self) -> Result<(), crate::settings::SettingsError> {
        let _io = self.io.lock();
        let Some(job) = self.mutate(|c| c.settings.stage_flush()) else {
            return Ok(());
        };
        let done = job.run();
        let now = crate::logging::now_ms();
        self.mutate(|c| c.settings.finish_write(done, now))
    }

    /// 按到达序写设置补丁（A2-09）：剔除同键上已被更晚到达的写覆盖过的值，其余照写
    /// （`deferred` = 纯几何补丁走合并写），写成之后记账。剔除、改内存、记账在同一次 设置内容 持锁内完成，
    /// 两条并发的写不会「先比对、后改」地交错；写盘在锁外（C1-06），失败时撤销记账、内存逐键回滚。
    ///
    /// 返回 `Ok(false)`：整个补丁都已过期，什么也没写（调用方不跑副作用）。`patch` 会被就地剔除，
    /// 调用方据此算副作用。
    ///
    /// # Errors
    ///
    /// 设置落盘失败（内存已回滚，不记账）。
    pub fn write_settings_ordered(
        &self,
        patch: &mut Map<String, Value>,
        seq: u64,
        deferred: bool,
    ) -> Result<bool, crate::settings::SettingsError> {
        let order = &self.order;
        if deferred {
            // 合并写只改内存、不写盘：不取落盘闸（拖动的高频写不该排在别人的写盘后面）
            return Ok(self.mutate(|c| {
                let pending = order.defer_stale(patch, seq);
                if patch.is_empty() {
                    return pending;
                }
                c.settings.set_deferred(patch);
                order.mark_applied(patch.keys(), seq);
                true
            }));
        }
        let _io = self.io.lock();
        let staged = self.mutate(|c| {
            order.drop_stale(patch, seq);
            // r15 U3：「不常驻托盘 + 关窗最小化」自动纠正；补上的键随补丁一起记账、算副作用
            crate::settings::couple_tray_patch(c.settings.raw(), patch);
            if patch.is_empty() {
                return None;
            }
            let job = c.settings.stage_set(patch);
            Some((job, order.mark_applied_undoable(patch.keys(), seq)))
        });
        let Some((job, before)) = staged else {
            return Ok(false);
        };
        let done = job.run();
        self.finish_settings_write(done, before, seq)?;
        Ok(true)
    }

    /// 托盘 / 热键的布尔开关切换（A2-10）：读、取反、改内存在**同一次** 设置内容 持锁内，并按「此刻到达」
    /// 记账——之前到达、命令体还没跑的同键 `set-setting` 不会再把它盖回去。写盘在锁外（C1-06）。
    ///
    /// 返回新值；`Ok(None)` 表示此刻已有更晚到达的写生效（不切换）。主线程调用：**不取**
    /// `settings_serial`（设置副作用会同步等主线程，主线程等那把锁会死锁）。
    ///
    /// # Errors
    ///
    /// 设置落盘失败（内存已回滚）。
    pub fn toggle_setting_flag(
        &self,
        key: &str,
    ) -> Result<Option<bool>, crate::settings::SettingsError> {
        let seq = self.order.fresh();
        let order = &self.order;
        let _io = self.io.lock();
        let staged = self.mutate(|c| {
            // U2：锁定键按生效值翻转（与托盘勾选、悬浮层看到的同一个值），写入后临时解锁让位于落盘值
            let current = if key == "clickThroughLocked" {
                c.settings.click_through_locked()
            } else {
                c.settings.flag(key)
            };
            let next = !current;
            let mut patch = Map::new();
            patch.insert(key.to_string(), Value::from(next));
            order.drop_stale(&mut patch, seq);
            if patch.is_empty() {
                return None;
            }
            let job = c.settings.stage_set(&patch);
            Some((next, job, order.mark_applied_undoable(patch.keys(), seq)))
        });
        let Some((next, job, before)) = staged else {
            return Ok(None);
        };
        let done = job.run();
        self.finish_settings_write(done, before, seq)?;
        Ok(Some(next))
    }
}

/// 帧装配需要的设置侧输入；在设置锁内一次采齐，随后与壳层/引擎独立合成。
#[derive(Debug)]
pub struct FrameSettings {
    pub mask: Option<(String, String)>,
    pub lang: String,
    pub shard: (u64, Arc<Value>),
    pub status_flags: crate::status::StatusFlags,
    pub page_settings: crate::status_page::StatusPageSettings,
    pub overlay_flags: hm_core::overlay_vm::OverlayFlags,
    pub hs: HsSettings,
    pub i18n: Arc<str>,
    pub dict: Option<Value>,
}
impl FrameSettings {
    pub(crate) fn of(settings: &mut SettingsStore, i18n: &I18n, want_dict: bool) -> Self {
        Self {
            mask: hm_domain::streamer::streamer_should_mask_state(settings.flag("streamerMode"))
                .then(|| {
                    (
                        i18n.t("mask.opponent", "对手").to_string(),
                        i18n.t("mask.opponentN", "对手 {n}").to_string(),
                    )
                }),
            lang: i18n.lang().to_string(),
            shard: settings.redacted_shard(),
            status_flags: crate::status::StatusFlags::from_settings(settings),
            page_settings: crate::status_page::StatusPageSettings::from_settings(settings),
            overlay_flags: overlay_flags_of(settings),
            hs: HsSettings::of(settings),
            i18n: i18n.json(),
            dict: want_dict.then(|| i18n.all()),
        }
    }
}

/// 健康与集成状态装配要用的设置事实；不含密钥值。
#[derive(Debug)]
pub struct HsSettings {
    pub issues: Vec<hm_core::types::StoreIssue>,
    pub obs_enabled: bool,
    pub twitch_enabled: bool,
    pub http_overlay_enabled: bool,
    pub obs_secret_issue: Option<hm_core::types::SecretIssueKind>,
    pub twitch_secret_issue: Option<hm_core::types::SecretIssueKind>,
}
impl HsSettings {
    pub fn of(settings: &SettingsStore) -> Self {
        use hm_core::types::{StoreIssue, StoreIssueKind as K, StoreKind};
        let obs_enabled = settings.flag("obsEnabled");
        let twitch_enabled = settings.flag("twitchEnabled");
        Self {
            issues: settings
                .issues()
                .into_iter()
                .map(|i| StoreIssue {
                    store: StoreKind::Settings,
                    kind: match i.kind {
                        "read-error" => K::ReadError,
                        "archive-failed" => K::ArchiveFailed,
                        "persist-failed" => K::PersistFailed,
                        _ => K::Corrupt,
                    },
                    ts: i.ts,
                    backup: i.backup,
                    dropped: None,
                    total: None,
                    detail: i.detail,
                })
                .collect(),
            obs_enabled,
            twitch_enabled,
            http_overlay_enabled: settings.flag("httpOverlayEnabled"),
            obs_secret_issue: obs_enabled
                .then(|| settings.secret_issue("obsPassword"))
                .flatten(),
            twitch_secret_issue: twitch_enabled
                .then(|| settings.secret_issue("twitchOauth"))
                .flatten(),
        }
    }
}
pub(crate) fn overlay_flags_of(
    settings: &crate::settings::SettingsStore,
) -> hm_core::overlay_vm::OverlayFlags {
    hm_core::overlay_vm::OverlayFlags {
        overlay_enabled: settings.flag("overlayEnabled"),
        overlay_preview: settings.flag("overlayPreview"),
        extra_windows: settings.flag("extraWindows"),
        expert: settings.text("uiMode") == "expert",
        click_through_locked: settings.click_through_locked(),
        show_opponent_panel: settings.flag("showOpponentPanel"),
        show_secrets: settings.flag("showSecrets"),
        show_opp_hand_markers: settings.flag("showOppHandMarkers"),
        show_effects: settings.flag("showEffects"),
        show_play_order: settings.flag("showPlayOrder"),
        show_bg_panel: settings.get("showBgPanel").and_then(Value::as_bool) != Some(false),
    }
}
