//! 设置元数据直接借用桥接层已有的 Value 树；嵌套控件也不再构造临时 Value。

use hm_contract::settings_ui::{
    SettingAside, SettingButton, SettingColorDot, SettingControl, SettingDepRule,
    SettingDetailLevel, SettingExpertActiveEntry, SettingGroupSchema, SettingLangOption,
    SettingOption, SettingRowSchema, SettingSlotText, SettingsUiSchema,
};
use serde::de::{Error as _, Unexpected};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, struct_readers, Fields};

use super::enums;

struct_readers! {
    pub(crate) fn settings_schema(v) -> SettingsUiSchema {
        req groups: |v| seq_with(v, group),
        req rows: |v| seq_with(v, row),
        req dep_rules: |v| seq_with(v, dep_rule),
        req normal_order,
        opt replays_bytes,
        counter_keywords = default_str_map(v, "counterKeywords")?,
    }

    fn group -> SettingGroupSchema {
        req group: enums::setting_group,
        req label_key,
        req icon,
    }

    fn row(v) -> SettingRowSchema {
        req id,
        opt key,
        req group: enums::setting_group,
        opt label_key,
        opt label_id,
        opt hint_key,
        opt hint_id,
        opt hint_class,
        opt hint_tip_key,
        opt col,
        opt deps,
        req tag: enums::setting_row_tag,
        opt new_in,
        opt badge_key,
        opt keywords_key,
        req control: control,
        before = default_seq(v, "before", aside)?,
        after = default_seq(v, "after", aside)?,
        req mode: enums::setting_row_mode,
        opt normal_label_key,
        opt normal_when: enums::setting_normal_when,
        opt label_text: slot_text,
        opt hint_text: slot_text,
        opt enabled_when: enums::setting_normal_when,
        opt hint_hidden_when: enums::setting_normal_when,
        opt factory: raw,
    }
}

/// 出厂值原样透传：比对时与帧里的设置值是同一种 `Value`。
fn raw(v: &Value) -> Result<Value, Error> {
    Ok(v.clone())
}

struct_readers! {
    fn dep_rule -> SettingDepRule {
        req id,
        req key,
        opt equals,
    }

    fn slot_text -> SettingSlotText {
        req key,
        req fallback,
    }

    fn option -> SettingOption {
        req value,
        req label_key,
    }

    fn lang_option -> SettingLangOption {
        req value,
        req label,
    }

    fn color_dot -> SettingColorDot {
        req color,
        req aria_key,
    }

    fn button -> SettingButton {
        req id,
        req label_key,
        opt icon,
        req variant: enums::setting_button_variant,
    }

    fn detail_level -> SettingDetailLevel {
        req value,
        req label_key,
        req on,
    }

    fn expert_entry -> SettingExpertActiveEntry {
        req key,
        req factory,
        req anchor,
    }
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

fn default_str_map(
    v: &Value,
    key: &str,
) -> Result<std::collections::HashMap<String, String>, Error> {
    let Some(val) = v.get(key) else {
        return Ok(std::collections::HashMap::new());
    };
    let map = crate::value_de::expect_map(val)?;
    let mut out = std::collections::HashMap::with_capacity(map.len());
    for (k, cell) in map {
        let s = cell
            .as_str()
            .ok_or_else(|| crate::value_de::invalid_type(cell, &"a string"))?;
        out.insert(k.clone(), s.to_owned());
    }
    Ok(out)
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
        "hint" => SettingAside::Hint {
            label_key: f.req("labelKey")?,
        },
        other => {
            return Err(Error::unknown_variant(other, &["sectionTitle", "hint"]));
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
