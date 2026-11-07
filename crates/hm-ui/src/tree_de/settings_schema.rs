//! 设置元数据直接借用桥接层已有的 Value 树；嵌套控件也不再构造临时 Value。

use hm_contract::settings_ui::{
    SettingAside, SettingButton, SettingColorDot, SettingControl, SettingDepRule,
    SettingDetailLevel, SettingExpertActiveEntry, SettingGroupSchema, SettingLangOption,
    SettingOption, SettingRowSchema, SettingSlotText, SettingsUiSchema,
};
use serde::de::{Error as _, Unexpected};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

use super::enums;

pub(crate) fn settings_schema(v: &Value) -> Result<SettingsUiSchema, Error> {
    let f = Fields::of(v, "SettingsUiSchema")?;
    Ok(SettingsUiSchema {
        groups: f.req_with("groups", |v| seq_with(v, group))?,
        rows: f.req_with("rows", |v| seq_with(v, row))?,
        dep_rules: f.req_with("depRules", |v| seq_with(v, dep_rule))?,
        normal_order: f.req("normalOrder")?,
        replays_bytes: f.opt("replaysBytes")?,
    })
}

fn group(v: &Value) -> Result<SettingGroupSchema, Error> {
    let f = Fields::of(v, "SettingGroupSchema")?;
    Ok(SettingGroupSchema {
        group: f.req_with("group", enums::setting_group)?,
        label_key: f.req("labelKey")?,
        icon: f.req("icon")?,
    })
}

fn row(v: &Value) -> Result<SettingRowSchema, Error> {
    let f = Fields::of(v, "SettingRowSchema")?;
    Ok(SettingRowSchema {
        id: f.req("id")?,
        key: f.opt("key")?,
        group: f.req_with("group", enums::setting_group)?,
        label_key: f.opt("labelKey")?,
        label_id: f.opt("labelId")?,
        hint_key: f.opt("hintKey")?,
        hint_id: f.opt("hintId")?,
        hint_class: f.opt("hintClass")?,
        hint_tip_key: f.opt("hintTipKey")?,
        col: f.opt("col")?,
        deps: f.opt("deps")?,
        tag: f.req_with("tag", enums::setting_row_tag)?,
        new_in: f.opt("newIn")?,
        badge_key: f.opt("badgeKey")?,
        keywords_key: f.opt("keywordsKey")?,
        control: f.req_with("control", control)?,
        before: default_seq(v, "before", aside)?,
        after: default_seq(v, "after", aside)?,
        mode: f.req_with("mode", enums::setting_row_mode)?,
        normal_label_key: f.opt("normalLabelKey")?,
        normal_when: f.opt_with("normalWhen", enums::setting_normal_when)?,
        label_text: f.opt_with("labelText", slot_text)?,
        hint_text: f.opt_with("hintText", slot_text)?,
        enabled_when: f.opt_with("enabledWhen", enums::setting_normal_when)?,
        hint_hidden_when: f.opt_with("hintHiddenWhen", enums::setting_normal_when)?,
        factory: f.opt_with("factory", raw)?,
    })
}

/// 出厂值原样透传：比对时与帧里的设置值是同一种 `Value`。
fn raw(v: &Value) -> Result<Value, Error> {
    Ok(v.clone())
}

fn dep_rule(v: &Value) -> Result<SettingDepRule, Error> {
    let f = Fields::of(v, "SettingDepRule")?;
    Ok(SettingDepRule {
        id: f.req("id")?,
        key: f.req("key")?,
        equals: f.opt("equals")?,
    })
}

fn slot_text(v: &Value) -> Result<SettingSlotText, Error> {
    let f = Fields::of(v, "SettingSlotText")?;
    Ok(SettingSlotText {
        key: f.req("key")?,
        fallback: f.req("fallback")?,
    })
}

fn option(v: &Value) -> Result<SettingOption, Error> {
    let f = Fields::of(v, "SettingOption")?;
    Ok(SettingOption {
        value: f.req("value")?,
        label_key: f.req("labelKey")?,
    })
}

fn lang_option(v: &Value) -> Result<SettingLangOption, Error> {
    let f = Fields::of(v, "SettingLangOption")?;
    Ok(SettingLangOption {
        value: f.req("value")?,
        label: f.req("label")?,
    })
}

fn color_dot(v: &Value) -> Result<SettingColorDot, Error> {
    let f = Fields::of(v, "SettingColorDot")?;
    Ok(SettingColorDot {
        color: f.req("color")?,
        aria_key: f.req("ariaKey")?,
    })
}

fn button(v: &Value) -> Result<SettingButton, Error> {
    let f = Fields::of(v, "SettingButton")?;
    Ok(SettingButton {
        id: f.req("id")?,
        label_key: f.req("labelKey")?,
        icon: f.opt("icon")?,
        variant: f.req_with("variant", enums::setting_button_variant)?,
    })
}

fn detail_level(v: &Value) -> Result<SettingDetailLevel, Error> {
    let f = Fields::of(v, "SettingDetailLevel")?;
    Ok(SettingDetailLevel {
        value: f.req("value")?,
        label_key: f.req("labelKey")?,
        on: f.req("on")?,
    })
}

fn expert_entry(v: &Value) -> Result<SettingExpertActiveEntry, Error> {
    let f = Fields::of(v, "SettingExpertActiveEntry")?;
    Ok(SettingExpertActiveEntry {
        key: f.req("key")?,
        factory: f.req("factory")?,
        anchor: f.req("anchor")?,
    })
}

// Vec 的 default 只处理缺键；在场的 null 仍须按数组拒收，不能走 opt_with。
fn default_seq<T>(
    v: &Value,
    key: &str,
    item: fn(&Value) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    v.get(key)
        .map_or_else(|| Ok(Vec::new()), |v| seq_with(v, item))
}

