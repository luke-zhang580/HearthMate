//! A10 W-ovl：hm-ui 悬浮层（WASM，frontendDist 根下的 `overlay.html`）的 DOM 接线冒烟——替代悬浮层源码文本锁里
//! 「W 类」（只在真 DOM 里成立、原生测试写不出行为断言的接线）。
//!
//! 起页：宿主替身同 [`super::MOCK_JS`]（状态流同真宿主走 `core.Channel`），`state` = hm-ui 回放夹具
//! `crates/hm-ui/fixtures/overlay-replay.ndjson` 中满足留牌场景的真实整帧，加显式 synthetic 评分模型与当前中文词典。
//! 模型仅补留牌四格评分以验证旧布局；原始 miss 帧由 ovl-mulligan-actual 单独验证。实体数组与 game 不改。
//! 页面里的 `__hmPush(edit)` 改帧后经 `state` 事件下发（seq 递增），用来模拟宿主推新帧。
//! 鼠标走 CDP `Input.dispatchMouseEvent`（Chromium 据此派发 pointer 事件，与真拖动同一条路）。
//!
//! W-ovl2（A10-W-07 起）另用：夹具第 0..=n 帧按顶层键累积的整帧（[`replay_frame`]，经 `__hmPush` 整帧下发）、页内探针
//!（[`POOL_PROBE_JS`] / [`PROBES_JS`]）与字体闸门（[`FONT_GATE_JS`]，扣住 `document.fonts.ready` 由驱动端放行）；
//! 挂这些 init 脚本走 [`Smoke::with_wasm_overlay_opts`]。

use std::path::Path;

use chromiumoxide::cdp::browser_protocol::{emulation, input};
use hm_contract::overlay::OVERLAY_PENDING_ECHO_TIMEOUT_MS;
use serde_json::{json, Value};

use super::checks::Outcome;
use super::{scenarios, Smoke, MOCK_JS};
use crate::browser::{sleep, Ctx, PageOpts, Tab, R};
use crate::jobj;
use crate::json::{self, JsExt};

/// ovl-pre-1 四项的真 DOM 场景（A10-W-17 ～ 20）：子模块，复用本模块私有的起页 / 推帧 / 稳定助手与探针。
#[path = "wovl_ovlpre1.rs"]
mod ovlpre1;
#[path = "wovl_subchips.rs"]
mod subchips;

/// 台账 §3.3 两条 D2 探针 P-G27 / P-G25 的真 DOM 场景（A10-W-29 / 30）：子模块，同样复用本模块私有助手。
#[path = "wovl_pg.rs"]
mod pg;

#[path = "wovl_mulligan.rs"]
mod mulligan;

/// 悬浮层本地重建接线：子模块，复用本模块私有的起页 / 推帧 / 稳定助手。
#[path = "wovl_rebuild.rs"]
mod rebuild;

/// 布局类源码锁迁来的悬浮层场景（LAYOUT-OVL-*）：子模块，同样复用本模块私有助手。
#[path = "wovl_layout.rs"]
mod ovl_layout;

/// 布局锁迁移的战棋、协同、字号与竞技场场景。
#[path = "wovl_layout2.rs"]
mod ovl_layout2;

/// WASM 悬浮层页（相对 frontendDist）。r15 删 TS 悬浮层后它就是唯一的悬浮层页 [`super::OVERLAY_PAGE`]，这里留同名别名，
/// A10 W-ovl 各场景的写法不变。
pub const OVERLAY_PAGE_WASM: &str = super::OVERLAY_PAGE;
const REPLAY: &str = "crates/hm-ui/fixtures/overlay-replay.ndjson";
/// 待回显超时（契约常量，hm-ui 拖拽松手后按它等宿主回显）。
const ECHO_TIMEOUT_MS: u64 = OVERLAY_PENDING_ECHO_TIMEOUT_MS as u64;

/// 页面里改帧再下发：`__hmPush(s => ({ ...s, settings: { ...s.settings, x: 1 } }))`，返回新 seq。改过的帧留在页面里，
/// 下一次在它上面接着改（替身自己的 `getState()` 不随 `emit` 变）。
const PUSH_JS: &str = r"(() => {
  let cur = null;
  window.__hmPush = (edit) => {
    const mock = window.__HM_MOCK__;
    const base = JSON.parse(JSON.stringify(cur || mock.getState()));
    const next = edit(base) || base;
    next.seq = Math.max(base.seq || 0, mock.getState().seq || 0) + 1;
    cur = next;
    mock.emit('state', next);
    return next.seq;
  };
})();";

/// 真实留牌整帧 + 显式 synthetic 四格评分模型 + 中文词典；不改变原始 replay_frame。
/// `fail` 是替身命令的固定回包（如 `set_setting` 只回 ok、不推帧 = 宿主不回显）。
fn scenario(repo: &Path, fail: Value) -> R<Value> {
    let mut state = replay_frame(repo, ReplayFrame::Mulligan)?;
    model_mulligan_scores_ready(&mut state)?;
    state.set("i18n", scenarios::load_json(repo, "locales/zh-CN.json")?);
    Ok(jobj! {
        "label" => "overlay",
        "state" => state,
        "matches" => Value::Array(vec![]),
        "archived" => Value::Array(vec![]),
        "fail" => fail,
        "h160Model" => "synthetic-mulligan-scores-ready",
    })
}

pub(super) fn outcome(pass: bool, detail: Value, expect: &str) -> Outcome {
    Outcome {
        pass,
        detail,
        expect: json::js(expect),
    }
}

/// CDP 鼠标事件（`buttons` = 当前按下的键位掩码）。
pub(super) async fn mouse(tab: &Tab, ty: &str, x: f64, y: f64, buttons: i64) -> R<()> {
    let button = if ty == "mouseMoved" && buttons == 0 {
        "none"
    } else {
        "left"
    };
    let mut ev =
        json!({ "type": ty, "x": x, "y": y, "button": button, "buttons": buttons, "modifiers": 0 });
    if ty != "mouseMoved" {
        ev["clickCount"] = json!(1);
    }
    tab.send::<input::DispatchMouseEventParams>(ev).await?;
    Ok(())
}

/// 舞台节点的行内落位与缩放变量（`{ left, top, scale, shown }`，left / top 为 px 数）。
fn stage_probe(stage: &str, var: &str) -> String {
    format!(
        "(() => {{ const el = document.getElementById('{stage}'); if (!el) return null; \
         return {{ left: parseFloat(el.style.left), top: parseFloat(el.style.top), \
           scale: el.style.getPropertyValue('{var}').trim(), shown: !el.classList.contains('hidden') }}; }})()"
    )
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 2.0
}

/* ───────── W-ovl2（A10-W-07 起）的夹具帧、页内探针与稳定助手 ───────── */

/// Browser test preconditions, independent of capture length and sampling order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReplayFrame {
    Mulligan,
    Constructed,
    Waiting,
    Pool,
    BgBoard,
    Grave,
}

impl std::fmt::Display for ReplayFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Mulligan => "mulligan-four-cards",
            Self::Constructed => "opponent-turn-eleven-nine-hand",
            Self::Waiting => "arena-win-settling",
            Self::Pool => "battlegrounds-nonempty-pool",
            Self::BgBoard => "battlegrounds-first-group-nonempty-board",
            Self::Grave => "both-graves-eight-hand-four-played",
        })
    }
}

impl ReplayFrame {
    fn matches(self, s: &Value) -> bool {
        let yes = |path: &[&str]| s.at(path) == &Value::Bool(true);
        let arena = s.at(&["game", "gameType"]).as_str() == Some("GT_UNDERGROUND_ARENA");
        let in_game = yes(&["game", "inGame"]);
        let opponent_turn = s.at(&["game", "myTurn"]) == &Value::Bool(false);
        let panels = yes(&["overlay", "panels", "deck"]) && yes(&["overlay", "panels", "opp"]);
        match self {
            Self::Mulligan => {
                arena
                    && in_game
                    && yes(&["game", "duringMulligan"])
                    && yes(&["overlay", "panels", "mulliganStage"])
                    && s.at(&["overlay", "mulligan", "cards"]).len() == 4
                    && s.at(&["opp", "hand"]).len() == 3
            }
            Self::Constructed => {
                arena
                    && in_game
                    && opponent_turn
                    && panels
                    && s.at(&["game", "turn"]).num() == 11.0
                    && s.at(&["opp", "hand"]).len() == 9
                    && yes(&["overlay", "panels", "oppHandMarkers"])
                    && s.at(&["overlay", "handMarkers", "chips"]).len() == 9
            }
            Self::Waiting => {
                arena
                    && s.at(&["game", "inGame"]) == &Value::Bool(false)
                    && s.at(&["game", "result"]).as_str() == Some("WON")
                    && s.at(&["hs", "scene"]).as_str() == Some("GAMEPLAY")
            }
            Self::Pool => {
                in_game
                    && s.at(&["game", "gameType"]).as_str() == Some("GT_BATTLEGROUNDS")
                    && yes(&["overlay", "panels", "bg"])
                    && s.at(&["bgPanel", "pool"]).as_obj().is_some()
                    && (1..=3).all(|tier| {
                        s.at(&["bgPool", "tiers"]).items().iter().any(|t| {
                            t.prop("tier").num() == f64::from(tier)
                                && !t.prop("minions").items().is_empty()
                        })
                    })
            }
            Self::BgBoard => {
                in_game
                    && s.at(&["game", "gameType"]).as_str() == Some("GT_BATTLEGROUNDS")
                    && yes(&["overlay", "panels", "bg"])
                    && s.at(&["bgPanel", "heroes"])
                        .items()
                        .iter()
                        .enumerate()
                        .find(|(_, row)| row.prop("board").as_obj().is_some())
                        .is_some_and(|(i, row)| {
                            let Some(hero) = s.at(&["bg", "heroes"]).items().get(i) else {
                                return false;
                            };
                            if !hero.prop("heroCardId").same(row.prop("heroCardId")) {
                                return false;
                            }
                            let latest = row.at(&["board", "latest"]);
                            if latest.is_nullish() {
                                !hero.prop("lastBoard").items().is_empty()
                            } else {
                                let n = latest.num();
                                n.is_finite()
                                    && n >= 0.0
                                    && n.fract() == 0.0
                                    && hero
                                        .prop("boards")
                                        .items()
                                        .get(n as usize)
                                        .is_some_and(|snap| !snap.prop("cards").items().is_empty())
                            }
                        })
            }
            Self::Grave => {
                arena
                    && in_game
                    && opponent_turn
                    && panels
                    && !s.at(&["grave", "mine"]).items().is_empty()
                    && !s.at(&["grave", "opp"]).items().is_empty()
                    && yes(&["oppPanel", "sections", "grave"])
                    && s.at(&["opp", "hand"]).len() == 8
                    && s.at(&["opp", "played"]).len() == 4
            }
        }
    }
}

