//! 「恢复上一个 / 恢复上次设置」快照槽位（M-08 ③，WASM 重写批 3；IR-E-02 → IR2-G-25）：`prevSettingsSnapshot` 的
//! 两类快照的读、写、恢复，以及 `restore-prev-settings` 命令的契约。
//!
//! 原在渲染层 `src/renderer/src/appSettings.ts` 的快照段（`parseSnapshotSlot` / `serializeSnapshotSlot` /
//! `composeSnapshot` / `snapshotOf` / `readSnapshot` / `hasSnapshot` / `restorePrev`）；w2-host-status 起宿主
//! `hm-app::onboarding` 为 `set-ui-mode` 抄过一份 `mode` 类的写法，现在两边都调这里。
//!
//! # 槽位格式
//!
//! 同一个设置键 `prevSettingsSnapshot`（≤ 16 KiB 的 JSON 对象文本，宿主净化只看体积不解释内容）里按类分键：
//! `{"__v":2,"mode":{…},"skin":{…}}`。外观预设 / 「全部重置外观」写 `skin`，引导选档 / 专家开关写 `mode`；皮肤画廊的
//! 「恢复上一个」与系统组的「恢复上次设置」各读各的、恢复时只清自己那一类（IR2-G-25：此前单槽，选一次皮肤预设就把
//! 模式快照冲掉）。不是 `__v: 2` 的槽位一律当空（两个恢复入口都不可用，下次写快照时整份覆盖）。两类都空写 `{}`。
//!
//! # 谁调
//!
//! - 宿主 `restore-prev-settings`（`hm-app::ipc::core`）：在设置串行闸下读落盘槽位、按 [`restore_patch`] 拼补丁、
//!   净化、按到达序写、跑副作用——替代渲染层自己拼 `set-setting` 补丁（TS `restorePrev`）；
//! - 宿主 `set-ui-mode`（`hm-app::onboarding::ui_mode_plan`）：`mode` 快照经 [`compose_snapshot`]；
//! - `hm-ui` 设置页：两个恢复按钮的可用态（[`has_snapshot`]）、皮肤画廊「恢复上一个」缩略图（[`read_snapshot`]）、
//!   外观预设 / 重置外观的 `skin` 快照（[`snapshot_body`] + [`compose_snapshot`]，上限 [`PREV_SETTINGS_SNAPSHOT_MAX_BYTES`]）。
//!
//! 只依赖 serde / serde_json（可编到 wasm32），不做 IO、不读时钟。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 快照所在的设置键。
pub const PREV_SETTINGS_SNAPSHOT_KEY: &str = "prevSettingsSnapshot";

/// 快照体积上限：16 KiB，按 **UTF-8 字节**计（IR-G1c-09）。与宿主净化 `settings::setting_json_max_bytes("prevSettingsSnapshot")`
/// 同值（`hm-app` 用例锁住）；TS `settingsMeta.PREV_SETTINGS_SNAPSHOT_MAX_BYTES` 同值。
pub const PREV_SETTINGS_SNAPSHOT_MAX_BYTES: usize = 16 * 1024;

/// 快照的两类（TS `SnapshotKind`）。顺序即序列化顺序（`mode` 在前）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SettingsSnapshotKind {
    /// 引导选档 / 设置页模式开关写的（系统组「恢复上次设置」读）
    #[default]
    Mode,
    /// 外观预设 / 「全部重置外观」写的（皮肤画廊「恢复上一个」读）
    Skin,
}

impl SettingsSnapshotKind {
    /// 两类，序列化顺序。
    pub const ALL: [Self; 2] = [Self::Mode, Self::Skin];

    /// 槽位里的键名（= serde 名）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mode => "mode",
            Self::Skin => "skin",
        }
    }
}

/// 解析后的槽位：类名 → 那一类的快照对象（只收对象）。
type Slot = Map<String, Value>;