fn kind<'a>(v: &'a Value, what: &'static str) -> Result<&'a str, Error> {
    let fields = v
        .as_object()
        .ok_or_else(|| Error::invalid_type(Unexpected::Other("non-object"), &what))?;
    fields
        .get("kind")
        .ok_or_else(|| Error::missing_field("kind"))?
        .as_str()
        .ok_or_else(|| Error::invalid_type(Unexpected::Other("non-string"), &"variant identifier"))
}

fn control(v: &Value) -> Result<SettingControl, Error> {
    let kind = kind(v, "internally tagged enum SettingControl")?;
    let f = Fields::of(v, "SettingControl")?;
    Ok(match kind {
        "switch" => SettingControl::Switch,
        "range" => SettingControl::Range {
            min: f.req("min")?,
            max: f.req("max")?,
            step: f.req("step")?,
            unit: f.opt("unit")?,
        },
        "number" => SettingControl::Number {
            min: f.req("min")?,
            max: f.req("max")?,
            step: f.req("step")?,
            default_value: f.req("defaultValue")?,
        },
        "select" => SettingControl::Select {
            options: f.req_with("options", |v| seq_with(v, option))?,
        },
        "text" => SettingControl::Text {
            placeholder: f.opt("placeholder")?,
            autocomplete_off: f.opt("autocompleteOff")?,
            browse: f.opt_with("browse", button)?,
        },
        "lang" => SettingControl::Lang {
            options: f.req_with("options", |v| seq_with(v, lang_option))?,
        },
        "seg" => SettingControl::Seg {
            options: f.req_with("options", |v| seq_with(v, option))?,
        },
        "color" => SettingControl::Color {
            reset_id: f.req("resetId")?,
            reset_color: f.req("resetColor")?,
            reset_aria_key: f.req("resetAriaKey")?,
            hex_id: f.opt("hexId")?,
            dots: default_seq(v, "dots", color_dot)?,
        },
        "image" => SettingControl::Image {
            pick: f.req_with("pick", button)?,
            thumb_id: f.req("thumbId")?,
            remove: f.req_with("remove", button)?,
        },
        "secret" => SettingControl::Secret {
            eye_id: f.req("eyeId")?,
            eye_aria_key: f.req("eyeAriaKey")?,
            autocomplete_off: f.opt("autocompleteOff")?,
        },
        "hotkey" => SettingControl::Hotkey {
            clear_id: f.req("clearId")?,
            clear_label_key: f.req("clearLabelKey")?,
            placeholder_key: f.req("placeholderKey")?,
        },
        "uiMode" => SettingControl::UiMode,
        "actions" => SettingControl::Actions {
            buttons: f.req_with("buttons", |v| seq_with(v, button))?,
        },
        "detailLevel" => SettingControl::DetailLevel {
            keys: f.req("keys")?,
            levels: f.req_with("levels", |v| seq_with(v, detail_level))?,
        },
        "expertActive" => SettingControl::ExpertActive {
            summary_key: f.req("summaryKey")?,
            view: f.req_with("view", button)?,
            entries: f.req_with("entries", |v| seq_with(v, expert_entry))?,
        },
        other => {
            return Err(Error::unknown_variant(
                other,
                &[
                    "switch",
                    "range",
                    "number",
                    "select",
                    "text",
                    "lang",
                    "seg",
                    "color",
                    "image",
                    "secret",
                    "hotkey",
                    "uiMode",
                    "actions",
                    "detailLevel",
                    "expertActive",
                ],
            ));
        }
    })
}

fn aside(v: &Value) -> Result<SettingAside, Error> {
    let kind = kind(v, "internally tagged enum SettingAside")?;
    let f = Fields::of(v, "SettingAside")?;
    Ok(match kind {
        "sectionTitle" => SettingAside::SectionTitle {
            label_key: f.req("labelKey")?,
        },
        "note" => SettingAside::Note {
            tone: f.req_with("tone", enums::setting_note_tone)?,
            label_key: f.req("labelKey")?,
        },
        "hint" => SettingAside::Hint {
            label_key: f.req("labelKey")?,
        },
        other => {
            return Err(Error::unknown_variant(
                other,
                &["sectionTitle", "note", "hint"],
            ));
        }
    })
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{json, Value};

    use super::{settings_schema, SettingsUiSchema};

    /// 出厂值原样透传，缺键与 null 都是没有；结果与契约自己的反序列化相同。
    #[test]
    fn factory_matches_the_contract_decoder() {
        let row = |factory: Option<Value>| {
            let mut row = json!({
                "id": "set-x", "key": "k", "group": "system", "tag": "div",
                "control": { "kind": "switch" }, "mode": "expertOnly",
            });
            if let Some(f) = factory {
                row["factory"] = f;
            }
            row
        };
        let cases = [
            Some(json!(true)),
            Some(json!(0.6)),
            Some(json!("dark")),
            Some(Value::Null),
            None,
        ];
        let rows: Vec<Value> = cases.iter().cloned().map(row).collect();
        let wire = json!({ "groups": [], "rows": rows, "depRules": [], "normalOrder": [] });
        let ours = settings_schema(&wire).expect("手写解码");
        let theirs = SettingsUiSchema::deserialize(&wire).expect("契约解码");
        assert_eq!(ours, theirs);
        let got: Vec<Option<Value>> = ours.rows.into_iter().map(|r| r.factory).collect();
        assert_eq!(
            got,
            [
                Some(json!(true)),
                Some(json!(0.6)),
                Some(json!("dark")),
                None,
                None
            ]
        );
    }
}
