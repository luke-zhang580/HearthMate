import { initSharedState } from './shared/context.js';
import { t, fmt, fmtOr, tEnumOr, tOr } from './shared/i18n.js';
import { makeRenderScheduler } from './shared/schedule.js';
import { activeTileLoader } from './shared/tileLoader.js';
import {
  buildCardRow,
  buildUnknownRow,
  type CardRowOpts,
  type CardRowStyle,
} from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';
import { initOverlayBg, renderBgPanel } from './overlayBg.js';
import { metaOf, metaNum } from './overlayMath.js';
import { errorText } from '../../shared/format.js';
import {
  cardPopPosition,
  fitMoreTotal,
  genPoolSearchEnabled,
  isSoloPanelName,
  SOLO_PANEL_NAMES,
  type SoloPanelName,
  overlayFontPx,
  fitPopExtraRows,
  fitPopKeepItems,
  popArtMaxHeightVh,
  synergyKeySet,
  synergyLinked,
  turnChimeVolume,
} from '../../shared/overlay.js';
import { stripSetPrefix } from '../../shared/cardId.js';
import {
  initOverlayConstructed,
  invalidateOverlayFps,
  renderArenaDraftPanel,
  renderDeckPanel,
  renderOppPanel,
  renderHandMarks,
} from './overlayConstructed.js';
import {
  initOverlayFrame,
  positionPanel,
  applySize,
  fitBodiesZoom,
  enqueueZoom,
  bindBodyLoadRefit,
  bindDrag,
  bindResize,
  startDrag,
  isOverlayPointerBusy,
  syncClickThroughLock,
} from './overlayFrame.js';
import {
  initOverlayHud,
  secretSection,
  graveSection,
  effectsSection,
  playOrderSection,
  gameChangersSection,
  discoverSection,
  mySecretsSection,
  currentHandSection,
  mulliganSection,
  fillFooterThink,
  patchFooterThink,
  patchCounters,
  patchHeroHp,
  renderStreamerMasks,
  noteStreamerGameFlow,
  updateTurnElapsed,
  ensureTurnElapsedTimer,
  metaForIds,
  metaSourcesForIds,
  getGraveMineCollapsed,
  getGraveOppCollapsed,
} from './overlayHud.js';

/** 独立窗口单面板：?panel=deck|opp；全屏悬浮层为空 */
const soloPanel = new URLSearchParams(location.search).get('panel');

let state: AppState | null = null;
// 共享模块（i18n / 卡行 / 弹层）经此闭包读取本窗口最新 state
initSharedState(() => state);

/** 本窗口由 preload-overlay.ts 注入，暴露面为 OverlayApi 最小面（一次性收窄，见 types.d.ts Window.api） */
const api = window.api as OverlayApi;
/** 悬浮层分区折叠（默认展开） */
const overlayFold = {
  secrets: false,
  gcMine: false,
  gcOpp: false,
  fxMine: false,
  fxOpp: false,
  poMine: false,
  poOpp: false,
};
type OverlayFoldKey = keyof typeof overlayFold;

function bindOverlayFold(head: HTMLElement, key: OverlayFoldKey): void {
  head.style.cursor = 'pointer';
  makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    overlayFold[key] = !overlayFold[key];
    render();
  });
}

function overlayFoldMark(key: OverlayFoldKey): string {
  return overlayFold[key] ? '▸' : '▾';
}

/** 上一帧 myTurn（对局中），用于回合提示音 */
let lastOverlayMyTurn = false;

function makeKeyboardClickable(el: HTMLElement): void {
  el.tabIndex = 0;
  el.setAttribute('role', 'button');
  el.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    event.preventDefault();
    el.click();
  });
}

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;
const deckPanel = $('#deck-panel');
const oppPanel = $('#opp-panel');
const bgPanel = $('#bg-panel');
const arenaDraftPanel = document.getElementById('arena-draft-panel');
const arenaDraftStage = document.getElementById('arena-draft-stage');
const cardPop = $('#card-pop');
const handMarksStrip = document.getElementById('hand-marks');
const streamerMask = document.getElementById('streamer-mask');
const streamerMaskBg = document.getElementById('streamer-mask-bg');

