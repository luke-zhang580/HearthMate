//! 构筑对手面板主体与独立对手窗：按宿主语义字段渲染列表，保留既有区块顺序与交互约定。
//!
//! `#opp-panel` 按宿主对手面板 VM 渲染，
//! 样式表零改动。数据只读宿主 VM（`AppState.opp` 上 tracker 填好的语义字段 + `AppState.oppPanel`），前端不重算宿主
//! 口径；留在这里的只有排版（chip 溢出删减、区块 `order`）与行内固定格式（`×n` / `≤n`、概率悬停的两个固定标签）。
//!
//! # 结构
//!
//! - [`OppPanel`]（本文件）：面板根、工具弹层、告警行、正文区块顺序、计数徽章、底栏、拉伸角；
//! - `header`：标题行（职业点 / 标题 / 锁角标 / 血量胶囊宿主）与副标题行（chip 与溢出删减、完整提示、工具条）；
//! - `hand`：对手手牌分区（计数 / 调度标签 / 逐张来源 · 回合 · 久持）；
//! - `guess`：牌库推测段（推测行 / 导入卡组行）与「推算不可靠」告警；
//! - `lists`：牌库已知、传说组提示、已使用、衍生 / 召唤。
//!
//! HUD 区块（奥秘 / 持续物 / 入场序 / 墓地 / 血量胶囊）由 `hud` 提供，计数徽章由 `badges` 提供，工具条与弹层由
//! `tools` 提供，告警行复用 `deck::AlertLine`；本面板负责这些组件的插入顺序。
//!
//! # 更新粒度
//!
//! 每个列表使用带键 `<For>`（行键
//! 序列）与行级 Memo（按行键取本行 VM），见 [`keyed_rows`]；行键保留时复用节点，行键增删时只处理对应行
//! 的挂载或卸载。行内容变化由 tachys 按值更新。面板不启用（全屏层 `overlay.panels.opp` 关闭，或本窗口属于
//! 其他面板的独立窗）时正文不挂载，不持续构建隐藏面板的行。
//!
//! # 展示与属性职责
//!
//! - 副标题 chip 的溢出删减挪到 `requestAnimationFrame` 里量（面板落位 / 宽度由 `layout` 写好之后）；
//! - 卡图背景同步写入，与 `CardRow` 共用卡图逻辑；
//! - 推测行与衍生行的单句提示分别写入两条通道：`data-tip` 经行根透传，原生 `title` 走
//!   `CardRowData.tip`，因为行根的 `title` 由 `CardRow` 自己设置。

mod guess;
mod hand;
pub(in crate::overlay) use hand::{
    hand_buff_tips, hand_cost_tip, hand_generation_stats_tip, hand_intel_rows, hidden_hand_cost,
};
mod header;
mod lists;

use hm_contract::deck_panel::PanelAlertVM;
use hm_contract::ipc::CounterSide;
use hm_contract::opp_panel::{OppHandSource, OppPanelSectionsVM, OppPanelVM};
use hm_contract::types::{OppHandCardVM, PossibleCardVM, UiText};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use self::guess::GuessSection;
use self::hand::HandSection;
use self::header::OppHeader;
use self::lists::{
    KnownSection, LegendaryBucketsSection, PackageSection, PlayedSection, SummonedSection,
};
use super::badges::CounterBadges;
use super::ctx::{
    overlay_card_row, panel_root_class, premium_u8, row_style, times, use_overlay, OverlayCtx,
    PanelName, RowExtra,
};
use super::deck::sections::{SecKind, SectionHost};
use super::deck::AlertLine;
use super::hud::{PlayOrderSection, SecretsSection, Side};
use super::layout::{bind_panel, request_refit};
use super::tools::PanelToolPops;
use crate::components::card_row::card_id_opt;
use crate::i18n::Tr;
use crate::overlay::frame::OvlOpp as OppVM;

