//! O-02 构筑对手面板主体与独立对手窗（WASM 批 4，w4-opp-a）：TS `overlayConstructed/opp.ts`（776 行）的平移。
//!
//! `#opp-panel` 按宿主对手面板 VM 渲染，
//! 样式表零改动。数据只读宿主 VM（`AppState.opp` 上 tracker 填好的语义字段 + `AppState.oppPanel`），前端不重算宿主
//! 口径；留在这里的只有排版（chip 溢出删减、区块 `order`）与行内固定格式（`×n` / `≤n`、概率悬停的两个固定标签）。
//!
//! # 结构
//!
//! - [`OppPanel`]（本文件）：面板根、工具弹层、告警行、正文区块顺序（TS `buildOppBody`）、计数徽章、底栏、拉伸角；
//! - `header`：标题行（职业点 / 标题 / 锁角标 / 血量胶囊宿主）与副标题行（chip 与溢出删减、完整提示、工具条）；
//! - `hand`：对手手牌分区（计数 / 调度标签 / 逐张来源 · 回合 · 久持）；
//! - `guess`：牌库推测段（推测行 / 导入卡组行）与「推算不可靠」告警；
//! - `lists`：牌库已知、传说组提示、已使用、衍生 / 召唤。
//!
//! HUD 区块（奥秘 / 持续物 / 入场序 / 墓地 / 血量胶囊）是 w4-opp-b 的组件，计数徽章是 w4-badges、工具条与弹层是
//! w4-tools、告警行是 w4-deck 的 `AlertLine`；本面板只按 TS 的 append 顺序放置。
//!
//! # 更新粒度（§5.5）
//!
//! TS 靠「结构指纹 + 数值指纹 + `patchOppPanelValues`」三件套避免整面板重建。这里每个列表都是「带键 `<For>`（行键
//! 序列）+ 行级 Memo（按行键取本行 VM）」（[`keyed_rows`]）：对手抽一张牌只在手牌分区末尾加一行、打出一张牌只卸那一行
//! （或只改那一行的 `×n`），其余行节点不换；行内容变了由 tachys 按值比对原位改写。面板不在屏上（全屏层 `overlay.panels.opp` 关、或本窗口是
//! 别的面板的独立窗）时正文整块不挂，宿主帧不会在隐藏面板里空转（TS 同样在这些分支早退）。
//!
//! # 与 TS 的差异
//!
//! - 副标题 chip 的溢出删减挪到 `requestAnimationFrame` 里量（面板落位 / 宽度由 w4-frame 在同一帧写好之后）；
//! - 卡图背景同步写入（TS 列表构建期挂 IntersectionObserver 懒加载；与 `CardRow` 同一处差异）；
//! - 推测行 / 衍生行的行级单句提示（TS `setTip(row, …)`）拆两半：`data-tip` 经行根透传，原生 `title` 走
//!   `CardRowData.tip`（`CardRow` 的行根 `title` 归组件管，透传的会被抹掉；w4-parity-audit-b #30）。

mod guess;
mod hand;
mod header;
mod lists;

use std::borrow::Cow;

use hm_contract::deck_panel::PanelAlertVM;
use hm_contract::ipc::CounterSide;
use hm_contract::opp_panel::{OppPanelSectionsVM, OppPanelVM};
use hm_contract::types::{OppHandCardVM, PossibleCardVM, UiText};
use leptos::prelude::*;

use self::guess::GuessSection;
use self::hand::HandSection;
use self::header::OppHeader;
use self::lists::{KnownSection, PackageSection, PlayedSection, SummonedSection};
use super::badges::CounterBadges;
use super::ctx::{
    overlay_card_row, overlay_row_style, panel_root_class, use_overlay, OverlayCtx, PanelName,
    RowExtra,
};
use super::deck::sections::{SecKind, SectionHost};
use super::deck::AlertLine;
use super::hud::{PlayOrderSection, SecretsSection, Side};
use super::layout::{bind_panel, request_refit};
use super::tools::PanelToolPops;
use crate::components::card_row::CardRowStyle;
use crate::i18n::Tr;
use crate::overlay::frame::OvlOpp as OppVM;

