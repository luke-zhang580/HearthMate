//! 本机草稿只保存名称与完整卡组码。恢复时重新解码，以当前卡库重建主牌、备牌和合法性提示。
use super::*;
use serde::{Deserialize, Serialize};

const KEY: &str = "hearthmate.builder.drafts.v1";
const LIMIT: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Draft {
    name: String,
    code: String,
}

fn parse(raw: Option<&str>) -> Option<Vec<Draft>> {
    let raw = raw.unwrap_or("[]");
    if raw.len() > 128 * 1024 {
        return None;
    }
    let drafts: Vec<Draft> = serde_json::from_str(raw).ok()?;
    (drafts.len() <= LIMIT
        && drafts.iter().all(|d| {
            !d.name.trim().is_empty()
                && d.name.chars().count() <= 80
                && !d.code.is_empty()
                && d.code.len() <= 8192
                && d.code
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))
        }))
    .then_some(drafts)
}

fn insert(drafts: &mut Vec<Draft>, draft: Draft) -> bool {
    drafts.retain(|d| d.code != draft.code);
    if drafts.len() >= LIMIT {
        return false;
    }
    drafts.insert(0, draft);
    true
}

#[derive(Clone, Copy)]
struct Shelf {
    drafts: RwSignal<Vec<Draft>>,
    selected: RwSignal<usize>,
}

impl Shelf {
    fn current(self) -> Option<Draft> {
        self.drafts
            .with_untracked(|items| items.get(self.selected.get_untracked()).cloned())
    }

    fn commit(self, draft: Draft, remove: bool) {
        // 确认框和编码期间列表可能改变，按卡组码定位，绝不按旧下标删除。
        let Some(mut next) = parse(bridge::storage_get(KEY).as_deref()) else {
            toast(ToastKind::Err, i18n_now().text("builder.draftStorageError"));
            return;
        };
        if remove {
            next.retain(|d| d != &draft);
        } else if !insert(&mut next, draft) {
            toast(ToastKind::Err, i18n_now().text("builder.draftLimit"));
            return;
        }
        let saved = serde_json::to_string(&next)
            .ok()
            .is_some_and(|raw| parse(Some(&raw)).is_some() && bridge::storage_set(KEY, &raw));
        if !saved {
            toast(ToastKind::Err, i18n_now().text("builder.draftStorageError"));
            return;
        }
        self.selected.set(0);
        self.drafts.set(next);
        toast(
            ToastKind::Ok,
            i18n_now().text(if remove {
                "builder.draftRemoved"
            } else {
                "builder.draftSaved"
            }),
        );
    }

    async fn save(self, name: String) {
        let epoch = MOUNT_GEN.get();
        let Some(request) = begin_encode() else {
            return;
        };
        let name = if name.trim().is_empty() {
            with_mem(|m| {
                format!(
                    "{} · {} · {}",
                    request.name,
                    m.total(),
                    m.draft.first().map_or("", |c| &c.name)
                )
            })
        } else {
            name.trim().to_owned()
        };
        let Some((code, request)) = encode(request, epoch).await else {
            return;
        };
        if operation_current(request.operation, epoch) {
            self.commit(
                Draft {
                    name: name.chars().take(80).collect(),
                    code,
                },
                false,
            );
        }
    }

    async fn restore(self) {
        let Some(draft) = self.current() else { return };
        let epoch = MOUNT_GEN.get();
        let (op, dirty) = with_mem(|m| {
            (
                m.operation(),
                !m.draft.is_empty() || !m.load_code.is_empty(),
            )
        });
        let i18n = i18n_now();
        if dirty
            && !confirm(ConfirmSpec {
                title: i18n.text("builder.draftRestore"),
                body: i18n.format("builder.draftReplace", &[("name", &draft.name)]),
                confirm_label: i18n.text("builder.draftRestore"),
                danger: true,
            })
            .await
        {
            return;
        }
        if operation_current(op, epoch) {
            let op = with_mem_mut(BuilderMemory::begin_operation);
            decode_into_builder(draft.code, op, epoch, current_lang_key()).await;
        }
    }

