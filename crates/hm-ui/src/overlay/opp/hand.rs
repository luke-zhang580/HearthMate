//! 对手手牌分区（TS `opp.ts` `buildOppHandSection` + `syncOppHandCount`）：分区标题（计数「共 N 张」、调度标签）
//! 与逐张行（来源 / 锻造 / 预备 / 礼物 / 增益 / 久持标记、入手回合、具名生成池、候选池）。
//!
//! 来源四分类、身份已知、久持、入手回合都是宿主 tracker 填在 `OppHandCardVM` 上的（`sourceKind` / `known` / `aged` /
//! `turnLabel`），分区计数与调度标签在 `OppPanelVM.handCount` / `.mulligan`；这里只照 TS 把它们写成行。
//!
//! 行不走 `CardRow`：隐藏身份的牌按牌背画（`.gem.r-unknown.back`）、具名池的 `.pool-tag` 要插在 `.cnt` 之前，`CardRow`
//! 两样都没有通道（报告「缺口」一节）。槽位与 `CardRow` / TS `buildCardRow` 相同：
//! `[.shade][.gem][.name > span][.marks][.pool-tag][.cnt]`。
//!
//! 身份未知、也没有候选池或具名池的牌不各占一行，合成压缩行 `.row.unknown.opp-pack`：牌背宝石 + 「×N」+ `.chips` 里
//! 逐张一枚 `.cnt` 胶囊（入手回合、来源图标、久持字色、悬停键值表）；每枚胶囊仍带 `data-opp-hand`，一枚对应一张牌。

use hm_contract::opp_panel::{OppHandSource, OppHandTurnKind};
use hm_contract::types::OppHandCardVM;
use leptos::prelude::*;

use super::super::ctx::use_overlay;
use super::{hand_drawer, index_keys, keyed_rows, order, pool_flag, ui};
use crate::components::card_art_tile_css;
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;

/// 「已预备」标记的图标（TS `OPP_HAND_PREPARED_ICON`：面板行、手牌标记层、图例三处同源）。
const PREPARED_ICON: &str = "i-bolt";

/// 对手手牌分区：空手牌整段不出（不留空标题）。两档（普通 / 专家）都出。
#[component]
pub(super) fn HandSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let len = Memo::new(move |_| {
        ctx.frame
            .opp
            .with(|o| o.as_ref().map_or(0, |o| o.hand.len()))
    });
    let has = Memo::new(move |_| len.get() > 0);
    // 整行与压缩行胶囊各一份行键：按实体编号移动；同名牌或未知牌离手时，不把旧行复用给下一张。
    let keys_for = move |side: bool| {
        Memo::new(move |_| {
            ctx.frame.opp.with(|o| {
                let Some(o) = o else { return Vec::new() };
                let cards: Vec<&OppHandCardVM> =
                    o.hand.iter().filter(|c| packed(c) == side).collect();
                let mut keys = index_keys(cards.len());
                for (key, card) in keys.iter_mut().zip(&cards) {
                    if let Some(id) = card.entity_id {
                        *key = (id.to_string(), 0);
                    }
                }
                keys
            })
        })
    };
    let row_keys = keys_for(false);
    let chip_keys = keys_for(true);
    let pick_from = move |side: bool| {
        move |i: usize| {
            ctx.frame.opp.with(|o| {
                o.as_ref()?
                    .hand
                    .iter()
                    .filter(|c| packed(c) == side)
                    .nth(i)
                    .cloned()
            })
        }
    };
    let pack_len = Memo::new(move |_| chip_keys.with(Vec::len));
    let has_pack = Memo::new(move |_| pack_len.get() > 0);
    // 「共 N 张」：逐张列表漏了牌才有（IR2-F-19）；「调度换 N 张」：真换过才有
    let count = Memo::new(move |_| {
        ctx.frame
            .opp_panel
            .with(|p| p.as_ref()?.hand_count.as_ref().map(|t| ui(tr, t)))
    });
    let mulligan = Memo::new(move |_| {
        ctx.frame
            .opp_panel
            .with(|p| p.as_ref()?.mulligan.as_ref().map(|t| ui(tr, t)))
    });
    let tip = Memo::new(move |_| {
        tip_kv_attrs(&[(tr.get("overlay.oppHand"), tr.get("overlay.oppHandTip"))])
    });
    let tip_kv = move || tip.with(|t| t.as_ref().map(|(kv, _)| kv.clone()));
    let tip_title = move || tip.with(|t| t.as_ref().map(|(_, title)| title.clone()));
    let count_view = move || {
        count
            .get()
            .map(|c| view! { <span class="sep-count">{c}</span> })
    };
    let mulligan_view = move || {
        mulligan
            .get()
            .map(|m| view! { <span class="sample-tag">{m}</span> })
    };
    // 压缩行只随「有没有」整块挂卸；张数变化只改计数，胶囊照行键增删
    let pack_view = move || {
        has_pack.get().then(|| {
            view! {
                <div class="row unknown opp-pack" data-opp-hand-pack="1" style:order={order::HAND}>
                    <div class="shade"></div>
                    <div class="gem r-unknown back"></div>
                    <div class="name">
                        <span>{move || format!("×{}", pack_len.get())}</span>
                    </div>
                    <div class="chips">
                        {keyed_rows(tr, chip_keys, pick_from(true), hand_chip_view)}
                    </div>
                </div>
            }
        })
    };
    move || {
        has.get().then(|| {
            view! {
                <div
                    class="sep"
                    data-opp-hand-head="1"
                    data-tip-kv=tip_kv
                    title=tip_title
                    style:order={order::HAND}
                >
                    <span class="sep-label">{tr.t("overlay.oppHand")}</span>
                    {count_view}
                    {mulligan_view}
                </div>
                {keyed_rows(tr, row_keys, pick_from(false), hand_row_view)}
                {pack_view}
            }
        })
    }
}