const POOL_FRAME: ReplayFrame = ReplayFrame::Pool;
const GRAVE_FRAME: ReplayFrame = ReplayFrame::Grave;
const OHM_FRAME: ReplayFrame = ReplayFrame::Constructed;
/// 副标题删减场景（W-09 / W-14 ~ 16）推的面板宽：都在 CSS 夹宽范围内（原先推 640 被夹到 420）。
const NARROW: i32 = 280;
const WIDE: i32 = 420;
/// 离可见区至少这么远的行算「没滚到」（懒加载器预读 120px，再留余量）。
const FAR_PX: f64 = 200.0;

/// Select the first accumulated real capture satisfying the original test preconditions.
/// Missing scenarios fail explicitly; no index or arbitrary-frame fallback.
fn select_replay(text: &str, selection: ReplayFrame) -> R<Value> {
    let mut acc = jobj! {};
    for (seen, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let frame = json::parse(line).ctx(&format!("解析 {REPLAY} 第 {seen} 帧"))?;
        let Some(kv) = frame.into_obj() else {
            return Err(format!("{REPLAY} 第 {seen} 帧不是对象"));
        };
        for (k, v) in kv {
            acc.set(&k, v);
        }
        if selection.matches(&acc) {
            return Ok(acc);
        }
    }
    Err(format!("{REPLAY} 没有满足 {selection} 原场景前提的帧"))
}

/// Explicit synthetic scores for the historical four-cell layout workload.
/// These constants are test data, not current cloud/log facts. Raw replay selection is unchanged.
pub(super) fn model_mulligan_scores_ready(state: &mut Value) -> R<()> {
    let cards = state.at(&["overlay", "mulligan", "cards"]).items();
    if cards.len() != 4 {
        return Err("mulligan layout model requires four real slots".to_owned());
    }
    let stats = [
        (
            73.5,
            57.1,
            "keep",
            "overlay.mullAdvKeep",
            "73.5%",
            "57.1%",
            "1.1k",
        ),
        (
            32.7,
            50.8,
            "swap",
            "overlay.mullAdvSwap",
            "32.7%",
            "50.8%",
            "5.5k",
        ),
        (
            28.5,
            45.1,
            "swap",
            "overlay.mullAdvSwap",
            "28.5%",
            "45.1%",
            "1k",
        ),
        (
            72.9,
            57.4,
            "keep",
            "overlay.mullAdvKeep",
            "72.9%",
            "57.4%",
            "974",
        ),
    ];
    let cards = cards.iter().zip(stats).map(|(card, (keep, wr, tone, advice, kt, wt, sample))| {
        card.spread(jobj! {
            "keepPct" => keep, "keepWr" => wr, "tone" => tone,
            "advice" => jobj! { "key" => advice },
            "keepText" => jobj! { "raw" => kt }, "wrText" => jobj! { "raw" => wt },
            "sample" => jobj! { "key" => "meta.sampleN", "vars" => jobj! { "n" => jobj! { "raw" => sample } } },
        })
    }).collect();
    state.prop_mut("overlay").set(
        "mulligan",
        jobj! { "withHead" => true, "cards" => Value::Array(cards) },
    );
    Ok(())
}

/// Explicit browser-model geometry, not a window observation from the source game log.
fn model_window(state: &mut Value) {
    state.prop_mut("hs").set(
        "hsWindow",
        jobj! {
            "client" => jobj! {"x" => 0, "y" => 0, "width" => 1920, "height" => 1080},
            "monitorWork" => jobj! {"x" => 0, "y" => 0, "width" => 1920, "height" => 1040},
            "foreground" => true, "minimized" => false, "mode" => "borderless", "dpi" => 96,
        },
    );
}

pub(super) fn replay_frame(repo: &Path, selection: ReplayFrame) -> R<Value> {
    let path = repo.join(REPLAY);
    let text = std::fs::read_to_string(&path).ctx(&format!("读 {}", path.display()))?;
    let mut state = select_replay(&text, selection)?;
    model_window(&mut state);
    Ok(state)
}

/// init 脚本：`window.__HM_FRAMES__[selector]` = 满足场景前提的整帧（[`push_frame`] 下发）。
pub(super) fn frames_init(repo: &Path, ns: &[ReplayFrame]) -> R<String> {
    let mut frames = jobj! {};
    for &n in ns {
        frames.set(&n.to_string(), replay_frame(repo, n)?);
    }
    Ok(format!("window.__HM_FRAMES__ = {};", frames.to_compact()))
}

/// 把语义选择出的整帧当宿主新帧下发（词典沿用当前帧的）。
pub(super) async fn push_frame(tab: &Tab, n: ReplayFrame) -> R<Value> {
    tab.eval(&format!(
        "window.__hmPush((s) => ({{ ...window.__HM_FRAMES__['{n}'], i18n: s.i18n }}))"
    ))
    .await
}

/// 副标题删减的一步：页内执行 `edit`（推帧，如 `__hmOppChips(420)`），稳定后量 `__hmSubs()`。
async fn sub_step(tab: &Tab, edit: &str) -> R<Value> {
    tab.eval(edit).await?;
    raf_settle(tab, 300).await?;
    tab.eval("window.__hmSubs()").await
}

/// 「当场重画」后的 `__hmSubs()`（[`PROBES_JS`] 的 `__hmRefresh`：两处 chip 内容先变再变回，按已落定的宽重量）：
/// 同一状态下正确删减的基准。
async fn refreshed(tab: &Tab) -> R<Value> {
    sub_step(tab, "window.__hmRefresh(1)").await?;
    sub_step(tab, "window.__hmRefresh(2)").await
}

/// 改窗口客户区（同起页时 [`crate::browser`] 的设备尺寸覆盖；页面收到 `resize`）。
async fn resize(tab: &Tab, width: i64, height: i64) -> R<()> {
    tab.send::<emulation::SetDeviceMetricsOverrideParams>(json!({
        "mobile": false,
        "width": width,
        "height": height,
        "screenWidth": width,
        "screenHeight": height,
        "deviceScaleFactor": 1,
        "screenOrientation": { "angle": 0, "type": "landscapePrimary" },
        "dontSetVisibleSize": false,
    }))
    .await?;
    Ok(())
}

/// 不等 `document.fonts.ready` 的稳定：rAF 两拍 + 短等（字体闸门场景里 [`Tab::settle`] 会一直等）。
pub(super) async fn raf_settle(tab: &Tab, ms: u64) -> R<()> {
    tab.eval(
        "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))",
    )
    .await?;
    sleep(ms).await;
    Ok(())
}

/// 随从池行探针。包一层 `IntersectionObserver.prototype` 的 observe / unobserve / disconnect，记下正被观察的节点
///（`__hmIoWatched`：节点 → 是否随从池行）；`__hmPoolRows()` 给每行到可见区（视口 ∩ 各层裁切祖先）的距离
///（负数 = 相交）、行内 `background-image` 是否已写、是否还挂着 `data-tile-src`；`__hmPoolWatched()` 数观察器里的
/// 随从池行与其中已脱离文档的。
const POOL_PROBE_JS: &str = r"(() => {
  const watched = new Map();
  window.__hmIoWatched = watched;
  const P = window.IntersectionObserver && window.IntersectionObserver.prototype;
  if (P) {
    const ob = P.observe, un = P.unobserve, dc = P.disconnect;
    P.observe = function (t) {
      watched.set(t, !!(t && t.matches && t.matches('.row[data-card-id]')));
      return ob.call(this, t);
    };
    P.unobserve = function (t) { watched.delete(t); return un.call(this, t); };
    P.disconnect = function () { watched.clear(); return dc.call(this); };
  }
  const clip = (el) => {
    let r = { l: 0, t: 0, r: window.innerWidth, b: window.innerHeight };
    for (let p = el.parentElement; p; p = p.parentElement) {
      const cs = getComputedStyle(p);
      if (cs.overflowX !== 'visible' || cs.overflowY !== 'visible') {
        const q = p.getBoundingClientRect();
        r = { l: Math.max(r.l, q.left), t: Math.max(r.t, q.top), r: Math.min(r.r, q.right), b: Math.min(r.b, q.bottom) };
      }
    }
    return r;
  };
  window.__hmPoolRows = () => [...document.querySelectorAll('#bg-pool-host .row[data-card-id]')].map((el, i) => {
    const q = el.getBoundingClientRect();
    const c = clip(el);
    const gap = Math.max(c.t - q.bottom, q.top - c.b, c.l - q.right, q.left - c.r);
    const bg = el.style.backgroundImage;
    return { i, id: el.dataset.cardId, gap: Math.round(gap), bg: !!bg && bg !== 'none', pending: el.hasAttribute('data-tile-src') };
  });
  window.__hmPoolWatched = () => {
    let pool = 0, stale = 0;
    for (const [t, isRow] of watched) {
      if (!isRow) continue;
      pool += 1;
      if (!t.isConnected) stale += 1;
    }
    return { pool, stale, rows: document.querySelectorAll('#bg-pool-host .row[data-card-id]').length };
  };
})();";

/// 点开 / 收起随从池前 3 档（各档的头在档内恒在，点一次翻一次）。
const TOGGLE_TIERS_JS: &str = "(() => { const heads = [...document.querySelectorAll('#bg-pool-host .bg-pool-tier')].slice(0, 3); \
     heads.forEach((h) => h.click()); return heads.length; })()";