/**
 * ?panel= 名字 → 面板元素（solo 布局与 main() 的「只留自己」共用一张表）。
 * Record<SoloPanelName,…> 保证名单里新增面板时这里编译期就会缺键报错。
 */
const panelByName: Record<SoloPanelName, HTMLElement | null> = {
  deck: deckPanel,
  opp: oppPanel,
  bg: bgPanel,
  arena: arenaDraftPanel,
};

/** 枚举翻译（缺 raw 回退空串，与主窗 misc.unknown 不同）；口径单源见 i18n.tEnumOr */
function tEnum(prefix: string, raw?: string): string {
  return tEnumOr(prefix, raw, t('misc.unknown'));
}

/** 悬浮层卡牌行样式：行根 class 与品质卡名 title 文案（与主窗 mkDeckRow 的差异点） */
const ROW_STYLE: CardRowStyle = {
  rowClass: 'row',
  premiumNameTitle: (name, quality) =>
    fmtOr('overlay.premiumName', '{name} ({quality})', { name, quality }),
};

/* ---------- 卡行 tile 背景懒加载（P2-15c，战棋池方案共享化） ---------- */
/**
 * 面板 build 期间由 withTileLoader 把共享槽位指到自己的 loader（shared/tileLoader.ts，
 * try/finally 保证出口恢复），期间所有 mkRow（含各区块构建器）自动走懒加载；
 * 槽位为 null 时 mkRow 保持同步写背景（战棋主区、弹层等小列表）。
 */
function mkRow(opts: CardRowOpts): HTMLElement {
  return buildCardRow(ROW_STYLE, opts, activeTileLoader());
}

/**
 * 内容指纹直接用共享 contentFp（默认稳定哨兵 fp:err，不再令面板每帧 dirty 空转）。
 * IPC 连续 'state' 合并成一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建）。
 */
const { render, scheduleRender } = makeRenderScheduler(renderOverlayFrame);

initOverlayFrame({
  soloPanel,
  api,
  deckPanel,
  oppPanel,
});
initOverlayHud({
  soloPanel,
  $,
  mkRow,
  api,
  render,
  scheduleRender,
  makeKeyboardClickable,
  bindOverlayFold,
  overlayFoldMark,
  overlayFold,
  tEnum,
  streamerMask,
  streamerMaskBg,
});
initOverlayConstructed({
  soloPanel,
  deckPanel,
  oppPanel,
  bgPanel,
  arenaDraftPanel,
  arenaDraftStage,
  handMarksStrip,
  $,
  mkRow,
  tEnum,
  api,
  render,
  makeKeyboardClickable,
  bindOverlayFold,
  overlayFoldMark,
  secretSection,
  graveSection,
  effectsSection,
  playOrderSection,
  gameChangersSection,
  discoverSection,
  mySecretsSection,
  currentHandSection,
  mulliganSection,
  fillFooterThink,
  unknownRow,
  overlayFold,
  get graveMineCollapsed() {
    return getGraveMineCollapsed();
  },
  get graveOppCollapsed() {
    return getGraveOppCollapsed();
  },
  metaForIds,
  metaSourcesForIds,
  updateTurnElapsed,
  ensureTurnElapsedTimer,
  positionPanel,
});
initOverlayBg({
  soloPanel,
  bgPanel,
  $,
  mkRow,
  render,
  makeKeyboardClickable,
  tEnum,
  api,
});

