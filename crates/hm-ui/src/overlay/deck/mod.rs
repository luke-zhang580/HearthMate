//! O-01 构筑卡组面板（`#deck-panel`）与独立卡组窗（`?panel=deck`）：WASM 批 4，包 w4-deck。
//!
//! TS 来源：`overlayConstructed/{deck,deckKnown,sections,state,ui}.ts`、`overlayHud.ts` 640–777（回合行 / 回合秒表）与
//! 1539–1650（底栏思考 / 今日胶囊）、`overlay.ts` 838–1011 里等待卡 / 无卡组卡的**内容**（阶段判定读宿主
//! `OverlayVM.phase` / `.solo.deckPhase`）。DOM / 类名 / `data-*` / 内联 `order` 与 TS 构建逐节点一致，CSS 零改动。
//!
//! # 数据口径
//!
//! 只读宿主 VM（`DeckVM` + 行上的 `drawOdds` / `meta` / `linked` / `hidden` / `depleted`、`DeckPanelVM` 的告警 / 今日 /
//! 思考、`OverlayVM` 的阶段与 `panels.secretsInDeck`），不在前端重算宿主口径；留在渲染层的只有 TS 本来就在 DOM 侧做的
//! 几件：行内固定格式（`×n` / 污染时的 `≤n`、概率悬停的两枚固定标签、胜率行拼接次序、`.linked` 行的「卡组联动」）、
//! 折叠态、区块顺序（`DECK_ORDER`）、副标题 chip 的宽度删减、回合秒表（墙钟）。
//!
//! # 更新粒度（台账批 4 ⚑：帧应用 p95 ≤ 2 ms、每帧 DOM 变更数 ≤ TS）
//!
//! TS 的结构 / 数值两级指纹 + `patchDeckPanelValues` 在细粒度信号下改写成：
//! - **结构 Memo**（[`DeckShape`]：主列表可见行的下标、手牌张数、已知牌段长度、备牌组、衍生 / 未知）——它变了对应列表
//!   按键增删（带键 `<For>`：只增删 / 挪动变了的那几行，不整段新建 + 卸旧，w4-parity-audit-b §8 R1）；
//! - **行级 Memo**（每行一份 `CardRowData`，内容不变不通知）——结构没变时只有数据变了的那几行原位重建，tachys 按值比较，
//!   只改真正变了的文本 / 属性（TS 的原位 patch 每帧对每行都写 `textContent`）。
//!
//! 面板不可见（全屏层 `overlay.panels.deck` 为假、或本窗口是别的独立面板窗）时 TS 不跑 `renderDeckPanel`，DOM 停在最后一次；
//! 这里同口径：全部内容 Memo 经 [`follow`] 在不可见时沿用上一次的值（不订阅帧子树、不写 DOM），HUD 区块不可见时卸下。
//!
//! # 壳与别包的接口
//!
//! 面板根节点交 w4-frame 的 `bind_panel`（本包不在根上写 `style`）；显隐类走壳的 `panel_root_class`。内嵌
//! `<PanelTools/>` / `<PanelToolPops/>`（w4-tools）、`<CounterBadges/>`（w4-badges）、我方 HUD 区块（w4-opp-b），插入点与
//! TS `overlay.html` + `deck.ts` 的 append 顺序一致。[`AlertLine`] 给对手 / 战棋面板复用，[`sections::SectionHost`]
//! 给对手面板复用（墓地 / 持续物常驻宿主）。

mod footer;
mod hand;
mod header;
mod known;
mod rows;
pub(crate) mod sections;
mod turn;
mod waiting;

use std::collections::HashMap;

use hm_contract::deck_panel::PanelAlertVM;
use hm_contract::ipc::CounterSide;
use hm_contract::overlay::{overlay_fold_family, OverlayFoldKey};
use hm_contract::types::StatusTone;
use leptos::prelude::*;

use super::badges::CounterBadges;
use super::ctx::{memo_step, panel_root_class, panel_visible, use_overlay, OverlayCtx, PanelName};
use super::hud::{install_grave_reset, Side};
use super::layout::{bind_panel, request_refit};
use super::tools::PanelToolPops;
use crate::overlay::frame::OvlDeck as DeckVM;
use crate::ui_text;

use self::footer::DeckFooter;
use self::hand::HandSection;
use self::header::{header_memo, DeckSubRow, DeckTitleRow};
use self::known::KnownSection;
use self::rows::{Gained, MainRows, Sideboards};
use self::sections::{SecKind, SectionHost, StageSections};
use self::turn::TurnLine;
use self::waiting::WaitingCard;