/// 墓地 / 副标题 / 对手手牌标记层探针与改帧助手：
/// - `__hmGrave()`：两侧面板里墓地区块头的 `aria-expanded`（区块没挂出为 `null`）；
/// - `__hmGraveGate(on)`：推帧改墓地门（宿主派生 `oppPanel.sections.grave`，同时改 `settings.showGrave`）；
/// - `__hmOppChips(w)`：推帧给对手副标题 4 枚 chip（职业 / 昵称 / 历史交手 / 疑似套路）并把对手面板宽改成 `w`；
/// - `__hmSubs()`：`#opp-sub` / `#deck-sub` 的可见 chip 数、`scrollWidth` / `clientWidth`、面板宽；对手手牌标记胶囊
///   两两重叠的最大比例（交叠面积 ÷ 较小一枚的面积）与各枚左上角（判是否重排过）；`layoutW` 是面板布局宽
///   （`offsetWidth`，不含 transform 缩放、含 CSS max-width 夹宽），`rectW` 是屏上宽；
/// - `__hmDeckChips(w)`：推帧给卡组补一条战绩（副标题凑满 职业 / 格式 / 战绩 / 先后手 4 枚）并把卡组面板宽改成 `w`；
/// - `__hmPanels(on)`：推帧开 / 关卡组与对手面板（宿主 `overlay.panels.deck` / `.opp`）；
/// - `__hmRefresh(1)` / `__hmRefresh(2)`：「当场重画」——先推一帧清空对手 chip、把卡组格式 chip 换字（两处 chip 内容都变，
///   删减作废、按已落定的宽重量），再推回原样；第 2 步之后的 chip 数就是这个宽度下的正确删减（基准）。
const PROBES_JS: &str = r"(() => {
  window.__hmGrave = () => Object.fromEntries(['deck-panel', 'opp-panel'].map((id) => {
    const h = document.querySelector('#' + id + ' .grave-block .grave-head');
    return [id, h ? h.getAttribute('aria-expanded') : null];
  }));
  window.__hmGraveGate = (on) => window.__hmPush((s) => ({ ...s,
    settings: { ...s.settings, showGrave: on },
    oppPanel: { ...s.oppPanel, sections: { ...s.oppPanel.sections, grave: on } } }));
  const CHIPS = [
    { kind: 'klass', text: { key: 'class.MAGE', fallback: { raw: 'MAGE' } }, prio: 4 },
    { kind: 'name', text: { raw: '炉边旅店的一位老朋友' }, prio: 3 },
    { kind: 'history', text: { raw: '历史交手 3 胜 2 负' }, prio: 2 },
    { kind: 'archetype', text: { raw: '疑似 奥秘快攻法师' }, prio: 1 },
  ];
  window.__hmOppChips = (w) => window.__hmPush((s) => ({ ...s,
    oppPanel: { ...s.oppPanel, chips: CHIPS },
    settings: { ...s.settings, overlaySizeOpp: { ...(s.settings.overlaySizeOpp || {}), w, h: -1 } } }));
  window.__hmDeckChips = (w) => window.__hmPush((s) => ({ ...s,
    deck: { ...s.deck, record: { w: 12, l: 9, rate: 57, rateTone: 'wr-high' } },
    settings: { ...s.settings, overlaySizeDeck: { ...(s.settings.overlaySizeDeck || {}), w, h: -1 } } }));
  window.__hmPanels = (on) => window.__hmPush((s) => ({ ...s,
    overlay: { ...s.overlay, panels: { ...s.overlay.panels, deck: on, opp: on } } }));
  let saved = null;
  window.__hmRefresh = (phase) => window.__hmPush((s) => {
    if (phase === 1) {
      saved = { oppPanel: s.oppPanel, game: s.game };
      return { ...s, oppPanel: { ...s.oppPanel, chips: [] }, game: { ...s.game, formatType: 'HM_REFRESH' } };
    }
    return { ...s, ...saved };
  });
  const sub = (id) => {
    const el = document.getElementById(id);
    if (!el) return null;
    const chips = [...el.querySelectorAll('.sub-chip')].filter((c) => c.getClientRects().length > 0);
    const panel = el.closest('#deck-panel, #opp-panel');
    return { n: chips.length, sw: el.scrollWidth, cw: el.clientWidth,
      panelW: panel ? Math.round(panel.getBoundingClientRect().width) : 0,
      layoutW: panel ? panel.offsetWidth : 0,
      text: chips.map((c) => (c.textContent || '').trim()) };
  };
  const ohm = () => {
    const r = [...document.querySelectorAll('#opp-hand-markers-chips .ohm-chip')]
      .filter((c) => c.getClientRects().length > 0).map((c) => c.getBoundingClientRect());
    let worst = 0;
    for (let i = 0; i < r.length; i += 1)
      for (let j = i + 1; j < r.length; j += 1) {
        const w = Math.min(r[i].right, r[j].right) - Math.max(r[i].left, r[j].left);
        const h = Math.min(r[i].bottom, r[j].bottom) - Math.max(r[i].top, r[j].top);
        const a = Math.min(r[i].width * r[i].height, r[j].width * r[j].height);
        if (w > 0 && h > 0 && a > 0) worst = Math.max(worst, (w * h) / a);
      }
    return { n: r.length, overlap: Math.round(worst * 100) / 100,
      pos: r.map((q) => `${Math.round(q.left)},${Math.round(q.top)}`).join(' ') };
  };
  window.__hmSubs = () => ({ opp: sub('opp-sub'), deck: sub('deck-sub'), ohm: ohm() });
})();";

/// 字体闸门：把 `document.fonts` 换成只改 `ready` 的代理，`ready` 是驱动端 `__hmReleaseFonts()` 才放行的 Promise
///（悬浮层没有 @font-face，「Web 字体晚到」实际是样式表由 `prepare_document` 异步插入；这里把「就绪」扣住，
/// 换成可控的时刻）。`__hmFontsHeld()` 报代理是否装上 / 是否已放行。
const FONT_GATE_JS: &str = r"(() => {
  const real = document.fonts;
  if (!real) return;
  let release = null;
  const gate = new Promise((r) => { release = r; });
  window.__hmRealFonts = real;
  window.__hmFontsReleased = false;
  window.__hmReleaseFonts = () => { window.__hmFontsReleased = true; release(real); return true; };
  window.__hmFontsHeld = () => ({ proxied: document.fonts !== real, released: window.__hmFontsReleased });
  const proxy = new Proxy(real, {
    get(t, k) {
      if (k === 'ready') return gate;
      const v = Reflect.get(t, k, t);
      return typeof v === 'function' ? v.bind(t) : v;
    },
  });
  Object.defineProperty(document, 'fonts', { configurable: true, get: () => proxy });
})();";

/// 「真字体到了」：副标题 chip 与对手手牌标记胶囊的字号突然变大（加一张样式表，不经任何宿主帧 / 视口变化）。
/// 走 CSSOM 的可构造样式表（`adoptedStyleSheets`）：悬浮层页 CSP 是 `style-src 'self'`，插 `<style>` 元素会被拦下、
/// 字号根本不变（wsmoke @0ccbd988 实测 W-10「放行前改大字号没有溢出」）；CSSOM 不受 style-src 管。
const LATE_FONT_JS: &str = "(() => { const sh = new CSSStyleSheet(); \
     sh.replaceSync('#opp-sub .sub-chip, #deck-sub .sub-chip { font-size: 40px !important; } \
     #opp-hand-markers-chips .ohm-chip { font-size: 30px !important; }'); \
     document.adoptedStyleSheets = [...document.adoptedStyleSheets, sh]; return true; })()";

