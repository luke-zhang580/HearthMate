//! 宿主出的皮肤 VM（台账 C.md §5.1 批 3：`SkinVM{cssVars, base, classScheme, panelAlpha}`）。
//!
//! 一份皮肤设置在不同宿主产出的令牌表不同（主窗 / 悬浮层的面积 RGB、对比底、底图层；悬浮层另钳
//! `--panel-alpha`），基底「跟随系统」时还取决于系统深浅色——后者只有 webview 知道。所以宿主一次给齐：
//! 主窗一套、悬浮层一套（独立面板窗与悬浮层同表），`auto` 基底时再给系统浅色那两套
//! （[`SkinFrameVM::auto_light`]），渲染层按 `prefers-color-scheme` 挑。
//!
//! 随低频分片 `skin` 下发（`STATE_SHARD_KEYS`），只在皮肤输入变化时重发，不进热帧。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::presets::clamp_panel_alpha;
use super::simple::{derive_simple, SkinSettings};
use super::validate::validate_skin_str;
use super::vars::{resolved_surface_tone, skin_to_css_vars, tile_surface_tone};
use super::{SkinHost, SkinJson, SkinTone};
use crate::types::{SkinBase, SkinClassScheme, SkinSemanticScheme};

/// 一个宿主窗口要注入的全部皮肤内容（渲染层注入器 `renderer/src/skin.ts` 的 `applySkinFromSettings`
/// 写进 `documentElement` 的那些）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct SkinVM {
    /// `--hm-*` → 值，逐键写进 `documentElement.style`（底图 `--hm-panel-image` 的 `file://` 仍由渲染层换成资产协议地址）
    pub css_vars: IndexMap<String, String>,
    /// `html[data-base]`：真实底色的明暗（IR-E2-06，不是名义基底）
    pub base: SkinTone,
    /// `html[data-tile-tone]`：卡图行所在面板面的明暗（IR-H2-02-r2；主窗与 base 同值）
    pub tile_tone: SkinTone,
    /// `html[data-class-scheme]`
    pub class_scheme: SkinClassScheme,
    /// `html[data-semantic-scheme]`
    pub semantic_scheme: SkinSemanticScheme,
    /// `--panel-alpha`（§7.7 预设钳制后的悬浮层不透明度）；主窗缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_alpha: Option<f64>,
}

/// 主窗与悬浮层（含独立面板窗）各一套。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct SkinHostsVM {
    pub main: SkinVM,
    pub overlay: SkinVM,
}

/// `AppState.skin`（低频分片）：皮肤设置变化时宿主重算一份。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct SkinFrameVM {
    /// 主窗（基底 auto 时是系统深色那一套）
    pub main: SkinVM,
    /// 悬浮层 / 独立面板窗（同上）
    pub overlay: SkinVM,
    /// 基底「跟随系统」且系统偏好浅色时改用这两套；基底不是 auto 时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_light: Option<SkinHostsVM>,
}

/// 简单层 + 高级层 → 生效皮肤（渲染层注入器的 `resolveSkin` 去掉令牌表那一半）：
/// 预设打底 → 简单层 → 高级层（校验 `ok` 才采纳，§7.8 三层回退）。
#[must_use]
pub fn resolve_skin(s: &SkinSettings, prefers_light: bool) -> SkinJson {
    let simple = derive_simple(s, prefers_light);
    let json = if s.skin_advanced_json.is_empty() {
        "{}"
    } else {
        s.skin_advanced_json.as_str()
    };
    let advanced = validate_skin_str(json, &simple);
    if advanced.ok {
        advanced.skin
    } else {
        simple
    }
}

fn host_vm(skin: &SkinJson, s: &SkinSettings, overlay_opacity: f64, host: SkinHost) -> SkinVM {
    let tile_tone = tile_surface_tone(skin, host);
    SkinVM {
        css_vars: skin_to_css_vars(skin, host, None),
        base: resolved_surface_tone(skin),
        tile_tone,
        class_scheme: skin.semantic.class_scheme,
        semantic_scheme: skin.semantic.semantic_scheme,
        // 「浅色 ≥ .55」护的是浅面板压游戏画面时的深字，按面板面明暗判（IR2-F-01，与 data-tile-tone 同源）
        panel_alpha: (host != SkinHost::Main)
            .then(|| clamp_panel_alpha(overlay_opacity, &s.skin_preset, tile_tone)),
    }
}

/// 当前系统明暗下，主窗与悬浮层共用的一次皮肤求值。
pub fn skin_hosts_vm(s: &SkinSettings, overlay_opacity: f64, prefers_light: bool) -> SkinHostsVM {
    let skin = resolve_skin(s, prefers_light);
    // 双态联动只切宿主配色，沿用用户的职业色、色盲方案和透明度。
    // 高级 JSON 仍在各自色板上校验，使自定义覆盖、恢复上一个保持同一条路径。
    let overlay_skin = if s.skin_preset == "linked" {
        let overlay_settings = SkinSettings {
            skin_preset: "dusk".to_owned(),
            skin_base: SkinBase::Dark,
            skin_bg_color: "#181a20".to_owned(),
            skin_accent: "#73a2cc".to_owned(),
            ..s.clone()
        };
        resolve_skin(&overlay_settings, false)
    } else {
        skin.clone()
    };
    SkinHostsVM {
        main: host_vm(&skin, s, overlay_opacity, SkinHost::Main),
        overlay: host_vm(&overlay_skin, s, overlay_opacity, SkinHost::Overlay),
    }
}

/// 皮肤设置（12 个 `skin*` 键）+ `overlayOpacity` → `AppState.skin`。
#[must_use]
pub fn skin_frame_vm(s: &SkinSettings, overlay_opacity: f64) -> SkinFrameVM {
    let fixed = skin_hosts_vm(s, overlay_opacity, false);
    SkinFrameVM {
        main: fixed.main,
        overlay: fixed.overlay,
        auto_light: (s.skin_base == SkinBase::Auto)
            .then(|| skin_hosts_vm(s, overlay_opacity, true)),
    }
}