/// 公开的抽牌或取回效果。
pub(super) fn hand_drawer_tip(tr: Tr, card: &OppHandCardVM) -> Option<(String, String)> {
    let name = card
        .drawer_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .or_else(|| card.drawer_card_id.as_deref().filter(|id| !id.is_empty()))?;
    let (label, template) = if card.source_kind == OppHandSource::Recovered {
        ("overlay.oppHandRecovered", "overlay.recoveredFrom")
    } else {
        ("overlay.oppHandDrawn", "overlay.drawnBy")
    };
    Some((tr.get(label), tr.fmt(template, &[("name", name)])))
}

pub(super) fn unknown_hand_card_name(tr: Tr, card: &OppHandCardVM) -> Option<String> {
    if let Some(key) = card.hidden_name_key.as_deref().filter(|k| !k.is_empty()) {
        return Some(tr.get(key));
    }
    if let Some(rarity) = hand_rarity_label(tr, card) {
        let key = match card.known_card_type.as_deref() {
            Some("MINION") => "overlay.rarityMinion",
            None => "overlay.rarityCard",
            _ => "",
        };
        if !key.is_empty() {
            return Some(tr.fmt(key, &[("rarity", &rarity)]));
        }
    }
    let key = match card.known_card_type.as_deref() {
        Some("SPELL") => "overlay.oppHandUnknownSpell",
        Some("MINION") => "overlay.oppHandUnknownMinion",
        Some("WEAPON") => "overlay.oppHandUnknownWeapon",
        Some("LOCATION") => "overlay.oppHandUnknownLocation",
        Some("HERO") => "overlay.oppHandUnknownHero",
        _ => match card.icebelt_draw? {
            hm_contract::types::IcebeltDrawHint::NonMinion => "overlay.icebeltNonMinion",
            hm_contract::types::IcebeltDrawHint::PairContainsNonMinion => "overlay.icebeltPair",
        },
    };
    Some(tr.get(key))
}

pub(super) fn hand_creator_tip(tr: Tr, card: &OppHandCardVM, name: &str) -> (String, String) {
    let (label, description) = if card.creator_transformed == Some(true) {
        ("overlay.transformation", "overlay.transformedBy")
    } else {
        ("legend.mark.created", "overlay.createdBy")
    };
    (tr.get(label), tr.fmt(description, &[("name", name)]))
}

pub(super) fn hand_rarity_label(tr: Tr, card: &OppHandCardVM) -> Option<String> {
    let key = match card.known_rarity.as_deref()? {
        "COMMON" => "analysis.rarity.common",
        "RARE" => "analysis.rarity.rare",
        "EPIC" => "analysis.rarity.epic",
        "LEGENDARY" => "analysis.rarity.legendary",
        _ => return None,
    };
    Some(tr.get(key))
}

pub(super) fn rune_names(tr: Tr, mask: u8) -> String {
    let names: Vec<_> = [
        (1, "pop.pool_blood"),
        (2, "pop.pool_frost"),
        (4, "pop.pool_unholy"),
    ]
    .into_iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, key)| tr.get(key))
    .collect();
    if names.is_empty() {
        tr.get("pop.anyRune")
    } else {
        names.join(" + ")
    }
}

pub(super) fn hand_effect_tips(tr: Tr, card: &OppHandCardVM, rows: &mut Vec<(String, String)>) {
    rows.extend(icebelt_draw_tip(tr, card));
    if let Some(mask @ 1..=7) = card.scion_runes {
        rows.push((tr.get("deck.runes"), rune_names(tr, mask)));
    }
    if let Some(cost @ 1..=10) = card.cheese_summon_cost {
        rows.push((tr.get("overlay.cheeseSummonCost"), cost.to_string()));
    }
}

pub(super) fn icebelt_draw_tip(tr: Tr, card: &OppHandCardVM) -> Option<(String, String)> {
    let key = match card.icebelt_draw? {
        hm_contract::types::IcebeltDrawHint::NonMinion => "overlay.icebeltConfirmedTip",
        hm_contract::types::IcebeltDrawHint::PairContainsNonMinion => "overlay.icebeltPairTip",
    };
    Some((tr.get("overlay.icebeltMagi"), tr.get(key)))
}