/// 收进压缩行的牌：身份未知，也没有候选池或具名池（有池的要整行写池名、悬停展开候选）；幸运币没有入手回合可写，照旧整行。
pub(super) fn packed(c: &OppHandCardVM) -> bool {
    c.known != Some(true)
        && c.opening_coin != Some(true)
        && c.possible_cards.as_ref().is_none_or(Vec::is_empty)
        && c.pool_key.as_deref().is_none_or(str::is_empty)
}

/// 压缩行里一枚胶囊的渲染数据：每张牌仍单独给出入手回合、来源与悬停详情。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct HandChip {
    /// `cnt`，久持再加 `age-old`（只压一档字色）
    pub class: &'static str,
    /// 标记里的第一枚图标；久持已由字色表达，不占图标位
    pub icon: Option<&'static str>,
    /// 入手回合 / 「起手」
    pub text: String,
    /// 费用修正角标，同整行
    pub delta: Option<(String, &'static str)>,
    /// 与整行相同的键值提示
    pub kv: Vec<(String, String)>,
}

pub(super) fn hand_chip(tr: Tr, c: &OppHandCardVM) -> HandChip {
    let row = hand_row(tr, c);
    HandChip {
        delta: row.cost_delta,
        class: if c.aged == Some(true) {
            "cnt age-old"
        } else {
            "cnt"
        },
        icon: row
            .marks
            .iter()
            .map(|(id, _)| *id)
            .find(|id| *id != "i-hourglass"),
        text: row.right,
        kv: row.kv,
    }
}

fn hand_chip_view(tr: Tr, c: &OppHandCardVM) -> AnyView {
    let HandChip {
        class,
        icon,
        text,
        delta,
        kv,
    } = hand_chip(tr, c);
    let (kv_json, kv_title) = tip_kv_attrs(&kv).unzip();
    let icon = icon.map(|id| {
        view! {
            <svg class="ic" aria-hidden="true">
                <use href=format!("#{id}")></use>
            </svg>
        }
    });
    let delta = delta.map(|(text, class)| view! { <b class=class>{text}</b> });
    view! {
        <span
            class=class
            data-opp-hand="1"
            data-entity-id=c.entity_id.map(|id| id.to_string())
            data-tip-kv=kv_json
            title=kv_title
        >
            {icon}
            {text}
            {delta}
        </span>
    }
    .into_any()
}

/// 一张对手手牌行的渲染数据（TS `buildOppHandSection` 循环体）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct HandRow {
    /// 行根 class：`row` + `known`（身份已知：左缘 accent）/ `unknown` + `age-old`（久持）
    pub class: String,
    /// 身份已知时的卡牌 id（卡图背景 + 卡牌大图锚点）
    pub card_id: Option<String>,
    /// `gem` / 隐藏身份 `gem r-unknown back`
    pub gem_class: &'static str,
    /// 宝石数字：费用；没有费用或隐藏身份时为空
    pub gem: String,
    /// 宝石后的费用修正角标（`−n` / `+n`，class `cost-delta down|up`）；未知牌也写
    pub cost_delta: Option<(String, &'static str)>,
    pub name: String,
    /// marks 槽：`(图标 id, 说明)`，按 TS 的先后
    pub marks: Vec<(&'static str, String)>,
    /// 具名生成池的池名（`.pool-tag`）
    pub pool: Option<String>,
    /// `.cnt`：入手回合 / 「起手」
    pub right: String,
    /// 行级键值提示
    pub kv: Vec<(String, String)>,
}

/// 来源 → 键值表「来源」一格的文案键（TS `OPP_HAND_SOURCE_I18N`）。
fn source_key(source: OppHandSource) -> &'static str {
    match source {
        OppHandSource::Start => "overlay.oppHandStart",
        OppHandSource::Drawn => "overlay.oppHandDrawn",
        OppHandSource::Created => "legend.mark.created",
        OppHandSource::Stolen => "legend.mark.stolen",
    }
}