impl Smoke {
    pub(super) async fn overlay_max_health(&self) -> R<Outcome> {
        let row = self.with_wasm_overlay(jobj! {}, async |tab: &Tab| {
            let probe = r"(() => {
                const read = id => { const p = document.querySelector('#'+id+' .hud-pill.hp');
                    return {text:p?.querySelector('span')?.textContent,
                        armor:p?.querySelector('.armor')?.textContent || null, title:p?.title,
                        low:p?.getAttribute('data-hp-low') || null}; };
                return {mine:read('deck-hp'),opp:read('opp-hp')};
            })()";
            tab.eval(r"window.__hmPush(s => ({...s, game:{...s.game,inGame:true,
                myHeroHp:33,myHeroMaxHp:40,myHeroArmor:5,oppHeroHp:30,oppHeroMaxHp:30,
                oppHeroArmor:0}}))").await?;
            raf_settle(tab, 100).await?;
            let initial = tab.eval(probe).await?;
            tab.eval(r"window.__hmPush(s => ({...s, game:{...s.game,
                myHeroHp:25,myHeroMaxHp:32,oppHeroHp:45,oppHeroMaxHp:45}}))").await?;
            raf_settle(tab, 100).await?;
            let stolen = tab.eval(probe).await?;
            tab.eval(r"window.__hmPush(s => ({...s, game:{...s.game,
                myHeroHp:33,myHeroMaxHp:33}}))").await?;
            raf_settle(tab, 100).await?;
            let restored = tab.eval(probe).await?;
            tab.eval(r"window.__hmPush(s => ({...s, game:{...s.game,
                myHeroMaxHp:null,oppHeroMaxHp:null}}))").await?;
            raf_settle(tab, 100).await?;
            let unknown = tab.eval(probe).await?;
            Ok(jobj! {"initial"=>initial,"stolen"=>stolen,"restored"=>restored,"unknown"=>unknown})
        }).await?;
        let pass = row.at(&["initial", "mine", "text"]).as_str() == Some("33/40")
            && row.at(&["stolen", "mine", "text"]).as_str() == Some("25/32")
            && row.at(&["stolen", "opp", "text"]).as_str() == Some("45/45")
            && row.at(&["stolen", "mine", "armor"]).as_str() == Some("+5")
            && row
                .at(&["stolen", "mine", "title"])
                .as_str()
                .is_some_and(|s| s.contains("生命上限 32"))
            && row.at(&["restored", "mine", "text"]).as_str() == Some("33/33")
            && row.at(&["unknown", "mine", "text"]).as_str() == Some("33");
        Ok(outcome(
            pass,
            row,
            "显示当前生命/真实上限，后续变化同步，护甲不混入上限",
        ))
    }

    pub(super) async fn overlay_panel_drag(&self) -> R<Outcome> {
        let result = self
            .with_wasm_overlay(jobj! {}, async |tab: &Tab| {
                resize(tab, 2560, 1440).await?;
                tab.eval(
                    r"window.__hmPush(s => ({...s, settings: {...s.settings,
                clickThroughLocked: false, overlayScale: 1.1,
                overlayPosDeck: {x:2350,y:10,anchor:{h:'right',x:0,y:0.00694}},
                overlaySizeDeck: {w:249,h:924}},
                overlay: {...s.overlay, panels:{...s.overlay.panels,mulliganStage:false}}}))",
                )
                .await?;
                raf_settle(tab, 200).await?;
                tab.eval(r"(() => {
                  const invoke = window.__TAURI__.core.invoke;
                  window.__dragInvoke = invoke;
                  window.__TAURI__.core.invoke = async (cmd, args, ...rest) => {
                    if (cmd === 'set_setting' && args?.patch?.overlayPosDeck)
                      await new Promise(resolve => { window.__releaseDragSetting = resolve; });
                    return invoke(cmd, args, ...rest);
                  };
                  window.__dragFrames = setInterval(() => {
                    const mock = window.__HM_MOCK__, s = mock.getState();
                    mock.emit('state', {...s, seq:(s.seq||0)+1});
                  }, 80);
                })()")
                .await?;
                let read = r"(() => {const e=document.getElementById('deck-panel');
                const h=e.querySelector('.panel-header').getBoundingClientRect();
                return {left:e.offsetLeft,top:e.offsetTop,x:h.left+30,y:h.top+12};})()";
                let start = tab.eval(read).await?;
                let (x, y) = (start.prop("x").num(), start.prop("y").num());
                mouse(tab, "mouseMoved", x, y, 0).await?;
                mouse(tab, "mousePressed", x, y, 1).await?;
                for step in 1..=6 {
                    mouse(
                        tab,
                        "mouseMoved",
                        x - 50.0 * f64::from(step),
                        y + 15.0 * f64::from(step),
                        1,
                    )
                    .await?;
                    sleep(30).await;
                }
                let held = tab.eval(read).await?;
                mouse(tab, "mouseReleased", x - 300.0, y + 90.0, 0).await?;
                sleep(2100).await;
                raf_settle(tab, 100).await?;
                let waiting = tab.eval(read).await?;
                tab.eval("window.__releaseDragSetting()").await?;
                raf_settle(tab, 200).await?;
                let after = tab.eval(read).await?;
                tab.eval("clearInterval(window.__dragFrames)").await?;
                tab.eval("window.__TAURI__.core.invoke = window.__dragInvoke").await?;
                let calls = tab
                    .eval("window.__HM_CALLS__.filter(c=>c.cmd==='set_setting')")
                    .await?;
                let delayed = jobj! {"start"=>start,"held"=>held,"waiting"=>waiting,"after"=>after,"calls"=>calls};
                // 留牌评分格仍显示时，向上拖到它的横向范围：松手不能被自动避让推回格下。
                tab.eval("window.__hmPush(s => ({...s,overlay:{...s.overlay,panels:{...s.overlay.panels,mulliganStage:true}}}))").await?;
                raf_settle(tab, 100).await?;
                tab.eval(r"window.__hmPush(s => {
                  const r=[...document.querySelectorAll('.mulligan-card-stats')].at(-1).getBoundingClientRect();
                  const x=Math.round(r.left+20), y=Math.round(r.bottom+80);
                  return {...s,settings:{...s.settings,
                    overlayPosDeck:{x,y,anchor:{h:'left',x:x/innerWidth,y:y/innerHeight}}}};
                })")
                .await?;
                raf_settle(tab, 200).await?;
                let start = tab.eval(read).await?;
                let (x, y) = (start.prop("x").num(), start.prop("y").num());
                let dy = 20.0 - start.prop("top").num();
                mouse(tab, "mouseMoved", x, y, 0).await?;
                mouse(tab, "mousePressed", x, y, 1).await?;
                for step in 1..=6 {
                    mouse(tab, "mouseMoved", x, y + dy * f64::from(step) / 6.0, 1).await?;
                    sleep(30).await;
                }
                let held = tab.eval(read).await?;
                mouse(tab, "mouseReleased", x, y + dy, 0).await?;
                raf_settle(tab, 100).await?;
                let released = tab.eval(read).await?;
                sleep(1700).await;
                let after = tab.eval(read).await?;
                Ok(jobj! {"delayed"=>delayed,"mulligan"=>jobj! {
                    "start"=>start,"held"=>held,"released"=>released,"after"=>after}})
            })
            .await?;
        let row = result.prop("delayed");
        let pass = near(
            row.at(&["held", "left"]).num(),
            row.at(&["waiting", "left"]).num(),
        ) && near(
            row.at(&["held", "top"]).num(),
            row.at(&["waiting", "top"]).num(),
        ) && (row.at(&["held", "left"]).num() - row.at(&["after", "left"]).num()).abs()
            <= 2.0
            && (row.at(&["held", "top"]).num() - row.at(&["after", "top"]).num()).abs() <= 2.0
            && (row.at(&["start", "left"]).num() - row.at(&["after", "left"]).num()).abs() > 200.0;
        let mulligan = result.prop("mulligan");
        let stays_put = ["released", "after"].iter().all(|step| {
            ["left", "top"].iter().all(|axis| {
                (mulligan.at(&["held", axis]).num() - mulligan.at(&[step, axis]).num()).abs() <= 2.0
            })
        }) && (mulligan.at(&["start", "top"]).num()
            - mulligan.at(&["held", "top"]).num())
        .abs()
            > 100.0;
        Ok(outcome(
            pass && stays_put,
            result,
            "写入延迟或留牌评分格显示时，松手后均保留用户的实际拖动落点",
        ))
    }

    /// 开 WASM 悬浮层页（1920×1080 深色、中文），等我方面板挂上并稳定后跑 `f`，关页。
    async fn with_wasm_overlay<T>(&self, fail: Value, f: impl AsyncFnOnce(&Tab) -> R<T>) -> R<T> {
        self.with_wasm_overlay_opts(fail, Vec::new(), false, f)
            .await
    }

    /// 同 [`Self::with_wasm_overlay`]，另挂 `extra_init`（排在替身与 `__hmPush` 之后、页面脚本之前执行）。
    /// `fonts_gated`：`extra_init` 里扣住了 `document.fonts.ready`（[`FONT_GATE_JS`]），起页后的稳定改走 [`raf_settle`]
    ///（[`Tab::settle`] 会等 `fonts.ready`，放行前一直等不到）。
    pub(super) async fn with_wasm_overlay_opts<T>(
        &self,
        fail: Value,
        extra_init: Vec<String>,
        fonts_gated: bool,
        f: impl AsyncFnOnce(&Tab) -> R<T>,
    ) -> R<T> {
        let sc = scenario(&self.repo, fail)?;
        let mut init_scripts = vec![
            format!("window.__HM_SCENARIO__ = {};", sc.to_compact()),
            MOCK_JS.to_owned(),
            PUSH_JS.to_owned(),
        ];
        init_scripts.extend(extra_init);
        let tab = self
            .session
            .new_tab(&PageOpts {
                width: 1920,
                height: 1080,
                color_scheme: "dark",
                locale: Some("zh-CN".to_owned()),
                timezone: Some("Asia/Shanghai"),
                init_scripts,
                collect_logs: true,
            })
            .await?;
        let url = format!("{}/{OVERLAY_PAGE_WASM}", self.origin);
        let result = async {
            tab.goto(&url).await?;
            tab.wait_for(
                "!!document.querySelector('#mulligan-options .mulligan-card-stats')",
                15_000,
            )
            .await
            .map_err(|e| format!("{e}（悬浮层首帧没挂出留牌格；页面日志：{:?}）", tab.logs()))?;
            if fonts_gated {
                raf_settle(&tab, 250).await?;
            } else {
                tab.settle(250).await?;
            }
            f(&tab).await
        }
        .await;
        self.session.close_tab(tab).await;
        result
    }

    /// A10-W-01（替 stage/mulligan.rs `widget_root_carries_card_id_around_the_stats`，回归史 G23）：留牌期 4 格，
    /// 每格评分块中心点命中的节点 `closest('[data-card-id]')` 是 `#mulligan-options` 直接子节点 `section.mulligan-card-widget`，
    /// `data-card-id` 依次等于宿主下发的卡牌 id；另检查三 / 四张起手的混合统计状态在不同语言、窗口和字号下水平对齐。
    pub(super) async fn w01(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay(jobj! {}, async |tab: &Tab| {
                let mut res = tab.eval(
                    "(() => { const opts = document.getElementById('mulligan-options');
                      const want = window.__HM_SCENARIO__.state.overlay.mulligan.cards.map((c) => c.cardId);
                      const cells = [...document.querySelectorAll('#mulligan-options .mulligan-card-stats')].map((s) => {
                        const r = s.getBoundingClientRect();
                        const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
                        const root = (hit && s.contains(hit) ? hit : s).closest('[data-card-id]');
                        return root ? { tag: root.tagName.toLowerCase(), widget: root.classList.contains('mulligan-card-widget'),
                          direct: root.parentElement === opts, id: root.dataset.cardId, hitInside: !!hit && s.contains(hit) } : null;
                      });
                      return { want, cells }; })()",
                )
                .await?;
                res.set("alignment", mulligan::alignment(tab, &self.repo).await?);
                Ok(res)
            })
            .await?;
        let want = res.prop("want").items();
        let cells = res.prop("cells").items();
        let mut bad = Vec::new();
        for message in res.at(&["alignment", "bad"]).items() {
            bad.push(message.as_str().unwrap_or("留牌格对齐检查失败").to_owned());
        }
        if cells.len() != want.len() || cells.is_empty() {
            bad.push(format!(
                "评分块 {} 个，宿主下发 {} 张",
                cells.len(),
                want.len()
            ));
        }
        for (i, (cell, id)) in cells.iter().zip(want).enumerate() {
            let ok = cell.prop("tag").as_str() == Some("section")
                && cell.prop("widget").truthy()
                && cell.prop("direct").truthy()
                && cell.prop("id").as_str() == id.as_str();
            if !ok {
                bad.push(format!("第 {i} 格：{}", cell.to_compact()));
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "cells" => res.prop("cells").clone(), "alignment" => res.prop("alignment").clone(), "bad" => Value::Array(bad.into_iter().map(json::js).collect()) },
            "评分块的卡牌锚点与宿主一致；三 / 四张起手、中英文与不同窗口和字号下，两项都没有 / 缺一项 / 无建议文案 / 建议留混排时：两项都没有的格为空格位，缺一项的格只出一行，无建议文案的徽章不可见但留同高占位，其余格统计框与首行数值水平对齐",
        ))
    }

    /// A10-W-02（替 fatal.rs `overlay_mode_paints_ts_overlay_line` 的 W 半段）：悬浮层页触发一次 `unhandledrejection` →
    /// body 直接子节点里出现唯一的 `#overlay-fatal[role=alert]`（不画主窗通栏横幅、没有按钮、文案带错误原因），8 s 后带上 `hidden`。
    pub(super) async fn w02(&self) -> R<Outcome> {
        let probe = "(() => { const el = document.getElementById('overlay-fatal');
            return el ? { role: el.getAttribute('role'), inBody: el.parentElement === document.body,
              buttons: el.querySelectorAll('button').length, hidden: el.classList.contains('hidden') || el.hidden,
              hasReason: (el.textContent || '').includes('a10-w02'), alerts: document.querySelectorAll('[role=alert]').length,
              dialogs: document.querySelectorAll('dialog[open]').length } : null; })()";
        let (shown, later) = self
            .with_wasm_overlay(jobj! {}, async |tab: &Tab| {
                tab.eval("(() => { Promise.reject(new Error('a10-w02')); return true; })()")
                    .await?;
                sleep(500).await;
                let shown = tab.eval(probe).await?;
                sleep(8_000).await;
                let later = tab.eval(probe).await?;
                Ok((shown, later))
            })
            .await?;
        let pass = shown.prop("role").as_str() == Some("alert")
            && shown.prop("inBody").truthy()
            && shown.prop("buttons").num() == 0.0
            && !shown.prop("hidden").truthy()
            && shown.prop("hasReason").truthy()
            && shown.prop("alerts").num() == 1.0
            && shown.prop("dialogs").num() == 0.0
            && later.prop("hidden").truthy();
        Ok(outcome(
            pass,
            jobj! { "shown" => shown, "after8s" => later },
            "0.5 s 时 #overlay-fatal：role=alert、body 直接子节点、0 个按钮、未隐藏、带错误原因，全页唯一 [role=alert]、无打开的 dialog；8.5 s 时已隐藏",
        ))
    }

    /// 悬浮层拖拽的待回显位置：分别核验宿主回显成功与超时回退。
    /// 留牌舞台 / 对手手牌标记层各跑两遍。宿主不回显：按住拖柄拖 ±300 / +40，拖动中推一帧改悬浮层大小 → 拖动中 left / top
    /// 只随指针、缩放变量已更新；松手后到超时前停在拖到处；超时后回到原位。宿主回显：松手 2 s 后仍停在拖到处。
    pub(super) async fn w03(&self) -> R<Outcome> {
        let stages = [
            ("mulligan-stage", "mulligan-handle", "--mulligan-font-scale"),
            ("opp-hand-markers", "opp-hand-markers-handle", "--ohm-scale"),
        ];
        let mut rows = Vec::new();
        let mut bad = Vec::new();
        for (stage, handle, var) in stages {
            for echo in [false, true] {
                let fail = if echo {
                    jobj! {}
                } else {
                    jobj! { "set_setting" => jobj! { "ok" => true, "error" => Value::Null } }
                };
                let row = self
                    .with_wasm_overlay(fail, async |tab: &Tab| {
                        drag_stage(tab, stage, handle, var, echo).await
                    })
                    .await
                    .unwrap_or_else(|e| jobj! { "error" => e });
                let tag = format!(
                    "{stage}{}",
                    if echo {
                        "（回显）"
                    } else {
                        "（不回显）"
                    }
                );
                let errs = judge_drag(&row, echo);
                bad.extend(errs.into_iter().map(|e| format!("{tag}：{e}")));
                rows.push(jobj! { "case" => tag, "row" => row });
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "cases" => Value::Array(rows), "bad" => Value::Array(bad.into_iter().map(json::js).collect()) },
            "拖动中 left/top = 起点 + 指针位移（±2px）且缩放变量随新帧更新；不回显：松手 0.6 s 仍在拖到处、2 s 后回到起点；回显：松手 2 s 后仍在拖到处",
        ))
    }
}

