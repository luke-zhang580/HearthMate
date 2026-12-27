//! 构筑卡组面板 #deck-panel 与独立卡组窗 ?panel=deck。
//!
//! 本包绘制卡组列表、回合行、底栏、等待卡与无卡组占位；
//! 阶段判定读取宿主
//! OverlayVM.phase / solo.deckPhase。
//!
//! # 数据口径
//!
//! 只读宿主 VM（`DeckVM` + 行上的 `drawOdds` / `meta` / `linked` / `hidden` / `depleted`、`DeckPanelVM` 的告警 / 今日 /
//! 思考、OverlayVM 的阶段与 panels.secretsInDeck），不在前端重算；渲染层只负责
//! 几件：行内固定格式（`×n` / 污染时的 `≤n`、概率悬停的两枚固定标签、胜率行拼接次序、`.linked` 行的「卡组联动」）、
//! 折叠态、区块顺序（`DECK_ORDER`）、副标题 chip 的宽度删减、回合秒表（墙钟）。
//!
//! # 更新粒度
//!
//! 结构与数值分别记忆：
//! - **结构 Memo**（[`DeckShape`]：主列表可见行的下标、已知牌段长度、备牌组、衍生 / 未知）——它变了对应列表
//!   按键增删（带键 `<For>`：只增删 / 挪动变了的那几行，不整段新建 + 卸旧）；
//! - **行级 Memo**（每行一份 `CardRowData`，内容不变不通知）——结构没变时只有数据变了的那几行原位重建，tachys 按值比较，
//!   只改真正变了的文本与属性。
//!
//! 面板不可见（全屏层 overlay.panels.deck 为假，或本窗口是别的独立面板窗）时保留最后一次内容；
//! 全部内容 Memo 经 follow 沿用上次值，不订阅帧子树、不写 DOM；HUD 区块不可见时卸下。
//!
//! # 壳与别包的接口
//!
//! 面板根节点交 layout::bind_panel 管理 style；显隐类走壳的 panel_root_class。内嵌
//! `<PanelTools/>` / `<PanelToolPops/>`、`<CounterBadges/>`、我方 HUD 区块，插入点与
//! 按页面骨架的顺序插入。AlertLine 给对手与战棋面板复用，sections::SectionHost
//! 给对手面板复用（墓地 / 持续物常驻宿主）。

mod footer;
mod hand;
mod header;
pub(super) mod known;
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

use crate::state::AnyMemo as Memo;

use super::badges::CounterBadges;
use super::ctx::{memo_step, panel_root_class, use_overlay, OverlayCtx, PanelName};
use super::hud::{install_grave_reset, Side};
use super::layout::{bind_panel, request_refit};
use super::tools::PanelToolPops;
use crate::overlay::frame::OvlDeck as DeckVM;
use crate::ui_text;

use self::footer::DeckFooter;
use self::hand::OwnHand;
use self::header::{header_memo, DeckSubRow, DeckTitleRow};
use self::known::{KnownGroup, KnownSection};
use self::rows::{Gained, MainRows, Sideboards};
use self::sections::{SecKind, SectionHost, StageSections};
use self::turn::TurnLine;
use self::waiting::WaitingCard;

/// 卡组面板各子组件共用的句柄（全是 `Copy`）。
#[derive(Clone, Copy)]
pub(super) struct DeckEnv {
    /// 悬浮层窗口上下文（帧子树 Memo、取词、渲染层状态）
    pub ctx: OverlayCtx,
    /// 本面板此刻跟帧：全屏层看 `overlay.panels.deck`，独立卡组窗有帧即真，别的独立面板窗恒假
    pub live: Memo<bool>,
}

