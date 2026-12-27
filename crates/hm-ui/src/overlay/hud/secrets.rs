//! 奥秘助手区块：位于专家模式对手面板，
//! 或对手面板关着时退到卡组面板（`OverlayPanelsVM.secretsInDeck`，由卡组面板在外面判，见 [`SecretsSection`]）。
//!
//! 行构建与交互单源：已确认行 / 候选行的数据（[`known_row`] / [`candidate_row`]）、点击 / 回车排除与恢复
//! （[`SecretToggle`]）在这里，贴屏浮窗（`secret_cands.rs`）共用同一套，只多一个右键大图。
//!
//! 只读宿主：标题「奥秘 ×N（竞技场池 / 预览示例）」、「可能 x/y」、用不用演示数据都在 `OppPanelVM.secrets`；候选已按
//! 「仍可能在前、已排除沉底」排好（`hm_core::game_view::sort_secret_candidates`），不在这里再排。

use std::time::Duration;

use hm_contract::opp_panel::{SecretCandMetaVM, DEMO_SECRETS};
use hm_contract::overlay::OverlayFoldKey;
use hm_contract::types::{CardLiteVM, SecretCardVM, SecretVM};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;
use wasm_bindgen::JsCast;

use super::{
    hud_row, non_empty, row_class, rows_shape, swap_block, HudRowData, RowMarks, TrigChip,
};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, FoldHead, PanelName};
use crate::overlay::drag::PENDING_ECHO_TIMEOUT_MS;
use crate::overlay::host::toggle_secret;
use crate::pages::t_or;
use crate::ui_text;

/// 折叠键（`overlayFold.secrets`）。
const FOLD_KEY: &str = OverlayFoldKey::Secrets.as_str();

/// 候选行右侧的排除/恢复切换按钮选择器（与行体点击钉住 `#hm-pool-tooltip` 解耦，兄弟节点排布）。
const EXCL_BTN_SEL: &str = "button[data-secret-toggle=\"1\"]";

/// 乐观切换的回滚时限：点击即本地翻转排除态，宿主回推（排除态真变了）后以宿主为准；`toggle-secret` 是不等回包的命令
/// （host::toggle_secret）；失败时无回推，到期撤掉本地翻转，恢复宿主口径。
/// 取悬浮层待回显超时（[`PENDING_ECHO_TIMEOUT_MS`]）。
const SECRET_ECHO_TIMEOUT: Duration = Duration::from_millis(PENDING_ECHO_TIMEOUT_MS as u64);

/* ───────────────────────── 行源 ───────────────────────── */

/// 一处奥秘列表的行源：已确认的（我方奥秘被偷等，排最前、不参与猜测）+ 候选（宿主已排好序）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct SecretSource {
    pub(super) known: Vec<CardLiteVM>,
    pub(super) candidates: Vec<SecretCardVM>,
    pub(super) active_slots: i64,
    pub(super) meta: Vec<SecretCandMetaVM>,
}

impl SecretSource {
    pub(super) fn live(
        vm: &SecretVM,
        active_slots: Option<i64>,
        meta: Vec<SecretCandMetaVM>,
    ) -> Self {
        Self {
            known: vm.known.clone().unwrap_or_default(),
            candidates: vm.candidates.clone(),
            active_slots: active_slots.unwrap_or(vm.count),
            meta,
        }
    }

    /// 预览演示候选取自宿主 DEMO_SECRETS，名字经字典渲染。
    fn demo(tr: Tr, meta: Vec<SecretCandMetaVM>) -> Self {
        Self {
            known: Vec::new(),
            candidates: DEMO_SECRETS
                .iter()
                .map(|d| SecretCardVM {
                    card_id: d.card_id.to_owned(),
                    name: tr.get(d.name_key),
                    cost: d.cost,
                    possible: d.possible,
                    ..SecretCardVM::default()
                })
                .collect(),
            active_slots: 1,
            meta,
        }
    }

    fn meta_of(&self, card_id: &str) -> Option<&SecretCandMetaVM> {
        self.meta.iter().find(|m| m.card_id == card_id)
    }