/// 公开抽牌效果的来源，和生成者、手牌本体身份分开。
pub(super) fn hand_drawer(card: &OppHandCardVM) -> Option<&str> {
    card.drawer_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .or_else(|| card.drawer_card_id.as_deref().filter(|id| !id.is_empty()))
}

/// 对手面板各区块的 flex `order`（TS `ui.ts` 的 `OPP_ORDER`）：与 `overlay.css` 的类级 order 同一坐标系，同档内按
/// DOM 先后。TS 用 `el.style.order = String(n)` 写在节点上，这里同样写内联 `order`（§5.4：与 TS 相同的内联 style）。
mod order {
    /// 奥秘助手（专家模式）
    pub(super) const SECRETS: &str = "-2";
    /// 对手手牌分区
    pub(super) const HAND: &str = "-1";
    /// 已使用（含空表占位）
    pub(super) const PLAYED: &str = "0";
    /// 牌库已知：与推测同档，靠 DOM 先后排在它之前
    pub(super) const DECK_KNOWN: &str = "1";
    /// 牌库推测 / 导入卡组 / 传说组提示
    pub(super) const GUESS: &str = "1";
    /// 衍生 / 召唤
    pub(super) const SUMMONED: &str = "2";
    /// 场上持续物宿主
    pub(super) const BOARD: &str = "5";
    /// 入场序
    pub(super) const PLAY_ORDER: &str = "6";
    /// 墓地宿主
    pub(super) const GRAVE: &str = "8";
}

/// 对手面板（整块 `#opp-panel`）。
///
/// 根节点的 `style` 归 w4-frame（[`bind_panel`]），本组件不写；显隐类经 [`panel_root_class`]（全屏层看
/// `overlay.panels.opp`、独立窗看 `?panel=`，再叠热键收起）。
#[component]
pub(crate) fn OppPanel() -> AnyView {
    let ctx = use_overlay();
    let solo = ctx.solo == Some(PanelName::Opp);
    let root = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Opp, root, true);

    // 面板在屏上且有数据才渲染内容（TS `renderOppPanel`：无状态早退；独立对手窗恒显；别的面板的独立窗早退；
    // 全屏层看宿主显隐——战棋局 / 选秀期 / showOpponentPanel 关 / 面板在独立窗都不出）
    let live =
        Memo::new(move |_| ctx.panel_live(PanelName::Opp) && ctx.frame.opp.with(Option::is_some));
    // 根与职业点的 `data-klass`（TS `oppPanel.dataset.klass = opp.klass ?? ''`）。面板不跟帧（隐藏）时留着上次的值：
    // TS 早退不碰它（审计 b #61）；从未跟过帧时不写
    let klass = Memo::new(move |prev: Option<&Option<String>>| {
        klass_step(live.get(), prev, || {
            ctx.frame
                .opp
                .with(|o| o.as_ref().map(|o| o.klass.clone().unwrap_or_default()))
        })
    });
    let alerts = Memo::new(move |_| {
        if !live.get() {
            return Vec::new();
        }
        // 卡组面板看不见时接手整局告警：独立对手窗（IR-F-07）/ 全屏层卡组面板被热键收起（IR-F-07-r1）
        let ingest = solo || (ctx.solo.is_none() && ctx.ui.panel_hidden_by_hotkey(PanelName::Deck));
        ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .map(|p| opp_alerts(p, ingest))
                .unwrap_or_default()
        })
    });
    // 内容高度变了（区块增删 / 行数变 / 告警行出没）：排一次正文 zoom 适配（TS 整建后 `fitBodyZoom`）
    let shape = Memo::new(move |_| {
        if !live.get() {
            return BodyShape::default();
        }
        let mut s = ctx
            .frame
            .opp
            .with(|o| o.as_ref().map(BodyShape::of_opp).unwrap_or_default());
        s.panel = ctx.frame.opp_panel.with(|p| {
            p.as_ref().map(|p| {
                (
                    p.sections.clone(),
                    p.guess_inferred,
                    p.hand_count.is_some(),
                    p.mulligan.is_some(),
                )
            })
        });
        s.alerts = alerts.with(|a| !a.is_empty());
        s.live = true;
        s
    });
    Effect::new(move |_| {
        crate::state::track_value(&shape);
        request_refit(PanelName::Opp);
    });

    let root_class = panel_root_class(PanelName::Opp, "");
    let klass_attr = move || klass.get();
    let alerts = Signal::from(alerts);
    let body = move || live.get().then(|| view! { <OppBody /> });
    view! {
        <div data-card-side="opp" id="opp-panel" class=root_class data-klass=klass_attr node_ref=root>
            <OppHeader live=live klass=klass />
            <PanelToolPops panel=PanelName::Opp />
            <AlertLine id="opp-alert" alerts=alerts />
            <div class="panel-body" id="opp-body">
                {body}
            </div>
            <CounterBadges side=CounterSide::Opp />
            <div class="panel-footer" id="opp-footer"></div>
            <div class="resize-grip" aria-hidden="true">
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-resize"></use>
                </svg>
            </div>
        </div>
    }
    .into_any()
}