function renderOverlayFrame(): void {
  if (!state) return;
  document.documentElement.lang = state.lang;
  const s = state.settings;
  document.documentElement.style.setProperty('--panel-alpha', String(s.overlayOpacity));

  // 根字号驱动面板内 em 文字缩放（布局尺寸仍用 px）
  const fontPx = `${overlayFontPx(s.overlayFontScale)}px`;
  deckPanel.style.fontSize = fontPx;
  oppPanel.style.fontSize = fontPx;
  if (bgPanel) bgPanel.style.fontSize = fontPx;
  if (arenaDraftPanel) arenaDraftPanel.style.fontSize = fontPx;
  // 穿透锁翻转时上次已发的穿透值失效（O-22）
  syncClickThroughLock(!!s.clickThroughLocked);

  // 双屏主播模式：extraWindows + streamerMode 时主进程保持全屏悬浮层可见，
  // 但它只承载主播遮罩贴片——deck/opp/bg/手牌标记全部隐藏（遮罩拖拽仍可用）。
  // 独立面板窗（soloPanel）不受影响。deck/opp/bg 只加 hidden 不清 DOM，指纹保留；
  // 竞技场评分层与手牌弧形条被清空 DOM，指纹随之作废（O-01），退出主播模式后按内容补渲染。
  if (!soloPanel && s.extraWindows && s.streamerMode) {
    deckPanel.classList.add('hidden');
    oppPanel.classList.add('hidden');
    if (bgPanel) bgPanel.classList.add('hidden');
    if (arenaDraftPanel) arenaDraftPanel.classList.add('hidden');
    if (arenaDraftStage) {
      arenaDraftStage.classList.add('hidden');
      arenaDraftStage.setAttribute('aria-hidden', 'true');
      const opts = document.getElementById('arena-draft-options');
      if (opts?.childElementCount) opts.innerHTML = '';
    }
    if (handMarksStrip) {
      handMarksStrip.classList.add('hidden');
      // 与 renderHandMarks 的隐藏路径一致：清空 chips
      const chipsHost = document.getElementById('hand-marks-chips');
      if (chipsHost?.childElementCount) chipsHost.innerHTML = '';
    }
    // DOM 已清空的面板必须同步清真指纹（此前写进从未被读的 lastContentFp）
    invalidateOverlayFps(['hand', 'arena']);
    if (cardPopCtl.activeCardId()) hideCardPop();
    renderStreamerMasks();
    return;
  }

  let deckExplicitH: boolean;
  let oppExplicitH: boolean;

  if (isSoloPanelName(soloPanel)) {
    for (const name of SOLO_PANEL_NAMES) {
      const el = panelByName[name];
      if (!el) continue;
      if (name === soloPanel) {
        el.classList.remove('hidden');
        el.style.transform = '';
        el.style.width = '100%';
        el.style.height = '100%';
        el.style.maxHeight = 'none';
        el.style.left = '';
        el.style.top = '';
        el.style.position = 'static';
      } else {
        el.classList.add('hidden');
      }
    }
    deckExplicitH = soloPanel === 'deck';
    oppExplicitH = soloPanel === 'opp';
  } else {
    const panelW = (s.overlaySizeDeck.w > 0 ? s.overlaySizeDeck.w : 280) * s.overlayScale;
    const deckPos = positionPanel(deckPanel, s.overlayPosDeck, innerWidth - panelW - 28, 110);
    const oppPos = positionPanel(oppPanel, s.overlayPosOpp, 28, 110);
    if (bgPanel) {
      positionPanel(bgPanel, s.overlayPosBg ?? { x: -1, y: -1 }, 28, 110);
      bgPanel.style.width = '280px';
      bgPanel.style.transform = `scale(${s.overlayScale})`;
    }
    // 全屏选秀用卡下舞台（CSS vh），不再定位可拖列表面板
    if (arenaDraftPanel && !arenaDraftPanel.classList.contains('hidden')) {
      positionPanel(
        arenaDraftPanel,
        s.overlayPosArena ?? { x: -1, y: -1 },
        Math.max(28, (innerWidth - 280) / 2),
        28,
      );
      arenaDraftPanel.style.width = '280px';
      arenaDraftPanel.style.transform = `scale(${s.overlayScale})`;
    }
    applySize(deckPanel, s.overlaySizeDeck, deckPos?.y);
    applySize(oppPanel, s.overlaySizeOpp, oppPos?.y);
    deckPanel.style.transform = `scale(${s.overlayScale})`;
    oppPanel.style.transform = `scale(${s.overlayScale})`;
    deckExplicitH = s.overlaySizeDeck.h > 0;
    oppExplicitH = s.overlaySizeOpp.h > 0;
  }

  const { drafting, dirty: arenaDirty } = renderArenaDraftPanel();
  const deckDirty = drafting ? false : renderDeckPanel();
  const oppDirty = drafting ? false : renderOppPanel();
  const bgDirty = drafting ? false : renderBgPanel();
  const handDirty = drafting ? false : renderHandMarks();
  renderStreamerMasks();

  // 思考时间每秒变，不进内容指纹；跳过重建时只改这一行文本
  patchFooterThink($('#deck-footer'));
  // 先刷新徽章再测缩放：徽章在 .panel-body 外，增减会改变内容区可用高度
  const counterRefit = patchCounters();
  patchHeroHp();

  const zoomJobs: { panel: HTMLElement; explicitH: boolean }[] = [];
  if (soloPanel === 'deck' || soloPanel === 'opp') {
    const active = soloPanel === 'deck' ? deckPanel : oppPanel;
    const dirty = (soloPanel === 'deck' ? deckDirty : oppDirty) || counterRefit[soloPanel];
    enqueueZoom(active, soloPanel, dirty, true, zoomJobs);
  } else {
    enqueueZoom(deckPanel, 'deck', deckDirty || counterRefit.deck, deckExplicitH, zoomJobs);
    enqueueZoom(oppPanel, 'opp', oppDirty || counterRefit.opp, oppExplicitH, zoomJobs);
  }
  if (zoomJobs.length) fitBodiesZoom(zoomJobs);

  const anyDirty = deckDirty || oppDirty || bgDirty || handDirty || arenaDirty;
  if (anyDirty) reconcileCardPop();
  // 内存读卡悬停高亮：只在 DOM 重建或悬停卡变化时重涂（O-13）
  void applyMemHover(anyDirty);
}