    /// 全部行（已确认在前）；多奥秘在场时仍可能的候选按所属最窄候选池升序前置，随后是已排除行。
    pub(super) fn rows(&self, tr: Tr, toggle: SecretToggle) -> Vec<HudRowData> {
        let known = self.known.iter().map(|k| {
            let klass = self.meta_of(&k.card_id).and_then(|m| m.card_class.clone());
            known_row_with_class(tr, k, klass)
        });
        let multi = self.active_slots >= 2;
        let mut indexed: Vec<(usize, &SecretCardVM, bool, i64, Option<&SecretCandMetaVM>)> = self
            .candidates
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let excluded = toggle.excluded(c);
                let meta = self.meta_of(&c.card_id);
                let narrow = meta.map_or(999, |m| m.narrowest_pool);
                (idx, c, excluded, narrow, meta)
            })
            .collect();
        if multi {
            crate::pages::sort_by(&mut indexed, |a, b| {
                a.2.cmp(&b.2)
                    .then_with(|| if a.2 { a.0.cmp(&b.0) } else { a.3.cmp(&b.3) })
                    .then_with(|| a.0.cmp(&b.0))
            });
        }
        let candidates = indexed.into_iter().map(|(_, c, excluded, _, meta)| {
            let mut row = candidate_row(tr, c, excluded);
            if let Some(m) = meta {
                row.klass = m.card_class.clone();
                let locked = !excluded && m.narrowest_pool == 1;
                if locked {
                    row.class.push_str(" secret-locked");
                    row.marks = RowMarks::Added("i-ok-f");
                    let locked_tip = tr.get("overlay.secretLocked");
                    row.tip = Some(match row.tip {
                        Some(existing) => format!("{locked_tip} · {existing}"),
                        None => locked_tip,
                    });
                }
                if multi && !excluded && m.slot_hits >= 2 {
                    row.right = format!("×{}", m.slot_hits);
                }
            }
            row
        });
        known.chain(candidates).collect()
    }

    /// 宿主口径下这张候选是否已排除（乐观翻转的基准）。
    fn vm_excluded(&self, card_id: &str) -> Option<bool> {
        self.candidates
            .iter()
            .find(|c| c.card_id == card_id)
            .map(|c| !c.possible)
    }
}

/* ───────────────────────── 行数据 ───────────────────────── */

/// 身份已确认的奥秘：左缘 ok 线（CSS）+ marks 槽 `i-ok-f`；只读，不能被点掉。
#[cfg(test)]
pub(super) fn known_row(tr: Tr, k: &CardLiteVM) -> HudRowData {
    known_row_with_class(tr, k, None)
}

fn known_row_with_class(tr: Tr, k: &CardLiteVM, klass: Option<String>) -> HudRowData {
    HudRowData {
        cost: k.cost,
        name: k.name.clone(),
        card_id: k.card_id.clone(),
        klass,
        class: row_class(false, &["secret-row", "secret-known"]),
        tip: non_empty(tr.get("overlay.secretConfirmed")),
        marks: RowMarks::Added("i-ok-f"),
        ..HudRowData::default()
    }
}

/// 候选行：已排除走 `.excluded`（压暗 + 灰度 + 删除线），手动排除另挂 `.manual`、
/// 仅手动挂 `.manual-only`；触发 chip 插在 `.cnt` 之前；可键盘触达。`excluded` 是显示态（宿主口径叠乐观翻转），
/// 行说明读取宿主数据；本地乐观切换只改 class，不改说明。
pub(super) fn candidate_row(tr: Tr, c: &SecretCardVM, excluded: bool) -> HudRowData {
    let mut extra = vec!["secret-row"];
    if c.manual == Some(true) {
        extra.push("manual");
    }
    if c.manual_only == Some(true) {
        extra.push("manual-only");
    }
    let excl_lbl = tr.get(if excluded {
        "overlay.secretRestore"
    } else {
        "overlay.secretExclude"
    });
    HudRowData {
        cost: c.cost,
        name: c.name.clone(),
        card_id: c.card_id.clone(),
        class: row_class(excluded, &extra),
        tip: non_empty(candidate_tip(tr, c)),
        button: true,
        trigs: trig_chips(tr, c),
        secret_excl_btn: Some((excluded, excl_lbl)),
        ..HudRowData::default()
    }
}

