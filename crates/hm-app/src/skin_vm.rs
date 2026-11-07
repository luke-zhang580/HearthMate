//! 宿主皮肤 VM 与皮肤写入闸（WASM 重写批 3，M-08：皮肤引擎下沉；台账 `ir2/raw/C.md` §5.1 批 3 行）。
//!
//! 皮肤引擎本体在 `hm_contract::skin`（编辑器通过只读草稿 IPC 使用）。这里只做宿主侧的
//! 三件事：
//!
//! 1. **`AppState.skin` 分片**（[`SkinShardCache::shard`]）：从设置分片（脱敏副本，皮肤键不受脱敏影响）抄出 12 个
//!    `skin*` 键 + `overlayOpacity`，算一份 `SkinFrameVM`（主窗 / 悬浮层各一套令牌表与宿主属性；基底
//!    「跟随系统」时另带系统浅色那两套）。两级记忆化（P3-4）：设置分片没换（同修订号、同一个 `Arc`）
//!    直接复用，连指纹都不算；设置改过才算**皮肤输入指纹**——改的不是皮肤键就复用、不重发。指纹即分片
//!    版本号（同指纹 ⇒ 同内容，纯函数）。
//! 2. **`set-setting` 写入闸**（[`screen_skin_patch`]）：补丁里的 `skinAdvancedJson` 过一遍
//!    `advanced_json_issues`，不过就从补丁里摘掉（TS 设置页本就「只在 validateSkin.ok 时落盘」，
//!    宿主此前只验「是 JSON 对象」）；P3-2 起摘掉的原因随回包 `IpcApplied.skinIssues` 回给渲染层。
//! 3. **`skin-import` 读入闸**（[`skin_import_issues`]）：同一份校验。R10-X1：不收**不再**回 `baddata`——原文照回、
//!    原因随 `SkinImportReply.issues`（渲染层照修前填进编辑框、逐条列原因、不落盘）；`baddata` 只留给形状不对。
//!
//! # 帧载荷
//!
//! 分片只在皮肤输入变化时发（全局 emit 一次，与 `settings` 分片同批）：默认石板约 5 KB × 2 套
//! （主窗 / 悬浮层），`auto` 基底再翻一倍。热帧不变（`skin` 是分片键，热帧直出整键跳过）。
//!
//! # 记忆化的锁
//!
//! [`SkinShardCache`] 每个 `AppContext` 一份（帧装配经 `DataPlane` 拿到同一份，主窗标题栏经 `AppContext` 拿），
//! 里面是一把叶子锁（不进锁秩系统，同 `stores.rs` 模块头「其余小锁」）：持锁只读 / 换一份 [`SkinShardMemo`]，
//! 不取任何锁，指纹与派生都在锁外做。快路径的键是「设置修订号 + 设置分片的 `Arc` 身份」：修订号只在一份设置存储里
//! 递增，同一份备忘录喂进别的设置来源（测试里共用一份数据面）时单看它会串值；`Arc` 身份全局唯一（备忘录自己持有
//! 一份克隆，地址不会被复用），两者都对上才说明是同一份设置。慢路径的键仍是内容指纹，同样不串值。

use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, MutexGuard};

use hm_contract::skin::{
    advanced_json_issues, skin_frame_vm, SkinIssue, SkinIssueVM, SkinSettings, SkinTone,
};
use hm_core::types::AppSettings;
use serde_json::{Map, Value};

use crate::state::ShardValue;

pub(crate) use hm_contract::skin::draft::{
    catalog as draft_catalog, default_thumb, evaluate as evaluate_draft,
};

/// 决定 `SkinFrameVM` 的设置键：12 个 `skin*` 键 + `overlayOpacity`（TS 注入器 `SKIN_FP_KEYS` 同表）。
pub const SKIN_FP_KEYS: [&str; 13] = [
    "skinPreset",
    "skinBase",
    "skinBgMode",
    "skinBgColor",
    "skinBgImage",
    "skinBgMask",
    "skinBgBlur",
    "skinBgFit",
    "skinAccent",
    "skinClassScheme",
    "skinSemanticScheme",
    "skinAdvancedJson",
    "overlayOpacity",
];

/// 高级层 JSON 的设置键。
const ADVANCED_JSON_KEY: &str = "skinAdvancedJson";

/// 最近一次算出的皮肤分片（叶子锁，见模块头）。
#[derive(Debug, Default)]
pub struct SkinShardCache {
    memo: Mutex<Option<SkinShardMemo>>,
}

