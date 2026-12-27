//! 四种已核实备牌主人共用领域规则；未知分组保留原码条目。

use hm_contract::deck_rules::{
    sideboard_kind, zilliax_complete, zilliax_module, DraftCard, SideboardIssue, SideboardKind,
    ZilliaxModule, BEATRIX_DBF, ETC_DBF, KING_DBF, ZILLIAX_DBF, ZILLIAX_MODULES,
};
use hm_contract::ipc::DeckSideboardCard;
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::{
    bump, i18n_now, operation_current, with_mem, with_mem_mut, AppCtx, Tick, Ticks, Tr, MOUNT_GEN,
};
use crate::components::{card_art_tile_urls, card_details};
use crate::feedback::{confirm, focus_quietly, ConfirmSpec};

fn select_target(owner: Option<i64>) {
    with_mem_mut(|m| m.select_sideboard(owner));
    bump(&[Tick::Form, Tick::Draft, Tick::Results, Tick::Msg]);
    spawn_local(super::run_search());
    request_animation_frame(|| {
        if let Some(input) = super::document().and_then(|d| d.get_element_by_id("builder-search")) {
            input.scroll_into_view_with_bool(true);
            focus_quietly(&input);
        }
    });
}

pub(super) fn search_target(tr: Tr, ticks: Ticks) -> impl IntoView {
    move || {
        ticks.draft.track();
        ticks.form.track();
        let owner = with_mem(|m| {
            m.editing_sideboard.and_then(|id| {
                m.draft
                    .iter()
                    .find(|c| c.dbf_id == id)
                    .map(|c| c.name.clone())
            })
        });
        owner.map(|name| view! {
            <div id="builder-search-target" class="builder-sideboard-row" role="status">
                <strong>{tr.fmt("builder.sideboardSearchTarget", &[("owner", &name)])}</strong>
                <button type="button" class="btn secondary sm" on:click=move |_| select_target(None)>{tr.t("builder.sideboardReturnMain")}</button>
            </div>
        }).into_any()
    }
}

pub(super) fn pick(owner: i64, card: DraftCard) {
    if with_mem(|m| m.sideboard_add_issue(owner, &card)) == Some(SideboardIssue::MoveMain) {
        let op = with_mem(|m| m.operation());
        let epoch = MOUNT_GEN.get();
        spawn_local(async move {
            let i18n = i18n_now();
            if confirm(ConfirmSpec {
                title: i18n.text("builder.sideboardMoveTitle"),
                body: i18n.format("builder.sideboardMoveBody", &[("card", &card.name)]),
                confirm_label: i18n.text("builder.sideboardMoveConfirm"),
                danger: true,
            })
            .await
                && operation_current(op, epoch)
            {
                with_mem_mut(|m| m.add_sideboard_card(owner, &card, true, &i18n));
                bump(&[Tick::Draft, Tick::Code, Tick::Msg]);
            }
        });
    } else {
        with_mem_mut(|m| m.add_sideboard_card(owner, &card, false, &i18n_now()));
        bump(&[Tick::Draft, Tick::Code, Tick::Msg]);
    }
}

fn cards_editor(tr: Tr, owner: i64, rows: &[DeckSideboardCard], kind: SideboardKind) -> AnyView {
    let (issue, read_only, cap, editing) = with_mem(|m| {
        (
            m.sideboard_issue(owner),
            m.read_only,
            m.draft
                .iter()
                .find(|c| c.dbf_id == owner)
                .and_then(|c| c.construction.as_ref())
                .and_then(|c| c.sideboard.as_ref())
                .map_or(0, |s| s.max_sideboard_cards),
            m.editing_sideboard == Some(owner),
        )
    });
    let count: i64 = rows.iter().map(|r| r.count).sum();
    let description = match kind {
        SideboardKind::Etc => "builder.sideboardEtc",
        SideboardKind::King => "builder.sideboardKing",
        _ => "builder.sideboardBeatrix",
    };
    let state = issue.map_or_else(
        || tr.get("builder.sideboardReady"),
        |i| tr.get(i.i18n_key()),
    );
    let entries = rows.iter().map(|row| {
        let dbf = row.card;
        let card = with_mem(|m| m.sideboard_details.iter().find(|c| c.dbf_id == dbf).cloned());
        let id = card.as_ref().map_or_else(String::new, |c| c.card_id.clone());
        let name = card.as_ref().map_or_else(|| format!("#{dbf}"), |c| c.name.clone());
        let cost = card.as_ref().map(|c| view! { <span class="pill">{c.cost.to_string()}</span> });
        view! {
            <div class="builder-sideboard-row" data-card-id=id data-sideboard-card=dbf>
                {cost}<span class="builder-sideboard-card-name">{format!("{name} ×{}", row.count)}</span>
                <button type="button" class="btn ghost sm" disabled=read_only
                    data-focus-key=format!("builder:side-minus:{owner}:{dbf}")
                    on:click=move |_| {
                        if with_mem_mut(|m| m.remove_sideboard_one(owner, dbf)) { bump(&[Tick::Draft, Tick::Code, Tick::Msg]); }
                    }>{tr.t("builder.sideboardRemoveCard")}</button>
            </div>
        }.into_any()
    }).collect_view();
    view! {
        <p class="hint">{tr.t(description)}</p>
        <div class="builder-sideboard-row"><strong>{format!("{count} / {cap}")}</strong>
            <span class="builder-sideboard-state" class:complete=issue.is_none() role="status">{state}</span>
            <button type="button" class="btn secondary sm" disabled=read_only aria-pressed=editing.to_string()
                data-sideboard-edit=owner on:click=move |_| select_target(Some(owner))>{tr.t("builder.sideboardEdit")}</button>
        </div>
        <div class="builder-sideboard-cards">{entries}</div>
    }.into_any()
}