/**
 * 重渲染后维持卡牌大图弹窗：面板 body 每次重建会让原悬停行失效，
 * 若仍在悬停同一张牌就重新锚定并保持显示（对局中状态频繁广播时不再闪烁/秒消），
 * 该牌已从列表消失才隐藏。真正的鼠标移开由 mouseout 处理。
 */
/** 按 data-card-id 精确找行：无 CSS.escape 时不拼原始字符串进选择器，改为遍历 + 全等比较 */
function findCardRow(cardId: string): HTMLElement | null {
  if (typeof window.CSS?.escape === 'function') {
    return document.querySelector(`[data-card-id="${CSS.escape(cardId)}"]`) as HTMLElement | null;
  }
  for (const el of document.querySelectorAll<HTMLElement>('[data-card-id]')) {
    if (el.dataset.cardId === cardId) return el;
  }
  return null;
}

function reconcileCardPop(): void {
  cardPopCtl.reconcile();
}

/* ---------- 悬停卡牌大图（共享控制器；悬浮层差异经配置注入） ---------- */
/** 弹层底部本地 meta 行（有数据才显示） */
function buildPopMetaLine(cardId: string): HTMLElement | null {
  const meta = metaOf(cardId);
  if (!meta || (meta.wr == null && meta.mullKeep == null)) return null;
  const line = document.createElement('div');
  line.className = 'pop-meta';
  const sample = state?.metaStatsSample ? ` · ${t('meta.sampleTag')}` : '';
  line.textContent =
    fmt('meta.line', {
      wr: meta.wr != null ? metaNum(meta.wr) : '—',
      mullKeep: meta.mullKeep != null ? metaNum(meta.mullKeep) : '—',
    }) + sample;
  return line;
}

/** 按键集合给全文档 [data-card-id] 涂 .synergy（键集合由 shared synergyKeySet 计算） */
function applySynergyKeys(
  hoverCardId: string,
  keys: ReadonlySet<string>,
  includeSelf: boolean,
): void {
  const hoverKey = stripSetPrefix(hoverCardId);
  document.querySelectorAll<HTMLElement>('[data-card-id]').forEach((el) => {
    el.classList.toggle(
      'synergy',
      synergyLinked({
        elCardId: el.dataset.cardId,
        elPossibleIds: el.dataset.possibleIds,
        hoverKey,
        keys,
        includeSelf,
      }),
    );
  });
}