/// 触发动作的显示名（`tOr('secretTrig.<id>', id)`；兼容简写 `ATTACK` → `ATTACK_ANY`）。
fn trigger_names(tr: Tr, c: &SecretCardVM) -> Vec<String> {
    c.triggers
        .iter()
        .flatten()
        .map(|t| {
            let key = if t == "ATTACK" {
                "ATTACK_ANY"
            } else {
                t.as_str()
            };
            t_or(tr, &format!("secretTrig.{key}"), t.clone())
        })
        .collect()
}

/// 触发 chip：仅手动只出一枚 `i-undo`；否则逐个触发名，条件型再补一枚「条件」小签。
fn trig_chips(tr: Tr, c: &SecretCardVM) -> Vec<TrigChip> {
    if c.manual_only == Some(true) {
        return vec![TrigChip::Manual];
    }
    let mut chips: Vec<TrigChip> = trigger_names(tr, c)
        .into_iter()
        .map(TrigChip::Trigger)
        .collect();
    if c.conditional == Some(true) {
        chips.push(TrigChip::Cond(tr.get("overlay.secretTrigCond")));
    }
    chips
}

/// 候选行说明：会被哪些动作检验 / 条件型 / 仅手动、已排除时是谁排的，末尾是操作提示。
fn candidate_tip(tr: Tr, c: &SecretCardVM) -> String {
    let mut bits: Vec<String> = Vec::new();
    if c.manual_only == Some(true) {
        bits.push(tr.get("overlay.secretManualOnly"));
    } else {
        let names = trigger_names(tr, c);
        if !names.is_empty() {
            let list = names.join(" / ");
            bits.push(tr.fmt("overlay.secretTrigHint", &[("list", list.as_str())]));
        }
        if c.conditional == Some(true) {
            bits.push(tr.get("overlay.secretConditional"));
        }
    }
    if !c.possible {
        bits.push(tr.get(if c.manual == Some(true) {
            "overlay.secretManualExcluded"
        } else {
            "overlay.secretAutoExcluded"
        }));
    }
    bits.push(tr.get("overlay.secretHint"));
    bits.join(" · ")
}

/* ───────────────────────── 乐观切换 ───────────────────────── */

/// 本地翻转表的一条：`(cardId, 点击时宿主口径的排除态)`。宿主回推后排除态已不等于点击时的值，这条自动失效。
type PendingFlip = (String, bool);

/// 显示态：这张有未回显的本地翻转就显示翻转后的值，否则宿主口径。
fn shown_excluded(pending: &[PendingFlip], c: &SecretCardVM) -> bool {
    let vm = !c.possible;
    match pending.iter().find(|(id, _)| *id == c.card_id) {
        Some((_, at_click)) if *at_click == vm => !vm,
        _ => vm,
    }
}

/// 点一次：没有翻转就记一条；有还在生效的翻转（回推未到又点了一次）就撤掉它（显示回到宿主口径，与连点两次的
/// 净效果一致）；有已失效的旧条目就按当前宿主口径重记。
fn flip(pending: &mut Vec<PendingFlip>, card_id: &str, vm_excluded: bool) {
    match pending.iter().position(|(id, _)| id == card_id) {
        Some(pos) => {
            let (_, at_click) = pending.remove(pos);
            if at_click != vm_excluded {
                pending.push((card_id.to_owned(), vm_excluded));
            }
        }
        None => pending.push((card_id.to_owned(), vm_excluded)),
    }
}

/// 一处奥秘列表（面板区块 / 贴屏浮窗各一份）的排除 / 恢复：本地乐观翻转 + `toggle-secret` + 到点回滚。
#[derive(Clone, Copy)]
pub(super) struct SecretToggle {
    pending: RwSignal<Vec<PendingFlip>>,
    /// 回滚定时器（同一时刻只有一个；组件卸载时清掉）
    timer: StoredValue<Option<crate::timers::Timer>>,
}

impl SecretToggle {
    /// 在组件体里建（随组件 Owner 释放，卸载时清掉定时器）。
    pub(super) fn new() -> Self {
        let toggle = Self {
            pending: RwSignal::new(Vec::new()),
            timer: StoredValue::new(None),
        };
        on_cleanup(move || toggle.clear_timer());
        toggle
    }