/// 具名生成池 → 池名（TS `poolKeyLabel`：`pool.<KEY>`，表里没有时退回原始键名）。
fn pool_label(tr: Tr, pool_key: &str) -> String {
    let key = format!("pool.{pool_key}");
    let text = tr.get(&key);
    if text == key {
        pool_key.to_owned()
    } else {
        text
    }
}

/// 一张对手手牌 → 行数据。宿主口径（来源 / 已知 / 久持 / 入手回合）直接读 VM 上的语义字段。
pub(super) fn hand_row(tr: Tr, c: &OppHandCardVM) -> HandRow {
    let known = c.known == Some(true);
    let aged = c.aged == Some(true);
    let turn = c.turn_label.clone().unwrap_or_default();
    let right = if c.opening_coin == Some(true) {
        String::new()
    } else {
        match turn.kind {
            OppHandTurnKind::Start => tr.get("overlay.oppHandStart"),
            OppHandTurnKind::Turn => turn_text(tr, turn.round),
        }
    };
    let pool = c
        .pool_key
        .as_deref()
        .filter(|k| !k.is_empty())
        .map(|k| pool_label(tr, k));
    let kv = hand_tip_rows(tr, c, turn.kind, pool.as_deref());

    let mut class = String::from(if known { "row known" } else { "row unknown" });
    if aged {
        class.push_str(" age-old");
    }
    let (card_id, gem_class, gem, name) = if known {
        (
            c.card_id.clone().filter(|id| !id.is_empty()),
            "gem",
            c.cost.map(|n| n.to_string()).unwrap_or_default(),
            c.name.clone().unwrap_or_default(),
        )
    } else {
        // 游戏隐藏身份：按背面朝上的牌画（`.row.unknown` / `.gem.r-unknown.back`），不写「?」与说明
        (None, "gem r-unknown back", String::new(), String::new())
    };
    HandRow {
        class,
        card_id,
        gem_class,
        gem,
        cost_delta: cost_delta_badge(c.cost_delta),
        name,
        marks: hand_marks(tr, c),
        pool,
        right,
        kv,
    }
}

/// 费用修正 → 角标文案与 class：减费「−n」（U+2212）、加费「+n」；0 或没有不画。
fn cost_delta_badge(delta: Option<i64>) -> Option<(String, &'static str)> {
    match delta? {
        0 => None,
        d if d < 0 => Some((format!("\u{2212}{}", d.unsigned_abs()), "cost-delta down")),
        d => Some((format!("+{d}"), "cost-delta up")),
    }
}

/// 「回合 N」（宿主已把 TURN 半回合折成游戏回合）；第 0 回合或没有回合数写「起手」。
fn turn_text(tr: Tr, round: Option<i64>) -> String {
    match round.filter(|n| *n > 0) {
        Some(n) => tr.fmt("overlay.turn", &[("n", n.to_string().as_str())]),
        None => tr.get("overlay.oppHandStart"),
    }
}

/// 「已在手 N 回合」（`turnsInHand` 是游戏回合数）；没有回合数不写。
fn aged_text(tr: Tr, c: &OppHandCardVM) -> Option<String> {
    c.turns_in_hand
        .map(|n| tr.fmt_plural("overlay.oppHandAged", n, &[]))
}