/// 一次拖动：起点 → 按住拖柄移到 (dx, +40)（朝视口中线方向）→（不回显时拖动中推帧改 overlayScale 1.25、量完改回）→
/// 松手 → 量。
async fn drag_stage(tab: &Tab, stage: &str, handle: &str, var: &str, echo: bool) -> R<Value> {
    let probe = stage_probe(stage, var);
    let start = tab.eval(&probe).await?;
    let grip = tab
        .eval(&format!(
            "(() => {{ const h = document.getElementById('{handle}'); if (!h) return null; const r = h.getBoundingClientRect(); \
             return {{ x: r.left + r.width / 2, y: r.top + r.height / 2, mid: window.innerWidth / 2 }}; }})()"
        ))
        .await?;
    if start.is_nullish() || grip.is_nullish() || !start.prop("shown").truthy() {
        return Ok(
            jobj! { "error" => "舞台或拖柄没挂出 / 未显示", "start" => start, "grip" => grip },
        );
    }
    let (x, y) = (grip.prop("x").num(), grip.prop("y").num());
    let dx = if x < grip.prop("mid").num() {
        300.0
    } else {
        -300.0
    };
    let dy = 40.0;
    mouse(tab, "mouseMoved", x, y, 0).await?;
    mouse(tab, "mousePressed", x, y, 1).await?;
    for i in 1..=6_i32 {
        let k = f64::from(i) / 6.0;
        mouse(tab, "mouseMoved", x + dx * k, y + dy * k, 1).await?;
        sleep(30).await;
    }
    if !echo {
        tab.eval(
            "window.__hmPush((s) => ({ ...s, settings: { ...s.settings, overlayScale: 1.25 } }))",
        )
        .await?;
    }
    tab.settle(50).await?;
    let held = tab.eval(&probe).await?;
    if !echo {
        // 改回原值再松手：缺省落位随悬浮层大小变，弹回要和起点同一口径
        tab.eval(
            "window.__hmPush((s) => ({ ...s, settings: { ...s.settings, overlayScale: window.__HM_MOCK__.getState().settings.overlayScale } }))",
        )
        .await?;
    }
    mouse(tab, "mouseReleased", x + dx, y + dy, 0).await?;
    sleep(600).await;
    let released = tab.eval(&probe).await?;
    sleep(ECHO_TIMEOUT_MS + 400 - 600).await;
    tab.settle(50).await?;
    let after = tab.eval(&probe).await?;
    Ok(
        jobj! { "dx" => dx, "dy" => dy, "start" => start, "held" => held, "released" => released, "after" => after },
    )
}

fn judge_drag(row: &Value, echo: bool) -> Vec<String> {
    if !row.prop("error").is_nullish() {
        return vec![row.prop("error").js_string()];
    }
    let (dx, dy) = (row.prop("dx").num(), row.prop("dy").num());
    let at = |k: &str| (row.at(&[k, "left"]).num(), row.at(&[k, "top"]).num());
    let (x0, y0) = at("start");
    let moved = |p: (f64, f64)| near(p.0, x0 + dx) && near(p.1, y0 + dy);
    let home = |p: (f64, f64)| near(p.0, x0) && near(p.1, y0);
    let mut bad = Vec::new();
    if !moved(at("held")) {
        bad.push(format!("拖动中不在起点 + 位移：{:?}", at("held")));
    }
    if !echo && row.at(&["held", "scale"]).js_string() == row.at(&["start", "scale"]).js_string() {
        bad.push("拖动中推帧后缩放变量没更新".to_owned());
    }
    if !moved(at("released")) {
        bad.push(format!("松手 0.6 s 不在拖到处：{:?}", at("released")));
    }
    let after = at("after");
    if echo && !moved(after) {
        bad.push(format!("宿主回显了仍弹走：{after:?}"));
    }
    if !echo && !home(after) {
        bad.push(format!("不回显超时后没弹回起点：{after:?}"));
    }
    bad
}

/* ───────── W-ovl2：A10-W-07 起 ───────── */

pub(super) fn strs(v: Vec<String>) -> Value {
    Value::Array(v.into_iter().map(json::js).collect())
}

/// 页面日志里 Rust panic / 未捕获异常（卡图 404 之类的资源错误不算）。
pub(super) fn crash_logs(tab: &Tab) -> Vec<String> {
    tab.logs()
        .into_iter()
        .filter(|l| l.contains("panicked") || l.contains("Uncaught") || l.contains("RuntimeError"))
        .collect()
}