    /// 这张候选的显示态（订阅本地翻转表）。
    pub(super) fn excluded(self, c: &SecretCardVM) -> bool {
        self.pending.with(|p| shown_excluded(p, c))
    }

    /// 点击 / 回车：找不到这张候选（行源刚换掉）就不动。
    fn click(self, card_id: &str, source: Memo<Option<SecretSource>>) {
        let Some(vm_excluded) =
            source.with_untracked(|s| s.as_ref().and_then(|s| s.vm_excluded(card_id)))
        else {
            return;
        };
        self.pending.update(|p| flip(p, card_id, vm_excluded));
        toggle_secret(card_id);
        self.arm_rollback();
    }

    fn arm_rollback(self) {
        self.clear_timer();
        let pending = self.pending;
        let handle = crate::timers::timeout(
            move || {
                // 组件已卸载时信号已释放：try_update 返回 None，不 panic
                pending.try_update(Vec::clear);
            },
            SECRET_ECHO_TIMEOUT,
        );
        // 已卸载时存不进去：计时照样到点，回调里的 try_update 空转
        self.timer.try_set_value(handle);
    }

    fn clear_timer(self) {
        if let Some(Some(handle)) = self.timer.try_get_value() {
            handle.clear();
        }
        // 已卸载时没有要清的句柄
        self.timer.try_set_value(None);
    }
}

/* ───────────────────────── 列表容器事件委托 ───────────────────────── */

fn toggle_btn_card_id(target: Option<web_sys::EventTarget>) -> Option<String> {
    let el = target?.dyn_into::<web_sys::Element>().ok()?;
    let btn = el.closest(EXCL_BTN_SEL).ok().flatten()?;
    btn.get_attribute("data-secret-card-id")
        .filter(|s| !s.is_empty())
}

/// 仅点击候选行右侧 `.secret-excl-btn` 时切换手动排除/恢复并阻止冒泡；点击卡体本身放行到 `#hm-pool-tooltip` 钉住详情。
pub(super) fn on_row_click(
    ev: &web_sys::MouseEvent,
    toggle: SecretToggle,
    source: Memo<Option<SecretSource>>,
) {
    let Some(card_id) = toggle_btn_card_id(ev.target()) else {
        return;
    };
    ev.stop_propagation();
    toggle.click(&card_id, source);
}

/// 候选奥秘整行右键快捷切换手动排除/恢复（已确认的 `.secret-known` 行只读放行）。
pub(super) fn on_row_contextmenu(
    ev: &web_sys::MouseEvent,
    toggle: SecretToggle,
    source: Memo<Option<SecretSource>>,
) {
    let Some(row) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| {
            el.closest(".secret-row:not(.secret-known)[data-card-id]")
                .ok()
                .flatten()
        })
    else {
        return;
    };
    let Some(card_id) = row.get_attribute("data-card-id").filter(|s| !s.is_empty()) else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    crate::tip::hide_tip();
    toggle.click(&card_id, source);
}

/// 仅焦点在 `.secret-excl-btn` 上按回车 / 空格时切换排除；焦点在卡体本身时放行到全局键盘钉住。
pub(super) fn on_row_key(
    ev: &web_sys::KeyboardEvent,
    toggle: SecretToggle,
    source: Memo<Option<SecretSource>>,
) {
    let key = ev.key();
    if key != "Enter" && key != " " {
        return;
    }
    let Some(card_id) = toggle_btn_card_id(ev.target()) else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    if ev.repeat() {
        return;
    }
    toggle.click(&card_id, source);
}

/* ───────────────────────── 面板区块 ───────────────────────── */

#[derive(Clone, Debug, PartialEq)]
struct SecretsModel {
    title: String,
    possible: Option<String>,
    filter_hint: Option<String>,
    hint: String,
    collapsed: bool,
    rows: Vec<HudRowData>,
}