/// 面板不可见时冻结的 Memo：可见时照常计算（内容不变不通知），不可见时沿用上一次的值、也不订阅 `f` 读的帧子树
/// 面板隐藏、移到独立窗、战棋局或选秀期不跟帧时，保留最后一次值；
/// 从未可见时使用缺省值。
///
/// `Memo::new_owning`：reactive_graph 0.2.14 `computed/memo.rs` 220–228（回调拿走上一次的值，返回「新值 + 是否变了」）。
#[inline(never)]
fn follow_boxed<T>(live: Memo<bool>, f: Box<dyn Fn() -> T + Send + Sync>) -> Memo<T>
where
    T: PartialEq + Default + Send + Sync + 'static,
{
    crate::state::memo_owning(move |prev: Option<T>| {
        if !live.get() {
            return (prev.unwrap_or_default(), false);
        }
        let next = f();
        let changed = prev.as_ref() != Some(&next);
        (next, changed)
    })
}

pub(super) fn follow<T>(live: Memo<bool>, f: impl Fn() -> T + Send + Sync + 'static) -> Memo<T>
where
    T: PartialEq + Default + Send + Sync + 'static,
{
    follow_boxed(live, Box::new(f))
}

type DeckSliceFn<T> = Box<dyn Fn(&DeckVM) -> Option<&T> + Send + Sync>;

#[inline(never)]
fn follow_slice_boxed<T>(env: DeckEnv, pick: DeckSliceFn<T>) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let DeckEnv { ctx, live, .. } = env;
    crate::state::memo_owning(move |prev: Option<Option<T>>| {
        if !live.get() {
            return (prev.flatten(), false);
        }
        ctx.frame
            .deck
            .with(|d| memo_step(prev, d.as_ref().and_then(&pick)))
    })
}

pub(super) fn follow_slice<T>(
    env: DeckEnv,
    pick: impl Fn(&DeckVM) -> Option<&T> + Send + Sync + 'static,
) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    follow_slice_boxed(env, Box::new(pick))
}

/// 卡组面板结构：张数、概率、文案等数值走行级 Memo。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct DeckShape {
    /// 主列表有牌；deck.cards 为空时正文显示未识别卡组占位。
    pub has_cards: bool,
    /// 主列表可见行在 `deck.cards` 里的下标（宿主 `CardVM.hidden` 已按「显示已抽」两档滤过）
    pub main: Vec<usize>,
    /// 牌库顶 / 底已知牌张数
    pub top: usize,
    pub bottom: usize,
    /// 备牌组的主人卡 id（每组一把折叠钥匙 `spare:<id>`）
    pub spare: Vec<String>,
    /// 衍生 / 洗入分节：专家档出分节标题、衍生牌行数、有没有「未知牌」行
    pub gained: GainedShape,
}

/// 「获得 / 洗入」分节的结构。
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

/// 卡组面板正文用到的折叠族（备牌组、奥秘退路、我方持续物 / 入场序）。
const DECK_FOLD_FAMILIES: [OverlayFoldKey; 7] = [
    OverlayFoldKey::Spare,
    OverlayFoldKey::Secrets,
    OverlayFoldKey::FxMine,
    OverlayFoldKey::VoidMine,
    OverlayFoldKey::GodfreyMine,
    OverlayFoldKey::PoMine,
    OverlayFoldKey::MyOther,
];

/// 折叠表里卡组面板用到的那几项（按键排好序；Memo 的值）：对手面板的 `fxOpp` / `poOpp` 翻转不让卡组面板重量正文
/// zoom；与本面板无关的折叠键不触发。
fn deck_folds(folds: &HashMap<String, bool>) -> Vec<(String, bool)> {
    let mut mine: Vec<(String, bool)> = folds
        .iter()
        .filter(|(k, _)| {
            let family = overlay_fold_family(k);
            matches!(family, "deckMain" | "deckTop" | "deckBottom" | "ownHand")
                || k.starts_with("spareInline:")
                || DECK_FOLD_FAMILIES.iter().any(|f| f.as_str() == family)
        })
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    crate::pages::sort_by(&mut mine, |a, b| a.cmp(b));
    mine
}

