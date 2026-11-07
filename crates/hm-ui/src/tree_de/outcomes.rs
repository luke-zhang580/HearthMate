//! 单层的操作结论回包（另存、清空战绩、备份、换令牌、选图、Twitch 授权、状态流订阅，状态页的打开目录、选安装目录、
//! 切界面模式、重查 log.config、导出诊断包）的树读取器；字段平铺，缺省规则照契约。

use hm_contract::ipc::{
    BackupDataReply, ClearMatchesReply, DiagnosticsExportReply, IpcOpenResult, IpcSavedPath,
    PickHsInstallDirReply, RecheckLogConfigReply, RotateHttpOverlayTokenReply, SetUiModeReply,
    SkinPickImageReply, StateStreamSubscribed, TwitchAuthReply,
};
use serde_json::{Error, Value};

use crate::value_de::Fields;

use super::enums;

pub(crate) fn saved_path(v: &Value) -> Result<IpcSavedPath, Error> {
    let f = Fields::of(v, "IpcSavedPath")?;
    Ok(IpcSavedPath {
        ok: f.req("ok")?,
        path: f.opt("path")?,
        error: f.opt("error")?,
    })
}

pub(crate) fn clear_matches(v: &Value) -> Result<ClearMatchesReply, Error> {
    let f = Fields::of(v, "ClearMatchesReply")?;
    Ok(ClearMatchesReply {
        ok: f.req("ok")?,
        cleared: f.req("cleared")?,
        error: f.opt("error")?,
        backup_path: f.opt("backupPath")?,
        backups: f.opt("backups")?,
        steps: f.opt("steps")?,
        detail: f.opt("detail")?,
        undo_backup: f.opt("undoBackup")?,
    })
}

pub(crate) fn backup_data(v: &Value) -> Result<BackupDataReply, Error> {
    let f = Fields::of(v, "BackupDataReply")?;
    Ok(BackupDataReply {
        ok: f.req("ok")?,
        copied: f.req("copied")?,
        path: f.opt("path")?,
        error: f.opt("error")?,
        over_cap: f.opt("overCap")?,
        pruned: f.opt("pruned")?,
        skipped_links: f.opt("skippedLinks")?,
    })
}

pub(crate) fn rotate_token(v: &Value) -> Result<RotateHttpOverlayTokenReply, Error> {
    let f = Fields::of(v, "RotateHttpOverlayTokenReply")?;
    Ok(RotateHttpOverlayTokenReply {
        ok: f.req("ok")?,
        url: f.opt("url")?,
        error: f.opt("error")?,
    })
}

pub(crate) fn skin_pick_image(v: &Value) -> Result<SkinPickImageReply, Error> {
    let f = Fields::of(v, "SkinPickImageReply")?;
    Ok(SkinPickImageReply {
        ok: f.req("ok")?,
        url: f.req("url")?,
    })
}

pub(crate) fn twitch_auth(v: &Value) -> Result<TwitchAuthReply, Error> {
    let f = Fields::of(v, "TwitchAuthReply")?;
    Ok(TwitchAuthReply {
        ok: f.req("ok")?,
        phase: f.req_with("phase", enums::twitch_auth_phase)?,
        user_code: f.opt("userCode")?,
        verification_uri: f.opt("verificationUri")?,
        expires_in: f.opt("expiresIn")?,
        error: f.opt("error")?,
        auto_refresh: f.req("autoRefresh")?,
        client_id_configured: f.req("clientIdConfigured")?,
    })
}

pub(crate) fn stream_subscribed(v: &Value) -> Result<StateStreamSubscribed, Error> {
    let f = Fields::of(v, "StateStreamSubscribed")?;
    Ok(StateStreamSubscribed {
        ok: f.req("ok")?,
        format: f.req("format")?,
        sub: f.req("sub")?,
    })
}

pub(crate) fn open_result(v: &Value) -> Result<IpcOpenResult, Error> {
    let f = Fields::of(v, "IpcOpenResult")?;
    Ok(IpcOpenResult {
        ok: f.req("ok")?,
        error: f.opt("error")?,
    })
}

pub(crate) fn pick_hs_dir(v: &Value) -> Result<PickHsInstallDirReply, Error> {
    let f = Fields::of(v, "PickHsInstallDirReply")?;
    Ok(PickHsInstallDirReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        path: f.opt("path")?,
    })
}

pub(crate) fn set_ui_mode(v: &Value) -> Result<SetUiModeReply, Error> {
    let f = Fields::of(v, "SetUiModeReply")?;
    Ok(SetUiModeReply {
        ok: f.req("ok")?,
        snapshot_skipped: f.req("snapshotSkipped")?,
        apply_errors: f.opt("applyErrors")?,
    })
}

pub(crate) fn recheck_log_config(v: &Value) -> Result<RecheckLogConfigReply, Error> {
    let f = Fields::of(v, "RecheckLogConfigReply")?;
    Ok(RecheckLogConfigReply {
        ok: f.req("ok")?,
        error: f.opt("error")?,
        changed: f.req("changed")?,
        path: f.opt("path")?,
        config: f.req("config")?,
    })
}