/// marks 槽：来源只给「非常规」两种上图标（起手 / 抽到是默认路径，右端胶囊已经说清楚了），其后锻造 / 预备 / 礼物 /
/// 增益 / 久持，先后同 TS。
fn hand_marks(tr: Tr, c: &OppHandCardVM) -> Vec<(&'static str, String)> {
    let on = |v: Option<bool>| v == Some(true);
    let buffs = c.buffs.as_deref().unwrap_or_default().len();
    let source = c.source_kind;
    let mut marks: Vec<(&'static str, String)> = Vec::new();
    match source {
        OppHandSource::Created if c.opening_coin != Some(true) => {
            marks.push(("i-sparkle", tr.get("legend.mark.created")));
        }
        OppHandSource::Stolen => marks.push(("i-steal", tr.get("legend.mark.stolen"))),
        OppHandSource::Start | OppHandSource::Drawn | OppHandSource::Created => {}
    }
    if let Some(drawer) = hand_drawer(c) {
        marks.push(("i-deck", tr.fmt("overlay.drawnBy", &[("name", drawer)])));
    }
    let flags = [
        (on(c.forged), "i-forge", "legend.mark.forged"),
        (on(c.prepared), PREPARED_ICON, "legend.mark.prepared"),
        (on(c.gift), "i-gift", "legend.mark.gift"),
    ];
    for (_, icon, key) in flags.into_iter().filter(|(set, _, _)| *set) {
        marks.push((icon, tr.get(key)));
    }
    if buffs > 0 {
        let n = buffs.to_string();
        marks.push(("i-buff", tr.fmt("overlay.handBuffs", &[("n", n.as_str())])));
    }
    if on(c.aged) {
        marks.push(("i-hourglass", aged_text(tr, c).unwrap_or_default()));
    }
    marks
}

/// 行级键值提示（TS `setTipKv(row, rows)`）：来源必给，其后入手回合 / 久持 / 具名池 / 预备 / 创建者 / 附魔名 / 机制标记，
/// 有才给。久持写成「在手 · 已在手 N 回合」：键值表的值才是会被读出来的那一格。
fn hand_tip_rows(
    tr: Tr,
    c: &OppHandCardVM,
    turn: OppHandTurnKind,
    pool: Option<&str>,
) -> Vec<(String, String)> {
    let source = c.source_kind;
    let source_key = if c.opening_coin == Some(true) {
        "overlay.oppHandCoinSource"
    } else {
        source_key(source)
    };
    let mut kv = vec![(tr.get("overlay.oppHandSource"), tr.get(source_key))];
    if let Some((d, _)) = cost_delta_badge(c.cost_delta) {
        kv.push((
            tr.get("overlay.oppHandCostDelta"),
            tr.fmt("overlay.oppHandCostDeltaBy", &[("d", d.as_str())]),
        ));
    }
    if turn == OppHandTurnKind::Turn && c.opening_coin != Some(true) {
        let round = c.turn_label.as_ref().and_then(|t| t.round);
        kv.push((tr.get("overlay.oppHandEntered"), turn_text(tr, round)));
    }
    if let Some(held) = aged_text(tr, c).filter(|_| c.aged == Some(true)) {
        kv.push((tr.get("overlay.oppHandHeld"), held));
    }
    if let Some(p) = pool {
        kv.push((tr.get("pop.possiblePool"), p.to_owned()));
    }
    if c.prepared == Some(true) {
        kv.push((
            tr.get("legend.mark.prepared"),
            tr.get("overlay.oppHandPrepared"),
        ));
    }
    if let Some(creator) = c.creator_name.as_deref().filter(|n| !n.is_empty()) {
        kv.push((
            tr.get("legend.mark.created"),
            tr.fmt("overlay.createdBy", &[("name", creator)]),
        ));
    }
    if let Some(drawer) = hand_drawer(c) {
        kv.push((
            tr.get("overlay.oppHandDrawn"),
            tr.fmt("overlay.drawnBy", &[("name", drawer)]),
        ));
    }
    // 附魔：标记只说得出「有几个」，名字得在提示里给全
    let buffs: Vec<&str> = c.buffs.iter().flatten().map(|b| b.name.as_str()).collect();
    if !buffs.is_empty() {
        kv.push((tr.get("legend.mark.buffed"), buffs.join(" · ")));
    }
    let markers = tr.mechanic_labels(c.markers.as_deref().unwrap_or_default());
    let markers = markers.join(" · ");
    if !markers.is_empty() {
        kv.push((tr.get("overlay.oppHandMarkers"), markers));
    }
    tr.assemble_tip(&mut kv, c.assemble.as_ref());
    kv
}

/// marks 槽实际画几枚与「+n」（TS `marksShownCount` / `buildMarks`）：≤2 枚原样，超过 2 枚只画 1 枚、其余合成「+n」，
/// 「+n」的说明是收进去的那几枚的说明以 ` · ` 连接（全空不挂）。
pub(super) fn marks_split(
    marks: &[(&'static str, String)],
) -> (usize, Option<(String, Option<String>)>) {
    let shown = if marks.len() <= 2 { marks.len() } else { 1 };
    let hidden = marks.get(shown..).unwrap_or_default();
    if hidden.is_empty() {
        return (shown, None);
    }
    let tip = hidden
        .iter()
        .map(|(_, label)| label.as_str())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    (
        shown,
        Some((
            format!("+{}", hidden.len()),
            (!tip.is_empty()).then_some(tip),
        )),
    )
}

/// marks 槽（同 `CardRow` 的 `marks_slot`）：`<div class="marks">` + ≤2 枚 `<svg class="ic">` + 可选 `.more`。
fn marks_view(marks: Vec<(&'static str, String)>) -> impl IntoView {
    let (shown, more) = marks_split(&marks);
    let more = more.map(|(text, tip)| {
        view! { <span class="more" data-tip=tip.clone() title=tip>{text}</span> }
    });
    let icons = marks
        .into_iter()
        .take(shown)
        .map(|(id, label)| {
            let label = (!label.is_empty()).then_some(label);
            view! {
                <svg class="ic" aria-hidden="true" data-tip=label.clone() title=label>
                    <use href=format!("#{id}")></use>
                </svg>
            }
            .into_any()
        })
        .collect_view();
    view! { <div class="marks">{icons}{more}</div> }
}

/// 一行对手手牌（按值建；行数据变了由行级闭包原位重建，tachys 只写变了的文本 / 属性）。
fn hand_row_view(tr: Tr, c: &OppHandCardVM) -> AnyView {
    let HandRow {
        class,
        card_id,
        gem_class,
        gem,
        cost_delta,
        name,
        marks,
        pool,
        right,
        kv,
    } = hand_row(tr, c);
    let cost_delta = cost_delta.map(|(text, class)| view! { <span class=class>{text}</span> });
    let (kv_json, kv_title) = tip_kv_attrs(&kv).unzip();
    let background = card_id.as_deref().map(card_art_tile_css);
    let possible_pool = pool_flag(c.possible_cards.as_ref());
    let name_tip = (!name.is_empty()).then(|| name.clone());
    let marks = (!marks.is_empty()).then(|| marks_view(marks));
    let pool = pool.map(|p| view! { <span class="pool-tag">{p}</span> });
    let right = (!right.is_empty()).then(|| view! { <div class="cnt">{right}</div> });
    view! {
        <div
            class=class
            data-card-id=card_id
            data-tip-kv=kv_json
            title=kv_title
            data-opp-hand="1"
            data-entity-id=c.entity_id.map(|id| id.to_string())
            data-opening-coin=(c.opening_coin == Some(true)).then_some("1")
            data-possible-pool=possible_pool
            style:order={order::HAND}
            style:background-image=background
        >
            <div class="shade"></div>
            <div class=gem_class>{gem}</div>
            {cost_delta}
            <div class="name" data-tip=name_tip.clone() title=name_tip data-tip-overflow="">
                <span>{name}</span>
            </div>
            {marks}
            {pool}
            {right}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use hm_contract::opp_panel::OppHandTurnLabelVM;
    use hm_contract::types::{CardBuffVM, OppHandOrigin, PossibleCardVM, TrackedMechanic};

    use super::super::test_util::tr_with;
    use super::*;

    fn zh() -> Tr {
        tr_with(&[
            ("overlay.oppHandStart", "起手"),
            ("overlay.oppHandDrawn", "抽到"),
            ("overlay.oppHandSource", "来源"),
            ("overlay.oppHandEntered", "入手"),
            ("overlay.oppHandHeld", "在手"),
            ("overlay.oppHandAged", "已在手 {n} 回合"),
            ("overlay.oppHandPrepared", "下回合减费"),
            ("overlay.oppHandMarkers", "机制"),
            ("overlay.turn", "回合 {n}"),
            ("overlay.handBuffs", "+{n}"),
            ("overlay.createdBy", "由 {name} 生成"),
            ("overlay.drawnBy", "由 {name} 抽到"),
            ("legend.mark.created", "生成"),
            ("legend.mark.stolen", "偷来"),
            ("legend.mark.forged", "锻造"),
            ("legend.mark.prepared", "已预备"),
            ("legend.mark.gift", "礼物"),
            ("legend.mark.buffed", "附魔"),
            ("pop.possiblePool", "候选"),
            ("pool.CONCOCTIONS", "药剂"),
            ("marker.TAUNT", "嘲讽"),
            ("marker.DEATHRATTLE", "亡语"),
            ("overlay.oppHandCostDelta", "费用修正"),
            ("overlay.oppHandCostDeltaBy", "{d}（纯净圣母）"),
        ])
    }

    /// 纯净圣母：宿主给的费用修正在宝石后画「−n」/「+n」角标，键值表第二格写来源；未知牌（整行或压缩胶囊）同样画；
    /// 0 或没有不画。
    #[test]
    fn cost_delta_badge_on_rows_and_chips() {
        let tr = zh();
        let mut card = known("A", "火球术", 4);
        assert_eq!(hand_row(tr, &card).cost_delta, None);
        card.cost_delta = Some(0);
        assert_eq!(hand_row(tr, &card).cost_delta, None, "0 不画");

        card.cost_delta = Some(-5);
        let row = hand_row(tr, &card);
        assert_eq!(
            row.cost_delta,
            Some(("\u{2212}5".to_owned(), "cost-delta down"))
        );
        assert_eq!(
            row.kv[1],
            ("费用修正".to_owned(), "\u{2212}5（纯净圣母）".to_owned())
        );
        assert_eq!(row.gem, "4", "宝石仍写宿主给的费用");

        let unknown = OppHandCardVM {
            source_kind: OppHandSource::Drawn,
            turn_label: turn(3),
            cost_delta: Some(-3),
            ..OppHandCardVM::default()
        };
        assert!(packed(&unknown));
        let chip = hand_chip(tr, &unknown);
        assert_eq!(
            chip.delta,
            Some(("\u{2212}3".to_owned(), "cost-delta down"))
        );
        assert_eq!(chip.text, "回合 3");

        card.cost_delta = Some(2);
        assert_eq!(
            hand_row(tr, &card).cost_delta,
            Some(("+2".to_owned(), "cost-delta up"))
        );
    }

    fn turn(round: i64) -> Option<OppHandTurnLabelVM> {
        Some(OppHandTurnLabelVM {
            kind: OppHandTurnKind::Turn,
            round: Some(round),
        })
    }

    fn known(id: &str, name: &str, cost: i64) -> OppHandCardVM {
        OppHandCardVM {
            card_id: Some(id.to_owned()),
            name: Some(name.to_owned()),
            cost: Some(cost),
            known: Some(true),
            source_kind: OppHandSource::Drawn,
            origin: OppHandOrigin::Drawn,
            turn_label: turn(1),
            ..OppHandCardVM::default()
        }
    }

    fn kv(rows: &[(&str, &str)]) -> Vec<(String, String)> {
        rows.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn ids(row: &HandRow) -> Vec<&str> {
        row.marks.iter().map(|(id, _)| *id).collect()
    }

    /// overlayOppDom ①：起手写「起手」，抽到 / 生成写游戏回合（宿主已把 TURN 半回合折成游戏回合）。
    #[test]
    fn right_label_is_start_or_game_round() {
        let tr = zh();
        let start = OppHandCardVM {
            turn_label: Some(OppHandTurnLabelVM::default()),
            source_kind: OppHandSource::Start,
            ..known("A", "火球术", 4)
        };
        assert_eq!(hand_row(tr, &start).right, "起手");
        let drawn = OppHandCardVM {
            turn_label: turn(3),
            drawer_name: Some("奥术智慧".to_owned()),
            ..known("B", "奥术飞弹", 1)
        };
        let drawn_row = hand_row(tr, &drawn);
        assert_eq!(drawn_row.right, "回合 3");
        assert_eq!(drawn_row.marks, [("i-deck", "由 奥术智慧 抽到".to_owned())]);
        assert!(drawn_row
            .kv
            .contains(&("抽到".to_owned(), "由 奥术智慧 抽到".to_owned())));
        assert_eq!(drawn_row.card_id.as_deref(), Some("B"));
        let created = OppHandCardVM {
            source_kind: OppHandSource::Created,
            turn_label: turn(4),
            creator_name: Some("砰砰博士".to_owned()),
            ..OppHandCardVM::default()
        };
        let row = hand_row(tr, &created);
        assert_eq!((row.name.as_str(), row.right.as_str()), ("", "回合 4"));
        // 第 0 回合 / 没有回合数：写「起手」，不写「回合 0」
        for round in [Some(0), None] {
            let opening = OppHandCardVM {
                turn_label: Some(OppHandTurnLabelVM {
                    kind: OppHandTurnKind::Turn,
                    round,
                }),
                ..known("D", "寒冰箭", 2)
            };
            let row = hand_row(tr, &opening);
            assert_eq!(row.right, "起手");
            assert!(row.kv.contains(&("入手".to_owned(), "起手".to_owned())));
        }
    }

    /// overlayOppDom ②：身份已知 = `.row.known` + data-card-id；隐藏身份 = `.row.unknown` 牌背 + 生成标记。
    #[test]
    fn known_and_unknown_rows() {
        let tr = zh();
        let k = hand_row(tr, &known("A", "火球术", 4));
        assert_eq!(k.class, "row known");
        assert_eq!(k.card_id.as_deref(), Some("A"));
        assert_eq!((k.gem_class, k.gem.as_str()), ("gem", "4"));
        assert!(k.marks.is_empty());

        let created = OppHandCardVM {
            source_kind: OppHandSource::Created,
            turn_label: turn(4),
            creator_name: Some("砰砰博士".to_owned()),
            ..OppHandCardVM::default()
        };
        let u = hand_row(tr, &created);
        assert_eq!(u.class, "row unknown");
        assert_eq!(u.card_id, None, "未知身份不挂卡图 / 卡牌大图");
        assert_eq!((u.gem_class, u.gem.as_str()), ("gem r-unknown back", ""));
        assert_eq!(u.name, "", "牌背不写说明");
        assert_eq!(ids(&u), ["i-sparkle"]);
        // 身份已知但没有费用：不写 0
        let no_cost = OppHandCardVM {
            cost: None,
            ..known("A", "火球术", 4)
        };
        assert_eq!(hand_row(tr, &no_cost).gem, "");
        assert_eq!(
            u.kv,
            kv(&[
                ("来源", "生成"),
                ("入手", "回合 4"),
                ("生成", "由 砰砰博士 生成"),
            ])
        );
    }

    /// overlayOppDom ③：久持（宿主 `aged`）只加 `.age-old` + 沙漏，不整行压暗；键值表「在手 · 已在手 5 回合」。
    #[test]
    fn aged_row_has_hourglass_and_held_line() {
        let tr = zh();
        let aged = OppHandCardVM {
            aged: Some(true),
            turns_in_hand: Some(5),
            ..known("C", "炎爆术", 10)
        };
        let row = hand_row(tr, &aged);
        assert_eq!(row.class, "row known age-old");
        assert_eq!(row.marks, [("i-hourglass", "已在手 5 回合".to_owned())]);
        assert_eq!(
            row.kv,
            kv(&[
                ("来源", "抽到"),
                ("入手", "回合 1"),
                ("在手", "已在手 5 回合")
            ])
        );
        // 3 个游戏回合：宿主不给 aged
        let young = OppHandCardVM {
            turns_in_hand: Some(3),
            ..known("C", "炎爆术", 10)
        };
        let row = hand_row(tr, &young);
        assert_eq!(row.class, "row known");
        assert!(row.marks.is_empty());
        // 久持但没有回合数：沙漏照画，不写「已在手 0 回合」
        let unknown_turns = OppHandCardVM {
            aged: Some(true),
            ..known("C", "炎爆术", 10)
        };
        let row = hand_row(tr, &unknown_turns);
        assert_eq!(row.marks, [("i-hourglass", String::new())]);
        assert!(!row.kv.iter().any(|(k, _)| k == "在手"));
    }

    /// overlayOppDom ⑧：生成 / 锻造 / 礼物 / 增益 / 久持五枚——只画第一枚 + 「+4」，说明里一枚不丢；附魔名进键值表。
    #[test]
    fn many_marks_overflow_into_more() {
        let tr = zh();
        let card = OppHandCardVM {
            source_kind: OppHandSource::Created,
            forged: Some(true),
            gift: Some(true),
            buffs: Some(vec![
                CardBuffVM {
                    card_id: "B1".to_owned(),
                    name: "力量祝福".to_owned(),
                },
                CardBuffVM {
                    card_id: "B2".to_owned(),
                    name: "王者祝福".to_owned(),
                },
            ]),
            aged: Some(true),
            turns_in_hand: Some(6),
            ..known("M", "锻造牌", 3)
        };
        let row = hand_row(tr, &card);
        assert_eq!(
            ids(&row),
            ["i-sparkle", "i-forge", "i-gift", "i-buff", "i-hourglass"]
        );
        let (shown, more) = marks_split(&row.marks);
        assert_eq!(shown, 1);
        let (text, tip) = more.unwrap_or_default();
        assert_eq!(text, "+4");
        let tip = tip.unwrap_or_default();
        for want in ["锻造", "礼物", "+2", "已在手 6 回合"] {
            assert!(tip.contains(want), "「+n」说明缺 {want}：{tip}");
        }
        assert!(row
            .kv
            .contains(&("附魔".to_owned(), "力量祝福 · 王者祝福".to_owned())));
    }

    /// overlayOppDom「B2-20」/ overlayR5Dom「IR-F-16」：预备牌一枚 `i-bolt`（不借 HUD 的 i-mana），说明下回合减费。
    #[test]
    fn prepared_mark_and_tip() {
        let tr = zh();
        let card = OppHandCardVM {
            prepared: Some(true),
            source_kind: OppHandSource::Drawn,
            turn_label: turn(2),
            ..OppHandCardVM::default()
        };
        let row = hand_row(tr, &card);
        assert_eq!(ids(&row), ["i-bolt"]);
        assert!(row
            .kv
            .contains(&("已预备".to_owned(), "下回合减费".to_owned())));
    }

    /// overlayOppDom (3)：未知生成牌有具名池时显示池名；表里没有的池退回原始键名；键值表补「候选」一行。
    #[test]
    fn pool_tag_label_and_fallback() {
        let tr = zh();
        let card = OppHandCardVM {
            source_kind: OppHandSource::Created,
            turn_label: turn(2),
            pool_key: Some("CONCOCTIONS".to_owned()),
            ..OppHandCardVM::default()
        };
        let row = hand_row(tr, &card);
        assert_eq!(row.pool.as_deref(), Some("药剂"));
        assert!(row.kv.contains(&("候选".to_owned(), "药剂".to_owned())));
        let odd = OppHandCardVM {
            pool_key: Some("CREWMATES".to_owned()),
            ..card
        };
        assert_eq!(hand_row(tr, &odd).pool.as_deref(), Some("CREWMATES"));
        assert_eq!(hand_row(tr, &known("H", "火球术", 4)).pool, None);
    }

    /// 已揭示手牌的机制标记以「 · 」连接进键值表；偷来的牌挂 `i-steal`，来源一格写「偷来」。
    #[test]
    fn markers_and_stolen_source() {
        let tr = zh();
        let card = OppHandCardVM {
            source_kind: OppHandSource::Stolen,
            markers: Some(vec![TrackedMechanic::Taunt, TrackedMechanic::Deathrattle]),
            ..known("S", "石化蜥蜴", 2)
        };
        let row = hand_row(tr, &card);
        assert_eq!(ids(&row), ["i-steal"]);
        assert_eq!(row.kv[0], ("来源".to_owned(), "偷来".to_owned()));
        assert!(row
            .kv
            .contains(&("机制".to_owned(), "嘲讽 · 亡语".to_owned())));
    }

    /// marks 槽：≤2 枚原样，3 枚起 1 + 「+n」；收进去的全无说明时只出「+n」。
    #[test]
    fn marks_split_rule() {
        let m = |id: &'static str, l: &str| (id, l.to_owned());
        assert_eq!(marks_split(&[]), (0, None));
        assert_eq!(
            marks_split(&[m("i-gift", "礼物"), m("i-buff", "+1")]),
            (2, None)
        );
        assert_eq!(
            marks_split(&[
                m("i-sparkle", "生成"),
                m("i-bolt", "已预备"),
                m("i-buff", "+1")
            ]),
            (1, Some(("+2".to_owned(), Some("已预备 · +1".to_owned()))))
        );
        assert_eq!(
            marks_split(&[m("a", ""), m("b", ""), m("c", "")]),
            (1, Some(("+2".to_owned(), None)))
        );
    }

    /// 压缩行只收身份未知、没有候选池与具名池的牌；已知牌、带池的生成牌、幸运币照旧整行。
    #[test]
    fn only_unknown_cards_without_pools_are_packed() {
        let unknown = OppHandCardVM {
            source_kind: OppHandSource::Drawn,
            turn_label: turn(2),
            ..OppHandCardVM::default()
        };
        assert!(packed(&unknown));
        assert!(!packed(&known("A", "火球术", 4)));
        let with_pool = OppHandCardVM {
            pool_key: Some("CONCOCTIONS".to_owned()),
            ..unknown.clone()
        };
        assert!(!packed(&with_pool));
        let with_candidates = OppHandCardVM {
            possible_cards: Some(vec![PossibleCardVM {
                card_id: "X".to_owned(),
                name: "某牌".to_owned(),
                cost: 2,
            }]),
            ..unknown.clone()
        };
        assert!(!packed(&with_candidates));
        let empty_lists = OppHandCardVM {
            possible_cards: Some(Vec::new()),
            pool_key: Some(String::new()),
            ..unknown.clone()
        };
        assert!(packed(&empty_lists), "空池等于没有池");
        let coin = OppHandCardVM {
            opening_coin: Some(true),
            ..unknown
        };
        assert!(!packed(&coin));
    }

    /// 胶囊：入手回合照整行右端写，来源图标取第一枚标记（沙漏不占位），久持只加 `age-old`，键值表与整行一致。
    #[test]
    fn chip_keeps_turn_source_and_tip() {
        let tr = zh();
        let created = OppHandCardVM {
            source_kind: OppHandSource::Created,
            turn_label: turn(4),
            creator_name: Some("砰砰博士".to_owned()),
            aged: Some(true),
            turns_in_hand: Some(5),
            ..OppHandCardVM::default()
        };
        let chip = hand_chip(tr, &created);
        assert_eq!(chip.class, "cnt age-old");
        assert_eq!(chip.icon, Some("i-sparkle"));
        assert_eq!(chip.text, "回合 4");
        assert_eq!(chip.kv, hand_row(tr, &created).kv);
        let start = OppHandCardVM {
            source_kind: OppHandSource::Start,
            turn_label: Some(OppHandTurnLabelVM::default()),
            ..OppHandCardVM::default()
        };
        let chip = hand_chip(tr, &start);
        assert_eq!(
            (chip.class, chip.icon, chip.text.as_str()),
            ("cnt", None, "起手")
        );
        let aged_only = OppHandCardVM {
            aged: Some(true),
            turns_in_hand: Some(6),
            ..start
        };
        assert_eq!(hand_chip(tr, &aged_only).icon, None);
    }

    /// 有候选的手牌行挂候选池锚点（交给 `#card-pop`，候选由卡牌大图按实体编号回查当前帧）。
    #[test]
    fn possible_cards_reach_the_row_attrs() {
        let card = OppHandCardVM {
            possible_cards: Some(vec![PossibleCardVM {
                card_id: "X".to_owned(),
                name: "某牌".to_owned(),
                cost: 2,
            }]),
            ..OppHandCardVM::default()
        };
        assert_eq!(pool_flag(card.possible_cards.as_ref()), Some("1"));
    }
}