/// 正文（TS `buildOppBody` 的 append 顺序）：奥秘 → 手牌 → 持续物宿主 → 入场序 → 牌库已知 → 牌库推测 → 传说组 →
/// 已使用 → 衍生 / 召唤 → 墓地宿主。视觉顺序由各节点的 `order` 决定（§6.4：告警 → 奥秘 → 手牌 → 已使用 → 牌库 →
/// 衍生 → 持续物 → 入场序 → 墓地）。
#[component]
fn OppBody() -> impl IntoView {
    let ctx = use_overlay();
    let on = move |pick: fn(&OppPanelSectionsVM) -> bool| Memo::new(move |_| section_on(ctx, pick));
    let secrets_on = on(|s| s.secrets);
    let effects_on = on(|s| s.effects);
    let play_order_on = on(|s| s.play_order);
    let guess_on = on(|s| s.guess);
    let grave_on = on(|s| s.grave);

    // 奥秘 / 入场序：TS 对 `ui.secretSection()` / `ui.playOrderSection('opp')` 的根节点 `setOrder`，这里经组件属性
    // 透传到区块根（w4-opp-b 自己也写同值时无害）
    let secrets = move || {
        secrets_on.get().then(|| {
            view! { <SecretsSection style:order={order::SECRETS} /> }
        })
    };
    let play_order = move || {
        play_order_on.get().then(|| {
            view! { <PlayOrderSection side=Side::Opp style:order={order::PLAY_ORDER} /> }
        })
    };
    let guess = move || guess_on.get().then(|| view! { <GuessSection /> });
    // 墓地 / 持续物走卡组面板同一个常驻宿主（TS `sections.ts` 的 `.empty-slot.sec-host`）：宿主节点恒在、空时 CSS 折
    // 0 高，区块内容由 HUD 组件按自己的数据更新，不连累面板其余部分
    view! {
        {secrets}
        <HandSection />
        <SectionHost kind=SecKind::Effects side=Side::Opp order=order::BOARD live=effects_on />
        {play_order}
        <KnownSection />
        {guess}
        <PackageSection />
        <PlayedSection />
        <SummonedSection />
        <SectionHost kind=SecKind::Grave side=Side::Opp order=order::GRAVE live=grave_on />
    }
}

/// 宿主给的区块显隐（`OppPanelVM.sections`）里的一项；首帧前 / 宿主没给对手面板 VM 时按关。
fn section_on(ctx: OverlayCtx, pick: impl FnOnce(&OppPanelSectionsVM) -> bool) -> bool {
    ctx.frame
        .opp_panel
        .with(|p| p.as_ref().is_some_and(|p| pick(&p.sections)))
}