fn secrets_view(
    m: SecretsModel,
    toggle: SecretToggle,
    source: Memo<Option<SecretSource>>,
) -> AnyView {
    // 折叠态只进结构键（翻转时整块换新、焦点由 swap_block 找回），箭头与 aria-expanded 由 FoldHead 自己按折叠表画
    let SecretsModel {
        title,
        possible,
        filter_hint,
        hint,
        collapsed: _,
        rows,
    } = m;
    let rows = rows
        .into_iter()
        .map(|r| hud_row(r).into_any())
        .collect_view();
    let pill = possible.map(|p| view! { <span class="sep-count pill">{p}</span> });
    let focus_banner =
        filter_hint.map(|text| view! { <div class="secret-filter-hint">{text}</div> });
    view! {
        <div
            class="secret-block"
            data-card-side="opp"
            on:click=move |ev| on_row_click(&ev, toggle, source)
            on:contextmenu=move |ev| on_row_contextmenu(&ev, toggle, source)
            on:keydown=move |ev| on_row_key(&ev, toggle, source)
        >
            <FoldHead
                key=FOLD_KEY.to_owned()
                class="sep secret-head"
                attr:data-tip=hint.clone()
                attr:title=hint
            >
                <span class="sep-label">{title}</span>
                {pill}
            </FoldHead>
            {focus_banner}
            {rows}
        </div>
    }
    .into_any()
}

