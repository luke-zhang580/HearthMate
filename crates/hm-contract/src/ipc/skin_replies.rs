//! 皮肤命令的回包：选图、导入、用户预设的列表 / 选中 / 改名。

use super::*;

ipc_contract! {
    /// `skin-pick-image` 成功：`{ ok: true, url }`（**没有** `error` 字段）；`url` 是底图复制进
    /// `userData/skins/current/` 之后的 `file://` 地址。失败（`cancel` / `badExt` / `empty` / `tooBig` /
    /// `write` / `forbidden`）走 [`IpcReply::Failed`]。
    pub struct SkinPickImageReply {
        /// 恒 `true`
        pub ok: bool,
        pub url: String,
    }
}

ipc_contract! {
    /// `skin-import` 成功：`{ ok: true, error: null, json: <文件原文>, issues? }`。形状不对（扩展名、> 64 KB、不是
    /// JSON、顶层不是对象）走 [`IpcReply::Failed`] `badData`；其余失败（`cancel` / 读文件的错误码 / `forbidden`）同样走
    /// [`IpcReply::Failed`]。
    ///
    /// 形状对、但宿主皮肤闸（`hm_contract::skin::advanced_json_issues`，与渲染层共用校验）不收的文件
    /// **照样回原文**，另带 `issues`（渲染层照修前把原文填进编辑框、逐条列 `skin.issue.*` 原因、不落盘）。
    pub struct SkinImportReply {
        /// 恒 `true`
        pub ok: bool,
        /// 恒 `null`（恒写出）
        pub error: Option<String>,
        pub json: String,
        /// 宿主皮肤闸不收这份文本的原因（非空）；缺省 = 闸收下
        #[serde(skip_serializing_if = "Option::is_none")]
        pub issues: Option<Vec<crate::skin::SkinIssueVM>>,
    }
}

impl SkinImportReply {
    /// `{ ok: true, error: null, json }`（宿主皮肤闸收下）
    #[must_use]
    pub fn of(json: String) -> Self {
        Self {
            ok: true,
            error: None,
            json,
            issues: None,
        }
    }

    /// `{ ok: true, error: null, json, issues }`（形状对、宿主皮肤闸不收：原文照回，原因随 `issues`）
    #[must_use]
    pub fn rejected(json: String, issues: Vec<crate::skin::SkinIssueVM>) -> Self {
        Self {
            ok: true,
            error: None,
            json,
            issues: Some(issues),
        }
    }
}

ipc_contract! {
    /// 一个用户皮肤预设的索引条目：`userData/skins/index.json` 与 `skin-preset-*` 回包共用。
    pub struct UserSkinPreset {
        pub id: String,
        pub name: String,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

ipc_contract! {
    /// `skin-preset-list` 成功：预设索引加 `ok: true`。原写法先序列化索引再追加 `ok`，字段序因此是
    /// `schemaVersion`、`presets`、`ok`。失败（`write` / `forbidden`）走 [`IpcReply::Failed`]。
    pub struct SkinPresetListReply {
        pub schema_version: i64,
        pub presets: Vec<UserSkinPreset>,
        /// 恒 `true`
        pub ok: bool,
        pub builtins: Vec<SkinBuiltinPreset>,
        pub default_thumb: [String; 8],
    }
}

ipc_contract! {
    /// `skin-preset-save` / `skin-preset-select` 成功：选中槽位的内容加 `ok: true`（同上，先序列化再追加：
    /// `preset`、`json`、`image`、`ok`）。失败（`invalid` / `write` / `forbidden`；`skin-preset-select` 另有 `badData`：
    /// 预设里的高级层没过宿主皮肤闸，整次不写）走 [`IpcReply::Failed`]。
    pub struct SkinPresetSelectionReply {
        pub preset: UserSkinPreset,
        /// 槽内的皮肤 JSON
        pub json: String,
        /// 槽内底图的渲染层 URL；无底图时为空串
        pub image: String,
        /// 恒 `true`
        pub ok: bool,
    }
}

ipc_contract! {
    /// `skin-preset-rename` 成功：`{ ok: true, preset }`。失败（`invalid` / `write` / `forbidden`）走
    /// [`IpcReply::Failed`]。
    pub struct SkinPresetRenameReply {
        /// 恒 `true`
        pub ok: bool,
        pub preset: UserSkinPreset,
    }
}

impl SkinPresetRenameReply {
    /// `{ ok: true, preset }`
    #[must_use]
    pub fn of(preset: UserSkinPreset) -> Self {
        Self { ok: true, preset }
    }
}