function applyDeckSynergy(
  cardId: string,
  det: {
    related: { cardId: string }[];
    parents: { cardId: string }[];
    dynamic?: { cards?: { cardId: string }[] } | null;
  },
  possibleIds: string,
  opts?: { includeSelf?: boolean },
): ReadonlySet<string> {
  const keys = synergyKeySet(cardId, det, possibleIds);
  applySynergyKeys(cardId, keys, !!opts?.includeSelf);
  return keys;
}

let lastMemHover = '';
/** 内存读卡悬停的协同键集合（只留 Set，不长期持有整份 CardDetailVM，O-21） */
let lastMemHoverKeys: ReadonlySet<string> | null = null;

const cardPopCtl = createCardPop({
  pop: cardPop,
  popSelector: '#card-pop',
  guardPopLeave: true,
  position: positionPop,
  findAnchor: findCardRow,
  getCardDetails: (cardId, premium) => api.getCardDetails(cardId, premium),
  onDetails: (cardId, det, anchor) => {
    applyDeckSynergy(cardId, det, anchor.dataset.possibleIds ?? '');
  },
  onHide: () => {
    document.querySelectorAll('.synergy').forEach((el) => el.classList.remove('synergy'));
    lastMemHover = '';
    lastMemHoverKeys = null;
  },
  // 卡图异步加载：onload 后重新按视口裁剪+定位（否则加载前测得偏矮而溢出）
  asyncArt: true,
  // 未知生成牌（✦ chip）：用创建者 related 作「可能的牌」池
  possiblePool: true,
  buildMetaLine: buildPopMetaLine,
  // 详情返回时锚点已脱离 DOM：收起，避免大图按旧矩形跳位
  hideWhenDetailAnchorLost: true,
  // 全屏悬浮层窗口 focusable:false，搜索框永远收不到键盘（P2-24）：只在独立面板窗渲染
  genPoolSearch: genPoolSearchEnabled(soloPanel),
});

function hideCardPop(): void {
  cardPopCtl.hide();
}

/**
 * 内存读卡悬停协同高亮。同一张卡且本帧无面板重建时什么都不做（O-13：不再每帧全文档扫 class）；
 * 只有 DOM 重建（dirty）或悬停卡变化时才重涂。
 */
async function applyMemHover(dirty: boolean): Promise<void> {
  if (!state || cardPopCtl.activeCardId()) return;
  const id = state.hs.memReader?.hoverCardId;
  if (!id) {
    if (lastMemHover) {
      lastMemHover = '';
      lastMemHoverKeys = null;
      document.querySelectorAll('.synergy').forEach((el) => el.classList.remove('synergy'));
    }
    return;
  }
  // DOM 重建后 .synergy 会丢：同一张卡用缓存键集合重涂，避免每帧 IPC 与全文档扫描
  if (id === lastMemHover && lastMemHoverKeys) {
    if (dirty) applySynergyKeys(id, lastMemHoverKeys, true);
    return;
  }
  if (id !== lastMemHover) {
    document.querySelectorAll('.synergy').forEach((el) => el.classList.remove('synergy'));
    lastMemHoverKeys = null;
    lastMemHover = id;
  }
  try {
    const det = await api.getCardDetails(id, 0);
    if (lastMemHover !== id || cardPopCtl.activeCardId()) return;
    lastMemHoverKeys = applyDeckSynergy(id, det, '', { includeSelf: true });
  } catch {
    if (lastMemHover === id) lastMemHoverKeys = null;
  }
}

/**
 * 把弹窗内容压进视口高度：弹窗大体鼠标穿透无法滚动，故超高时
 * 先把相关卡网格切成双列，再从尾部逐行裁掉并累加到「还有 N 张」提示。
 * 生成池浏览器已分页，禁止再裁行，以免搜索/分页失效。
 * 布局读取有上限：切列后 1 次、批量删行后 1 次、校正后 1 次、卡图压缩后 1 次（O-15）。
 */