/// 奥秘助手区块（`.secret-block`）。门：`OppPanelVM.sections.secrets`（专家模式且开了 showSecrets）且宿主给了
/// `OppPanelVM.secrets`；门关着不留节点。**卡组面板里嵌它时由卡组面板再判 `OverlayPanelsVM.secretsInDeck`**
/// （对手面板关着才退到卡组面板；本组件不知道自己在哪块面板里）。
/// 区块根 order 由调用方通过属性展开传入。
#[component]
pub(crate) fn SecretsSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let toggle = SecretToggle::new();
    let head = crate::state::memo(move |_| {
        ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .filter(|p| p.sections.secrets)
                .and_then(|p| p.secrets.clone())
        })
    });
    let source = crate::state::memo(move |_| -> Option<SecretSource> {
        let (demo, active_slots, meta) = head.with(|h| {
            let h = h.as_ref()?;
            Some((h.demo, h.active_slots, h.cand_meta.clone()))
        })?;
        if demo {
            Some(SecretSource::demo(tr, meta))
        } else {
            ctx.frame.secrets.with(|s| {
                s.as_ref()
                    .map(|vm| SecretSource::live(vm, active_slots, meta))
            })
        }
    });
    let model = crate::state::memo(move |_| -> Option<SecretsModel> {
        let (title, possible, filter_hint) = head.with(|h| {
            h.as_ref()
                .map(|h| (h.title.clone(), h.possible.clone(), h.filter_hint.clone()))
        })?;
        let lang = ctx.frame.lang.get();
        let collapsed = ctx.ui.collapsed(FOLD_KEY);
        let rows = if collapsed {
            Vec::new()
        } else {
            source.with(|s| s.as_ref().map(|s| s.rows(tr, toggle)).unwrap_or_default())
        };
        Some(SecretsModel {
            title: ui_text::render(tr, &title, &lang),
            possible: possible.map(|p| ui_text::render(tr, &p, &lang)),
            filter_hint: (!collapsed)
                .then(|| filter_hint.map(|f| ui_text::render(tr, &f, &lang)))
                .flatten(),
            hint: tr.get("overlay.secretHint"),
            collapsed,
            rows,
        })
    });
    swap_block(
        model,
        |m: &SecretsModel| {
            format!(
                "{}|{}",
                u8::from(m.filter_hint.is_some()),
                rows_shape(m.collapsed, m.rows.iter().map(|r| r.card_id.as_str()))
            )
        },
        move |m| secrets_view(m, toggle, source),
        &[PanelName::Opp, PanelName::Deck],
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_util::zh;
    use super::*;

    fn cand(id: &str, possible: bool) -> SecretCardVM {
        SecretCardVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 3,
            possible,
            ..SecretCardVM::default()
        }
    }

    /// 触发 chip、仅手动、条件型与已确认行的说明逐项验证，面板与浮窗共用构建。
    #[test]
    fn candidate_row_trigger_chips_manual_and_conditional() {
        let tr = zh();
        let spell = SecretCardVM {
            triggers: Some(vec!["SPELL_PLAYED".to_owned()]),
            ..cand("EX1_287", true)
        };
        let row = candidate_row(tr, &spell, false);
        assert_eq!(row.class, "row secret-row");
        assert!(row.button, "候选行要可键盘触达");
        assert_eq!(
            row.trigs,
            vec![TrigChip::Trigger(tr.get("secretTrig.SPELL_PLAYED"))]
        );
        let hint = tr.fmt(
            "overlay.secretTrigHint",
            &[("list", tr.get("secretTrig.SPELL_PLAYED").as_str())],
        );
        assert_eq!(
            row.tip.as_deref(),
            Some(format!("{hint} · {}", tr.get("overlay.secretHint")).as_str())
        );

        let cond = SecretCardVM {
            triggers: Some(vec!["MINION_PLAYED".to_owned(), "NOT_IN_DICT".to_owned()]),
            conditional: Some(true),
            ..cand("EX1_294", true)
        };
        let row = candidate_row(tr, &cond, false);
        assert_eq!(
            row.trigs,
            vec![
                TrigChip::Trigger(tr.get("secretTrig.MINION_PLAYED")),
                // 字典没有的触发名原样回显（tOr）
                TrigChip::Trigger("NOT_IN_DICT".to_owned()),
                TrigChip::Cond(tr.get("overlay.secretTrigCond")),
            ]
        );
        assert!(row
            .tip
            .as_deref()
            .is_some_and(|t| t.contains(&tr.get("overlay.secretConditional"))));

        let manual = SecretCardVM {
            manual: Some(true),
            manual_only: Some(true),
            triggers: Some(vec!["SPELL_PLAYED".to_owned()]),
            ..cand("EX1_289", false)
        };
        let row = candidate_row(tr, &manual, true);
        assert_eq!(row.class, "row excluded secret-row manual manual-only");
        assert_eq!(
            row.trigs,
            vec![TrigChip::Manual],
            "仅手动只出 i-undo，不列触发名"
        );
        assert_eq!(
            row.tip.as_deref(),
            Some(
                [
                    tr.get("overlay.secretManualOnly"),
                    tr.get("overlay.secretManualExcluded"),
                    tr.get("overlay.secretHint"),
                ]
                .join(" · ")
                .as_str()
            )
        );
        // 自动排除的说明不同（谁排的必须能看出来）
        let auto = candidate_row(tr, &cand("X", false), true);
        assert!(auto
            .tip
            .as_deref()
            .is_some_and(|t| t.contains(&tr.get("overlay.secretAutoExcluded"))));
        assert!(
            auto.trigs.is_empty(),
            "没有触发也不是条件型：不造 .secret-trigs"
        );
    }

    #[test]
    fn known_row_is_read_only_with_ok_mark() {
        let tr = zh();
        let k = CardLiteVM {
            card_id: "K1".to_owned(),
            name: "寒冰陷阱".to_owned(),
            cost: 2,
            ..CardLiteVM::default()
        };
        let row = known_row(tr, &k);
        assert_eq!(row.class, "row secret-row secret-known");
        assert_eq!(row.marks, RowMarks::Added("i-ok-f"));
        assert!(!row.button, "已确认行不能被点掉");
        assert!(row.trigs.is_empty());
        assert_eq!(row.tip, Some(tr.get("overlay.secretConfirmed")));
        assert_eq!(row.right, "");
    }

    /// overlayBoardDom ②③：点击即本地翻转；回推前再点一次撤回；回推到了以后条目失效、显示跟宿主走。
    #[test]
    fn optimistic_flip_until_host_echo() {
        let c2 = cand("C2", true);
        let mut pending = Vec::new();
        assert!(!shown_excluded(&pending, &c2));
        flip(&mut pending, "C2", false);
        assert!(shown_excluded(&pending, &c2), "点击后立刻压暗（乐观更新）");
        // 宿主回推：C2 已排除；本地条目失效，显示 = 宿主口径
        let echoed = cand("C2", false);
        assert!(shown_excluded(&pending, &echoed));
        // 再点一次（恢复）：失效条目按当前宿主口径重记
        flip(&mut pending, "C2", true);
        assert!(!shown_excluded(&pending, &echoed));
        // 回推未到又点：撤掉生效中的翻转
        flip(&mut pending, "C2", true);
        assert!(pending.is_empty());
        assert!(shown_excluded(&pending, &echoed));
        // 只翻被点的那张
        flip(&mut pending, "C1", true);
        assert!(!shown_excluded(&pending, &c2));
    }

    #[test]
    fn demo_source_follows_host_demo_table() {
        let tr = zh();
        let demo = SecretSource::demo(tr, Vec::new());
        assert!(demo.known.is_empty());
        let ids: Vec<&str> = demo.candidates.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, ["CORE_EX1_294", "CORE_EX1_289", "CORE_LOOT_101"]);
        assert_eq!(demo.candidates[0].name, tr.get("overlay.secretsDemoMirror"));
        assert_eq!(demo.vm_excluded("CORE_LOOT_101"), Some(true));
        assert_eq!(demo.vm_excluded("nope"), None);
    }

    /// 已确认在前、候选照宿主顺序（宿主已把已排除的沉底，这里不再排）。
    #[test]
    fn live_rows_known_first_then_host_order() {
        let tr = zh();
        let vm = SecretVM {
            count: 1,
            known: Some(vec![CardLiteVM {
                card_id: "K1".to_owned(),
                ..CardLiteVM::default()
            }]),
            candidates: vec![cand("C2", true), cand("C1", false)],
            ..SecretVM::default()
        };
        let src = SecretSource::live(&vm, None, Vec::new());
        let rows: Vec<HudRowData> = src
            .known
            .iter()
            .map(|k| known_row(tr, k))
            .chain(
                src.candidates
                    .iter()
                    .map(|c| candidate_row(tr, c, !c.possible)),
            )
            .collect();
        let ids: Vec<&str> = rows.iter().map(|r| r.card_id.as_str()).collect();
        assert_eq!(ids, ["K1", "C2", "C1"]);
        assert!(rows[2].class.contains("excluded"));
    }

    #[test]
    fn locked_one_of_one_candidate_gets_green_check_and_multi_hits_only_at_two_plus() {
        let owner = Owner::new();
        owner.with(|| {
            let tr = zh();
            let toggle = SecretToggle::new();
            let vm = SecretVM {
                count: 2,
                candidates: vec![
                    cand("LOCKED", true),
                    cand("SHARED", true),
                    cand("SINGLE", true),
                ],
                ..SecretVM::default()
            };
            let meta = vec![
                SecretCandMetaVM {
                    card_id: "LOCKED".to_owned(),
                    card_class: Some("MAGE".to_owned()),
                    slot_hits: 1,
                    narrowest_pool: 1,
                },
                SecretCandMetaVM {
                    card_id: "SHARED".to_owned(),
                    card_class: Some("MAGE".to_owned()),
                    slot_hits: 2,
                    narrowest_pool: 2,
                },
                SecretCandMetaVM {
                    card_id: "SINGLE".to_owned(),
                    card_class: Some("MAGE".to_owned()),
                    slot_hits: 1,
                    narrowest_pool: 2,
                },
            ];
            let src = SecretSource::live(&vm, Some(2), meta);
            let rows = src.rows(tr, toggle);
            assert!(rows[0].class.contains("secret-locked"));
            assert_eq!(rows[0].marks, RowMarks::Added("i-ok-f"));
            assert_eq!(rows[0].right, "", "锁定 1/1 不显示多余 ×1");
            assert_eq!(rows[1].right, "×2", "跨 2 槽共享的候选显示 ×2");
            assert_eq!(rows[2].right, "", "仅命中 1 槽不显示 ×1");
        });
    }

    /// 竞技场奥秘标题使用竞技场池措辞：宿主
    /// opp_panel::secrets_section 追加 overlay.secretsArenaNote；
    /// 这里验证中英字典不把它表述为全卡池。
    #[test]
    fn arena_secret_note_says_arena_pool_in_both_locales() {
        for (lang, banned, must) in [
            ("zh-CN", "全卡池", "竞技场"),
            ("en-US", "full pool", "arena"),
        ] {
            let dict = crate::test_support::locale(lang);
            let note = dict
                .get("overlay.secretsArenaNote")
                .expect("缺 overlay.secretsArenaNote")
                .to_lowercase();
            assert!(!note.contains(banned), "仍写「{banned}」：{note}");
            assert!(note.contains(must), "没说「{must}」：{note}");
        }
    }
}