/// [`SkinShardCache`] 里的一份：上一帧的设置分片（修订号 + 同一个 `Arc`）与它对应的皮肤分片。
#[derive(Debug)]
struct SkinShardMemo {
    /// 设置分片的修订号（`SettingsStore` 每写一次加一）
    settings_rev: u64,
    /// 设置分片本身：设置分片按修订号记忆化，设置没改过就是同一个 `Arc`；这里持有一份克隆，地址不会被别的值复用
    settings: Arc<Value>,
    /// 皮肤输入指纹（= 分片版本号）
    fp: u64,
    shard: ShardValue,
}

impl SkinShardMemo {
    /// 快路径：还是同一份设置分片（同修订号、同一个 `Arc`）——一个键都没改过，不必再算指纹。
    fn same_settings(&self, settings_rev: u64, settings: &Arc<Value>) -> Option<ShardValue> {
        (self.settings_rev == settings_rev && Arc::ptr_eq(&self.settings, settings))
            .then(|| self.shard.clone())
    }

    /// 慢路径命中：设置改过、但皮肤输入没变（改的是别的键）——复用同一个分片与版本号（广播器不重发），
    /// 换上这份设置，下一帧走快路径。
    fn same_skin(
        &mut self,
        fp: u64,
        settings_rev: u64,
        settings: &Arc<Value>,
    ) -> Option<ShardValue> {
        if self.fp != fp {
            return None;
        }
        self.settings_rev = settings_rev;
        self.settings = Arc::clone(settings);
        Some(self.shard.clone())
    }
}

/// 皮肤输入指纹：[`SKIN_FP_KEYS`] 的原始 JSON 值逐个入哈希（只读不拷贝；高级层文本最长 64 KB——P3-4 起只在
/// 设置分片换了时算，不再每帧算）。
#[must_use]
pub fn skin_fingerprint(settings: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for key in SKIN_FP_KEYS {
        key.hash(&mut h);
        match settings.get(key) {
            None => 0_u8.hash(&mut h),
            Some(Value::String(s)) => {
                1_u8.hash(&mut h);
                s.hash(&mut h);
            }
            Some(Value::Number(n)) => {
                2_u8.hash(&mut h);
                n.as_f64().map(f64::to_bits).hash(&mut h);
            }
            Some(other) => {
                3_u8.hash(&mut h);
                other.to_string().hash(&mut h);
            }
        }
    }
    h.finish()
}