fn source_key(ctx: AppCtx) -> String {
    ctx.state.with_untracked(|state| {
        state.as_ref().map_or_else(String::new, |s| {
            format!("{}|{}|{}", s.lang, s.cards_db.locale, s.cards_db.revision)
        })
    })
}

fn load_modules(ctx: AppCtx, retry: bool) {
    let Some(seq) = with_mem_mut(|m| m.begin_modules(source_key(ctx), retry)) else {
        return;
    };
    bump(&[Tick::Draft]);
    spawn_local(async move {
        let detail = card_details::fetch_details(
            (None, 0),
            hm_contract::deck_rules::ZILLIAX_CARD_ID.into(),
            0,
            None,
            false,
        )
        .await
        .and_then(|d| std::rc::Rc::try_unwrap(d).ok());
        if with_mem_mut(|m| m.complete_modules(seq, detail)) {
            bump(&[Tick::Draft]);
        }
    });
}

fn load_facts(ctx: AppCtx, retry: bool) {
    let source = source_key(ctx);
    let Some((seq, ids)) = with_mem_mut(|m| m.begin_facts(source.clone(), retry)) else {
        return;
    };
    bump(&[Tick::Draft]);
    spawn_local(async move {
        let res = crate::bridge::call("search-cards", serde_json::json!({"query":{"dbfIds":ids}}))
            .await
            .and_then(|v| {
                crate::bridge::decode_reply_with("search-cards", &v, crate::tree_de::search_cards)
            });
        let reply = match res {
            Ok(reply) => Some(reply),
            Err(err) => {
                crate::bridge::report_error("search-cards", &err);
                None
            }
        };
        if source == source_key(ctx) && with_mem_mut(|m| m.complete_facts(seq, reply)) {
            bump(&[Tick::Draft]);
        }
    });
}

pub(super) fn watch(ctx: AppCtx, ticks: Ticks) {
    let source = Memo::new(move |_| {
        ctx.state.track();
        source_key(ctx)
    });
    Effect::new(move |_| {
        // 读一次只为订阅来源键：Memo 是惰性的，只 track 不读就不会算值，也就连不上它自己的上游
        let _source = source.get();
        ticks.draft.track();
        load_modules(ctx, false);
        load_facts(ctx, false);
    });
}

fn focus_module(dbf: i64) {
    request_animation_frame(move || {
        if let Some(el) =
            super::document().and_then(|d| d.get_element_by_id(&format!("builder-module-{dbf}")))
        {
            focus_quietly(&el);
        }
    });
}