/// 卡组面板各子组件共用的句柄（全是 `Copy`，W-11）。
#[derive(Clone, Copy)]
pub(super) struct DeckEnv {
    /// 悬浮层窗口上下文（帧子树 Memo、取词、渲染层状态）
    pub ctx: OverlayCtx,
    /// 本面板此刻跟帧：全屏层看 `overlay.panels.deck`，独立卡组窗有帧即真，别的独立面板窗恒假
    pub live: Memo<bool>,
    /// 本窗口是卡组面板的独立窗（透传给 HUD 区块）
    pub solo: bool,
}

/// 面板不可见时冻结的 Memo：可见时照常计算（内容不变不通知），不可见时沿用上一次的值、也不订阅 `f` 读的帧子树
/// （TS：面板隐藏 / 在独立窗 / 战棋局 / 选秀期 `renderDeckPanel` 不跑，DOM 停在最后一次）。从未可见过时是缺省值
/// （TS 从没渲染过的节点就是 `overlay.html` 里的空壳）。
///
/// `Memo::new_owning`：reactive_graph 0.2.14 `computed/memo.rs` 220–228（回调拿走上一次的值，返回「新值 + 是否变了」）。
pub(super) fn follow<T>(live: Memo<bool>, f: impl Fn() -> T + Send + Sync + 'static) -> Memo<T>
where
    T: PartialEq + Default + Send + Sync + 'static,
{
    Memo::new_owning(move |prev: Option<T>| {
        if !live.get() {
            return (prev.unwrap_or_default(), false);
        }
        let next = f();
        let changed = prev.as_ref() != Some(&next);
        (next, changed)
    })
}

/// 行级窄订阅（r15-ovl-perf-rows）：同 [`follow`] 在面板不可见时冻结（不订阅帧子树），值是整份卡组投影里本行的那一片。
/// `pick` 在借用上取片，与上一次相等就原样留下（不克隆、不通知，下游的行 Memo 不重算），不等才克隆一份（[`memo_step`]，
/// 与帧子树记忆同口径）。改前每行 `deck.with(|d| 整行重拼字符串 + 比较)`：卡组里任何一处变了（手牌、已知牌、别的行），
/// 每一行都把卡名 / 概率悬停 / 胜率行重拼一遍；改后只有本行那一片真的变了才重拼。
pub(super) fn follow_slice<T>(
    env: DeckEnv,
    pick: impl Fn(&DeckVM) -> Option<&T> + Send + Sync + 'static,
) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let DeckEnv { ctx, live, .. } = env;
    Memo::new_owning(move |prev: Option<Option<T>>| {
        if !live.get() {
            return (prev.flatten(), false);
        }
        ctx.frame
            .deck
            .with(|d| memo_step(prev, d.as_ref().and_then(&pick)))
    })
}

/// 卡组面板的结构（TS `deckStructureSlice` 里决定「整建」的那部分；张数 / 概率 / 文案这类数值走行级 Memo）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct DeckShape {
    /// 主列表有牌（`deck.cards` 非空）：否则正文出「未识别卡组」占位（TS `!deck || deck.cards.length === 0`）
    pub has_cards: bool,
    /// 主列表可见行在 `deck.cards` 里的下标（宿主 `CardVM.hidden` 已按「显示已抽」两档滤过）
    pub main: Vec<usize>,
    /// 我方手牌张数
    pub hand: usize,
    /// 牌库顶 / 底已知牌张数
    pub top: usize,
    pub bottom: usize,
    /// 备牌组的主人卡 id（每组一把折叠钥匙 `spare:<id>`）
    pub spare: Vec<String>,
    /// 衍生 / 洗入分节：专家档出分节标题、衍生牌行数、有没有「未知牌」行
    pub gained: GainedShape,
}

/// 「获得 / 洗入」分节的结构（TS `buildDeckGained`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct GainedShape {
    pub expert: bool,
    pub created: usize,
    pub unknown: bool,
}

/// 从本帧卡组算结构（纯函数，原生单测）。
pub(super) fn deck_shape(deck: Option<&DeckVM>, expert: bool) -> DeckShape {
    let Some(d) = deck else {
        return DeckShape {
            gained: GainedShape {
                expert,
                ..GainedShape::default()
            },
            ..DeckShape::default()
        };
    };
    DeckShape {
        has_cards: !d.cards.is_empty(),
        main: d
            .cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.hidden != Some(true))
            .map(|(i, _)| i)
            .collect(),
        hand: d.hand.as_ref().map_or(0, Vec::len),
        top: d.top_known.len(),
        bottom: d.bottom_known.len(),
        spare: d
            .sideboards
            .iter()
            .map(|g| g.owner_card_id.clone())
            .collect(),
        gained: GainedShape {
            expert,
            created: d.created_cards.len(),
            unknown: d.unknown_count > 0,
        },
    }
}

