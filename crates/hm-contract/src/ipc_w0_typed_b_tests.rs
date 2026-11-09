use serde_json::json;

use super::*;

fn s<T: Serialize>(x: &T) -> String {
    serde_json::to_string(x).expect("序列化")
}

/// 写出与期望字节逐字相同，再按同一类型读回与原值相等（往返）。
fn round_trip<T>(value: &T, wire: &str)
where
    T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
{
    assert_eq!(s(value), wire);
    let back: T = serde_json::from_str(wire).expect("读回");
    assert_eq!(&back, value, "{wire}");
}

/// `null` / 裸字符串回包：成功写出 `null` 或字符串本身，失败是信封；读回时各归各位。
#[test]
fn unit_and_bare_string_replies_are_wire_transparent() {
    round_trip(&IpcReply::<()>::Data(()), "null");
    round_trip(
        &IpcReply::<()>::failed(IpcErrorCode::Forbidden),
        r#"{"ok":false,"error":"forbidden"}"#,
    );
    round_trip(
        &IpcReply::Data(Some("http://127.0.0.1:9700/?t=abc".to_string())),
        r#""http://127.0.0.1:9700/?t=abc""#,
    );
    round_trip(&IpcReply::<Option<String>>::Data(None), "null");
    round_trip(
        &IpcReply::<Option<String>>::failed(IpcErrorCode::Forbidden),
        r#"{"ok":false,"error":"forbidden"}"#,
    );
}

/// `get-state`：快照原样写出（键序 = 插入序，不按结构体声明序重排），读回相等。
#[test]
fn app_state_snapshot_keeps_the_prebuilt_tree() {
    let tree = json!({ "seq": 7, "lang": "zh-CN", "settings": { "lang": "zh-CN" }, "i18n": {} });
    let snapshot = match tree.clone() {
        serde_json::Value::Object(map) => AppStateSnapshot(map),
        _ => AppStateSnapshot::default(),
    };
    let wire = s(&tree);
    assert_eq!(
        wire,
        r#"{"seq":7,"lang":"zh-CN","settings":{"lang":"zh-CN"},"i18n":{}}"#
    );
    round_trip(&IpcReply::Data(snapshot), &wire);
    assert_eq!(
        s(&IpcReply::<AppStateSnapshot>::failed(
            IpcErrorCode::Forbidden
        )),
        r#"{"ok":false,"error":"forbidden"}"#
    );
}

#[test]
fn about_info_serializes_like_the_hand_built_json() {
    round_trip(
        &IpcReply::Data(AboutInfo {
            version: "0.9.0".into(),
            commit: "abc1234".into(),
            build_date: "2026-09-28".into(),
            data_dir: "C:\\Users\\u\\AppData\\Roaming\\HearthMate".into(),
            logs_dir: "C:\\Users\\u\\AppData\\Roaming\\HearthMate\\logs".into(),
            licenses_dir: String::new(),
            update_repo: "owner/repo".into(),
        }),
        r#"{"version":"0.9.0","commit":"abc1234","buildDate":"2026-09-28","dataDir":"C:\\Users\\u\\AppData\\Roaming\\HearthMate","logsDir":"C:\\Users\\u\\AppData\\Roaming\\HearthMate\\logs","licensesDir":"","updateRepo":"owner/repo"}"#,
    );
    round_trip(
        &IpcReply::<AboutInfo>::failed(IpcErrorCode::Forbidden),
        r#"{"ok":false,"error":"forbidden"}"#,
    );
}

#[test]
fn recheck_log_config_reply_writes_nulls() {
    round_trip(
        &IpcReply::Data(RecheckLogConfigReply {
            ok: true,
            error: None,
            changed: false,
            path: None,
            config: "[Power]\nLogLevel=1\n".into(),
        }),
        r#"{"ok":true,"error":null,"changed":false,"path":null,"config":"[Power]\nLogLevel=1\n"}"#,
    );
    round_trip(
        &IpcReply::Data(RecheckLogConfigReply {
            ok: true,
            error: Some("denied".into()),
            changed: true,
            path: Some("C:\\L\\log.config".into()),
            config: String::new(),
        }),
        r#"{"ok":true,"error":"denied","changed":true,"path":"C:\\L\\log.config","config":""}"#,
    );
    round_trip(
        &IpcReply::<RecheckLogConfigReply>::failed(IpcErrorCode::Forbidden),
        r#"{"ok":false,"error":"forbidden"}"#,
    );
}