/// 对手面板告警行（TS `buildOppBody` 末尾的 `alerts`，交给 `renderAlertLine`）：宿主给好的两段直接拼，不再排序。
///
/// - `ingest`：卡组面板此刻看不见（独立对手窗 / 全屏层卡组面板被热键收起）时先接宿主 `OppPanelVM.ingestAlerts`
///   （「整局视图可能不可信」三条，只有 err / warn，已按紧要程度排好）；「接不接」是窗口里的会话状态，归渲染层；
/// - 再接本面板的 `OppPanelVM.alerts`（只有「推算不可靠」一条 warn，紧要程度最低）——拼接即是告警行的全序。
fn opp_alerts(p: &OppPanelVM, ingest: bool) -> Vec<PanelAlertVM> {
    p.ingest_alerts
        .iter()
        .flatten()
        .filter(|_| ingest)
        .chain(p.alerts.iter().flatten())
        .cloned()
        .collect()
}

/// 正文的形状（只用于「内容高度变了 → 请求 zoom 适配」）：区块有无、各列表行数、告警行有无。
#[derive(Clone, Debug, Default, PartialEq)]
struct BodyShape {
    live: bool,
    /// 区块显隐、推测标签、手牌分区的计数 / 调度标签有无
    panel: Option<(OppPanelSectionsVM, bool, bool, bool)>,
    alerts: bool,
    hand: usize,
    known: usize,
    guess: usize,
    deck: usize,
    imported: bool,
    packages: Vec<usize>,
    played: usize,
    summoned: usize,
}

impl BodyShape {
    fn of_opp(o: &OppVM) -> Self {
        Self {
            hand: o.hand.len(),
            known: o.deck_known.len(),
            guess: o.guess.as_ref().map_or(0, Vec::len),
            deck: o.deck.len(),
            imported: o.deck_imported,
            packages: o
                .arena_package_hints
                .iter()
                .flatten()
                .map(|h| h.rest.len())
                .collect(),
            played: o.played.len(),
            summoned: o.summoned.len(),
            ..Self::default()
        }
    }
}

/* ───────────────────────── 面板内共用小件 ───────────────────────── */

/// 列表的行键：行身份（卡牌 id；没有身份的列表用空串）+ 同身份的第几个——同一 id 重复出现也唯一（`<For>` 的键必须
/// 唯一）。没有身份的列表（对手手牌）即按下标。
pub(super) type RowKey = (String, usize);

/// 按显示顺序由各行身份算行键（O(n²)，n 是一段列表的行数，几十以内）。
pub(super) fn row_keys<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<RowKey> {
    let ids: Vec<&str> = ids.into_iter().collect();
    ids.iter()
        .enumerate()
        .map(|(i, id)| {
            let nth = ids[..i].iter().filter(|prev| *prev == id).count();
            ((*id).to_owned(), nth)
        })
        .collect()
}

/// 没有行身份的列表（对手手牌）：键即下标。
pub(super) fn index_keys(len: usize) -> Vec<RowKey> {
    row_keys(std::iter::repeat_n("", len))
}

/// 列表的两级更新（§4.5 + w4-parity-audit-b §8 R1）：带键 `<For>`——键序列变了只增删 / 挪动变化的那几行（对手抽一张 =
/// 末尾加一行、打出一张 = 卸那一行），不整段新建 + 卸旧；每行一个行级 Memo（按行键找到本帧下标、`pick` 取本行数据），
/// 内容变了只原位重建那一行（tachys 按值比对，只写变了的文本 / 属性）。行闭包订阅字典：`CardRow` 体内的品质卡名提示与
/// 标记说明随换语言换新（#84；组件体本身不跟踪信号）。行视图一律 `.into_any()`（W-0）。
fn keyed_rows<T, V>(
    tr: Tr,
    keys: Memo<Vec<RowKey>>,
    pick: impl Fn(usize) -> Option<T> + Copy + Send + Sync + 'static,
    row: fn(Tr, &T) -> V,
) -> impl IntoView
where
    T: Clone + PartialEq + Send + Sync + 'static,
    V: IntoView + 'static,
{
    view! {
        <For
            each={move || keys.get()}
            key={|k: &RowKey| k.clone()}
            children={move |k: RowKey| {
                let data = Memo::new(move |_| {
                    let ix = keys.with(|ks| ks.iter().position(|x| *x == k))?;
                    pick(ix)
                });
                (move || {
                    let _dict = tr.tracked();
                    data.with(|d| d.as_ref().map(|d| row(tr, d)))
                })
                    .into_any()
            }}
        />
    }
}