/// 对手面板各区块的 flex `order`：与 `overlay.css` 的类级 order 同一坐标系，同档内按
/// DOM 先后；各节点使用内联 `order` 指定档位。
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
/// 根节点的 `style` 归落位引擎（[`bind_panel`]），本组件不写；显隐类经 [`panel_root_class`]（全屏层看
/// `overlay.panels.opp`、独立窗看 `?panel=`，再叠热键收起）。
#[component]
pub(crate) fn OppPanel() -> AnyView {
    let ctx = use_overlay();
    let solo = ctx.solo == Some(PanelName::Opp);
    let root = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Opp, root, true);

    // 仅在所属面板启用且有对手数据时构建内容；
    // 全屏层显隐取宿主 panels.opp；独立窗由 panel_live 判断所属面板。
    let live = crate::state::memo(move |_| {
        ctx.panel_live(PanelName::Opp) && ctx.frame.opp.with(Option::is_some)
    });
    // 根与职业点的 `data-klass` 来自对手职业，缺省用空串；面板不跟帧时保留上一值，
    // 从未跟帧时不写该属性。
    let klass = crate::state::memo(move |prev: Option<&Option<String>>| {
        klass_step(live.get(), prev, || {
            ctx.frame
                .opp
                .with(|o| o.as_ref().map(|o| o.klass.clone().unwrap_or_default()))
        })
    });
    let alerts = crate::state::memo(move |_| {
        if !live.get() {
            return Vec::new();
        }
        // 卡组面板看不见时接手整局告警：独立对手窗/ 全屏层卡组面板被热键收起
        let ingest = solo || (ctx.solo.is_none() && ctx.ui.panel_hidden_by_hotkey(PanelName::Deck));
        ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .map(|p| opp_alerts(p, ingest))
                .unwrap_or_default()
        })
    });
    // 内容高度可能因区块、行数或告警变化而改变，需请求正文缩放适配。
    let shape = crate::state::memo(move |_| {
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
        s.buckets_mode = ctx.frame.settings.with(|set| {
            set.as_ref().map_or(
                hm_contract::types::OppArenaLegendaryBucketsMode::default(),
                |set| set.opp_show_arena_legendary_buckets,
            )
        });
        s.live = true;
        s
    });
    let folds = crate::state::memo(move |_| {
        ctx.ui.folds.with(|m| {
            let mut mine: Vec<(String, bool)> = m
                .iter()
                .filter(|(k, _)| {
                    k.starts_with("oppBucket:")
                        || matches!(
                            k.as_str(),
                            "oppHand"
                                | "oppPlayed"
                                | "oppKnown"
                                | "oppGuess"
                                | "oppPackage"
                                | "oppSummoned"
                                | "secrets"
                                | "fxOpp"
                                | "voidOpp"
                                | "godfreyOpp"
                                | "poOpp"
                        )
                })
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            crate::pages::sort_by(&mut mine, |a, b| a.cmp(b));
            mine
        })
    });
    crate::state::fx(move |_| {
        crate::state::track_value(&shape);
        crate::state::track_value(&folds);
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
            <div
                class="panel-body"
                id="opp-body"
                data-fold-hand=move || ctx.ui.collapsed("oppHand").then_some("1")
                data-fold-played=move || ctx.ui.collapsed("oppPlayed").then_some("1")
                data-fold-known=move || ctx.ui.collapsed("oppKnown").then_some("1")
                data-fold-guess=move || ctx.ui.collapsed("oppGuess").then_some("1")
                data-fold-package=move || ctx.ui.collapsed("oppPackage").then_some("1")
                data-fold-summoned=move || ctx.ui.collapsed("oppSummoned").then_some("1")
                on:scroll=move |_| super::hit::opponent_body_scrolled()
            >
                {body}
            </div>
            <CounterBadges side=CounterSide::Opp />
            <OppFooter live=live />
            <div class="resize-grip" aria-hidden="true">
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-resize"></use>
                </svg>
            </div>
        </div>
    }
    .into_any()
}