pub(crate) fn diagnostics_export(v: &Value) -> Result<DiagnosticsExportReply, Error> {
    let f = Fields::of(v, "DiagnosticsExportReply")?;
    Ok(DiagnosticsExportReply {
        ok: f.req("ok")?,
        path: f.opt("path")?,
        files: f.opt("files")?,
        error: f.opt("error")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use hm_contract::ipc::IpcReply;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    /// 逐层删键 / 换类型与 derive 同成败、同值；再与失败信封一起经 `IpcReply` 的两条路对拍。
    fn check<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        wire: Value,
        decode: fn(&Value) -> Result<T, Error>,
    ) {
        check_tree_with(wire.clone(), decode);
        for v in [
            wire,
            json!({"ok":false,"error":"forbidden"}),
            json!({"ok":false,"error":"write","reason":{"key":"err.kind.readOnly"}}),
            json!(null),
            json!([]),
        ] {
            assert_eq!(
                crate::bridge::ipc_reply_from_tree_with(&v, decode),
                crate::bridge::ipc_reply_from_tree::<T>(&v),
                "{v}"
            );
        }
    }

    #[test]
    fn saved_path_keeps_path_and_clipboard_error() {
        check(json!({"ok":true,"path":"D:\\导出\\战绩.csv"}), saved_path);
        check(
            json!({"ok":true,"path":"C:\\a.png","error":"clipboard"}),
            saved_path,
        );
        check(json!({"ok":false,"error":"cancel"}), saved_path);
    }

    #[test]
    fn clear_matches_keeps_backups_steps_and_undo() {
        check(
            json!({"ok":true,"cleared":i64::MAX,"error":null,"backupPath":"备份/~",
                "backups":["a","b"],"steps":["matches","archive"],"detail":"细节",
                "undoBackup":"undo/~"}),
            clear_matches,
        );
        check(
            json!({"ok":false,"cleared":0,"error":"write"}),
            clear_matches,
        );
    }

    #[test]
    fn backup_data_keeps_copied_cap_pruned_and_skipped_links() {
        check(
            json!({"ok":true,"copied":["matches.json","settings.json"],"path":"备份/~",
                "overCap":true,"pruned":u32::MAX,"skippedLinks":["skins/a","replays/x"]}),
            backup_data,
        );
        check(json!({"ok":true,"copied":[]}), backup_data);
        check(json!({"ok":false,"copied":[],"error":"write"}), backup_data);
    }

    #[test]
    fn token_image_and_stream_replies_keep_their_fields() {
        check(
            json!({"ok":true,"url":"http://127.0.0.1:9666/?t=abc","error":null}),
            rotate_token,
        );
        check(
            json!({"ok":true,"url":"asset://skin/背景.png"}),
            skin_pick_image,
        );
        check(
            json!({"ok":true,"format":1,"sub":u64::MAX}),
            stream_subscribed,
        );
    }

    #[test]
    fn twitch_reply_keeps_every_phase_and_device_code() {
        for phase in ["idle", "waiting", "success", "expired", "denied", "error"] {
            check(
                json!({"ok":true,"phase":phase,"userCode":"ABCD-EFGH",
                    "verificationUri":"https://www.twitch.tv/activate","expiresIn":i64::MAX,
                    "error":null,"autoRefresh":true,"clientIdConfigured":false}),
                twitch_auth,
            );
        }
        check(
            json!({"ok":false,"phase":"error","error":"network","autoRefresh":false,
                "clientIdConfigured":true}),
            twitch_auth,
        );
        assert!(matches!(
            crate::bridge::ipc_reply_from_tree_with(
                &json!({"ok":false,"error":"forbidden"}),
                twitch_auth
            ),
            Ok(IpcReply::Failed(_))
        ));
    }

    #[test]
    fn status_page_replies_keep_their_fields() {
        check(json!({"ok":true}), open_result);
        check(json!({"ok":false,"error":"open"}), open_result);
        check(
            json!({"ok":true,"error":null,"path":"D:\\Battle.net\\Hearthstone"}),
            pick_hs_dir,
        );
        check(
            json!({"ok":false,"error":"notHs","path":"C:\\游戏"}),
            pick_hs_dir,
        );
        check(json!({"ok":false,"error":"cancel"}), pick_hs_dir);
        check(
            json!({"ok":true,"snapshotSkipped":true,"applyErrors":["overlay","hotkeys"]}),
            set_ui_mode,
        );
        check(json!({"ok":true,"snapshotSkipped":false}), set_ui_mode);
        check(
            json!({"ok":true,"error":"write","changed":true,
                "path":"C:\\Users\\玩家\\AppData\\Local\\Blizzard\\Hearthstone\\log.config",
                "config":"[Power]\nLogLevel=1\n"}),
            recheck_log_config,
        );
        check(
            json!({"ok":true,"error":null,"changed":false,"path":null,"config":""}),
            recheck_log_config,
        );
        check(
            json!({"ok":true,"path":"诊断/~","files":["host.log","settings.json"]}),
            diagnostics_export,
        );
        check(
            json!({"ok":false,"error":"unavailable"}),
            diagnostics_export,
        );
    }
}