#[test]
fn pick_hs_install_dir_reply_covers_every_branch() {
    round_trip(
        &PickHsInstallDirReply::picked("D:\\Hearthstone".into()),
        r#"{"ok":true,"error":null,"path":"D:\\Hearthstone"}"#,
    );
    round_trip(
        &PickHsInstallDirReply::failed(IpcErrorCode::Cancel, None),
        r#"{"ok":false,"error":"cancel"}"#,
    );
    round_trip(
        &PickHsInstallDirReply::failed(IpcErrorCode::NotHs, Some("D:\\x".into())),
        r#"{"ok":false,"error":"notHs","path":"D:\\x"}"#,
    );
    round_trip(
        &PickHsInstallDirReply::from(IpcResult::failure(IpcErrorCode::Forbidden)),
        r#"{"ok":false,"error":"forbidden"}"#,
    );
}

#[test]
fn rotate_token_reply_always_writes_url() {
    round_trip(
        &IpcReply::Data(RotateHttpOverlayTokenReply::rotated(Some(
            "http://127.0.0.1:9700/?t=x".into(),
        ))),
        r#"{"ok":true,"url":"http://127.0.0.1:9700/?t=x","error":null}"#,
    );
    round_trip(
        &IpcReply::Data(RotateHttpOverlayTokenReply::rotated(None)),
        r#"{"ok":true,"url":null,"error":null}"#,
    );
    // 失败信封只核写出：本类型除 `ok` 外全是 `Option`，读侧按它也读得出信封（`ok: false`、`url` 缺省），
    // 所以不做「读回成 Failed」的断言——按 `ok` 判定即可（见类型文档）
    assert_eq!(
        s(&IpcReply::<RotateHttpOverlayTokenReply>::failed(
            IpcErrorCode::Unavailable
        )),
        r#"{"ok":false,"error":"unavailable"}"#
    );
}

#[test]
fn skin_replies_serialize_like_the_hand_built_json() {
    round_trip(
        &IpcReply::Data(SkinPickImageReply {
            ok: true,
            url: "file:///C:/u/skins/current/bg-1.png".into(),
        }),
        r#"{"ok":true,"url":"file:///C:/u/skins/current/bg-1.png"}"#,
    );
    round_trip(
        &IpcReply::<SkinPickImageReply>::failed(IpcErrorCode::TooBig),
        r#"{"ok":false,"error":"tooBig"}"#,
    );
    round_trip(
        &IpcReply::Data(SkinImportReply::of("{}".into())),
        r#"{"ok":true,"error":null,"json":"{}"}"#,
    );
    // 宿主皮肤闸不收的文件照回原文，原因随 `issues`（码 + 变量，无变量的码不带 `params`）
    let bad = r##"{"surface":{"line":"url(x)"},"overlay":{"maskBg":"#0008"}}"##;
    let mut path = indexmap::IndexMap::new();
    path.insert(
        "path".to_string(),
        crate::skin::SkinIssueParam::Text("surface.line".into()),
    );
    round_trip(
        &IpcReply::Data(SkinImportReply::rejected(
            bad.into(),
            vec![
                crate::skin::SkinIssueVM {
                    code: crate::skin::SkinIssueCode::BadColor,
                    params: Some(path),
                },
                crate::skin::SkinIssueVM {
                    code: crate::skin::SkinIssueCode::MaskOpaque,
                    params: None,
                },
            ],
        )),
        r##"{"ok":true,"error":null,"json":"{\"surface\":{\"line\":\"url(x)\"},\"overlay\":{\"maskBg\":\"#0008\"}}","issues":[{"code":"badColor","params":{"path":"surface.line"}},{"code":"maskOpaque"}]}"##,
    );
    round_trip(
        &IpcReply::<SkinImportReply>::failed(IpcErrorCode::BadData),
        r#"{"ok":false,"error":"badData"}"#,
    );
    let preset = UserSkinPreset {
        id: "p1".into(),
        name: "夜".into(),
        created_at: 1,
        updated_at: 2,
    };
    round_trip(
        &IpcReply::Data(SkinPresetListReply {
            schema_version: 1,
            presets: vec![preset.clone()],
            ok: true,
            builtins: Vec::new(),
            default_thumb: Default::default(),
        }),
        r#"{"schemaVersion":1,"presets":[{"id":"p1","name":"夜","createdAt":1,"updatedAt":2}],"ok":true,"builtins":[],"defaultThumb":["","","","","","","",""]}"#,
    );
    round_trip(
        &IpcReply::Data(SkinPresetSelectionReply {
            preset: preset.clone(),
            json: "{}".into(),
            image: String::new(),
            ok: true,
        }),
        r#"{"preset":{"id":"p1","name":"夜","createdAt":1,"updatedAt":2},"json":"{}","image":"","ok":true}"#,
    );
    round_trip(
        &IpcReply::Data(SkinPresetRenameReply::of(preset)),
        r#"{"ok":true,"preset":{"id":"p1","name":"夜","createdAt":1,"updatedAt":2}}"#,
    );
    round_trip(
        &IpcReply::<SkinPresetRenameReply>::failed(IpcErrorCode::Write),
        r#"{"ok":false,"error":"write"}"#,
    );
}