function fitPopToViewport(): void {
  const limit = innerHeight - 16;
  let h = cardPop.offsetHeight;
  if (h <= limit) return;
  // 1) 所有相关卡网格切双列（行数减半）
  cardPop
    .querySelectorAll('.pop-rel-grid:not(.two-col)')
    .forEach((g) => g.classList.add('two-col'));
  h = cardPop.offsetHeight;
  if (h <= limit) return;
  // 生成池网格已自带分页，禁止再裁行；按区块 class 认（搜索框在全屏悬浮层不渲染，P2-24）
  const isGenGrid = (grid: HTMLElement): boolean => !!grid.closest('.pop-genpool');
  // 2) 仍超高：按行高估算需删行数后批量删（不在循环里反复读 offsetHeight 强制同步布局）
  const grids = [...cardPop.querySelectorAll('.pop-rel-grid')].filter(
    (g) => !isGenGrid(g as HTMLElement),
  ) as HTMLElement[];
  let trimmed = 0;
  let lastRowH = 26 + 3;
  const trimRows = (grid: HTMLElement, rowsToDrop: number): number => {
    const cols = grid.classList.contains('two-col') ? 2 : 1;
    const items = grid.children.length;
    // 行数 → 保留张数换算单源：shared/overlay.fitPopKeepItems（rowH=1 时 overflow 即行数）
    const { needRows, keepItems } = fitPopKeepItems({ items, cols, overflow: rowsToDrop, rowH: 1 });
    for (let i = items; i > keepItems; i--) {
      const last = grid.lastElementChild;
      if (!last) break;
      grid.removeChild(last);
      trimmed++;
    }
    return needRows;
  };
  for (let gi = grids.length - 1; gi >= 0 && h > limit; gi--) {
    const grid = grids[gi];
    if (grid.children.length === 0) continue;
    const firstRow = grid.firstElementChild as HTMLElement | null;
    const rowH = (firstRow?.offsetHeight || 26) + 3; // 3 = 网格 gap
    lastRowH = rowH;
    const dropped = trimRows(grid, Math.ceil((h - limit) / rowH));
    h -= dropped * rowH;
  }
  // 3) 估算误差校正：只读一次布局，按超出像素一次算出还要删的行数（最多 8 行）
  const over = cardPop.offsetHeight - limit;
  let extra = fitPopExtraRows(over, lastRowH);
  while (extra > 0) {
    const grid = grids.filter((g) => g.children.length > 0).pop();
    if (!grid) break;
    extra -= trimRows(grid, extra);
  }
  if (trimmed > 0) {
    const wrap = cardPop.querySelector('.pop-related-wrap') ?? cardPop;
    let more = wrap.querySelector('.pop-rel-more.fit-more') as HTMLElement | null;
    if (!more) {
      more = document.createElement('div');
      more.className = 'pop-rel-more fit-more';
      wrap.append(more);
    }
    // 二次调用（如卡图 onload 后再裁）累计，不用本轮的小数覆盖上轮的「还有 N 张」
    const total = fitMoreTotal(Number(more.dataset.trimmed), trimmed);
    more.dataset.trimmed = String(total);
    more.textContent = fmt('pop.more', { n: total });
  }
  // 生成池仍超高：一次算出卡图 max-height，不裁池
  const art = cardPop.querySelector('.pop-art img') as HTMLElement | null;
  if (art) {
    const overPx = cardPop.offsetHeight - limit;
    if (overPx > 0) {
      const cur = parseFloat(art.style.maxHeight);
      const mh = popArtMaxHeightVh({
        overPx,
        artPx: art.offsetHeight,
        innerH: innerHeight,
        startVh: Number.isFinite(cur) && cur > 0 ? cur : 52,
      });
      art.style.maxHeight = `${mh}vh`;
    }
  }
}