/// 正文插入顺序：奥秘 → 手牌 → 持续物宿主 → 入场序 → 牌库已知 → 牌库推测 → 传说组 →
/// 已使用 → 衍生 / 召唤 → 墓地宿主。视觉顺序由节点 `order` 决定：告警 → 奥秘 → 手牌 → 已使用 → 牌库 →
/// 衍生 → 持续物 → 入场序 → 墓地。
#[component]
fn OppBody() -> impl IntoView {
    let ctx = use_overlay();
    let on = move |pick: fn(&OppPanelSectionsVM) -> bool| {
        crate::state::memo(move |_| section_on(ctx, pick))
    };
    let secrets_on = on(|s| s.secrets);
    let effects_on = on(|s| s.effects);
    let play_order_on = on(|s| s.play_order);
    let guess_on = on(|s| s.guess);
    let grave_on = on(|s| s.grave);

    // 奥秘与入场序的内联 order 经组件属性
    // 透传到 HUD 区块根，保持与正文其余区块相同的排序坐标系。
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
    // 墓地 / 持续物走卡组面板同一个常驻宿主：宿主节点恒在、空时 CSS 折
    // 0 高，区块内容由 HUD 组件按自己的数据更新，不连累面板其余部分
    view! {
        {secrets}
        <HandSection />
        <SectionHost kind=SecKind::Effects side=Side::Opp order=order::BOARD live=effects_on />
        <SectionHost kind=SecKind::Void side=Side::Opp order=order::BOARD live=effects_on />
        <SectionHost kind=SecKind::Godfrey side=Side::Opp order=order::BOARD live=effects_on />
        {play_order}
        <KnownSection />
        {guess}
        <LegendaryBucketsSection />
        <PackageSection />
        <PlayedSection />
        <SummonedSection />
        <SectionHost kind=SecKind::Grave side=Side::Opp order=order::GRAVE live=grave_on />
    }
}

/// `#opp-footer`：对手牌库剩余与手牌数胶囊 + 一键复制对手已知卡组码按钮。
#[component]
fn OppFooter(live: Memo<bool>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let info = crate::state::memo(move |_| {
        if !live.get() {
            return None;
        }
        ctx.frame.opp.with(|opp| {
            let o = opp.as_ref()?;
            let can_copy = !o.played.is_empty() || !o.deck.is_empty() || !o.deck_known.is_empty();
            let show = o.deck_count > 0 || o.hand_size > 0 || can_copy;
            if !show {
                return None;
            }
            Some((
                format!(
                    "{} {} · {} {}",
                    tr.get("overlay.deck"),
                    o.deck_count,
                    tr.get("overlay.hand"),
                    o.hand_size
                ),
                can_copy,
            ))
        })
    });
    let has_footer = crate::state::memo(move |_| info.with(Option::is_some));
    crate::state::fx(move |_| {
        crate::state::track_value(&has_footer);
        request_refit(PanelName::Opp);
    });
    view! {
        <div class="panel-footer" id="opp-footer">
            {move || {
                info.get().map(|(text, can_copy)| {
                    super::ctx::footer_deck_recap(
                        text,
                        can_copy.then(|| ("opp", tr.get("decklib.copy"))),
                    )
                })
            }}
        </div>
    }
}

/// 宿主给的区块显隐（`OppPanelVM.sections`）里的一项；首帧前 / 宿主没给对手面板 VM 时按关。
fn section_on(ctx: OverlayCtx, pick: impl FnOnce(&OppPanelSectionsVM) -> bool) -> bool {
    ctx.frame
        .opp_panel
        .with(|p| p.as_ref().is_some_and(|p| pick(&p.sections)))
}

