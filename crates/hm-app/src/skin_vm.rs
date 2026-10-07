//! 宿主皮肤 VM 与皮肤写入闸（WASM 重写批 3，M-08：皮肤引擎下沉；台账 `ir2/raw/C.md` §5.1 批 3 行）。
//!
//! 皮肤引擎本体在 `hm_core::skin`（定义在 `hm-contract`，`hm-ui` 设置页编辑器调同一份）。这里只做宿主侧的
//! 三件事：
//!
//! 1. **`AppState.skin` 分片**（[`skin_shard`]）：从设置分片（脱敏副本，皮肤键不受脱敏影响）抄出 12 个
//!    `skin*` 键 + `overlayOpacity`，算一份 `SkinFrameVM`（主窗 / 悬浮层各一套令牌表与宿主属性；基底
//!    「跟随系统」时另带系统浅色那两套）。按**皮肤输入指纹**记忆化——设置改了别的键不重算、不重发；
//!    指纹即分片版本号（同指纹 ⇒ 同内容，纯函数）。
//! 2. **`set-setting` 写入闸**（[`screen_skin_patch`]）：补丁里的 `skinAdvancedJson` 过一遍
//!    `advanced_json_accepted`，不过就从补丁里摘掉（TS 设置页本就「只在 validateSkin.ok 时落盘」，
//!    宿主此前只验「是 JSON 对象」）。
//! 3. **`skin-import` 读入闸**（[`skin_import_accepted`]）：同一份校验，不过回 `baddata`。
//!
//! # 帧载荷
//!
//! 分片只在皮肤输入变化时发（全局 emit 一次，与 `settings` 分片同批）：默认石板约 5 KB × 2 套
//! （主窗 / 悬浮层），`auto` 基底再翻一倍。热帧不变（`skin` 是分片键，热帧直出整键跳过）。
//!
//! # 记忆化的锁
//!
//! [`SKIN_SHARD_MEMO`] 是进程级叶子锁（不进锁秩系统，同 `stores.rs` 模块头「其余小锁」）：持锁只读 / 换
//! 一个 `(指纹, 分片)`，不取任何锁，派生在锁外做。键是内容指纹而不是设置修订号，所以并行的多个测试上下文
//! 共用它也不会串值。

use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex};

use hm_core::skin::{advanced_json_accepted, skin_frame_vm, SkinSettings};
use hm_core::types::AppSettings;
use serde_json::{Map, Value};

use crate::state::ShardValue;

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
static SKIN_SHARD_MEMO: Mutex<Option<(u64, ShardValue)>> = Mutex::new(None);

/// 皮肤输入指纹：[`SKIN_FP_KEYS`] 的原始 JSON 值逐个入哈希（每帧都算，只读不拷贝）。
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

fn memo_get(fp: u64) -> Option<ShardValue> {
    let guard = match SKIN_SHARD_MEMO.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .as_ref()
        .filter(|(memo_fp, _)| *memo_fp == fp)
        .map(|(_, shard)| shard.clone())
}

fn memo_put(fp: u64, shard: &ShardValue) {
    let mut guard = match SKIN_SHARD_MEMO.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    *guard = Some((fp, shard.clone()));
}

/// `AppState.skin` 分片（帧装配在两把锁外调，[`crate::app::compose_frame`]）。
///
/// 版本号 = 皮肤输入指纹：皮肤键没变就是同一个 `Arc`、同一个版本，广播器不重发。
#[must_use]
pub fn skin_shard(settings: &Value) -> ShardValue {
    let fp = skin_fingerprint(settings);
    if let Some(hit) = memo_get(fp) {
        return hit;
    }
    let (inputs, opacity) = skin_inputs(settings);
    let vm = skin_frame_vm(&inputs, opacity);
    let value = serde_json::to_value(&vm).unwrap_or_else(|e| {
        tracing::warn!("[skin] SkinFrameVM 序列化失败：{e}");
        Value::Null
    });
    let shard = ShardValue::versioned(fp, Arc::new(value));
    memo_put(fp, &shard);
    shard
}

/// `set-setting` 写入闸：补丁里的 `skinAdvancedJson` 没过皮肤校验就摘掉（其余键照写）。
///
/// 返回是否摘掉了。渲染层设置页只在本地 `validateSkin.ok` 时才写这个键，正常路径不会被摘；被摘说明
/// 写入方绕过了渲染层（或两侧口径漂移），记一条 `warn!`。
pub fn screen_skin_patch(patch: &mut Map<String, Value>) -> bool {
    let rejected = patch
        .get(ADVANCED_JSON_KEY)
        .and_then(Value::as_str)
        .is_some_and(|text| !advanced_json_accepted(text));
    if rejected {
        patch.shift_remove(ADVANCED_JSON_KEY);
        tracing::warn!("[settings] skinAdvancedJson 未通过皮肤校验（validate_skin），本次丢弃该键");
    }
    rejected
}