/// 设置 JSON → 皮肤设置切片 + `overlayOpacity`。缺键 / 形状不对的回出厂值（存储层已净化，正常不会发生）。
#[must_use]
pub fn skin_inputs(settings: &Value) -> (SkinSettings, f64) {
    let mut s = SkinSettings::default();
    let text = |key: &str| {
        settings
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let num = |key: &str| settings.get(key).and_then(Value::as_f64);
    fn literal<T: serde::de::DeserializeOwned>(settings: &Value, key: &str) -> Option<T> {
        settings
            .get(key)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
    }
    if let Some(v) = text("skinPreset") {
        s.skin_preset = v;
    }
    if let Some(v) = literal(settings, "skinBase") {
        s.skin_base = v;
    }
    if let Some(v) = literal(settings, "skinBgMode") {
        s.skin_bg_mode = v;
    }
    if let Some(v) = text("skinBgColor") {
        s.skin_bg_color = v;
    }
    if let Some(v) = text("skinBgImage") {
        s.skin_bg_image = v;
    }
    if let Some(v) = num("skinBgMask") {
        s.skin_bg_mask = v;
    }
    if let Some(v) = num("skinBgBlur") {
        s.skin_bg_blur = v;
    }
    if let Some(v) = literal(settings, "skinBgFit") {
        s.skin_bg_fit = v;
    }
    if let Some(v) = text("skinAccent") {
        s.skin_accent = v;
    }
    if let Some(v) = literal(settings, "skinClassScheme") {
        s.skin_class_scheme = v;
    }
    if let Some(v) = literal(settings, "skinSemanticScheme") {
        s.skin_semantic_scheme = v;
    }
    if let Some(v) = text(ADVANCED_JSON_KEY) {
        s.skin_advanced_json = v;
    }
    let opacity = num("overlayOpacity").unwrap_or_else(|| AppSettings::default().overlay_opacity);
    (s, opacity)
}

impl SkinShardCache {
    fn lock(&self) -> MutexGuard<'_, Option<SkinShardMemo>> {
        match self.memo.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// `AppState.skin` 分片（帧装配在两把锁外调，[`crate::app::compose_frame`]；入参就是同一帧的 `settings` 分片）。
    ///
    /// 版本号 = 皮肤输入指纹：皮肤键没变就是同一个 `Arc`、同一个版本，广播器不重发。P3-4：设置分片没换（同修订号、
    /// 同一个 `Arc`）时连指纹都不算——此前每帧对 13 个键（含最长 64 KB 的高级层文本）算一次哈希。
    #[must_use]
    pub fn shard(&self, settings_rev: u64, settings: &Arc<Value>) -> ShardValue {
        if let Some(hit) = self
            .lock()
            .as_ref()
            .and_then(|m| m.same_settings(settings_rev, settings))
        {
            return hit;
        }
        let fp = skin_fingerprint(settings);
        if let Some(hit) = self
            .lock()
            .as_mut()
            .and_then(|m| m.same_skin(fp, settings_rev, settings))
        {
            return hit;
        }
        let (inputs, opacity) = skin_inputs(settings);
        let vm = skin_frame_vm(&inputs, opacity);
        let value = serde_json::to_value(vm).unwrap_or_else(|e| {
            tracing::warn!("[skin] SkinFrameVM 序列化失败：{e}");
            Value::Null
        });
        let shard = ShardValue::versioned(fp, Arc::new(value));
        *self.lock() = Some(SkinShardMemo {
            settings_rev,
            settings: Arc::clone(settings),
            fp,
            shard: shard.clone(),
        });
        shard
    }
}

/// 主窗原生标题栏该用的明暗（UI5）：入参是 [`SkinShardCache::shard`] 的值（`SkinFrameVM` 的 JSON），按**有效基底**判。
///
/// - 基底「跟随系统」（分片带 `autoLight`）→ `None`，标题栏跟系统走。不能按其中一套的明暗钉死：Windows 上
///   `set_theme` 会连 WebView2 的 `prefers-color-scheme` 一起改，钉死后渲染层按系统偏好挑 `main` / `autoLight`
///   就永远挑同一套；
/// - 其余按主窗**真实底色**的明暗（`main.base`，IR-E2-06，不是名义基底——深色基底配浅色自定义底色时是浅）；
/// - 形状不对（序列化失败兜底的 `null` 等）→ `None`，退回跟系统，不乱钉。
#[must_use]
pub fn title_bar_theme(skin: &Value) -> Option<tauri::Theme> {
    if skin.get("autoLight").is_some_and(|v| !v.is_null()) {
        return None;
    }
    let base = skin.get("main")?.get("base")?;
    match serde_json::from_value::<SkinTone>(base.clone()).ok()? {
        SkinTone::Dark => Some(tauri::Theme::Dark),
        SkinTone::Light => Some(tauri::Theme::Light),
    }
}

/// `set-setting` 写入闸：补丁里的 `skinAdvancedJson` 没过皮肤校验就摘掉（其余键照写），回摘掉的原因。
///
/// `None` = 没摘（补丁里没有这个键，或它过了闸）；`Some(原因)`（非空）= 摘掉了，调用方把原因随回包回给渲染层
/// （P3-2：此前只回布尔、记一条 `warn!`，多键补丁照回 `ok`，用户数据被静默丢弃）。渲染层设置页只在本地
/// `validateSkin.ok` 时才写这个键，正常路径不会被摘；被摘说明写入方绕过了渲染层（或两侧口径漂移）。
pub fn screen_skin_patch(patch: &mut Map<String, Value>) -> Option<Vec<SkinIssueVM>> {
    let issues = advanced_json_issues(patch.get(ADVANCED_JSON_KEY)?.as_str()?);
    let first = issues.first()?.code.as_str();
    patch.shift_remove(ADVANCED_JSON_KEY);
    tracing::warn!("[settings] skinAdvancedJson 未通过皮肤校验（{first}），本次丢弃该键");
    Some(issues.iter().map(SkinIssue::to_vm).collect())
}

/// `skin-import` 读入闸：文件内容（已过扩展名 / 体积 / JSON 对象三道形状闸）再过同一份皮肤校验，回不收的原因
/// （空表 = 收下；口径见 `hm_contract::skin::advanced_json_issues`：两档基底任一 ok 即收，不收时回深色基底那一档的 errors）。
#[must_use]
pub fn skin_import_issues(text: &str) -> Vec<SkinIssueVM> {
    advanced_json_issues(text)
        .iter()
        .map(SkinIssue::to_vm)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::skin::advanced_json_accepted;
    use serde_json::json;

    fn settings(patch: Value) -> Value {
        let mut v = serde_json::to_value(AppSettings::default()).expect("出厂设置可序列化");
        if let (Some(base), Value::Object(p)) = (v.as_object_mut(), patch) {
            for (k, val) in p {
                base.insert(k, val);
            }
        }
        v
    }

    /// 一帧的设置分片（修订号 + 新的 `Arc`）→ 皮肤分片（每次一份新的备忘录）。
    fn shard_of(rev: u64, patch: Value) -> ShardValue {
        SkinShardCache::default().shard(rev, &Arc::new(settings(patch)))
    }

    /// 出厂设置的皮肤分片：主窗 / 悬浮层两套齐全，悬浮层带 `panelAlpha`，非 auto 基底不带 `autoLight`。
    #[test]
    fn default_settings_shard_carries_two_hosts() {
        let shard = shard_of(1, json!({}));
        let v = &*shard.value;
        assert_eq!(
            v["main"]["cssVars"]["--hm-surface-rgb"],
            json!("250 249 245")
        );
        assert_eq!(
            v["overlay"]["cssVars"]["--hm-surface-rgb"],
            json!("24 27 34")
        );
        assert_eq!(v["main"]["base"], json!("light"));
        assert_eq!(v["overlay"]["base"], json!("dark"));
        assert_eq!(v["main"]["classScheme"], json!("wow"));
        assert_eq!(v["main"]["semanticScheme"], json!("default"));
        assert!(
            v["main"].get("panelAlpha").is_none(),
            "主窗不钳 --panel-alpha"
        );
        assert_eq!(v["overlay"]["panelAlpha"], json!(0.94));
        assert!(v.get("autoLight").is_none());
        // 与引擎同一份：分片就是 skin_frame_vm 的序列化
        let (inputs, opacity) = skin_inputs(&settings(json!({})));
        assert_eq!(inputs, SkinSettings::default());
        assert_eq!(
            *v,
            serde_json::to_value(skin_frame_vm(&inputs, opacity)).expect("序列化")
        );
    }

    /// UI5：主窗标题栏按有效基底定明暗——深 / 浅基底钉死，跟随系统交还系统（`None`）。
    #[test]
    fn title_bar_theme_follows_effective_base() {
        let theme = |patch: Value| title_bar_theme(&shard_of(41, patch).value);
        assert_eq!(
            theme(json!({})),
            Some(tauri::Theme::Light),
            "出厂联动主题主窗浅色"
        );
        assert_eq!(
            theme(json!({ "skinBase": "dark" })),
            Some(tauri::Theme::Dark)
        );
        assert_eq!(
            theme(json!({ "skinBase": "light" })),
            Some(tauri::Theme::Light)
        );
        // 用户自挑的浅底色压过深色基底（D2-01）：真实底色浅，标题栏也浅
        assert_eq!(
            theme(json!({ "skinBase": "dark", "skinBgMode": "color", "skinBgColor": "#fafaf0" })),
            Some(tauri::Theme::Light)
        );
        assert_eq!(theme(json!({ "skinBase": "auto" })), None, "跟随系统");
    }

    /// 判的是真实底色（`main.base`），不是名义基底；`autoLight` 只要在就交还系统；形状不对不乱钉。
    #[test]
    fn title_bar_theme_reads_the_real_surface_tone() {
        // 名义深色、真实底色浅（浅色自定义底色）：分片里 main.base 已是 light
        assert_eq!(
            title_bar_theme(&json!({ "main": { "base": "light" } })),
            Some(tauri::Theme::Light)
        );
        // auto 下两套明暗哪怕一样也不钉（钉了会改掉 WebView2 的 prefers-color-scheme）
        assert_eq!(
            title_bar_theme(&json!({
                "main": { "base": "dark" },
                "autoLight": { "main": { "base": "dark" } },
            })),
            None
        );
        assert_eq!(
            title_bar_theme(&json!({ "main": { "base": "dark" }, "autoLight": null })),
            Some(tauri::Theme::Dark),
            "autoLight 为 null 视同缺省"
        );
        for bad in [
            Value::Null,
            json!({}),
            json!({ "main": {} }),
            json!({ "main": { "base": "dim" } }),
        ] {
            assert_eq!(title_bar_theme(&bad), None, "{bad}");
        }
    }

    /// 版本号 = 皮肤输入指纹：改别的设置键不变（不重发），改皮肤键 / overlayOpacity 才变。
    #[test]
    fn shard_revision_follows_skin_inputs_only() {
        let a = shard_of(1, json!({}));
        let b = shard_of(2, json!({ "overlayScale": 1.2, "lang": "en-US" }));
        assert_eq!(a.rev, b.rev);
        assert!(Arc::ptr_eq(&a.value, &b.value) || a.value == b.value);
        let c = shard_of(3, json!({ "skinAccent": "#e0a13a" }));
        assert_ne!(a.rev, c.rev);
        let d = shard_of(4, json!({ "overlayOpacity": 0.5 }));
        assert_ne!(a.rev, d.rev);
        assert_eq!(d.value["overlay"]["panelAlpha"], json!(0.5));
    }

    /// 基底「跟随系统」：另带系统浅色那两套（主窗 data-base 变浅）。
    #[test]
    fn auto_base_ships_the_light_variant() {
        let shard = shard_of(5, json!({ "skinBase": "auto" }));
        let v = &*shard.value;
        assert_eq!(v["main"]["base"], json!("dark"));
        assert_eq!(v["autoLight"]["main"]["base"], json!("light"));
        assert_eq!(
            v["autoLight"]["main"]["cssVars"]["--hm-base"],
            json!("#f4f3ef")
        );
        assert!(v["autoLight"]["overlay"]["panelAlpha"].is_number());
    }

    /// P3-4：快路径只认「同修订号 + 同一个 `Arc`」——修订号相同但不是同一份设置（另一份设置存储各自计数）不命中；
    /// 设置换了、皮肤输入没变走慢路径命中，换上新设置、下一帧回到快路径；皮肤输入变了两路都不命中（调用方重算）。
    #[test]
    fn memo_fast_path_needs_the_same_settings_shard() {
        let a = Arc::new(settings(json!({})));
        let shard = ShardValue::versioned(skin_fingerprint(&a), Arc::new(json!({ "probe": 1 })));
        let mut memo = SkinShardMemo {
            settings_rev: 7,
            settings: Arc::clone(&a),
            fp: shard.rev,
            shard: shard.clone(),
        };
        // 同修订号、同一个 Arc：命中（不算指纹）
        assert!(memo
            .same_settings(7, &a)
            .is_some_and(|hit| Arc::ptr_eq(&hit.value, &shard.value)));
        // 同修订号、内容相同但不是同一个 Arc（别的上下文的设置分片）：不命中
        let twin = Arc::new(settings(json!({})));
        assert!(memo.same_settings(7, &twin).is_none());
        // 同一个 Arc、修订号不同：不命中
        assert!(memo.same_settings(8, &a).is_none());
        // 改了别的键（新修订号、新 Arc）：指纹相同 → 慢路径命中、同一个版本号，换上新设置
        let other = Arc::new(settings(json!({ "overlayScale": 1.2 })));
        let fp = skin_fingerprint(&other);
        assert_eq!(fp, shard.rev);
        assert!(memo
            .same_skin(fp, 8, &other)
            .is_some_and(|hit| hit.rev == shard.rev && Arc::ptr_eq(&hit.value, &shard.value)));
        assert!(
            memo.same_settings(8, &other).is_some(),
            "换上新设置后下一帧走快路径"
        );
        assert!(memo.same_settings(7, &a).is_none());
        // 皮肤输入变了：慢路径也不命中，备忘录不动
        let accent = Arc::new(settings(json!({ "skinAccent": "#e0a13a" })));
        assert!(memo
            .same_skin(skin_fingerprint(&accent), 9, &accent)
            .is_none());
        assert!(memo.same_settings(8, &other).is_some(), "没命中不换设置");
    }

    /// P3-4：同一帧序列里设置分片没换（同修订号、同一个 `Arc`）——拿到的就是同一个皮肤分片（快路径），
    /// 与算出来的那份同版本、同内容。
    #[test]
    fn skin_shard_reuses_the_shard_while_settings_are_unchanged() {
        let s = Arc::new(settings(
            json!({ "skinPreset": "ivory", "skinBase": "light" }),
        ));
        let cache = SkinShardCache::default();
        let first = cache.shard(4242, &s);
        let again = cache.shard(4242, &s);
        assert!(
            Arc::ptr_eq(&first.value, &again.value),
            "快路径复用同一个分片"
        );
        assert_eq!(first.rev, again.rev);
        assert_eq!(first.rev, skin_fingerprint(&s));
        assert_eq!(*first.value, *again.value);
        let (inputs, opacity) = skin_inputs(&s);
        assert_eq!(
            *again.value,
            serde_json::to_value(skin_frame_vm(&inputs, opacity)).expect("序列化")
        );
    }

    /// 写入闸：坏的高级层 JSON 从补丁里摘掉，其余键照写；好的（含空串 = `{}`）放行。P3-2：摘掉时回原因
    /// （线上形状 = TS `SkinIssue`），没摘回 `None`。
    #[test]
    fn set_setting_screen_drops_invalid_advanced_json_only() {
        let mut bad = Map::new();
        bad.insert("skinAccent".into(), json!("#e0a13a"));
        bad.insert(
            ADVANCED_JSON_KEY.into(),
            json!(r#"{"surface":{"baseColor":"url(http://evil/x.png)"}}"#),
        );
        let issues = screen_skin_patch(&mut bad).expect("坏的高级层被摘掉");
        assert_eq!(
            serde_json::to_value(issues).expect("序列化"),
            json!([{ "code": "badColor", "params": { "path": "surface.baseColor" } }])
        );
        assert!(!bad.contains_key(ADVANCED_JSON_KEY));
        assert_eq!(bad.get("skinAccent"), Some(&json!("#e0a13a")));
        for good in [
            "{}",
            "",
            r##"{"accent":{"color":"#e0a13a"}}"##,
            // 成对颜色只有一侧合法：渲染层按当前基底校验可能放行，宿主不知道系统深浅色 → 任一档 ok 即放行
            r##"{"surface":{"baseColor":{"light":"#fff","dark":"url(x)"}}}"##,
        ] {
            let mut p = Map::new();
            p.insert(ADVANCED_JSON_KEY.into(), json!(good));
            assert!(screen_skin_patch(&mut p).is_none(), "{good}");
            assert!(p.contains_key(ADVANCED_JSON_KEY));
        }
        for bad_text in [
            r#"{"schemaVersion":2}"#,
            r#"{"overlay":{"maskBg":"rgba(0,0,0,.5)"}}"#,
            r#"{"surface":{"image":{"src":"https://evil/x.png"}}}"#,
        ] {
            let mut p = Map::new();
            p.insert(ADVANCED_JSON_KEY.into(), json!(bad_text));
            assert!(
                screen_skin_patch(&mut p).is_some_and(|issues| !issues.is_empty()),
                "{bad_text}"
            );
            assert!(p.is_empty(), "{bad_text}");
        }
        // 没有这个键的补丁原样不动
        let mut other = Map::new();
        other.insert("overlayScale".into(), json!(1.1));
        assert!(screen_skin_patch(&mut other).is_none());
        assert_eq!(other.len(), 1);
    }

    /// 读入闸与写入闸同口径（R10-X1：回原因而不是布尔）：收下回空表；不收回码 + 变量，线上形状 = TS `SkinIssue`。
    #[test]
    fn import_gate_uses_the_same_validation() {
        assert!(skin_import_issues(r#"{"schemaVersion":1,"name":"夜"}"#).is_empty());
        assert_eq!(
            serde_json::to_value(skin_import_issues(r#"{"surface":{"baseColor":"url(x)"}}"#))
                .expect("序列化"),
            json!([{ "code": "badColor", "params": { "path": "surface.baseColor" } }])
        );
        // 无变量的码不带 params（同 TS `issue(code)`）
        assert_eq!(
            serde_json::to_value(skin_import_issues(
                r#"{"overlay":{"maskBg":"rgba(0,0,0,.5)"}}"#
            ))
            .expect("序列化"),
            json!([{ "code": "maskOpaque" }])
        );
        // 形状闸在 shell.rs 前面挡；这里只核「解析失败 / 非对象」也是一条原因、不会被当成收下
        assert!(!skin_import_issues("[1, 2]").is_empty());
        assert!(!skin_import_issues("{ not json").is_empty());
        // 成对颜色只有一侧合法：任一档基底 ok 即收下（与 set-setting 闸同口径）
        assert!(skin_import_issues(
            r##"{"surface":{"baseColor":{"light":"#fff","dark":"url(x)"}}}"##
        )
        .is_empty());
        // 与布尔闸逐条一致
        for text in [
            "{}",
            r#"{"schemaVersion":2}"#,
            r#"{"surface":{"image":{"src":"https://evil/x.png"}}}"#,
        ] {
            assert_eq!(
                skin_import_issues(text).is_empty(),
                advanced_json_accepted(text),
                "{text}"
            );
        }
    }
}