/// 卡组面板正文用到的折叠族（我方手牌、备牌组、奥秘退路、我方持续物 / 入场序）。
const DECK_FOLD_FAMILIES: [OverlayFoldKey; 5] = [
    OverlayFoldKey::MyHand,
    OverlayFoldKey::Spare,
    OverlayFoldKey::Secrets,
    OverlayFoldKey::FxMine,
    OverlayFoldKey::PoMine,
];

/// 折叠表里卡组面板用到的那几项（按键排好序；Memo 的值）：对手面板的 `fxOpp` / `poOpp` 翻转不让卡组面板重量正文
/// zoom（w4-parity-audit-b §8 R8：此前订阅整张折叠表）。
fn deck_folds(folds: &HashMap<String, bool>) -> Vec<(String, bool)> {
    let mut mine: Vec<(String, bool)> = Vec::new();
    for (key, value) in folds {
        let family = overlay_fold_family(key);
        if DECK_FOLD_FAMILIES.iter().any(|f| f.as_str() == family) {
            // HashMap 的键唯一；按键有序插入与原先的 (String, bool) 排序同序，
            // 不为这个折叠小表单态化整套稳定排序。
            let at = mine.partition_point(|(prev, _)| prev < key);
            mine.insert(at, (key.clone(), *value));
        }
    }
    mine
}

/// 卡组面板（`#deck-panel` 整块）。根节点交 w4-frame 的 `bind_panel` 管 `style`；显隐 / 淡入 / 拖拽态类走壳的
/// `panel_root_class`。`solo` = 本窗口是卡组面板的独立窗。
#[component]
pub(crate) fn DeckPanel(solo: bool) -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let root = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Deck, root, true);
    // 新一局两侧墓地回到展开：卡组面板在每个窗口里恰好常驻一份，复位挂这里（墓地区块可能跨局未挂，#103）
    install_grave_reset();

    // 本窗口里卡组面板跟不跟帧：宿主结论（全屏层 `overlay.panels.deck`、独立卡组窗恒显、别的独立窗恒隐），不叠热键收起
    // （TS 热键收起是渲染之后再藏，`renderDeckPanel` 照跑）
    let live = Memo::new(move |_| {
        ctx.frame.overlay.with(|o| {
            o.as_ref()
                .is_some_and(|vm| panel_visible(ctx.solo, PanelName::Deck, vm))
        })
    });
    // 正文第一次可见之后才建（TS：从没渲染过的面板里只有 overlay.html 的等待卡）；建好后不再拆
    let ever_live =
        Memo::new(move |prev: Option<&bool>| prev.copied().unwrap_or(false) || live.get());
    let env = DeckEnv { ctx, live, solo };

    let shape = follow(live, move || {
        let expert = ctx.frame.expert.get();
        ctx.frame.deck.with(|d| deck_shape(d.as_ref(), expert))
    });
    let has_cards = Memo::new(move |_| shape.with(|s| s.has_cards));
    let main_keys = Memo::new(move |_| shape.with(|s| s.main.clone()));
    let hand_n = Memo::new(move |_| shape.with(|s| s.hand));
    let top_n = Memo::new(move |_| shape.with(|s| s.top));
    let bottom_n = Memo::new(move |_| shape.with(|s| s.bottom));
    let spare_keys = Memo::new(move |_| shape.with(|s| s.spare.clone()));
    let gained = Memo::new(move |_| shape.with(|s| s.gained));

    let alerts = follow(live, move || {
        ctx.frame
            .deck_panel
            .with(|p| p.as_ref().map(|p| p.alerts.clone()).unwrap_or_default())
    });
    let header = header_memo(env);

    // 结构变了（行集合 / 区块出没 / 本面板的折叠翻转）排一次正文 zoom 适配（TS 整建后 `enqueueZoom(deckPanel, dirty)`）
    let folds = Memo::new(move |_| ctx.ui.folds.with(deck_folds));
    Effect::new(move |_| {
        crate::state::track_value(&shape);
        crate::state::track_value(&alerts);
        crate::state::track_value(&folds);
        request_refit(PanelName::Deck);
    });

    let klass = move || header.with(|h| h.as_ref().map(|h| h.klass.clone()));
    let body = move || {
        ever_live.get().then(|| {
            let main = move || {
                if has_cards.get() {
                    view! {
                        <MainRows env=env keys=main_keys/>
                        <KnownSection env=env top=true count=top_n/>
                        <KnownSection env=env top=false count=bottom_n/>
                        <Sideboards env=env keys=spare_keys/>
                        <Gained env=env shape=gained/>
                    }
                    .into_any()
                } else {
                    // TS `buildDeckBody` 的无卡组分支：占位行（DECK_ORDER.placeholder = -2）
                    view! { <div class="placeholder" style:order="-2">{tr.t("overlay.noDeck")}</div> }
                        .into_any()
                }
            };
            view! {
                <StageSections env=env/>
                <HandSection env=env count=hand_n/>
                {main}
                <SectionHost
                    kind=SecKind::Grave
                    side=Side::Mine
                    solo=solo
                    order="8"
                    live=live
                />
            }
        })
    };

    view! {
        <div id="deck-panel" class=panel_root_class(PanelName::Deck, "") data-klass=klass node_ref=root>
            <div class="panel-header">
                <DeckTitleRow header=header/>
                <DeckSubRow env=env header=header/>
            </div>
            <PanelToolPops panel=PanelName::Deck/>
            <TurnLine env=env/>
            <AlertLine id="deck-alert" alerts=alerts/>
            <div class="panel-body" id="deck-body">
                <WaitingCard env=env/>
                {body}
            </div>
            <CounterBadges side=CounterSide::Mine/>
            <DeckFooter env=env/>
            <div class="resize-grip" aria-hidden="true">
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-resize"></use>
                </svg>
            </div>
        </div>
    }
    .into_any()
}