function positionPop(anchor: HTMLElement): void {
  fitPopToViewport();
  const ar = anchor.getBoundingClientRect();
  const popW = cardPop.offsetWidth || 270;
  const popH = cardPop.offsetHeight || 360;
  const { x, y } = cardPopPosition({
    prefer: 'left',
    anchorLeft: ar.left,
    anchorRight: ar.right,
    anchorTop: ar.top,
    popW,
    popH,
    innerW: innerWidth,
    innerH: innerHeight,
  });
  cardPop.style.left = `${x}px`;
  cardPop.style.top = `${y}px`;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
function unknownRow(count: number): HTMLElement {
  return buildUnknownRow('row', count);
}

async function main(): Promise<void> {
  // 单面板独立窗口（deck/opp/bg/arena 四种，与 main/overlayPolicy.EXTRA_PANELS 同口径）：
  // 隐藏其余面板；标题栏靠 body.solo-panel 的 -webkit-app-region:drag 拖动整窗，
  // 同一条 CSS 还负责清掉无边框窗口里多余的圆角/边框/投影（P1-2 / P2-30）。
  if (isSoloPanelName(soloPanel)) {
    document.body.classList.add('solo-panel');
    for (const name of SOLO_PANEL_NAMES) {
      if (name !== soloPanel) panelByName[name]?.classList.add('hidden');
    }
  }
  state = await api.getState();
  lastOverlayMyTurn = !!(state.game.inGame && state.game.myTurn);
  noteStreamerGameFlow(state.game.inGame, !!state.settings.streamerMode);
  bindDrag(deckPanel, 'overlayPosDeck');
  bindDrag(oppPanel, 'overlayPosOpp');
  if (bgPanel) bindDrag(bgPanel, 'overlayPosBg');
  if (arenaDraftPanel) bindDrag(arenaDraftPanel, 'overlayPosArena');
  // 三选一评分舞台：舞台本身 pointer-events:none 穿透游戏，只有左上角手柄可抓（P2-30）。
  // 与列表面板共用 overlayPosArena —— 两者互斥出现（全屏走舞台、solo 窗走列表面板）。
  if (arenaDraftStage) {
    const arenaHandle = document.getElementById('arena-draft-handle');
    if (arenaHandle) bindDrag(arenaDraftStage, 'overlayPosArena', arenaHandle);
  }
  if (streamerMask) bindDrag(streamerMask, 'overlayPosStreamerMask');
  if (streamerMaskBg) bindDrag(streamerMaskBg, 'overlayPosStreamerMaskBg');
  if (handMarksStrip) {
    // 标记条只经专属手柄拖动，chip 区域不再整条抢占。
    // 舞台本身 pointer-events:none（CSS），指针事件只从手柄与圆球（pointer-events:auto）冒泡上来：
    // 因此「Alt+左键」只在按住圆球时可整条拖动，条上空白处不可拖（O-17，与 CSS 口径一致）。
    const handle = document.getElementById('hand-marks-handle');
    bindDrag(handMarksStrip, 'overlayPosHandMarks', handle ?? undefined);
    if (!soloPanel) {
      handMarksStrip.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || !e.altKey || isOverlayPointerBusy()) return;
        e.preventDefault();
        startDrag(handMarksStrip, 'overlayPosHandMarks', handMarksStrip, e);
      });
    }
    document.getElementById('hand-marks-chips')?.addEventListener('pointerdown', (e) => {
      // 圆球按下不触发拖拽；按住 Alt 时放行给标记条的整体拖拽（上面的 Alt 监听）
      if (!e.altKey) e.stopPropagation();
    });
    cardPopCtl.bindHoverContainer(handMarksStrip);
  }
  // 独立窗口由 OS 缩放，不再绑面板内拉伸把手
  if (!soloPanel) {
    bindResize(deckPanel, 'overlaySizeDeck');
    bindResize(oppPanel, 'overlaySizeOpp');
  }
  // 悬停大图：事件委托绑在各稳定 body 容器上（滚动时收起）
  cardPopCtl.bindHoverContainer($('#deck-body'));
  cardPopCtl.bindHoverContainer($('#opp-body'));
  if (bgPanel) cardPopCtl.bindHoverContainer($('#bg-body'));
  if (arenaDraftPanel) cardPopCtl.bindHoverContainer($('#arena-draft-body'));
  // 捕获阶段监听 img load：卡条若改为 <img> 或弹窗外图片撑高时重测缩放（只绑一次）
  bindBodyLoadRefit(deckPanel);
  bindBodyLoadRefit(oppPanel);
  if (bgPanel) bindBodyLoadRefit(bgPanel);
  window.addEventListener('resize', () => scheduleRender());
  render();
  ensureTurnElapsedTimer();
  api.onState((s) => {
    if (state && s.seq <= state.seq) return;
    const prevTurn = lastOverlayMyTurn;
    state = s;
    noteStreamerGameFlow(s.game.inGame, !!s.settings.streamerMode);
    const myTurn = !!(s.game.inGame && s.game.myTurn);
    const ownsTurnSound = s.settings.extraWindows
      ? soloPanel === 'deck' || (!soloPanel && !s.hs.extraDeckWindowReady)
      : !soloPanel;
    if (ownsTurnSound && s.settings.turnSound && myTurn && !prevTurn) playTurnChime();
    lastOverlayMyTurn = myTurn;
    scheduleRender();
    updateTurnElapsed();
    // 秒表按对局起停（局外不空跑，O-16）：每次状态推送确保该活着时活着
    ensureTurnElapsedTimer();
  });
  api.rendererReady();
}