/// `skin-import` 读入闸：文件内容（已过扩展名 / 体积 / JSON 对象三道形状闸）再过同一份皮肤校验。
#[must_use]
pub fn skin_import_accepted(text: &str) -> bool {
    advanced_json_accepted(text)
}

#[cfg(test)]
mod tests {
    use super::*;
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

    /// 出厂设置的皮肤分片：主窗 / 悬浮层两套齐全，悬浮层带 `panelAlpha`，非 auto 基底不带 `autoLight`。
    #[test]
    fn default_settings_shard_carries_two_hosts() {
        let shard = skin_shard(&settings(json!({})));
        let v = &*shard.value;
        assert_eq!(v["main"]["cssVars"]["--hm-surface-rgb"], json!("21 21 23"));
        assert_eq!(
            v["overlay"]["cssVars"]["--hm-surface-rgb"],
            json!("15 16 22")
        );
        assert_eq!(v["main"]["base"], json!("dark"));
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

    /// 版本号 = 皮肤输入指纹：改别的设置键不变（不重发），改皮肤键 / overlayOpacity 才变。
    #[test]
    fn shard_revision_follows_skin_inputs_only() {
        let a = skin_shard(&settings(json!({})));
        let b = skin_shard(&settings(json!({ "overlayScale": 1.2, "lang": "en-US" })));
        assert_eq!(a.rev, b.rev);
        assert!(Arc::ptr_eq(&a.value, &b.value) || a.value == b.value);
        let c = skin_shard(&settings(json!({ "skinAccent": "#e0a13a" })));
        assert_ne!(a.rev, c.rev);
        let d = skin_shard(&settings(json!({ "overlayOpacity": 0.5 })));
        assert_ne!(a.rev, d.rev);
        assert_eq!(d.value["overlay"]["panelAlpha"], json!(0.5));
    }

    /// 基底「跟随系统」：另带系统浅色那两套（主窗 data-base 变浅）。
    #[test]
    fn auto_base_ships_the_light_variant() {
        let shard = skin_shard(&settings(json!({ "skinBase": "auto" })));
        let v = &*shard.value;
        assert_eq!(v["main"]["base"], json!("dark"));
        assert_eq!(v["autoLight"]["main"]["base"], json!("light"));
        assert_eq!(
            v["autoLight"]["main"]["cssVars"]["--hm-base"],
            json!("#f2f2f5")
        );
        assert!(v["autoLight"]["overlay"]["panelAlpha"].is_number());
    }

    /// 写入闸：坏的高级层 JSON 从补丁里摘掉，其余键照写；好的（含空串 = `{}`）放行。
    #[test]
    fn set_setting_screen_drops_invalid_advanced_json_only() {
        let mut bad = Map::new();
        bad.insert("skinAccent".into(), json!("#e0a13a"));
        bad.insert(
            ADVANCED_JSON_KEY.into(),
            json!(r#"{"surface":{"baseColor":"url(http://evil/x.png)"}}"#),
        );
        assert!(screen_skin_patch(&mut bad));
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
            assert!(!screen_skin_patch(&mut p), "{good}");
            assert!(p.contains_key(ADVANCED_JSON_KEY));
        }
        for bad_text in [
            r#"{"schemaVersion":2}"#,
            r#"{"overlay":{"maskBg":"rgba(0,0,0,.5)"}}"#,
            r#"{"surface":{"image":{"src":"https://evil/x.png"}}}"#,
        ] {
            let mut p = Map::new();
            p.insert(ADVANCED_JSON_KEY.into(), json!(bad_text));
            assert!(screen_skin_patch(&mut p), "{bad_text}");
        }
        // 没有这个键的补丁原样不动
        let mut other = Map::new();
        other.insert("overlayScale".into(), json!(1.1));
        assert!(!screen_skin_patch(&mut other));
        assert_eq!(other.len(), 1);
    }

    #[test]
    fn import_gate_uses_the_same_validation() {
        assert!(skin_import_accepted(r#"{"schemaVersion":1,"name":"夜"}"#));
        assert!(!skin_import_accepted(
            r#"{"surface":{"baseColor":"url(x)"}}"#
        ));
        assert!(!skin_import_accepted("[1, 2]"));
        assert!(!skin_import_accepted("{ not json"));
    }
}