    async fn remove(self) {
        let Some(draft) = self.current() else { return };
        let epoch = MOUNT_GEN.get();
        let i18n = i18n_now();
        if confirm(ConfirmSpec {
            title: i18n.text("builder.draftRemove"),
            body: i18n.format("builder.draftRemoveConfirm", &[("name", &draft.name)]),
            confirm_label: i18n.text("builder.draftRemove"),
            danger: true,
        })
        .await
            && MOUNT_GEN.get() == epoch
        {
            self.commit(draft, true);
        }
    }
}

pub(super) fn row(tr: Tr, ticks: Ticks) -> impl IntoView {
    let initial = parse(bridge::storage_get(KEY).as_deref());
    let invalid = initial.is_none();
    let shelf = Shelf {
        drafts: RwSignal::new(initial.unwrap_or_default()),
        selected: RwSignal::new(0),
    };
    let name = RwSignal::new(String::new());
    let empty = move || shelf.drafts.with(Vec::is_empty);
    let options = move || {
        shelf.drafts.with(|items| {
            items.iter().enumerate().map(|(i, d)| {
                let label = format!("{}. {}", i + 1, d.name);
                view! { <option value=i.to_string() prop:selected=move || shelf.selected.get() == i>{label}</option> }
            }).collect_view()
        })
    };
    view! {
        <details class="builder-local-drafts">
            <summary>{tr.t("builder.localDrafts")} " (" {move || shelf.drafts.with(Vec::len)} "/12)"</summary>
            <div class="builder-load-row">
                <label class="builder-load-label">
                    {tr.t("builder.draftName")}
                    <input id="builder-draft-name" type="text" maxlength="80" autocomplete="off"
                        on:input=move |ev| name.set(event_target_value(&ev)) />
                </label>
                <button id="btn-builder-draft-save" class="btn" type="button" disabled=move || {
                    ticks.draft.track();
                    ticks.form.track();
                    invalid || with_mem(|m| m.draft.is_empty() || m.editing_problem().is_some())
                } on:click=move |_| spawn_local(shelf.save(name.get_untracked()))>
                    {tr.t("builder.draftSave")}
                </button>
            </div>
            <div class="builder-load-row" class:hidden=empty>
                <label class="builder-load-label">
                    {tr.t("builder.localDrafts")}
                    <select id="builder-drafts" on:change=move |ev| {
                        if let Ok(i) = event_target_value(&ev).parse() { shelf.selected.set(i); }
                    }>{options}</select>
                </label>
                <button id="btn-builder-draft-restore" class="btn" type="button" disabled=empty on:click=move |_| spawn_local(shelf.restore())>
                    {tr.t("builder.draftRestore")}
                </button>
                <button id="btn-builder-draft-remove" class="btn ghost" type="button" disabled=empty on:click=move |_| spawn_local(shelf.remove())>
                    {tr.t("builder.draftRemove")}
                </button>
            </div>
            {invalid.then(|| view! { <p class="hint">{tr.t("builder.draftStorageError")}</p> })}
        </details>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(i: usize) -> Draft {
        Draft {
            name: format!("草稿 {i}"),
            code: format!("ABC{i}+/="),
        }
    }

    #[test]
    fn dedupes_by_code_and_never_evicts_on_overflow() {
        let mut items = parse(None).expect("new");
        for i in 0..LIMIT {
            assert!(insert(&mut items, entry(i)));
        }
        let full = items.clone();
        assert!(!insert(&mut items, entry(LIMIT)));
        assert_eq!(items, full);
        let renamed = Draft {
            name: "新名称".into(),
            ..entry(0)
        };
        assert!(insert(&mut items, renamed.clone()));
        assert_eq!(items.len(), LIMIT);
        assert_eq!(items[0], renamed);
        let raw = serde_json::to_string(&items).expect("encode");
        assert_eq!(parse(Some(&raw)), Some(items));
    }

    #[test]
    fn rejects_broken_or_oversized_storage_without_overwriting_it() {
        for raw in ["", "{}", r#"[{"name":"draft","code":"not a code"}]"#] {
            assert!(parse(Some(raw)).is_none());
        }
        let too_many = serde_json::to_string(&vec![entry(1); LIMIT + 1]).expect("json");
        assert!(parse(Some(&too_many)).is_none());
    }
}