impl Smoke {
    /// A10-W-07（替 bg/pool.rs `pool_row_tiles_go_through_lazy_loader`）：下发满足战棋非空池前提的真实回放整帧
    ///（战棋、有随从池），点开随从池与前 3 档 → 可见区（视口 ∩ 各层裁切祖先）内的行写了 `background-image`、摘了
    /// `data-tile-src`，离可见区 ≥200px 的行背景空着、挂着 `data-tile-src`；把一行没滚到的行滚进来 → 补上背景；
    /// 收起这 3 档（行卸下）→ 观察器里不留脱离文档的行，页面无 panic / 未捕获异常。
    pub(super) async fn w07(&self) -> R<Outcome> {
        let init = vec![
            frames_init(&self.repo, &[POOL_FRAME])?,
            POOL_PROBE_JS.to_owned(),
        ];
        let res = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                push_frame(tab, POOL_FRAME).await?;
                tab.wait_for(
                    "!!document.querySelector('#bg-pool-host .bg-pool-head')",
                    5_000,
                )
                .await
                .map_err(|e| format!("{e}（{POOL_FRAME} 场景没挂出随从池）"))?;
                tab.eval(
                    "(() => { if (!document.querySelector('#bg-pool-host .bg-pool-tier')) \
                     document.querySelector('#bg-pool-host .bg-pool-head').click(); return true; })()",
                )
                .await?;
                raf_settle(tab, 100).await?;
                let opened = tab.eval(TOGGLE_TIERS_JS).await?;
                raf_settle(tab, 500).await?;
                let first = tab.eval("window.__hmPoolRows()").await?;
                let target = first
                    .items()
                    .iter()
                    .find(|r| r.prop("gap").num() >= FAR_PX)
                    .map(|r| r.prop("i").num());
                let mut second = Value::Null;
                if let Some(i) = target {
                    tab.eval(&format!(
                        "(() => {{ const el = document.querySelectorAll('#bg-pool-host .row[data-card-id]')[{i}]; \
                         if (el) el.scrollIntoView({{ block: 'center' }}); return !!el; }})()"
                    ))
                    .await?;
                    raf_settle(tab, 500).await?;
                    second = tab.eval("window.__hmPoolRows()").await?;
                }
                let watched = tab.eval("window.__hmPoolWatched()").await?;
                tab.eval(TOGGLE_TIERS_JS).await?;
                raf_settle(tab, 300).await?;
                let after = tab.eval("window.__hmPoolWatched()").await?;
                Ok(jobj! {
                    "opened" => opened,
                    "target" => target.map_or(Value::Null, json::js),
                    "first" => first,
                    "second" => second,
                    "watched" => watched,
                    "after" => after,
                    "crash" => strs(crash_logs(tab)),
                })
            })
            .await?;
        let bad = judge_pool(&res);
        let rows = res.prop("first").items();
        let brief = |pick: &dyn Fn(f64) -> bool| {
            Value::Array(
                rows.iter()
                    .filter(|r| pick(r.prop("gap").num()))
                    .take(6)
                    .cloned()
                    .collect(),
            )
        };
        Ok(outcome(
            bad.is_empty(),
            jobj! {
                "rows" => rows.len(),
                "inViewSample" => brief(&|g| g <= -4.0),
                "farSample" => brief(&|g| g >= FAR_PX),
                "target" => res.prop("target").clone(),
                "watched" => res.prop("watched").clone(),
                "after" => res.prop("after").clone(),
                "crash" => res.prop("crash").clone(),
                "bad" => strs(bad),
            },
            "可见区内的行有行内 background-image、无 data-tile-src；离可见区 ≥200px 的行无背景、挂 data-tile-src；滚进来的行补上背景；收起后观察器里 0 个脱离文档的随从池行，无 panic / 未捕获异常",
        ))
    }

    /// A10-W-08（替 hud/grave.rs `grave_reset_is_installed_by_the_resident_deck_panel`，#103）：下发满足双墓地前提的真实回放整帧
    ///（两侧墓地都有牌）→ 两侧墓地展开；点两侧墓地头折叠；墓地门关（`oppPanel.sections.grave = false`，区块卸下）再开、
    /// 不换局 → 仍折叠（折叠态跨卸载保留）；门关 → 改 `overlay.matchKey`（换局）→ 门开 → 两侧都回到展开。
    pub(super) async fn w08(&self) -> R<Outcome> {
        let init = vec![
            frames_init(&self.repo, &[GRAVE_FRAME])?,
            PROBES_JS.to_owned(),
        ];
        let steps = self
            .with_wasm_overlay_opts(jobj! {}, init, false, async |tab: &Tab| {
                let mut steps = jobj! {};
                push_frame(tab, GRAVE_FRAME).await?;
                tab.wait_for(
                    "document.querySelectorAll('#deck-panel .grave-head, #opp-panel .grave-head').length >= 2",
                    5_000,
                )
                .await
                .map_err(|e| format!("{e}（{GRAVE_FRAME} 场景两侧墓地没都挂出：{:?}）", tab.logs()))?;
                raf_settle(tab, 200).await?;
                steps.set("open", tab.eval("window.__hmGrave()").await?);
                tab.eval(
                    "(() => { document.querySelectorAll('#deck-panel .grave-head, #opp-panel .grave-head')\
                     .forEach((h) => h.click()); return true; })()",
                )
                .await?;
                raf_settle(tab, 200).await?;
                steps.set("folded", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(false)").await?;
                raf_settle(tab, 200).await?;
                steps.set("hidden", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(true)").await?;
                raf_settle(tab, 200).await?;
                steps.set("sameMatch", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(false)").await?;
                raf_settle(tab, 200).await?;
                tab.eval(
                    "window.__hmPush((s) => ({ ...s, overlay: { ...s.overlay, matchKey: `${s.overlay.matchKey}|a10-w08` } }))",
                )
                .await?;
                raf_settle(tab, 200).await?;
                steps.set("newMatchHidden", tab.eval("window.__hmGrave()").await?);
                tab.eval("window.__hmGraveGate(true)").await?;
                raf_settle(tab, 200).await?;
                steps.set("newMatch", tab.eval("window.__hmGrave()").await?);
                Ok(steps)
            })
            .await?;
        let want: [(&str, Option<&str>); 6] = [
            ("open", Some("true")),
            ("folded", Some("false")),
            ("hidden", None),
            ("sameMatch", Some("false")),
            ("newMatchHidden", None),
            ("newMatch", Some("true")),
        ];
        let mut bad = Vec::new();
        for (step, exp) in want {
            for side in ["deck-panel", "opp-panel"] {
                let got = steps.at(&[step, side]).as_str();
                if got != exp {
                    bad.push(format!(
                        "{step} {side}：aria-expanded {got:?}，应为 {exp:?}"
                    ));
                }
            }
        }
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => steps, "bad" => strs(bad) },
            "两侧墓地：初始展开 → 折叠 → 门关卸下 → 同局门开仍折叠 → 门关后换局 → 门开两侧都回到展开（aria-expanded=true）",
        ))
    }

    /// A10-W-09（替 opp/header.rs `chips_retrim_on_viewport_and_panel_size` 的 size 一路，#66）：对手副标题
    /// 给 4 枚 chip，只推帧改「对手面板尺寸」`overlaySizeOpp.w` 280 → 420 → 280。每步面板布局宽（`offsetWidth`）须等于推的宽
    ///（原先推 640 被 CSS 夹到 420 仍判过）、`#opp-sub` 不溢出；420 时可见 chip 须等于同宽「当场重画」的基准（拉宽后补回，
    /// 44217760 修的缺陷），基准须多于 280 时（否则场景没构成删减）；改回 280 后回到初次的数。
    pub(super) async fn w09(&self) -> R<Outcome> {
        let res = self.width_steps("__hmOppChips").await?;
        let bad = judge_width_steps(&res, "opp");
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "overlaySizeOpp.w 280 → 420 → 280：面板布局宽每步等于推的宽、#opp-sub 不溢出；420 时 chip 数 = 同宽当场重画（且多于 280 时）；改回 280 后同初次",
        ))
    }

    /// A10-W-14（NEW-GW-02：卡组副标题与修复前的对手副标题同构）：卡组补一条战绩凑满 4 枚 chip，只推帧改「卡组面板尺寸」
    /// `overlaySizeDeck.w` 280 → 420 → 280，判法同 [`Self::w09`]（`#deck-sub`）。
    pub(super) async fn w14(&self) -> R<Outcome> {
        let res = self.width_steps("__hmDeckChips").await?;
        let bad = judge_width_steps(&res, "deck");
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "overlaySizeDeck.w 280 → 420 → 280：面板布局宽每步等于推的宽、#deck-sub 不溢出；420 时 chip 数 = 同宽当场重画（且多于 280 时）；改回 280 后同初次",
        ))
    }

    /// A10-W-15（#66 的 viewport 一路）：两面板都 420、副标题凑满 chip；CDP 把窗口客户区 1920×1080 → 1280×720 → 1920×1080
    ///（面板实际缩放 1 → 0.8 → 1，见 hm-ui `overlay_base_scale`）。每步两处副标题不溢出、面板布局宽仍 420、chip 数等于
    /// 当场重画的基准；缩放须真的变了（屏上宽 ÷ 布局宽前后差 >0.05，否则场景没走到 viewport 一路）。
    pub(super) async fn w15(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay_opts(
                jobj! {},
                vec![PROBES_JS.to_owned()],
                false,
                async |tab: &Tab| {
                    let mut out = jobj! {};
                    let both = format!("window.__hmOppChips({WIDE}), window.__hmDeckChips({WIDE})");
                    out.set("big", sub_step(tab, &both).await?);
                    for (step, fresh, (w, h)) in [
                        ("small", "smallFresh", (1280, 720)),
                        ("bigAgain", "bigFresh", (1920, 1080)),
                    ] {
                        resize(tab, w, h).await?;
                        raf_settle(tab, 400).await?;
                        out.set(step, tab.eval("window.__hmSubs()").await?);
                        out.set(fresh, refreshed(tab).await?);
                    }
                    out.set("crash", strs(crash_logs(tab)));
                    Ok(out)
                },
            )
            .await?;
        let mut bad = Vec::new();
        for side in ["opp", "deck"] {
            for step in ["big", "small", "smallFresh", "bigAgain", "bigFresh"] {
                judge_sub_step(&mut bad, &res, step, side, WIDE);
            }
            same_n(&mut bad, &res, side, "small", "smallFresh");
            same_n(&mut bad, &res, side, "bigAgain", "bigFresh");
            let ratio = |step: &str| {
                res.at(&[step, side, "panelW"]).num()
                    / res.at(&[step, side, "layoutW"]).num().max(1.0)
            };
            if (ratio("big") - ratio("small")).abs() <= 0.05 {
                bad.push(format!(
                    "{side}：窗口缩放后面板缩放没变（{:.3} → {:.3}），场景没走到 viewport 一路",
                    ratio("big"),
                    ratio("small")
                ));
            }
        }
        crash_bad(&mut bad, &res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "窗口 1920×1080 → 1280×720 → 1920×1080：面板缩放随之变、布局宽仍 420；每步卡组 / 对手副标题不溢出、chip 数 = 同状态当场重画",
        ))
    }

    /// A10-W-16（#66 的 visible 一路）：两面板 280、副标题凑满 chip（量 narrow）→ 推帧关两面板（`overlay.panels`）→ 隐藏期间
    /// 两面板改 420 → 再开。重新显示后两处副标题不溢出、面板布局宽 420、chip 数等于当场重画的基准，且基准多于 280 时
    ///（隐藏时量不到宽、全画交给 CSS 裁切，显示后须按新宽重删 / 补回）。
    pub(super) async fn w16(&self) -> R<Outcome> {
        let res = self
            .with_wasm_overlay_opts(
                jobj! {},
                vec![PROBES_JS.to_owned()],
                false,
                async |tab: &Tab| {
                    let mut out = jobj! {};
                    let both =
                        |w: i32| format!("window.__hmOppChips({w}), window.__hmDeckChips({w})");
                    out.set("narrow", sub_step(tab, &both(NARROW)).await?);
                    out.set("hidden", sub_step(tab, "window.__hmPanels(false)").await?);
                    out.set("hiddenWide", sub_step(tab, &both(WIDE)).await?);
                    out.set("shown", sub_step(tab, "window.__hmPanels(true)").await?);
                    out.set("shownFresh", refreshed(tab).await?);
                    out.set("crash", strs(crash_logs(tab)));
                    Ok(out)
                },
            )
            .await?;
        let mut bad = Vec::new();
        for side in ["opp", "deck"] {
            judge_sub_step(&mut bad, &res, "narrow", side, NARROW);
            for step in ["hidden", "hiddenWide"] {
                if res.at(&[step, side, "cw"]).num() > 0.0 {
                    bad.push(format!(
                        "{step}：#{side}-sub 仍有宽度（面板没藏起来，场景不成立）：{}",
                        res.at(&[step, side]).to_compact()
                    ));
                }
            }
            judge_sub_step(&mut bad, &res, "shown", side, WIDE);
            judge_sub_step(&mut bad, &res, "shownFresh", side, WIDE);
            regrow(&mut bad, &res, side, "narrow", "shownFresh");
            same_n(&mut bad, &res, side, "shown", "shownFresh");
        }
        crash_bad(&mut bad, &res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "steps" => res, "bad" => strs(bad) },
            "两面板 280 → 隐藏 → 隐藏中改 420 → 显示：卡组 / 对手副标题不溢出、布局宽 420、chip 数 = 当场重画（且多于 280 时）",
        ))
    }

    /// 只推帧改一侧面板宽（`push` = `__hmOppChips` / `__hmDeckChips`）280 → 420，420 时当场重画一次当基准，
    /// 再改回 280；每步量 `__hmSubs()`。
    async fn width_steps(&self, push: &'static str) -> R<Value> {
        self.with_wasm_overlay_opts(
            jobj! {},
            vec![PROBES_JS.to_owned()],
            false,
            async |tab: &Tab| {
                let mut out = jobj! {};
                let set = |w: i32| format!("window.{push}({w})");
                out.set("narrow", sub_step(tab, &set(NARROW)).await?);
                out.set("wide", sub_step(tab, &set(WIDE)).await?);
                out.set("wideFresh", refreshed(tab).await?);
                out.set("narrowAgain", sub_step(tab, &set(NARROW)).await?);
                out.set("crash", strs(crash_logs(tab)));
                Ok(out)
            },
        )
        .await
    }

    /// A10-W-10（替 overlay/mod.rs `page_settles_layout_after_fonts_are_ready` 与 layout.rs
    /// `text_measuring_effects_track_the_settled_epoch`）：init 脚本扣住 `document.fonts.ready`；起页、下发夹具累积到
    /// 对手11回合且9张手牌的整帧（[`OHM_FRAME`]：对局中、对手手牌标记层 9 枚胶囊）、给对手副标题
    /// 4 枚 chip 并把对手面板拉到 640 → 量一次（base）；插样式表把副标题 chip / 对手手牌标记胶囊字号改大（模拟真字体
    /// 到达，不经宿主帧 / 视口变化）→ 放行前仍是旧删减：对手 / 卡组副标题溢出（stale）；放行 `fonts.ready` → 两帧内
    /// 两处副标题按新字宽重删到不溢出、可见 chip 变少；对手手牌标记 9 枚胶囊 stale 时须互相压盖（>10%，不构成即判失败、
    /// 不再跳过——ACCEPTANCE-LOG-r15b1 登记的空转），放行后须重排到压盖 ≤10% 或比 stale 小。
    pub(super) async fn w10(&self) -> R<Outcome> {
        let init = vec![
            FONT_GATE_JS.to_owned(),
            PROBES_JS.to_owned(),
            frames_init(&self.repo, &[OHM_FRAME])?,
        ];
        let res = self
            .with_wasm_overlay_opts(jobj! {}, init, true, async |tab: &Tab| {
                let held = tab
                    .eval("window.__hmFontsHeld ? window.__hmFontsHeld() : null")
                    .await?;
                push_frame(tab, OHM_FRAME).await?;
                raf_settle(tab, 300).await?;
                tab.eval("window.__hmOppChips(640)").await?;
                raf_settle(tab, 300).await?;
                let base = tab.eval("window.__hmSubs()").await?;
                tab.eval(LATE_FONT_JS).await?;
                raf_settle(tab, 300).await?;
                let stale = tab.eval("window.__hmSubs()").await?;
                tab.eval("window.__hmReleaseFonts()").await?;
                raf_settle(tab, 400).await?;
                let after = tab.eval("window.__hmSubs()").await?;
                Ok(jobj! {
                    "held" => held,
                    "base" => base,
                    "stale" => stale,
                    "after" => after,
                    "crash" => strs(crash_logs(tab)),
                })
            })
            .await?;
        let bad = judge_fonts(&res);
        Ok(outcome(
            bad.is_empty(),
            jobj! { "probe" => res, "bad" => strs(bad) },
            "第 50 帧、fonts.ready 扣住期间改大字号：对手 / 卡组副标题溢出、9 枚标记胶囊压盖 >10%（未重量）；放行后两帧内两处副标题不溢出且可见 chip 变少、标记胶囊压盖 ≤10% 或减小",
        ))
    }
}