/// 对手面板告警将宿主给出的两段按顺序拼接，不重新排序。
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
    buckets: Vec<usize>,
    buckets_mode: hm_contract::types::OppArenaLegendaryBucketsMode,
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
            buckets: o
                .arena_legendary_buckets
                .iter()
                .flatten()
                .map(|b| b.cards.len())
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

/// 按下标构造占位键；手牌调用方随后逐项替换为真实实体编号，不以这些占位键追踪手牌身份。
pub(super) fn index_keys(len: usize) -> Vec<RowKey> {
    row_keys(std::iter::repeat_n("", len))
}

/// 列表的两级更新：带键 `<For>`——键序列变了只增删 / 挪动变化的那几行（对手抽一张 =
/// 末尾加一行、打出一张 = 卸那一行），不整段新建 + 卸旧；每行一个行级 Memo（按行键找到本帧下标、`pick` 取本行数据），
/// 内容变了只原位重建那一行（tachys 按值比对，只写变了的文本 / 属性）。行闭包订阅字典：`CardRow` 体内的品质卡名提示与
/// 标记说明随换语言换新（组件体本身不跟踪信号）。行视图一律 `.into_any()`。
type RowMaker = Box<dyn Fn(RowKey) -> Box<dyn Fn() -> Option<AnyView> + Send + Sync> + Send + Sync>;

#[inline(never)]
fn keyed_rows_shell(keys: Memo<Vec<RowKey>>, make: RowMaker) -> AnyView {
    (move || {
        keys.get()
            .into_iter()
            .map(|k| {
                let render = make(k);
                (move || render()).into_any()
            })
            .collect::<Vec<AnyView>>()
    })
    .into_any()
}

fn keyed_rows<T, V>(
    tr: Tr,
    keys: Memo<Vec<RowKey>>,
    pick: impl Fn(usize) -> Option<T> + Copy + Send + Sync + 'static,
    row: fn(Tr, &T) -> V,
) -> AnyView
where
    T: Clone + PartialEq + Send + Sync + 'static,
    V: IntoView + 'static,
{
    keyed_rows_shell(
        keys,
        Box::new(move |k| {
            let data = crate::state::memo(move |_| {
                let ix = keys.with(|ks| ks.iter().position(|x| *x == k))?;
                pick(ix)
            });
            Box::new(move || {
                let _dict = tr.tracked();
                data.with(|d| d.as_ref().map(|d| row(tr, d).into_any()))
            })
        }),
    )
}

/// 宿主文案（`UiText`）取词插值；对手面板的文案不含本地化数值，语言参数不用。
fn ui(tr: Tr, text: &UiText) -> String {
    crate::ui_text::render(tr, text, "")
}

/// 生成牌候选池通过 `data-possible-pool` 标识供联动描边使用；空池不写锚点，候选本身不进入 DOM，
/// 联动描边按行身份回查当前帧（[`anchor_pool`]）。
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
                .find(|c| c.entity_id == id)?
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

/// `data-klass` 记忆步：不跟帧时保留旧值且不读本帧；跟帧时调用 `read`。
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

    /// 接手整局告警时，宿主 `ingestAlerts` 按原序接入对手面板；不接手时不重复这些告警。
    /// 本例检查三条宿主告警的顺序与首条严重度，不在前端重新排序。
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

    /// 宿主 `OppPanelVM.alerts` 接在整局告警之后；不接手整局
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

    /// 面板不跟帧时，`data-klass` 保留旧值，不调用本帧读取函数。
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

    fn possible(ids: &[&str]) -> Vec<PossibleCardVM> {
        ids.iter()
            .map(|id| PossibleCardVM {
                card_id: (*id).to_owned(),
                name: format!("{id}名"),
                cost: 1,
                ..PossibleCardVM::default()
            })
            .collect()
    }

    /// 候选池非空时才写锚点。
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
                    entity_id: 41,
                    possible_cards: Some(possible(&["P1", "P2"])),
                    ..OppHandCardVM::default()
                },
                OppHandCardVM {
                    entity_id: 42,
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
                rarity: None,
                ..hm_contract::types::OppCardVM::default()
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