/// `parseSnapshotSlot`：`__v: 2` 的槽位按类取；认不出的（非 JSON、非对象、没有 `__v: 2`）当空。空串按 `{}` 读。
fn parse_slot(raw: &str) -> Slot {
    let text = if raw.is_empty() { "{}" } else { raw };
    let mut slot = Slot::new();
    let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(text) else {
        return slot;
    };
    if parsed.get("__v").and_then(Value::as_f64) != Some(2.0) {
        return slot;
    }
    for kind in SettingsSnapshotKind::ALL {
        if let Some(part) = parsed.get(kind.as_str()).filter(|p| p.is_object()) {
            slot.insert(kind.as_str().to_string(), part.clone());
        }
    }
    slot
}

/// `serializeSnapshotSlot`：`{"__v":2, 各非空类…}`；两类都空时写 `{}`（与旧的「清空槽位」同值）。
fn serialize_slot(slot: &Slot) -> String {
    let mut out = Map::new();
    out.insert("__v".to_string(), Value::from(2));
    let mut any = false;
    for kind in SettingsSnapshotKind::ALL {
        let Some(part) = slot
            .get(kind.as_str())
            .filter(|p| p.as_object().is_some_and(|o| !o.is_empty()))
        else {
            continue;
        };
        out.insert(kind.as_str().to_string(), part.clone());
        any = true;
    }
    if any {
        Value::Object(out).to_string()
    } else {
        "{}".to_string()
    }
}

/// 按类取快照（TS `readSnapshot`）：槽位里没有这一类一律当空，不越界读。
#[must_use]
pub fn read_snapshot(raw: &str, kind: SettingsSnapshotKind) -> Map<String, Value> {
    match parse_slot(raw).remove(kind.as_str()) {
        Some(Value::Object(body)) => body,
        _ => Map::new(),
    }
}

/// 恢复按钮可用（TS `hasSnapshot`）：这一类快照里至少有一个键是现行设置键。`is_key` = 「`key in settings`」
/// （宿主传设置 schema 的登记判定；`hm-ui` 可传序列化后的 `AppSettings` 对象的 `contains_key`）。
#[must_use]
pub fn has_snapshot(raw: &str, kind: SettingsSnapshotKind, is_key: impl Fn(&str) -> bool) -> bool {
    read_snapshot(raw, kind)
        .keys()
        .any(|key| is_key(key.as_str()))
}

/// 被改动键的旧值（TS `snapshotOf` 的取值段）：按 `keys` 的顺序从当前设置里取，跳过 `prevSettingsSnapshot` 本身，
/// 当前设置里没有的键不写（TS 取到 `undefined`，`JSON.stringify` 省略）。
#[must_use]
pub fn snapshot_body<'a>(
    current: &Map<String, Value>,
    keys: impl IntoIterator<Item = &'a str>,
) -> Map<String, Value> {
    keys.into_iter()
        .filter(|key| *key != PREV_SETTINGS_SNAPSHOT_KEY)
        .filter_map(|key| current.get(key).map(|v| (key.to_string(), v.clone())))
        .collect()
}

/// 把 `kind` 这一类换成 `body`、另一类原样保留，返回新槽位 JSON（TS `composeSnapshot`，IR2-G-25）。上限按 UTF-8
/// 字节计（IR-G1c-09，`limit` 传 [`PREV_SETTINGS_SNAPSHOT_MAX_BYTES`] 或宿主净化的同值）：两类合起来超限先舍掉另一类；
/// 这一类自己都放不下回 `None`——调用方提示 `toast.snapshotTooLarge`，槽位保持原样（不写半截，也不拿 `{}` 把另一类冲掉）。
#[must_use]
pub fn compose_snapshot(
    prev_raw: &str,
    kind: SettingsSnapshotKind,
    body: Map<String, Value>,
    limit: usize,
) -> Option<String> {
    let mut slot = parse_slot(prev_raw);
    slot.insert(kind.as_str().to_string(), Value::Object(body.clone()));
    let json = serialize_slot(&slot);
    if json.len() <= limit {
        return Some(json);
    }
    let mut alone = Slot::new();
    alone.insert(kind.as_str().to_string(), Value::Object(body));
    let json = serialize_slot(&alone);
    (json.len() <= limit).then_some(json)
}