/// 宿主文案（`UiText`）取词插值；对手面板的文案不含本地化数值，语言参数不用。
fn ui(tr: Tr, text: &UiText) -> String {
    crate::ui_text::render(tr, text, "")
}

/// TS `timesCountLabel`：`×n`。
fn times(n: i64) -> String {
    format!("×{n}")
}

/// 契约里的费用（i64）→ 卡牌行宝石（i32）；越界按 0（实际费用不会越界）。
fn cost_i32(cost: i64) -> i32 {
    i32::try_from(cost).unwrap_or(0)
}

/// 品质（1 金色 / 2 钻石 / 3 异画）；白名单由 `CardRow` 再收一道。
fn premium_u8(premium: Option<i64>) -> u8 {
    premium.and_then(|p| u8::try_from(p).ok()).unwrap_or(0)
}

/// 空串的卡牌 id 按缺省（TS `if (opts.cardId)`）。
fn card_id_opt(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_owned())
}

/// 悬浮层卡牌行样式，行根末尾追加 `extra`（TS 在 `mkRow` 之后 `classList.add` 的类）。
fn row_style(extra: &'static str) -> CardRowStyle {
    let mut style = overlay_row_style();
    if !extra.is_empty() {
        style.extra_class = if style.extra_class.is_empty() {
            Cow::Borrowed(extra)
        } else {
            Cow::Owned(format!("{} {extra}", style.extra_class))
        };
    }
    style
}

/// 生成牌的候选池锚点（TS `row.dataset.possiblePool`，交给 `#card-pop` 展开）：池为空时不写。候选本身不进 DOM，
/// 卡牌大图与协同高亮按行身份回查当前帧（[`anchor_pool`]）。
fn pool_flag(cards: Option<&Vec<PossibleCardVM>>) -> Option<&'static str> {
    cards.is_some_and(|c| !c.is_empty()).then_some("1")
}

/// 候选池锚点（`data-possible-pool="1"`）在本帧对应的候选：对手手牌——面板行与卡下胶囊——带 `data-entity-id`，按实体
/// 编号找；衍生 / 召唤行按 `data-card-id` 找（宿主按卡牌 id 归并，一种牌一行）。找不到那一行或那一行没有候选为 `None`。
pub(super) fn anchor_pool<'a>(
    o: &'a OppVM,
    entity_id: Option<&str>,
    card_id: Option<&str>,
) -> Option<&'a [PossibleCardVM]> {
    let pool = match entity_id {
        Some(id) => {
            let id = id.parse::<i64>().ok()?;
            o.hand
                .iter()
                .find(|c| c.entity_id == Some(id))?
                .possible_cards
                .as_ref()
        }
        None => {
            let id = card_id?;
            o.summoned
                .iter()
                .find(|s| s.card_id == id)?
                .possible_cards
                .as_ref()
        }
    };
    pool.map(Vec::as_slice)
}

/// `data-klass` 的记忆步（审计 b #61）：面板不跟帧时留上次的值（TS 早退不碰），不摘、不读本帧；跟帧时取 `read`。
fn klass_step(
    live: bool,
    prev: Option<&Option<String>>,
    read: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if !live {
        return prev.cloned().flatten();
    }
    read()
}

#[cfg(test)]
mod test_util {
    pub(super) use crate::test_support::tr_with;
}

#[cfg(test)]
mod tests {
    use hm_contract::types::StatusTone;

    use super::*;

    fn alert(tone: StatusTone, key: &str) -> PanelAlertVM {
        PanelAlertVM {
            tone,
            text: UiText::key(key),
        }
    }

    fn keys(alerts: &[PanelAlertVM]) -> Vec<&str> {
        alerts
            .iter()
            .map(|a| a.text.key.as_deref().unwrap_or_default())
            .collect()
    }