/* ───────────────────────── 告警行（三面板同形） ───────────────────────── */

/// 告警行的一次渲染结果（TS `ui.ts` 的 `renderAlertLine` 写进 DOM 的东西）。
#[derive(Clone, Debug, PartialEq, Default)]
struct AlertView {
    /// 有告警：去掉 `.hidden`
    shown: bool,
    /// `data-state`：最紧要一条的六态名（空集合时摘掉）
    state: Option<&'static str>,
    /// `.ic` 里 `<use>` 的 symbol id（TS 首次有告警才补 `<use>`，之后空集合也不删）
    icon: Option<&'static str>,
    /// `.txt`：最紧要一条的整句
    text: String,
    /// `.more`：`+n`（只有一条时空串）
    more: String,
    /// `data-tip` + `title`：全部文案以 ` · ` 连接（TS 空集合时不动它，沿用上一次）
    tip: Option<String>,
}

/// 六态 → `data-state`（`StatusTone` 的线上名，同 TS `AlertState`）。
const fn alert_state(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Ok => "ok",
        StatusTone::Info => "info",
        StatusTone::Warn => "warn",
        StatusTone::Err => "err",
        StatusTone::Unknown => "unknown",
    }
}

/// 六态 → 图标（TS `ALERT_ICON`）。
const fn alert_icon(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Ok => "i-ok-f",
        StatusTone::Info => "i-info-f",
        StatusTone::Warn => "i-warn-f",
        StatusTone::Err => "i-err-f",
        StatusTone::Unknown => "i-unknown",
    }
}

/// TS `renderAlertLine`：宿主已按紧要程度排好（`DeckPanelVM.alerts` 文档），第一条上行、其余计入「+n」。
fn alert_view(prev: Option<&AlertView>, items: &[(StatusTone, String)]) -> AlertView {
    let Some((tone, text)) = items.first() else {
        return AlertView {
            icon: prev.and_then(|p| p.icon),
            tip: prev.and_then(|p| p.tip.clone()),
            ..AlertView::default()
        };
    };
    let joined = items
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    AlertView {
        shown: true,
        state: Some(alert_state(*tone)),
        icon: Some(alert_icon(*tone)),
        text: text.clone(),
        more: if items.len() > 1 {
            format!("+{}", items.len() - 1)
        } else {
            String::new()
        },
        tip: (!joined.is_empty()).then_some(joined),
    }
}