fn module_choice(tr: Tr, module: &ZilliaxModule, index: usize) -> AnyView {
    let dbf = module.dbf_id;
    let (card, selected, disabled, count) = with_mem(|m| {
        let row = m
            .sideboards
            .iter()
            .find(|s| s.owner == ZILLIAX_DBF && s.card == dbf);
        let selected = row.is_some();
        let functional_full = !module.cosmetic
            && !selected
            && m.sideboards
                .iter()
                .filter(|s| {
                    s.owner == ZILLIAX_DBF && zilliax_module(s.card).is_some_and(|m| !m.cosmetic)
                })
                .count()
                >= 2;
        (
            m.module_card(dbf).cloned(),
            selected,
            m.read_only
                || (!selected
                    && (m.modules.loading || m.module_card(dbf).is_none() || functional_full)),
            row.map_or(0, |s| s.count),
        )
    });
    let name = if module.cosmetic {
        tr.fmt(
            "builder.sideboardAppearance",
            &[("n", &(index + 1).to_string())],
        )
    } else {
        card.as_ref()
            .map_or_else(|| module.card_id.into(), |c| c.name.clone())
    };
    // 身材没到齐就不写这一行（不拿「?」占位）
    let stats = card.as_ref().filter(|_| !module.cosmetic).and_then(|c| {
        let (attack, health) = (c.attack?, c.health?);
        Some(tr.fmt(
            "builder.sideboardStats",
            &[
                ("cost", &c.cost.to_string()),
                ("attack", &attack.to_string()),
                ("health", &health.to_string()),
            ],
        ))
    });
    let art = module.cosmetic.then(|| {
        let src = card_art_tile_urls(module.card_id)
            .into_iter()
            .next()
            .unwrap_or_default();
        view! { <img class="builder-module-art" src=src alt="" loading="lazy" /> }
    });
    let mark = if selected {
        format!("✓ ×{count}")
    } else {
        String::new()
    };
    view! {
        <button type="button" class="builder-module" class:selected=selected
            id=format!("builder-module-{dbf}") data-focus-key=format!("builder:module:{dbf}")
            data-card-id=module.card_id aria-pressed=selected.to_string() disabled=disabled
            on:click=move |_| {
                if with_mem_mut(|m| m.toggle_module(dbf)) {
                    bump(&[Tick::Draft, Tick::Code, Tick::Msg]);
                    focus_module(dbf);
                }
            }>
            {art}
            <span class="builder-module-name">{name}</span>
            {stats.map(|text| view! { <span class="hint">{text}</span> })}
            <span class="builder-module-check" aria-hidden="true">{mark}</span>
        </button>
    }
    .into_any()
}

fn zilliax_editor(tr: Tr, ctx: AppCtx) -> AnyView {
    let (complete, loading, failed, stats, unexpected, read_only) = with_mem(|m| {
        (
            zilliax_complete(&m.sideboards),
            m.modules.loading,
            m.modules.failed,
            m.module_stats(),
            m.sideboards
                .iter()
                .filter(|s| s.owner == ZILLIAX_DBF && zilliax_module(s.card).is_none())
                .cloned()
                .collect::<Vec<_>>(),
            m.read_only,
        )
    });
    let state = tr.get(if complete {
        "builder.sideboardComplete"
    } else {
        "builder.sideboardIncomplete"
    });
    let preview = stats.map(|(cost, attack, health)| {
        tr.fmt(
            "builder.sideboardStats",
            &[
                ("cost", &cost.to_string()),
                ("attack", &attack.to_string()),
                ("health", &health.to_string()),
            ],
        )
    });
    let functional = ZILLIAX_MODULES
        .iter()
        .filter(|m| !m.cosmetic)
        .enumerate()
        .map(|(i, m)| module_choice(tr, m, i))
        .collect_view();
    let cosmetic = ZILLIAX_MODULES
        .iter()
        .filter(|m| m.cosmetic)
        .enumerate()
        .map(|(i, m)| module_choice(tr, m, i))
        .collect_view();
    let extra = unexpected
        .into_iter()
        .map(|row| {
            let id = row.card;
            view! {
            <div class="builder-sideboard-row">
                <span>{format!("#{id} ×{}", row.count)}</span>
                <button type="button" class="btn ghost sm" disabled=read_only on:click=move |_| {
                    if with_mem_mut(|m| m.remove_sideboard(ZILLIAX_DBF, Some(id))) {
                        bump(&[Tick::Draft, Tick::Code, Tick::Msg]);
                    }
                }>{tr.t("builder.sideboardRemoveEntry")}</button>
            </div>
        }.into_any()
        })
        .collect_view();
    view! {
        <div class="builder-zilliax" aria-busy=loading>
            <p class="builder-sideboard-state" class:complete=complete role="status">{state}</p>
            {preview.map(|text| view! { <p class="builder-sideboard-preview">{text}</p> })}
            {loading.then(|| view! { <p class="hint">{tr.t("builder.sideboardLoading")}</p> })}
            {failed.then(|| view! {
                <div class="builder-sideboard-row" role="status">
                    <span class="hint">{tr.t("builder.sideboardLoadFailed")}</span>
                    <button type="button" class="btn secondary sm" on:click=move |_| load_modules(ctx, true)>
                        {tr.t("builder.sideboardRetry")}
                    </button>
                </div>
            })}
            {extra}
            <fieldset class="builder-module-group">
                <legend>{tr.t("builder.sideboardFunctional")}</legend>
                <div class="builder-module-grid">{functional}</div>
            </fieldset>
            <fieldset class="builder-module-group">
                <legend>{tr.t("builder.sideboardCosmetic")}</legend>
                <div class="builder-module-grid cosmetics">{cosmetic}</div>
            </fieldset>
        </div>
    }.into_any()
}