/// 行已回填：行内 `background-image` 已写、`data-tile-src` 已摘。
fn tile_loaded(r: &Value) -> bool {
    r.prop("bg").truthy() && !r.prop("pending").truthy()
}

/// 行待加载：背景空着、挂着 `data-tile-src`。
fn tile_deferred(r: &Value) -> bool {
    !r.prop("bg").truthy() && r.prop("pending").truthy()
}

fn judge_pool(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let rows = res.prop("first").items();
    if rows.is_empty() {
        bad.push(format!(
            "随从池没有行（点开了 {} 档）",
            res.prop("opened").js_string()
        ));
        return bad;
    }
    let in_view: Vec<&Value> = rows
        .iter()
        .filter(|r| r.prop("gap").num() <= -4.0)
        .collect();
    let far: Vec<&Value> = rows
        .iter()
        .filter(|r| r.prop("gap").num() >= FAR_PX)
        .collect();
    if in_view.is_empty() {
        bad.push("可见区内没有随从池行".to_owned());
    }
    if far.is_empty() {
        bad.push(format!(
            "没有离可见区 ≥{FAR_PX}px 的行（{} 行都在附近）",
            rows.len()
        ));
    }
    for r in in_view.iter().filter(|r| !tile_loaded(r)) {
        bad.push(format!("可见区内的行没回填背景：{}", r.to_compact()));
    }
    for r in far.iter().filter(|r| !tile_deferred(r)) {
        bad.push(format!(
            "没滚到的行提前写了背景 / 没挂 data-tile-src：{}",
            r.to_compact()
        ));
    }
    if let Some(i) = res.prop("target").as_num() {
        let row = res
            .prop("second")
            .items()
            .iter()
            .find(|r| r.prop("i").num() == i);
        match row {
            Some(r) if r.prop("gap").num() <= -4.0 && tile_loaded(r) => {}
            Some(r) => bad.push(format!("滚进来的行没补上背景：{}", r.to_compact())),
            None => bad.push(format!("滚动后找不到第 {i} 行")),
        }
    }
    let watched = res.prop("watched");
    if watched.prop("pool").num() <= 0.0 {
        bad.push(format!(
            "收起前观察器里没有待加载的随从池行：{}",
            watched.to_compact()
        ));
    }
    let after = res.prop("after");
    if after.prop("rows").num() != 0.0 {
        bad.push(format!("收起 3 档后仍有行：{}", after.to_compact()));
    }
    if after.prop("stale").num() != 0.0 {
        bad.push(format!(
            "行卸下后观察器仍在观察脱离文档的行：{}",
            after.to_compact()
        ));
    }
    if !res.prop("crash").items().is_empty() {
        bad.push(format!(
            "页面 panic / 未捕获异常：{}",
            res.prop("crash").to_compact()
        ));
    }
    bad
}

/// 副标题删减的一步站得住：有宿主、面板显示、面板布局宽（`offsetWidth`）= 推的宽（不被 CSS 夹宽）、不溢出。
fn judge_sub_step(bad: &mut Vec<String>, res: &Value, step: &str, side: &str, want_w: i32) {
    let v = |k: &str| res.at(&[step, side, k]).num();
    if res.at(&[step, side]).is_nullish() {
        bad.push(format!("{step}：没有 #{side}-sub"));
        return;
    }
    if v("cw") <= 0.0 {
        bad.push(format!("{step}：#{side}-sub 宽 0（面板没显示）"));
        return;
    }
    if (v("layoutW") - f64::from(want_w)).abs() > 1.0 {
        bad.push(format!(
            "{step}：#{side}-panel 布局宽 {} ≠ 推的 {want_w}（被夹宽或没落位，场景不成立）",
            v("layoutW")
        ));
    }
    if v("sw") > v("cw") + 1.0 {
        bad.push(format!(
            "{step}：#{side}-sub 溢出 scrollWidth {} > clientWidth {}",
            v("sw"),
            v("cw")
        ));
    }
}