    /// 宿主 `opp_panel_vm` 的两段告警：整局三条（已排好，err > warn）+ 「推算不可靠」。
    fn panel(ingest: bool, unreliable: bool) -> OppPanelVM {
        OppPanelVM {
            ingest_alerts: ingest.then(|| {
                vec![
                    alert(StatusTone::Err, "overlay.localUnresolved"),
                    alert(StatusTone::Err, "overlay.logIngest"),
                    alert(StatusTone::Warn, "overlay.pendingOverflow"),
                ]
            }),
            alerts: unreliable
                .then(|| vec![alert(StatusTone::Warn, "overlay.oppDeckGuessUnreliable")]),
            ..OppPanelVM::default()
        }
    }

    /// overlayR5Dom「IR-F-07-r1」/ overlaySoloEntryDom「IR-F-07」：卡组面板看不见时宿主 `ingestAlerts` 三条转到对手面板
    /// （顺序沿用宿主排好的，最紧要的 err 上行）；看得见时不重复。
    #[test]
    fn ingest_alerts_follow_deck_panel_visibility() {
        let p = panel(true, false);
        let moved = opp_alerts(&p, true);
        assert_eq!(
            keys(&moved),
            [
                "overlay.localUnresolved",
                "overlay.logIngest",
                "overlay.pendingOverflow"
            ]
        );
        assert_eq!(moved[0].tone, StatusTone::Err);
        assert!(opp_alerts(&p, false).is_empty());
        assert!(opp_alerts(&OppPanelVM::default(), true).is_empty());
    }

    /// TS `buildOppBody`：「推算不可靠」（宿主 `OppPanelVM.alerts`）接在整局告警之后（`ALERT_RANK` 最低）；不接整局
    /// 告警时只剩它。
    #[test]
    fn unreliable_guess_alert_goes_last() {
        let both = opp_alerts(&panel(true, true), true);
        assert_eq!(
            keys(&both),
            [
                "overlay.localUnresolved",
                "overlay.logIngest",
                "overlay.pendingOverflow",
                "overlay.oppDeckGuessUnreliable"
            ]
        );
        assert_eq!(both[3].tone, StatusTone::Warn);
        let only = opp_alerts(&panel(true, true), false);
        assert_eq!(keys(&only), ["overlay.oppDeckGuessUnreliable"]);
    }

    /// 审计 b #61（A10 由源码锁改行为）：面板不跟帧时 `data-klass` 留上次的值（TS 早退不碰）、不读本帧，不摘。
    #[test]
    fn klass_is_kept_while_not_live() {
        let mage = Some("mage".to_owned());
        let reads = std::cell::Cell::new(0_u32);
        let rogue = || {
            reads.set(reads.get() + 1);
            Some("rogue".to_owned())
        };
        assert_eq!(super::klass_step(false, Some(&mage), rogue), mage);
        assert_eq!(super::klass_step(false, Some(&None), rogue), None);
        assert_eq!(super::klass_step(false, None, rogue), None);
        assert_eq!(reads.get(), 0, "不跟帧时不读本帧");
        assert_eq!(
            super::klass_step(true, Some(&mage), rogue),
            Some("rogue".to_owned())
        );
        assert_eq!(super::klass_step(true, None, || None), None);
        assert_eq!(reads.get(), 1);
    }

    /// 行键：身份 + 同身份序号，重复 id 也唯一；没有身份的列表按下标。
    #[test]
    fn row_keys_are_unique_per_list() {
        let k = row_keys(["A", "B", "A", "", "A"]);
        assert_eq!(
            k,
            [
                ("A".to_owned(), 0),
                ("B".to_owned(), 0),
                ("A".to_owned(), 1),
                (String::new(), 0),
                ("A".to_owned(), 2),
            ]
        );
        assert_eq!(
            index_keys(3),
            [(String::new(), 0), (String::new(), 1), (String::new(), 2)]
        );
        assert!(row_keys(Vec::<&str>::new()).is_empty());
        // 打出中间一张（已使用按费用 / 卡名排序，新牌插在中间）：其余行的键不变，只多出那一行
        let before = row_keys(["A", "C"]);
        let after = row_keys(["A", "B", "C"]);
        assert!(before.iter().all(|k| after.contains(k)));
    }