async fn clear_group(owner: i64, name: String) {
    let op = with_mem(|m| m.operation());
    let epoch = MOUNT_GEN.get();
    let i18n = i18n_now();
    if confirm(ConfirmSpec {
        title: i18n.text("builder.sideboardClearTitle"),
        body: i18n.format("builder.sideboardClearBody", &[("owner", &name)]),
        confirm_label: i18n.text("builder.sideboardClear"),
        danger: true,
    })
    .await
        && operation_current(op, epoch)
        && with_mem_mut(|m| m.remove_sideboard(owner, None))
    {
        bump(&[Tick::Draft, Tick::Code, Tick::Msg]);
    }
}

fn group(tr: Tr, ctx: AppCtx, owner: i64, name: String, rows: Vec<DeckSideboardCard>) -> AnyView {
    let (present, read_only, kind) = with_mem(|m| {
        (
            m.draft.iter().any(|c| c.dbf_id == owner && c.count > 0),
            m.read_only,
            m.draft
                .iter()
                .find(|c| c.dbf_id == owner)
                .and_then(sideboard_kind),
        )
    });
    let heading = tr.fmt("builder.sideboardOwner", &[("owner", &name)]);
    let editor = if owner == ZILLIAX_DBF && present {
        zilliax_editor(tr, ctx)
    } else if let Some(kind) = kind {
        cards_editor(tr, owner, &rows, kind)
    } else {
        let entries = rows
            .iter()
            .map(|s| {
                view! {
                    <li>{format!("#{} ×{}", s.card, s.count)}</li>
                }
                .into_any()
            })
            .collect_view();
        view! {
            <p class="hint">{tr.t(if matches!(owner, ETC_DBF | KING_DBF | BEATRIX_DBF) { "builder.sideboardUnknown" } else { "builder.sideboardReadOnly" })}</p>
            <ul class="builder-sideboard-entries">{entries}</ul>
        }
        .into_any()
    };
    let has_rows = !rows.is_empty();
    view! {
        <section class="builder-sideboard-group" data-sideboard-owner=owner>
            <div class="builder-sideboard-heading">
                <h3>{heading}</h3>
                {has_rows.then(|| view! {
                    <button type="button" class="btn ghost sm" disabled=read_only
                        data-focus-key=format!("builder:clear-sideboard:{owner}")
                        on:click=move |_| spawn_local(clear_group(owner, name.clone()))>
                        {tr.t("builder.sideboardClear")}
                    </button>
                })}
            </div>
            {(!present).then(|| view! { <p class="hint">{tr.t("builder.sideboardMissingOwner")}</p> })}
            {editor}
        </section>
    }.into_any()
}

pub(super) fn section(tr: Tr, ctx: AppCtx, ticks: Ticks) -> impl IntoView {
    let refresh = move || {
        ticks.draft.track();
        let (loading, failed) = with_mem(|m| (m.facts_loading, m.facts_failed));
        (loading || failed).then(|| view! {
            <div class="builder-sideboard-row" role="status">
                <span class="hint">{tr.t(if loading { "builder.factsLoading" } else { "builder.factsFailed" })}</span>
                {failed.then(|| view! { <button type="button" class="btn secondary sm" on:click=move |_| load_facts(ctx, true)>{tr.t("builder.sideboardRetry")}</button> })}
            </div>
        }).into_any()
    };
    let groups = move || {
        ticks.draft.track();
        ticks.form.track();
        tr.tracked();
        let groups = with_mem(|m| {
            let mut owners: Vec<i64> = m
                .draft
                .iter()
                .filter(|c| matches!(c.dbf_id, ZILLIAX_DBF | ETC_DBF | KING_DBF | BEATRIX_DBF))
                .map(|c| c.dbf_id)
                .collect();
            for row in &m.sideboards {
                if !owners.contains(&row.owner) {
                    owners.push(row.owner);
                }
            }
            owners
                .into_iter()
                .map(|owner| {
                    let name = m
                        .draft
                        .iter()
                        .find(|c| c.dbf_id == owner)
                        .map_or_else(|| format!("#{owner}"), |c| c.name.clone());
                    let rows = m
                        .sideboards
                        .iter()
                        .filter(|s| s.owner == owner)
                        .cloned()
                        .collect();
                    (owner, name, rows)
                })
                .collect::<Vec<_>>()
        });
        groups
            .into_iter()
            .map(|(owner, name, rows)| group(tr, ctx, owner, name, rows))
            .collect_view()
    };
    view! { <div id="builder-sideboards">{refresh}{groups}</div> }
}
