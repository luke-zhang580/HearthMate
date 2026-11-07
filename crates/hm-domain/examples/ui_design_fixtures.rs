//! Export real settings metadata and theme VMs for the UI design review harness.
//! cargo run -p hm-domain --example ui_design_fixtures > target/ui-design-fixtures.json
use hm_contract::skin::{preset_skin, resolve_color, skin_frame_vm, SkinSettings, PRESET_IDS};
use hm_contract::types::SkinBase;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut themes = serde_json::Map::new();
    for id in PRESET_IDS {
        let palette = preset_skin(id);
        let settings = SkinSettings {
            skin_preset: id.to_owned(),
            skin_base: if palette.base == hm_contract::skin::SkinTone::Light {
                SkinBase::Light
            } else {
                SkinBase::Dark
            },
            skin_bg_color: resolve_color(&palette.surface.base_color, palette.base, ""),
            skin_accent: resolve_color(&palette.accent.color, palette.base, ""),
            ..SkinSettings::default()
        };
        themes.insert(
            id.to_owned(),
            serde_json::to_value(skin_frame_vm(&settings, 0.9))?,
        );
    }
    println!(
        "{}",
        serde_json::json!({
            "themes": themes,
            "settingsUiSchema": hm_domain::settings_ui_schema::settings_ui_schema()
        })
    );
    Ok(())
}