/// 卡组面板 #deck-panel：layout::bind_panel 管理根 style；显隐、淡入、拖拽态类走壳的
/// `panel_root_class`。
#[component]
pub(crate) fn DeckPanel() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let root = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Deck, root, true);
    // 卡组面板在每窗常驻一份，安装两侧墓地跨局复位，不依赖墓地区块是否挂载。
    install_grave_reset();

    // 本窗口里卡组面板跟不跟帧：宿主结论（全屏层 `overlay.panels.deck`、独立卡组窗恒显、别的独立窗恒隐），不叠热键收起
    // 热键收起只隐藏已渲染的面板，不改变内容跟帧条件。
    let live = crate::state::memo(move |_| ctx.panel_live(PanelName::Deck));
    // 正文第一次可见后才建；建好后不再拆。
    let ever_live =
        crate::state::memo(move |prev: Option<&bool>| prev.copied().unwrap_or(false) || live.get());
    let env = DeckEnv { ctx, live };

    let shape = follow(live, move || {
        let expert = ctx.frame.expert.get();
        ctx.frame.deck.with(|d| deck_shape(d.as_ref(), expert))
    });
    let has_cards = crate::state::memo(move |_| shape.with(|s| s.has_cards));
    let cards_len = follow(live, move || {
        ctx.frame
            .deck
            .with(|d| d.as_ref().map_or(0, |d| d.cards.len()))
    });
    let top_n = crate::state::memo(move |_| shape.with(|s| s.top));
    let bottom_n = crate::state::memo(move |_| shape.with(|s| s.bottom));
    let spare_keys = crate::state::memo(move |_| shape.with(|s| s.spare.clone()));
    let gained = crate::state::memo(move |_| shape.with(|s| s.gained));

    let alerts = follow(live, move || {
        ctx.frame
            .deck_panel
            .with(|p| p.as_ref().map(|p| p.alerts.clone()).unwrap_or_default())
    });
    let header = header_memo(env);

    // 行集合、区块出没或本面板折叠翻转时，排一次正文 zoom 适配。
    let folds = crate::state::memo(move |_| ctx.ui.folds.with(deck_folds));
    crate::state::fx(move |_| {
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
                        <super::ctx::FoldHead key="deckMain".into() class="sep zone-head">
                            <span class="sep-label">
                                {move || {
                                    let n = ctx.frame.deck.with(|d| d.as_ref().map_or(0, |d| d.total_remaining));
                                    tr.fmt("overlay.inDeckCount", &[("n", &n.to_string())])
                                }}
                            </span>
                        </super::ctx::FoldHead>
                        <MainRows env=env count=cards_len/>
                        <Sideboards env=env keys=spare_keys/>
                        <Gained env=env shape=gained/>
                    }
                    .into_any()
                } else {
                    // 无卡组时显示占位行，order = DECK_ORDER.placeholder。
                    view! { <div class="placeholder" style:order="-2">{tr.t("overlay.noDeck")}</div> }
                        .into_any()
                }
            };
            view! {
                <StageSections env=env/>
                {main}
                <KnownSection env=env group=KnownGroup::Top count=top_n/>
                <KnownSection env=env group=KnownGroup::Bottom count=bottom_n/>
                <OwnHand env=env/>
                <SectionHost kind=SecKind::Grave side=Side::Mine order="8" live=live/>
            }
        })
    };

    view! {
        <div data-card-side="me" id="deck-panel" class=panel_root_class(PanelName::Deck, "") data-klass=klass node_ref=root>
            <div class="panel-header">
                <DeckTitleRow header=header/>
                <DeckSubRow env=env header=header/>
            </div>
            <PanelToolPops panel=PanelName::Deck/>
            <TurnLine env=env/>
            <AlertLine id="deck-alert" alerts=alerts/>
            <div
                class="panel-body"
                id="deck-body"
                data-deck-collapsed=move || ctx.ui.collapsed("deckMain").then_some("1")
                data-fold-hand=move || ctx.ui.collapsed("ownHand").then_some("1")
                on:scroll=move |_| super::hit::opponent_body_scrolled()
            >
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

/// 告警行的一次渲染结果。
#[derive(Clone, Debug, PartialEq, Default)]
struct AlertView {
    /// 有告警：去掉 `.hidden`
    shown: bool,
    /// `data-state`：最紧要一条的六态名（空集合时摘掉）
    state: Option<&'static str>,
    /// .ic 中的 symbol id；首次告警后保留图标，空集合也不删。
    icon: Option<&'static str>,
    /// `.txt`：最紧要一条的整句
    text: String,
    /// `.more`：`+n`（只有一条时空串）
    more: String,
    /// 全部文案以 · 连接的 data-tip 与 title；空集合时沿用上次值。
    tip: Option<String>,
}

/// 六态到 data-state：使用 StatusTone 线上名。
const fn alert_state(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Ok => "ok",
        StatusTone::Info => "info",
        StatusTone::Warn => "warn",
        StatusTone::Err => "err",
        StatusTone::Unknown => "unknown",
    }
}