/// 「恢复上一个 / 恢复上次设置」的补丁（TS `restorePrev` 的拼补丁段）：这一类快照里、`is_key` 认的、不是
/// `prevSettingsSnapshot` 本身的键原样写回，并把槽位里**只有这一类**清掉（另一类留着，IR2-G-25）。没有可恢复的键回
/// `None`（不发补丁、不提示）。补丁未净化：调用方照常过设置净化（快照里已不合法的旧值由净化丢掉）。
#[must_use]
pub fn restore_patch(
    prev_raw: &str,
    kind: SettingsSnapshotKind,
    is_key: impl Fn(&str) -> bool,
) -> Option<Map<String, Value>> {
    let mut slot = parse_slot(prev_raw);
    let Some(Value::Object(snap)) = slot.remove(kind.as_str()) else {
        return None;
    };
    let mut patch: Map<String, Value> = snap
        .into_iter()
        .filter(|(key, _)| key != PREV_SETTINGS_SNAPSHOT_KEY && is_key(key.as_str()))
        .collect();
    if patch.is_empty() {
        return None;
    }
    patch.insert(
        PREV_SETTINGS_SNAPSHOT_KEY.to_string(),
        Value::from(serialize_slot(&slot)),
    );
    Some(patch)
}

/* ───────────────────────────── `restore-prev-settings`（类型化命令） ───────────────────────────── */

/// `restore-prev-settings` 的入参（通道入参名 `payload`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct RestorePrevSettingsRequest {
    pub kind: SettingsSnapshotKind,
}