/// 两步可见 chip 数相同（`got` 是被测路径，`want` 是基准）。
fn same_n(bad: &mut Vec<String>, res: &Value, side: &str, got: &str, want: &str) {
    let n = |step: &str| res.at(&[step, side, "n"]).num();
    if n(got) != n(want) {
        bad.push(format!(
            "{side}：{got} 可见 chip {} ≠ {want} 的 {}",
            n(got),
            n(want)
        ));
    }
}

/// 场景构成了删减：宽的基准（`wide`）可见 chip 多于窄时（`narrow`）；不多说明 280 时就没删，测不出补回。
fn regrow(bad: &mut Vec<String>, res: &Value, side: &str, narrow: &str, wide: &str) {
    let n = |step: &str| res.at(&[step, side, "n"]).num();
    if n(wide) <= n(narrow) {
        bad.push(format!(
            "{side}：{wide} 可见 chip {} 不多于 {narrow} 的 {}（场景没构成删减）",
            n(wide),
            n(narrow)
        ));
    }
}

fn crash_bad(bad: &mut Vec<String>, res: &Value) {
    if !res.prop("crash").items().is_empty() {
        bad.push(format!(
            "页面 panic / 未捕获异常：{}",
            res.prop("crash").to_compact()
        ));
    }
}

/// 280 → 420 → 420 当场重画 → 280。
fn judge_width_steps(res: &Value, side: &str) -> Vec<String> {
    let mut bad = Vec::new();
    for (step, w) in [
        ("narrow", NARROW),
        ("wide", WIDE),
        ("wideFresh", WIDE),
        ("narrowAgain", NARROW),
    ] {
        judge_sub_step(&mut bad, res, step, side, w);
    }
    regrow(&mut bad, res, side, "narrow", "wideFresh");
    // 拉宽后补回：量在新宽落位之后（44217760 修对手、NEW-GW-02 疑卡组的缺陷是这里仍停在窄时的数）
    same_n(&mut bad, res, side, "wide", "wideFresh");
    same_n(&mut bad, res, side, "narrowAgain", "narrow");
    crash_bad(&mut bad, res);
    bad
}

fn judge_fonts(res: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    if !res.at(&["held", "proxied"]).truthy() {
        bad.push(format!("字体闸门没装上：{}", res.prop("held").to_compact()));
    }
    let v = |step: &str, side: &str, k: &str| res.at(&[step, side, k]).num();
    for side in ["opp", "deck"] {
        if res.at(&["stale", side]).is_nullish() || v("base", side, "n") <= 0.0 {
            bad.push(format!(
                "{side}：副标题没有 chip（base {}）",
                res.at(&["base", side]).to_compact()
            ));
            continue;
        }
        if v("stale", side, "sw") <= v("stale", side, "cw") + 1.0 {
            bad.push(format!(
                "{side}：放行前改大字号没有溢出（场景没构成「量的是旧字体」）：{}",
                res.at(&["stale", side]).to_compact()
            ));
        }
        if v("after", side, "sw") > v("after", side, "cw") + 1.0 {
            bad.push(format!(
                "{side}：fonts.ready 放行后没重删，仍溢出：{}",
                res.at(&["after", side]).to_compact()
            ));
        }
        if v("after", side, "n") >= v("stale", side, "n") {
            bad.push(format!(
                "{side}：放行后可见 chip 没变少：{} → {}",
                v("stale", side, "n"),
                v("after", side, "n")
            ));
        }
    }
    // 对手手牌标记：所选场景9枚胶囊，放行前改大字号须构成压盖（不构成即场景失败，不再跳过），放行后须重排到压盖减小
    let (n_ohm, stale_ohm, after_ohm) = (
        res.at(&["stale", "ohm", "n"]).num(),
        res.at(&["stale", "ohm", "overlap"]).num(),
        res.at(&["after", "ohm", "overlap"]).num(),
    );
    if n_ohm < 9.0 {
        bad.push(format!(
            "对手手牌标记只有 {n_ohm} 枚胶囊（应为 {OHM_FRAME} 场景的9枚）"
        ));
    } else if stale_ohm <= 0.1 {
        bad.push(format!(
            "放行前改大字号后标记胶囊压盖只有 {stale_ohm}（≤10%，场景没构成「旧字宽下的压盖」）：{}",
            res.at(&["stale", "ohm"]).to_compact()
        ));
    } else if after_ohm > 0.1 && after_ohm >= stale_ohm {
        bad.push(format!(
            "对手手牌标记胶囊放行后没重排：压盖 {stale_ohm} → {after_ohm}"
        ));
    }
    if !res.prop("crash").items().is_empty() {
        bad.push(format!(
            "页面 panic / 未捕获异常：{}",
            res.prop("crash").to_compact()
        ));
    }
    bad
}

#[cfg(test)]
mod replay_selection_tests {
    use super::*;

    #[test]
    fn selectors_follow_semantics_after_extra_frames_and_fail_when_absent() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(repo.join(REPLAY)).expect("replay fixture");
        for selection in [
            ReplayFrame::Mulligan,
            ReplayFrame::Constructed,
            ReplayFrame::Waiting,
            ReplayFrame::Pool,
            ReplayFrame::BgBoard,
            ReplayFrame::Grave,
        ] {
            let expected =
                select_replay(&text, selection).expect("original scenario remains present");
            if selection == ReplayFrame::Mulligan {
                assert_eq!(expected.at(&["opp", "hand"]).len(), 3);
                let mut wrong_hand = expected.clone();
                wrong_hand.prop_mut("opp").set("hand", Value::Array(vec![]));
                assert!(!selection.matches(&wrong_hand));
            }
            let padded = format!("{{\"seq\":-2}}\n{{\"seq\":-1}}\n{text}");
            assert!(select_replay(&padded, selection)
                .expect("semantic selection")
                .same(&expected));
            assert!(
                select_replay("{}\n", selection).is_err(),
                "{selection} must not fall back"
            );
        }
    }

    #[test]
    fn bg_board_requires_source_cards_for_the_first_rendered_group() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut state = replay_frame(&repo, ReplayFrame::BgBoard).expect("actual board");
        state.prop_mut("bg").set("heroes", Value::Array(vec![]));
        assert!(!ReplayFrame::BgBoard.matches(&state));
        let mut state = replay_frame(&repo, ReplayFrame::BgBoard).unwrap();
        state
            .prop_mut("bgPanel")
            .set("heroes", Value::Array(vec![]));
        assert!(!ReplayFrame::BgBoard.matches(&state));
    }

    #[test]
    fn pool_requires_actual_rows_and_browser_geometry_does_not_change_entity_facts() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(repo.join(REPLAY)).expect("replay fixture");
        let mut pool = select_replay(&text, ReplayFrame::Pool).expect("pool scenario");
        pool.prop_mut("bgPool").set("tiers", Value::Array(vec![]));
        assert!(!ReplayFrame::Pool.matches(&pool));
        let mut actual = select_replay(&text, ReplayFrame::Constructed).expect("hand scenario");
        let hand = actual.at(&["opp", "hand"]).clone();
        let game = actual.prop("game").clone();
        model_window(&mut actual);
        assert!(actual.at(&["opp", "hand"]).same(&hand));
        assert!(actual.prop("game").same(&game));
        assert_eq!(
            actual.at(&["hs", "hsWindow", "client", "width"]).num(),
            1920.0
        );
    }

    #[test]
    fn layout_score_model_preserves_real_identity_arrays_and_raw_missing_stats() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let raw = replay_frame(&repo, ReplayFrame::Mulligan).expect("actual mulligan");
        assert!(!raw.at(&["overlay", "mulligan", "miss"]).is_nullish());
        assert!(raw
            .at(&["overlay", "mulligan", "cards"])
            .items()
            .iter()
            .all(|c| c.prop("keepPct").is_nullish() && c.prop("keepWr").is_nullish()));
        let mut model = raw.clone();
        model_mulligan_scores_ready(&mut model).expect("four-cell model");
        for key in ["game", "opp", "board", "discover"] {
            assert!(model.prop(key).same(raw.prop(key)));
        }
        for (a, b) in raw
            .at(&["overlay", "mulligan", "cards"])
            .items()
            .iter()
            .zip(model.at(&["overlay", "mulligan", "cards"]).items())
        {
            for key in ["cardId", "name", "pos"] {
                assert!(a.prop(key).same(b.prop(key)));
            }
            assert!(!b.prop("keepPct").is_nullish() && !b.prop("keepWr").is_nullish());
        }
        assert!(model.at(&["overlay", "mulligan", "miss"]).is_nullish());
        let mut restored = model.clone();
        restored
            .prop_mut("overlay")
            .set("mulligan", raw.at(&["overlay", "mulligan"]).clone());
        assert!(
            restored.same(&raw),
            "only modeled stage score facts may change"
        );
        assert!(
            replay_frame(&repo, ReplayFrame::Mulligan)
                .unwrap()
                .same(&raw),
            "raw replay must not be mutated"
        );
    }

    #[test]
    fn actual_mulligan_scenario_retains_missing_stats_without_layout_model() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let actual = scenarios::scenario("ovl-mulligan-actual", &repo, "zh-CN", &jobj! {}).unwrap();
        let model = scenarios::scenario("ovl-mulligan", &repo, "zh-CN", &jobj! {}).unwrap();
        assert!(actual.prop("h160Model").is_nullish());
        assert!(!actual
            .at(&["state", "overlay", "mulligan", "miss"])
            .is_nullish());
        assert_eq!(
            model.prop("h160Model").as_str(),
            Some("synthetic-mulligan-scores-ready")
        );
        assert!(model
            .at(&["state", "overlay", "mulligan", "miss"])
            .is_nullish());
        assert!(actual
            .at(&["state", "opp"])
            .same(model.at(&["state", "opp"])));
    }
}
