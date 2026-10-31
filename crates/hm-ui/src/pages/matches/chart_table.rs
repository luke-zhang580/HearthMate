//! 图表的表格视图；只在用户切到数据时创建行，使用同一份摘要和截断范围。

use leptos::prelude::*;

use crate::i18n::Tr;

pub(super) fn toggle(tr: Tr, table: RwSignal<bool>, id: &'static str) -> AnyView {
    view! {
        <button type="button" id=id class="btn secondary"
            aria-pressed=move || table.get().to_string()
            on:click=move |_| table.update(|v| *v = !*v)>
            {move || tr.get(if table.get() { "matches.showChart" } else { "matches.showData" })}
        </button>
    }
    .into_any()
}

pub(super) fn time(lang: &str, ts: i64) -> String {
    String::from(
        js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ts as f64))
            .to_locale_string(lang, &js_sys::Object::new()),
    )
}

pub(super) fn table(
    tr: Tr,
    caption: String,
    headers: &[&str],
    rows: Vec<Vec<String>>,
    note: Option<String>,
) -> AnyView {
    let region_label = caption.clone();
    let headers = headers
        .iter()
        .map(|key| view! { <th scope="col">{tr.get(key)}</th> }.into_any())
        .collect_view();
    let rows = rows
        .into_iter()
        .map(|row| {
            let cells = row
                .into_iter()
                .map(|cell| view! { <td>{cell}</td> }.into_any())
                .collect_view();
            view! { <tr>{cells}</tr> }.into_any()
        })
        .collect_view();
    view! {
        <div class="table-wrap chart-data-table" role="region" aria-label=region_label tabindex="0">
            <table class="table">
                <caption>{caption}</caption>
                <thead><tr>{headers}</tr></thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
        {note.map(|note| view! { <p class="hint">{note}</p> })}
    }
    .into_any()
}