/// `restore-prev-settings` 的成功回包；失败走信封 `{ ok: false, error }`（`invalid` 入参不对 / `write` 没写成 /
/// `forbidden` 越权）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct RestorePrevSettingsReply {
    #[cfg_attr(feature = "ts-export", ts(type = "true"))]
    pub ok: bool,
    /// 写回了快照（渲染层据此 toast `toast.saved`）；`false` = 这一类没有可恢复的键，或整份补丁已被更晚到达的写覆盖
    pub restored: bool,
    /// 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_errors: Option<Vec<String>>,
    /// 快照里的 `skinAdvancedJson` 没过宿主皮肤闸、被摘掉的原因（该键没写，同 `IpcApplied.skinIssues`）；缺省 = 没摘
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin_issues: Option<Vec<crate::skin::SkinIssueVM>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::IpcReply;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().expect("对象").clone()
    }

    /// 现行设置键的替身：`skinAccent` / `showBgPanel` / `uiMode` / `prevSettingsSnapshot` 算，别的不算。
    fn is_key(key: &str) -> bool {
        matches!(
            key,
            "skinAccent" | "showBgPanel" | "uiMode" | "showEffects" | "prevSettingsSnapshot"
        )
    }

    /// rendererSettingsSnapshot「IR-E-02：两个恢复入口按快照的 kind 各读各的」：槽位是对方写的，这一侧形同空——
    /// 按钮禁用、不发补丁；kind 匹配时只写回自己那一类的键，并清空槽位。
    #[test]
    fn each_restore_entry_reads_only_its_own_kind() {
        let mode_slot = json!({ "__v": 2, "mode": { "showBgPanel": false } }).to_string();
        let skin_slot = json!({ "__v": 2, "skin": { "skinAccent": "#112233" } }).to_string();
        // 皮肤画廊对 mode 快照形同空
        assert!(!has_snapshot(
            &mode_slot,
            SettingsSnapshotKind::Skin,
            is_key
        ));
        assert_eq!(
            restore_patch(&mode_slot, SettingsSnapshotKind::Skin, is_key),
            None
        );
        // 系统组对 skin 快照形同空
        assert!(!has_snapshot(
            &skin_slot,
            SettingsSnapshotKind::Mode,
            is_key
        ));
        assert_eq!(
            restore_patch(&skin_slot, SettingsSnapshotKind::Mode, is_key),
            None
        );
        // kind 匹配：皮肤恢复只发皮肤键、不带模式键，槽位清空
        assert!(has_snapshot(&skin_slot, SettingsSnapshotKind::Skin, is_key));
        let patch =
            restore_patch(&skin_slot, SettingsSnapshotKind::Skin, is_key).expect("有可恢复的键");
        assert_eq!(patch["skinAccent"], json!("#112233"));
        assert_eq!(
            patch[PREV_SETTINGS_SNAPSHOT_KEY],
            json!("{}"),
            "恢复后槽位必须清空"
        );
        assert!(!patch.contains_key("uiMode"));
        // kind 匹配：模式恢复只发模式键
        let patch =
            restore_patch(&mode_slot, SettingsSnapshotKind::Mode, is_key).expect("有可恢复的键");
        assert_eq!(patch["showBgPanel"], json!(false));
        assert_eq!(patch[PREV_SETTINGS_SNAPSHOT_KEY], json!("{}"));
        assert!(!patch.contains_key("skinAccent"));
    }

    /// r7UiBMainDom「IR2-G-25：选皮肤预设不冲掉模式快照；两个恢复入口各恢复各的」：写 skin 时保留已有的 mode；
    /// 恢复 mode 后只清 mode、skin 留着。
    #[test]
    fn skin_snapshot_keeps_mode_and_restore_clears_only_its_kind() {
        let mode_only = json!({ "__v": 2, "mode": { "showBgPanel": false } }).to_string();
        let current =
            obj(json!({ "skinPreset": "dark", "skinAccent": "#000000", "uiMode": "expert" }));
        let body = snapshot_body(
            &current,
            ["skinPreset", "skinAccent", PREV_SETTINGS_SNAPSHOT_KEY],
        );
        assert_eq!(
            body,
            obj(json!({ "skinPreset": "dark", "skinAccent": "#000000" }))
        );
        let slot = compose_snapshot(
            &mode_only,
            SettingsSnapshotKind::Skin,
            body,
            PREV_SETTINGS_SNAPSHOT_MAX_BYTES,
        )
        .expect("放得下");
        let v: Value = serde_json::from_str(&slot).expect("JSON");
        assert_eq!(
            v["mode"]["showBgPanel"],
            json!(false),
            "模式快照被皮肤快照覆盖"
        );
        assert_eq!(v["skin"]["skinPreset"], json!("dark"));
        assert!(has_snapshot(&slot, SettingsSnapshotKind::Mode, is_key));
        assert!(has_snapshot(&slot, SettingsSnapshotKind::Skin, is_key));
        let patch = restore_patch(&slot, SettingsSnapshotKind::Mode, is_key).expect("可恢复");
        assert_eq!(patch["showBgPanel"], json!(false));
        let rest: Value =
            serde_json::from_str(patch[PREV_SETTINGS_SNAPSHOT_KEY].as_str().expect("文本"))
                .expect("JSON");
        assert_eq!(rest.get("mode"), None, "恢复后模式那一类应清掉");
        assert_eq!(
            rest["skin"]["skinAccent"],
            json!("#000000"),
            "恢复模式时把皮肤快照也清掉了"
        );
        assert_eq!(
            read_snapshot(&slot, SettingsSnapshotKind::Skin),
            obj(json!({ "skinPreset": "dark", "skinAccent": "#000000" }))
        );
    }

    /// 旧格式槽位（`{"__kind": …}`，没有 `__v: 2`）认不出、当空：两个恢复入口都不可用、不发补丁；下次写快照整份覆盖。
    #[test]
    fn legacy_kind_slot_reads_as_empty() {
        let legacy_skin = json!({ "__kind": "skin", "skinAccent": "#112233" }).to_string();
        let legacy_mode = json!({ "__kind": "mode", "showBgPanel": false }).to_string();
        for slot in [&legacy_skin, &legacy_mode] {
            for kind in SettingsSnapshotKind::ALL {
                assert!(!has_snapshot(slot, kind, is_key), "{slot} {kind:?}");
                assert_eq!(read_snapshot(slot, kind), Map::new(), "{slot} {kind:?}");
                assert_eq!(restore_patch(slot, kind, is_key), None, "{slot} {kind:?}");
            }
        }
        assert_eq!(
            compose_snapshot(
                &legacy_skin,
                SettingsSnapshotKind::Mode,
                obj(json!({ "uiMode": "expert" })),
                PREV_SETTINGS_SNAPSHOT_MAX_BYTES
            )
            .as_deref(),
            Some(r#"{"__v":2,"mode":{"uiMode":"expert"}}"#)
        );
    }

    /// 恢复补丁只写现行设置键、不写 `prevSettingsSnapshot` 本身；快照里一个现行键都没有时不发补丁（按钮却可能亮着——
    /// TS `hasSnapshot` 不排除 `prevSettingsSnapshot`，照抄）。
    #[test]
    fn restore_writes_only_known_keys() {
        let slot = json!({ "__v": 2, "mode": { "uiMode": "normal", "gone": 1, "prevSettingsSnapshot": "x" } }).to_string();
        let patch = restore_patch(&slot, SettingsSnapshotKind::Mode, is_key).expect("可恢复");
        let mut keys: Vec<&str> = patch.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["prevSettingsSnapshot", "uiMode"]);
        assert_eq!(patch[PREV_SETTINGS_SNAPSHOT_KEY], json!("{}"));
        let only_self =
            json!({ "__v": 2, "mode": { "prevSettingsSnapshot": "x", "gone": 1 } }).to_string();
        assert!(has_snapshot(&only_self, SettingsSnapshotKind::Mode, is_key));
        assert_eq!(
            restore_patch(&only_self, SettingsSnapshotKind::Mode, is_key),
            None
        );
        for junk in [
            "",
            "not json",
            "[]",
            "{\"mode\":{\"uiMode\":\"normal\"}}",
            "{\"__v\":2,\"mode\":3}",
        ] {
            assert!(
                !has_snapshot(junk, SettingsSnapshotKind::Mode, is_key),
                "{junk}"
            );
            assert_eq!(
                restore_patch(junk, SettingsSnapshotKind::Mode, is_key),
                None,
                "{junk}"
            );
        }
        // `__v` 按数值比（JS `parsed.__v === 2` 对 2.0 也成立）
        let float_v = r##"{"__v":2.0,"skin":{"skinAccent":"#abcdef"}}"##;
        assert!(has_snapshot(float_v, SettingsSnapshotKind::Skin, is_key));
    }

    /// settingsSnapshotLimit「按 UTF-8 字节判上限」+ composeSnapshot（IR2-G-25）：两类合起来超限先舍另一类；这一类自己都
    /// 放不下回 None；恰好 16384 字节可写、多一个字节不行。
    #[test]
    fn compose_respects_the_utf8_byte_limit() {
        let limit = PREV_SETTINGS_SNAPSHOT_MAX_BYTES;
        assert_eq!(limit, 16 * 1024);
        // 「中」三字节：5 500 个 ≈ 16.5 KB 的 skin，合上 mode 超限，舍掉 skin 后放得下
        let big_skin = format!(r#"{{"__v":2,"skin":{{"x":"{}"}}}}"#, "中".repeat(5_500));
        assert_eq!(
            compose_snapshot(
                &big_skin,
                SettingsSnapshotKind::Mode,
                obj(json!({ "a": 1 })),
                limit
            )
            .as_deref(),
            Some(r#"{"__v":2,"mode":{"a":1}}"#)
        );
        // 6 000 个「中」：按 UTF-16 码元没超、按 UTF-8 字节超
        let huge = obj(json!({ "x": "中".repeat(6_000) }));
        assert_eq!(
            compose_snapshot("", SettingsSnapshotKind::Mode, huge, limit),
            None
        );
        // ASCII 边界：`{"__v":2,"mode":{"a":"…"}}` 的固定开销（25 字节）之外恰好填满 16384 字节可写、多一个字节不行
        let overhead = compose_snapshot(
            "",
            SettingsSnapshotKind::Mode,
            obj(json!({ "a": "" })),
            limit,
        )
        .expect("空串放得下")
        .len();
        assert_eq!(overhead, r#"{"__v":2,"mode":{"a":""}}"#.len());
        let fits = obj(json!({ "a": "x".repeat(limit - overhead) }));
        let json =
            compose_snapshot("", SettingsSnapshotKind::Mode, fits, limit).expect("恰好放得下");
        assert_eq!(json.len(), limit);
        let over = obj(json!({ "a": "x".repeat(limit - overhead + 1) }));
        assert_eq!(
            compose_snapshot("", SettingsSnapshotKind::Mode, over, limit),
            None
        );
        // 非 JSON 的旧槽位当空
        assert_eq!(
            compose_snapshot(
                "not json",
                SettingsSnapshotKind::Skin,
                obj(json!({ "a": 1 })),
                limit
            )
            .as_deref(),
            Some(r#"{"__v":2,"skin":{"a":1}}"#)
        );
        // 空 body：两类都空写 `{}`
        assert_eq!(
            compose_snapshot("", SettingsSnapshotKind::Mode, Map::new(), limit).as_deref(),
            Some("{}")
        );
    }

    /// 契约：入参严格（kind 只认 mode / skin、必填）；回包与失败信封 untagged 不混淆；枚举逐值往返。
    #[test]
    fn restore_command_contract_is_wire_transparent() {
        let req: RestorePrevSettingsRequest =
            serde_json::from_value(json!({ "kind": "skin" })).expect("读");
        assert_eq!(req.kind, SettingsSnapshotKind::Skin);
        assert!(serde_json::from_value::<RestorePrevSettingsRequest>(json!({})).is_err());
        assert!(
            serde_json::from_value::<RestorePrevSettingsRequest>(json!({ "kind": "all" })).is_err()
        );
        assert!(serde_json::from_value::<RestorePrevSettingsRequest>(json!("mode")).is_err());
        for kind in SettingsSnapshotKind::ALL {
            let v = serde_json::to_value(kind).expect("序列化");
            assert_eq!(v, json!(kind.as_str()));
            assert_eq!(
                serde_json::from_value::<SettingsSnapshotKind>(v).expect("读回"),
                kind
            );
        }
        let ok: IpcReply<RestorePrevSettingsReply> = IpcReply::Data(RestorePrevSettingsReply {
            ok: true,
            restored: true,
            apply_errors: None,
            skin_issues: None,
        });
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(v, json!({ "ok": true, "restored": true }));
        assert_eq!(
            serde_json::from_value::<IpcReply<RestorePrevSettingsReply>>(v).expect("读回"),
            ok
        );
        // P3-1：快照里的高级层被宿主皮肤闸摘掉时原因随回包（追加在末尾）
        let screened: IpcReply<RestorePrevSettingsReply> =
            IpcReply::Data(RestorePrevSettingsReply {
                ok: true,
                restored: true,
                apply_errors: None,
                skin_issues: Some(vec![crate::skin::SkinIssueVM {
                    code: crate::skin::SkinIssueCode::MaskOpaque,
                    params: None,
                }]),
            });
        let v = serde_json::to_value(&screened).expect("序列化");
        assert_eq!(
            v,
            json!({ "ok": true, "restored": true, "skinIssues": [{ "code": "maskOpaque" }] })
        );
        assert_eq!(
            serde_json::from_value::<IpcReply<RestorePrevSettingsReply>>(v).expect("读回"),
            screened
        );
        let failed: IpcReply<RestorePrevSettingsReply> =
            serde_json::from_value(json!({ "ok": false, "error": "write" })).expect("读回");
        assert_eq!(failed, IpcReply::failed("write"));
        let default = RestorePrevSettingsReply::default();
        assert_eq!(
            serde_json::from_value::<RestorePrevSettingsReply>(
                serde_json::to_value(&default).expect("序列化")
            )
            .expect("读回"),
            default
        );
    }
}