/// 告警行（`.alert-line` > `svg.ic` + `.txt` + `.more`）：卡组 / 对手 / 战棋三面板同形，w4-opp-a / w5-bg 复用。
/// 节点常驻（TS `overlay.html` 里就有），空集合时挂 `.hidden`；`id` 是各面板的 `#deck-alert` / `#opp-alert` / `#bg-alert`。
#[component]
pub(crate) fn AlertLine(
    /// 节点 id
    id: &'static str,
    /// 本帧告警（宿主已排好序）
    #[prop(into)]
    alerts: Signal<Vec<PanelAlertVM>>,
) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let line = Memo::new_owning(move |prev: Option<AlertView>| {
        let items: Vec<(StatusTone, String)> = ctx.frame.lang.with(|lang| {
            alerts.with(|list| {
                list.iter()
                    .map(|a| (a.tone, ui_text::render(tr, &a.text, lang)))
                    .collect()
            })
        });
        let next = alert_view(prev.as_ref(), &items);
        let changed = prev.as_ref() != Some(&next);
        (next, changed)
    });
    let class = move || {
        if line.with(|l| l.shown) {
            "alert-line"
        } else {
            "alert-line hidden"
        }
    };
    let state = move || line.with(|l| l.state);
    let tip = move || line.with(|l| l.tip.clone());
    let icon = move || {
        line.with(|l| l.icon).map(|icon| {
            let href = format!("#{icon}");
            view! { <use href=href></use> }
        })
    };
    view! {
        <div class=class id=id data-state=state data-tip=tip title=tip>
            <svg class="ic" aria-hidden="true">{icon}</svg>
            <span class="txt">{move || line.with(|l| l.text.clone())}</span>
            <span class="more">{move || line.with(|l| l.more.clone())}</span>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::types::{CardVM, CreatedCardVM, OwnHandCardVM, SideboardGroupVM};

    use super::*;

    fn card(id: &str, remaining: i64, hidden: bool) -> CardVM {
        CardVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            remaining,
            initial: 2,
            hidden: hidden.then_some(true),
            ..CardVM::default()
        }
    }

    /// overlayDeckDom「灰显 / 隐藏两档」的结构半边：隐藏档（宿主标 `hidden`）的行不进主列表，灰显档留在原位。
    #[test]
    fn shape_skips_hidden_rows_and_counts_sections() {
        let deck = DeckVM {
            cards: vec![card("A", 2, false), card("B", 0, true), card("C", 1, false)],
            hand: Some(vec![OwnHandCardVM::default(), OwnHandCardVM::default()]),
            sideboards: vec![SideboardGroupVM {
                owner_card_id: "ETC_080".to_owned(),
                ..SideboardGroupVM::default()
            }],
            created_cards: vec![CreatedCardVM::default()],
            unknown_count: 1,
            ..DeckVM::default()
        };
        let s = deck_shape(Some(&deck), false);
        assert!(s.has_cards);
        assert_eq!(s.main, vec![0, 2]);
        assert_eq!(s.hand, 2);
        assert_eq!(s.spare, vec!["ETC_080".to_owned()]);
        assert_eq!(
            s.gained,
            GainedShape {
                expert: false,
                created: 1,
                unknown: true
            }
        );
        // 无卡组：只留模式（衍生分节的标题看它），正文走占位分支
        let none = deck_shape(None, true);
        assert!(!none.has_cards);
        assert!(none.main.is_empty());
        assert!(none.gained.expert);
        // 有卡组对象但主列表为空：同样是占位分支（TS `deck.cards.length === 0`）
        assert!(!deck_shape(Some(&DeckVM::default()), false).has_cards);
    }

    /// overlayIngestAlertDom「告警行露出 / 恢复后收起」+ ui.ts `renderAlertLine` 的 DOM 写法。
    #[test]
    fn alert_view_follows_render_alert_line() {
        let empty = alert_view(None, &[]);
        assert_eq!(
            empty,
            AlertView::default(),
            "从没告警过：节点保持 overlay.html 的空壳"
        );

        let items = vec![
            (StatusTone::Err, "日志读取异常".to_owned()),
            (StatusTone::Unknown, "打出序列被截断".to_owned()),
        ];
        let shown = alert_view(None, &items);
        assert!(shown.shown);
        assert_eq!(shown.state, Some("err"));
        assert_eq!(shown.icon, Some("i-err-f"));
        assert_eq!(shown.text, "日志读取异常");
        assert_eq!(shown.more, "+1");
        assert_eq!(shown.tip.as_deref(), Some("日志读取异常 · 打出序列被截断"));

        let single = alert_view(None, &items[1..]);
        assert_eq!(single.state, Some("unknown"));
        assert_eq!(single.icon, Some("i-unknown"));
        assert_eq!(single.more, "");

        // 恢复：收起、摘 data-state、清空文字；图标与 tip 沿用上一次（TS 不动它们）
        let gone = alert_view(Some(&shown), &[]);
        assert!(!gone.shown);
        assert_eq!(gone.state, None);
        assert_eq!(gone.text, "");
        assert_eq!(gone.more, "");
        assert_eq!(gone.icon, Some("i-err-f"));
        assert_eq!(gone.tip, shown.tip);
    }

    /// §8 R8：refit 只跟卡组面板用到的折叠键（含备牌组的动态键 `spare:<id>`），对手面板的键不算；结果按键排序（Memo
    /// 比较与 HashMap 遍历序无关）。
    #[test]
    fn deck_folds_keep_only_this_panels_keys() {
        let folds: HashMap<String, bool> = [
            ("fxOpp", true),
            ("poOpp", false),
            ("myHand", true),
            ("spare:ETC_080", false),
            ("secrets", true),
            ("poMine", false),
            ("fxMine", true),
            ("spareX", true),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let mine = deck_folds(&folds);
        let got: Vec<(&str, bool)> = mine.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(
            got,
            [
                ("fxMine", true),
                ("myHand", true),
                ("poMine", false),
                ("secrets", true),
                ("spare:ETC_080", false),
            ]
        );
        assert!(deck_folds(&HashMap::new()).is_empty());
    }

    #[test]
    fn deck_folds_order_matches_tuple_sort() {
        let keys = [
            "myHand",
            "spare",
            "spare:ETC_080",
            "spare:z",
            "spare:Z",
            "spare:中",
            "secrets",
            "poMine",
            "fxMine",
            "fxOpp",
            "poOpp",
            "spareX",
            "",
        ];
        for seed in 0..64 {
            let mut folds = HashMap::new();
            for step in 0..keys.len() {
                let i = (step + seed) % keys.len();
                let i = if seed % 2 == 0 { i } else { keys.len() - 1 - i };
                folds.insert(keys[i].to_owned(), (step + seed) % 3 == 0);
            }
            let mut expected: Vec<(String, bool)> = folds
                .iter()
                .filter(|(key, _)| {
                    let family = overlay_fold_family(key);
                    DECK_FOLD_FAMILIES.iter().any(|f| f.as_str() == family)
                })
                .map(|(key, value)| (key.clone(), *value))
                .collect();
            expected.sort();
            assert_eq!(deck_folds(&folds), expected, "seed {seed}");
        }
    }

    #[test]
    fn alert_tone_names_and_icons() {
        assert_eq!(alert_state(StatusTone::Warn), "warn");
        assert_eq!(alert_icon(StatusTone::Warn), "i-warn-f");
        assert_eq!(alert_state(StatusTone::Ok), "ok");
        assert_eq!(alert_icon(StatusTone::Info), "i-info-f");
    }

    /// overlayR5Units「IR-F-12：告警行正文不再按 12 个 UTF-16 单元硬截，截断交给 CSS 按宽度省略」的逻辑半边
    /// （r15-test-ledger G36；`.alert-line` / `.txt` 的 nowrap + ellipsis + min-width:0 那半边是 CSS 源码锁，交
    /// r15-css-locks）：英文三条长告警整句进 `.txt`，tip 是全部文案。
    #[test]
    fn alert_text_is_never_hard_truncated() {
        let en: HashMap<String, String> =
            serde_json::from_str(include_str!("../../../../../locales/en-US.json")).expect("字典");
        for key in [
            "overlay.logIngest",
            "overlay.localUnresolved",
            "overlay.deckModelTainted",
        ] {
            let text = en.get(key).expect("英文字典缺键").clone();
            assert!(
                text.chars().count() > 12,
                "{key} 不超过 12 个字符，用例不作数"
            );
            let v = alert_view(None, &[(StatusTone::Err, text.clone())]);
            assert_eq!(v.text, text, "{key} 被截断了");
            assert_eq!(v.tip.as_deref(), Some(text.as_str()));
        }
        // 中文同理（宿主已按紧要度排好序，最紧要的一条整句进 `.txt`）
        let zh = "本地玩家尚未识别，本局视图可能为空或不可靠".to_owned();
        let v = alert_view(
            None,
            &[
                (StatusTone::Err, zh.clone()),
                (StatusTone::Warn, "追赶丢了事件".to_owned()),
            ],
        );
        assert_eq!(v.text, zh);
        assert_eq!(v.more, "+1");
    }
}