/* ---------- 启动失败兜底（O-02） ---------- */
/**
 * 悬浮层没有主窗那样的状态页：getState() / 初始化抛错时 onState 永不注册、整窗白屏。
 * 这里至少在左上角落一行错误（不依赖 i18n——state 可能根本没拿到），并写 console 便于排查。
 */
let fatalHideTimer: ReturnType<typeof setTimeout> | null = null;

function showFatalBanner(kind: 'boot' | 'unhandled', err: unknown): void {
  const msg = errorText(err);
  console.error(`[overlay] ${kind}:`, err);
  let el = document.getElementById('overlay-fatal');
  if (!el) {
    el = document.createElement('div');
    el.id = 'overlay-fatal';
    el.setAttribute('role', 'alert');
    document.body.append(el);
  }
  const head = tOr(
    kind === 'boot' ? 'overlay.fatalBoot' : 'overlay.fatalUnhandled',
    kind === 'boot' ? 'HearthMate overlay failed to start' : 'HearthMate overlay error',
  );
  el.textContent = `${head}: ${msg}`;
  el.classList.remove('hidden');
  // 启动失败常驻；运行期偶发错误提示几秒后收起，不长期挡住游戏画面
  if (fatalHideTimer) clearTimeout(fatalHideTimer);
  fatalHideTimer = null;
  if (kind !== 'boot') {
    fatalHideTimer = setTimeout(() => {
      fatalHideTimer = null;
      el?.classList.add('hidden');
    }, 8000);
  }
}

window.addEventListener('unhandledrejection', (e) => {
  showFatalBanner('unhandled', e.reason);
});
window.addEventListener('error', (e) => {
  showFatalBanner('unhandled', e.error ?? e.message);
});

/** WebAudio 两声提示：880Hz / 1320Hz 各 120ms，音量随设置（默认 0.5） */
let chimeCtx: AudioContext | null = null;

function playTurnChime(): void {
  try {
    const vol = turnChimeVolume(state?.settings.turnSoundVolume);
    // 复用单例 AudioContext：每回合 new + close 会反复建销音频线程
    if (!chimeCtx) {
      const Ctx =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      chimeCtx = new Ctx();
    }
    const ctx = chimeCtx;
    if (ctx.state === 'suspended') void ctx.resume();
    const beep = (freq: number, when: number) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.value = freq;
      gain.gain.value = vol;
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(when);
      osc.stop(when + 0.12);
    };
    const t0 = ctx.currentTime;
    beep(880, t0);
    beep(1320, t0 + 0.14);
  } catch {
    /* 音频失败静默 */
  }
}

main().catch((err: unknown) => showFatalBanner('boot', err));