    #[test]
    fn small_formatters() {
        assert_eq!(times(3), "×3");
        assert_eq!(cost_i32(7), 7);
        assert_eq!(cost_i32(i64::MAX), 0);
        assert_eq!(premium_u8(Some(2)), 2);
        assert_eq!(premium_u8(Some(-1)), 0);
        assert_eq!(premium_u8(None), 0);
        assert_eq!(card_id_opt(""), None);
        assert_eq!(card_id_opt("CS2_029").as_deref(), Some("CS2_029"));
    }

    fn possible(ids: &[&str]) -> Vec<PossibleCardVM> {
        ids.iter()
            .map(|id| PossibleCardVM {
                card_id: (*id).to_owned(),
                name: format!("{id}名"),
                cost: 1,
            })
            .collect()
    }

    /// 候选池锚点只在池非空时写（TS `if (possibleCards.length)`）。
    #[test]
    fn pool_flag_only_for_non_empty_pools() {
        assert_eq!(pool_flag(Some(&possible(&["A", "B"]))), Some("1"));
        assert_eq!(pool_flag(Some(&Vec::new())), None);
        assert_eq!(pool_flag(None), None);
    }

    /// 锚点回查本帧：手牌（面板行与卡下胶囊）按实体编号，衍生行按卡牌 id；找不到那一行、那一行没有候选、实体编号读不出
    /// 时都没有候选。
    #[test]
    fn anchor_pool_finds_the_row_in_the_frame() {
        let opp = OppVM {
            hand: vec![
                OppHandCardVM {
                    entity_id: Some(41),
                    possible_cards: Some(possible(&["P1", "P2"])),
                    ..OppHandCardVM::default()
                },
                OppHandCardVM {
                    entity_id: Some(42),
                    ..OppHandCardVM::default()
                },
            ],
            summoned: vec![hm_contract::types::OppSummonedVM {
                card_id: "TOKEN".to_owned(),
                possible_cards: Some(possible(&["S1"])),
                ..hm_contract::types::OppSummonedVM::default()
            }],
            ..OppVM::default()
        };
        let ids = |pool: Option<&[PossibleCardVM]>| {
            pool.map(|p| p.iter().map(|c| c.card_id.clone()).collect::<Vec<_>>())
        };
        assert_eq!(
            ids(anchor_pool(&opp, Some("41"), Some("CRE"))),
            Some(vec!["P1".to_owned(), "P2".to_owned()]),
            "带实体编号按手牌找，不看卡牌 id"
        );
        assert_eq!(
            anchor_pool(&opp, Some("42"), None),
            None,
            "那张手牌没有候选"
        );
        assert_eq!(anchor_pool(&opp, Some("43"), None), None, "手里没有这张");
        assert_eq!(anchor_pool(&opp, Some("x"), None), None);
        assert_eq!(
            ids(anchor_pool(&opp, None, Some("TOKEN"))),
            Some(vec!["S1".to_owned()]),
            "衍生行按卡牌 id 找"
        );
        assert_eq!(anchor_pool(&opp, None, Some("OTHER")), None);
        assert_eq!(anchor_pool(&opp, None, None), None);
    }

    /// 正文形状只数结构（行数 / 区块），不收行内数值：打出同一张牌第二次不触发 zoom 适配。
    #[test]
    fn body_shape_ignores_counts() {
        let mut opp = OppVM {
            played: vec![hm_contract::types::OppCardVM {
                card_id: "P".to_owned(),
                name: "奥术飞弹".to_owned(),
                cost: 1,
                count: 1,
                premium: None,
            }],
            hand_size: 3,
            ..OppVM::default()
        };
        let before = BodyShape::of_opp(&opp);
        opp.played[0].count = 2;
        opp.hand_size = 4;
        opp.deck_count = 19;
        assert_eq!(BodyShape::of_opp(&opp), before);
        opp.played.push(opp.played[0].clone());
        assert_ne!(BodyShape::of_opp(&opp), before);
    }
}