/// 六态 → 图标。`Unknown` 档的告警都是确定的事实（截断、不支持的模式等），用信息图标，不画「?」。
const fn alert_icon(tone: StatusTone) -> &'static str {
    match tone {
        StatusTone::Ok => "i-ok-f",
        StatusTone::Info | StatusTone::Unknown => "i-info-f",
        StatusTone::Warn => "i-warn-f",
        StatusTone::Err => "i-err-f",
    }
}

/// 宿主已按紧要程度排序：第一条上行，其余计入 +n。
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

/// 告警行（.alert-line > svg.ic + .txt + .more）：卡组、对手、战棋三面板复用。
/// 节点常驻，空集合时挂 hidden；id 分别为 deck-alert / opp-alert / bg-alert。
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
    let line = crate::state::memo_owning(move |prev: Option<AlertView>| {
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
    use hm_contract::types::{CardVM, CreatedCardVM, SideboardGroupVM};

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

    /// 主列表隐藏行不进入结构，灰显行留在原位。
    #[test]
    fn shape_skips_hidden_rows_and_counts_sections() {
        let deck = DeckVM {
            cards: vec![card("A", 2, false), card("B", 0, true), card("C", 1, false)],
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
        // 卡组对象存在但主列表为空时也走占位分支。
        assert!(!deck_shape(Some(&DeckVM::default()), false).has_cards);
    }

    /// 告警出现与恢复时，显示属性及保留值的边界。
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
        assert_eq!(single.icon, Some("i-info-f"), "不画「?」图标");
        assert_eq!(single.more, "");

        // 恢复时收起、摘 data-state、清空文字；图标与 tip 沿用上次值。
        let gone = alert_view(Some(&shown), &[]);
        assert!(!gone.shown);
        assert_eq!(gone.state, None);
        assert_eq!(gone.text, "");
        assert_eq!(gone.more, "");
        assert_eq!(gone.icon, Some("i-err-f"));
        assert_eq!(gone.tip, shown.tip);
    }

    /// refit 只跟卡组面板用到的折叠键（含 spare:<id>），对手面板的键不算；结果按键排序（Memo
    /// 比较与 HashMap 遍历序无关）。
    #[test]
    fn deck_folds_keep_only_this_panels_keys() {
        let folds: HashMap<String, bool> = [
            ("fxOpp", true),
            ("poOpp", false),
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
                ("poMine", false),
                ("secrets", true),
                ("spare:ETC_080", false),
            ]
        );
        assert!(deck_folds(&HashMap::new()).is_empty());
    }

    #[test]
    fn alert_tone_names_and_icons() {
        assert_eq!(alert_state(StatusTone::Warn), "warn");
        assert_eq!(alert_icon(StatusTone::Warn), "i-warn-f");
        assert_eq!(alert_state(StatusTone::Ok), "ok");
        assert_eq!(alert_icon(StatusTone::Info), "i-info-f");
    }

    /// 告警正文不按 UTF-16 长度截断，宽度省略由 CSS 负责；
    /// 此用例只验证数据侧：
    /// 英文三条长告警整句进入正文，tip 包含全部文案。
    #[test]
    fn alert_text_is_never_hard_truncated() {
        let en = crate::test_support::locale("en-US");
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
