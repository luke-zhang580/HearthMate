import { initSharedState } from './shared/context.js';
import { t, fmt, tOr, fmtOr, tEnumOr, isArenaGameType, displayDeckName } from './shared/i18n.js';
import { contentFp, makeRenderScheduler } from './shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader, type TileLazyLoader } from './shared/dom.js';
import {
  buildCardRow,
  buildUnknownRow,
  type CardRowOpts,
  type CardRowStyle,
} from './shared/cardRow.js';
import { createCardPop } from './shared/cardPop.js';

/** 独立窗口单面板：?panel=deck|opp；全屏悬浮层为空 */
const soloPanel = new URLSearchParams(location.search).get('panel');

let state: AppState | null = null;
// 共享模块（i18n / 卡行 / 弹层）经此闭包读取本窗口最新 state
initSharedState(() => state);

/** 本窗口由 preload-overlay.ts 注入，暴露面为 OverlayApi 最小面（一次性收窄，见 types.d.ts Window.api） */
const api = window.api as OverlayApi;
let lastIgnoreSent: boolean | null = null;
type DragPosKey =
  | 'overlayPosDeck'
  | 'overlayPosOpp'
  | 'overlayPosBg'
  | 'overlayPosArena'
  | 'overlayPosHandMarks'
  | 'overlayPosStreamerMask'
  | 'overlayPosStreamerMaskBg';
/** 按屏幕比例（0–1）记忆位置的拖拽键：分辨率无关（主播遮罩） */
const RATIO_POS_KEYS: ReadonlySet<DragPosKey> = new Set([
  'overlayPosStreamerMask',
  'overlayPosStreamerMaskBg',
]);
let drag: {
  el: HTMLElement;
  key: DragPosKey;
  dx: number;
  dy: number;
  /** 发起拖拽的指针与捕获元素：指针移出窗口仍能收到 move/up */
  pointerId?: number;
  captureEl?: HTMLElement;
} | null = null;
/** 墓地区块折叠状态（默认折叠，不进设置） */
let graveMineCollapsed = true;
let graveOppCollapsed = true;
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
/** 抽牌概率区块折叠状态（默认展开，不进设置） */
let drawStatsCollapsed = false;
/** 战棋随从池区块折叠状态（默认折叠） */
let bgPoolCollapsed = true;
/** 战棋「上次战斗」区块折叠状态（默认折叠） */
let bgCombatCollapsed = true;
/** 战棋「重摆」模式：本地调整我方顺序并重跑模拟 */
let bgResimMode = false;
let bgResimMine: BgBoardCardVM[] | null = null;
let bgResimOpp: BgBoardCardVM[] | null = null;
let bgResimOdds: BgSimResultVM | null = null;
let bgResimStatus: 'idle' | 'loading' | 'error' = 'idle';
let bgResimSignature = '';
let bgResimRequestSeq = 0;
let bgBoardIoOpen = false;
let bgBoardIoText = '';
let bgBoardIoMsg = '';
/** 战棋随从池种族筛选：null/'ALL' = 全部 */
let bgPoolRaceFilter: string | null = null;
/** 战棋随从池：已展开的酒馆等级（手风琴，默认全收起） */
const bgPoolOpenTiers = new Set<number>();
let resize: {
  el: HTMLElement;
  key: 'overlaySizeDeck' | 'overlaySizeOpp';
  startX: number;
  startY: number;
  startW: number;
  startH: number;
  /** 本次拖拽是否调整过高度（纯横向拖拽时保持原高度设置，不锁定为固定高） */
  hTouched: boolean;
  /** 拖拽开始时面板是否已是固定高度（此时横向拖动也需要实时重算内容缩放） */
  fixedH: boolean;
  pointerId?: number;
  captureEl?: HTMLElement;
} | null = null;

let turnElapsedTimer: ReturnType<typeof setInterval> | null = null;

/** 按本地原型名查找云端胜率与样本（精确 / 忽略大小写 / slug 化；与 archetypes.lookupArchetypeStat 同口径） */
function lookupArchetypeStat(
  name: string,
  map: Record<string, { wr: number; n: number }>,
): { wr: number; n: number } | undefined {
  if (!name || !map) return undefined;
  if (map[name]) return map[name];
  const lower = name.toLowerCase();
  if (map[lower]) return map[lower];
  const slug = lower.replace(/\s+/g, '-');
  if (map[slug]) return map[slug];
  // 反向：云端 slug 含本地英文词时（如 pure-paladin ↔ Paladin）不强制猜，避免误配
  return undefined;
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

/** 各面板上次 DOM 重建的内容指纹；相同则跳过重建与 fitBodyZoom。bgPool 与 bg 分离，池不随英雄状态重建 */
const lastContentFp = { deck: '', opp: '', bg: '', hand: '', bgPool: '', streamer: '', arena: '' };
/** 各面板上次参与内容缩放的布局键（字号/尺寸/视口） */
const lastZoomKey = { deck: '', opp: '' };

/** 卡图 load 后待重测缩放的面板 */
const zoomDirty = new Set<HTMLElement>();
let zoomRaf = 0;

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;
const deckPanel = $('#deck-panel');
const oppPanel = $('#opp-panel');
const bgPanel = $('#bg-panel');
const arenaDraftPanel = document.getElementById('arena-draft-panel');
const cardPop = $('#card-pop');
const handMarksStrip = document.getElementById('hand-marks');
const streamerMask = document.getElementById('streamer-mask');
const streamerMaskBg = document.getElementById('streamer-mask-bg');

/* ---------- 主播模式遮罩 ---------- */
/** 与 streamerMode.STREAMER_MASK_SHOW_MS 同口径：对局开始起约 20 秒，覆盖 VS 加载画面 */
const STREAMER_MASK_SHOW_MS = 20_000;
/** 主遮罩默认位置（屏幕比例，16:9 全屏 VS 画面对手名牌区域） */
const STREAMER_MASK_DEF = { x: 0.72, y: 0.58 };
/** 战棋排行榜遮罩默认位置（左侧名字浮窗区域） */
const STREAMER_MASK_BG_DEF = { x: 0.035, y: 0.12 };
/** 对局开始墙钟（inGame 上升沿记录；0 = 不在局内） */
let streamerMaskGameStart = 0;
/** 20 秒窗口到期后触发一次重绘把遮罩收起 */
let streamerMaskTimer: ReturnType<typeof setTimeout> | null = null;
/** 上一帧 streamerMode 开关值（null = 尚未收到首帧），用于检测「对局中途才开启」的上升沿 */
let lastStreamerModeOn: boolean | null = null;

/** 与 streamerMode.streamerMaskGameStartAction 同口径 */
function streamerMaskGameStartAction(
  inGame: boolean,
  hasStart: boolean,
  streamerModeOn: boolean,
  lastOn: boolean | null,
): 'set' | 'reset' | 'clear' | 'keep' {
  if (!inGame) return 'clear';
  if (!hasStart) return 'set';
  if (streamerModeOn && lastOn === false) return 'reset';
  return 'keep';
}

/** 跟踪 inGame 与 streamerMode 的上升/下降沿，驱动「对局开始约 20 秒」窗口 */
function noteStreamerGameFlow(inGame: boolean, streamerModeOn: boolean): void {
  const action = streamerMaskGameStartAction(
    inGame,
    streamerMaskGameStart > 0,
    streamerModeOn,
    lastStreamerModeOn,
  );
  if (action === 'set' || action === 'reset') {
    // reset：对局中途把 streamerMode 由关切开，即使已过 20 秒也立即可见可拖
    streamerMaskGameStart = Date.now();
  } else if (action === 'clear') {
    streamerMaskGameStart = 0;
    if (streamerMaskTimer) {
      clearTimeout(streamerMaskTimer);
      streamerMaskTimer = null;
    }
  }
  lastStreamerModeOn = streamerModeOn;
}

/** 本地 meta 查询（CORE_ 归一化，与 archetypes.lookupCoreVan 同口径） */
type MetaCardVM = NonNullable<AppState['metaStats']>[string];
function metaOf(cardId: string): MetaCardVM | undefined {
  const map = state?.metaStats;
  if (!map) return undefined;
  if (map[cardId]) return map[cardId];
  const norm = cardId.replace(/^(CORE_|VAN_)/i, '');
  if (map[norm]) return map[norm];
  const withCore = `CORE_${norm}`;
  if (map[withCore]) return map[withCore];
  return undefined;
}

type MetaMetric = 'wr' | 'mullKeep' | 'mullWr';
/** 与 archetypes.lookupCoreVan 同口径后再取 metric */
function metaSourceOf(
  cardId: string,
  metric: MetaMetric,
): 'sample' | 'local' | 'cloud' | undefined {
  const map = state?.metaStatsSources;
  if (!map) return undefined;
  const norm = cardId.replace(/^(CORE_|VAN_)/i, '');
  const sources = map[cardId] ?? map[norm] ?? map[`CORE_${norm}`];
  return sources?.[metric];
}

/** 数值展示：去掉多余尾零（与 overlayCounters.overlayMetaNum 同口径） */
function metaNum(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Math.round(n * 10) / 10);
}

/** metaStats 为内置演示样本时，tooltip 追加「示例数据」尾注 */
function metaSampleSuffix(metricSource?: 'sample' | 'local' | 'cloud'): string {
  // 与 metaStats.metaSampleNeedsTag 同口径
  if (metricSource === 'sample' || (metricSource == null && state?.metaStatsSample)) {
    return `\n${t('meta.sampleTag')}`;
  }
  if (metricSource !== 'cloud') return '';
  const source = state?.cloud?.constructed;
  if (!source) return '';
  const updated = source.updatedAt
    ? new Date(source.updatedAt).toLocaleString(state?.lang || undefined)
    : t('meta.sourceTimeUnknown');
  const fetched = source.fetchedAt
    ? new Date(source.fetchedAt).toLocaleString(state?.lang || undefined)
    : '—';
  if (!source.aggregate && source.archetypeName) {
    return `\n${fmt('meta.cloudSourceArchetype', {
      source: source.source,
      archetype: source.archetypeName,
      matched: source.matchedCards ?? 0,
      slice: constructedSliceSuffix(source),
      format: source.format,
      rank: source.rank,
      time: source.time,
      updated,
      fetched,
    })}`;
  }
  return `\n${fmt('meta.cloudSource', {
    source: source.source,
    slice: constructedSliceSuffix(source),
    format: source.format,
    rank: source.rank,
    time: source.time,
    updated,
    fetched,
  })}`;
}

/** 与 cloudSlices.constructedSliceFlags 同口径（文案仍走 i18n） */
function constructedSliceSuffix(
  source: NonNullable<NonNullable<AppState['cloud']>['constructed']>,
): string {
  const bits: string[] = [];
  if (source.coinPlay === 'play') bits.push(t('meta.cloudSlicePlay'));
  if (source.coinPlay === 'coin') bits.push(t('meta.cloudSliceCoin'));
  if (source.opponentClass) {
    const klass = source.opponentClass.replace(/[^a-z]/gi, '').toUpperCase();
    bits.push(fmt('meta.cloudSliceVs', { class: t(`class.${klass}`) }));
  }
  return bits.length ? ` · ${bits.join(' · ')}` : ''; // 与 cloudSlices.constructedSliceSuffixText 同口径
}

/** 战棋玩家感知的酒馆轮数（与 overlayCounters.bgRound 同口径：TURN tag 双方各计一步，除 2 上取整） */
function bgRound(turn: number): number {
  return Math.ceil(turn / 2);
}

/** 与 overlayCounters.i18nEnumValue 同口径（缺 raw 回退空串，与主窗 misc.unknown 不同） */
function tEnum(prefix: string, raw?: string): string {
  return tEnumOr(prefix, raw, t('misc.unknown'));
}

/**
 * 超几何：牌库剩 N 张、该牌剩 r 张，抽 k 张至少抽到 1 张的概率。
 * 与 holdChance.atLeastOneDrawProb 同口径（renderer 不能 import main）。
 * P = 1 − C(N−r,k)/C(N,k)；N<k 时按抽完牌库计；N=0 / r=0 / k≤0 返回 0。
 */
function drawAtLeastOneProb(N: number, r: number, k: number): number {
  if (N <= 0 || r <= 0 || k <= 0) return 0;
  const kk = k > N ? N : k;
  const rr = r > N ? N : r;
  if (N - rr < kk) return 1;
  let miss = 1;
  for (let i = 0; i < kk; i++) miss *= (N - rr - i) / (N - i);
  return 1 - miss;
}

/** 累计抽到提示：「2 张内 X% · 3 张内 Y%」（与 holdChance.drawCumPercents 同口径） */
function drawCumHint(N: number, r: number): string {
  if (N <= 0 || r <= 0) return '';
  const p2 = Math.round(drawAtLeastOneProb(N, r, 2) * 100);
  const p3 = Math.round(drawAtLeastOneProb(N, r, 3) * 100);
  return `${fmt('overlay.drawWithin', { k: 2, p: p2 })} · ${fmt('overlay.drawWithin', { k: 3, p: p3 })}`;
}

/** 费用桶：0-1 / 2 / 3 / 4 / 5 / 6 / 7+（与 overlayCounters.costBucketIndex 同口径） */
const COST_BUCKETS: { label: string; min: number; max: number }[] = [
  { label: '0-1', min: 0, max: 1 },
  { label: '2', min: 2, max: 2 },
  { label: '3', min: 3, max: 3 },
  { label: '4', min: 4, max: 4 },
  { label: '5', min: 5, max: 5 },
  { label: '6', min: 6, max: 6 },
  { label: '7+', min: 7, max: 99 },
];

/** 与 overlayCounters.costBucketIndex 同口径：0-1→0 … 7+→6 */
function costBucketIndex(cost: number): number {
  const c = Math.max(0, Math.floor(cost));
  if (c <= 1) return 0;
  if (c >= 7) return 6;
  return c - 1; // 2→1 … 6→5
}

/** 悬浮层卡牌行样式：行根 class 与品质卡名 title 文案（与主窗 mkDeckRow 的差异点） */
const ROW_STYLE: CardRowStyle = {
  rowClass: 'row',
  premiumNameTitle: (name, quality) =>
    fmtOr('overlay.premiumName', '{name} ({quality})', { name, quality }),
};

/* ---------- 卡行 tile 背景懒加载（P2-15c，战棋池方案共享化） ---------- */
/** 各重建容器一只加载器：容器重建前 reset() 断开旧观察目标 */
const deckTiles = makeTileLazyLoader();
const oppTiles = makeTileLazyLoader();
const bgPoolTiles = makeTileLazyLoader();
/**
 * 当前面板构建期间生效的懒加载器：面板 build 开始时指到自己的 loader、
 * 出口清空；期间所有 mkRow（含各区块构建器）自动走懒加载。
 * 为 null 时 mkRow 保持同步写背景（战棋主区、弹层等小列表）。
 */
let activeTileLoader: TileLazyLoader | null = null;

function mkRow(opts: CardRowOpts): HTMLElement {
  return buildCardRow(ROW_STYLE, opts, activeTileLoader);
}

/** 与 overlayCounters.stripCoreVanPrefix 同口径 */
function stripCoreVanPrefix(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '');
}

type OppLinkCard = {
  origin?: string;
  cardId?: string;
  creatorCardId?: string;
  possibleCards?: readonly { cardId: string }[];
};

/** 与 overlayCounters.oppCreatedLinkKeys 同口径 */
function oppCreatedLinkKeys(opp: {
  hand?: readonly OppLinkCard[];
  summoned?: readonly OppLinkCard[];
}): string[] {
  const keys = new Set<string>();
  const add = (id?: string) => {
    if (id) keys.add(stripCoreVanPrefix(id));
  };
  const visit = (c: OppLinkCard, created: boolean) => {
    if (!created && !c.creatorCardId && !(c.possibleCards && c.possibleCards.length)) return;
    add(c.cardId);
    add(c.creatorCardId);
    for (const p of c.possibleCards ?? []) add(p.cardId);
  };
  for (const h of opp.hand ?? []) visit(h, h.origin === 'created');
  for (const s of opp.summoned ?? []) visit(s, true);
  return [...keys];
}

/** 与 overlayCounters.remainingDeckLinkKeys 同口径 */
function remainingDeckLinkKeys(
  cards: readonly { cardId: string; remaining: number }[] | undefined,
): string[] {
  const keys: string[] = [];
  const seen = new Set<string>();
  for (const c of cards ?? []) {
    if (c.remaining <= 0) continue;
    const k = stripCoreVanPrefix(c.cardId);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    keys.push(k);
  }
  return keys;
}

/** 与 overlayCounters.cardLinkedToOpp 同口径 */
function cardLinkedToOpp(cardId: string, linkKeys: readonly string[]): boolean {
  const key = stripCoreVanPrefix(cardId);
  return !!key && linkKeys.includes(key);
}

/** 与 overlayCounters.chipLinkedToDeck 同口径 */
function chipLinkedToDeck(card: OppLinkCard, deckKeys: readonly string[]): boolean {
  if (deckKeys.length === 0) return false;
  const set = new Set(deckKeys);
  const hits = [
    card.cardId,
    card.creatorCardId,
    ...(card.possibleCards ?? []).map((p) => p.cardId),
  ];
  return hits.some((id) => !!id && set.has(stripCoreVanPrefix(id)));
}

/** 我方面板：top-deck 费用段概率 + 剩余法力曲线（可折叠） */
function drawStatsSection(deck: DeckVM): HTMLElement | null {
  const N = deck.totalRemaining;
  if (!state?.game.inGame || N <= 0 || deck.drawOddsUnreliable) return null; // drawStatsVisible

  // 牌库剩余按费用桶（top-deck 概率只用牌库 remaining）
  const deckBuckets = new Array(COST_BUCKETS.length).fill(0) as number[];
  for (const c of deck.cards) {
    if (c.remaining > 0) deckBuckets[costBucketIndex(c.cost)] += c.remaining;
  }
  // 法力曲线：牌库 remaining + createdCards
  const curveBuckets = deckBuckets.slice();
  for (const c of deck.createdCards) {
    if (c.count > 0) curveBuckets[costBucketIndex(c.cost)] += c.count;
  }
  const curveMax = Math.max(1, ...curveBuckets);

  const wrap = document.createElement('div');
  wrap.className = 'draw-stats-block';

  const head = document.createElement('div');
  head.className = 'sep draw-stats-head';
  head.style.cursor = 'pointer';
  head.textContent = `${drawStatsCollapsed ? '▸' : '▾'} ${t('overlay.drawStats')}`;
  makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    drawStatsCollapsed = !drawStatsCollapsed;
    render();
  });
  wrap.append(head);

  if (!drawStatsCollapsed) {
    const badges = document.createElement('div');
    badges.className = 'draw-stats-badges';
    for (let i = 0; i < COST_BUCKETS.length; i++) {
      const sum = deckBuckets[i];
      const pct = Math.round((sum / N) * 100); // drawBucketPct
      const b = document.createElement('span');
      b.className = 'draw-stats-badge';
      b.textContent = `${COST_BUCKETS[i].label} ${pct}%`;
      b.title = fmt('overlay.manaLeft', { c: COST_BUCKETS[i].label, n: sum });
      badges.append(b);
    }
    wrap.append(badges);

    const curve = document.createElement('div');
    curve.className = 'mana-curve';
    for (let i = 0; i < COST_BUCKETS.length; i++) {
      const n = curveBuckets[i];
      const col = document.createElement('div');
      col.className = 'mana-curve-col';
      col.title = fmt('overlay.manaLeft', { c: COST_BUCKETS[i].label, n });
      const bar = document.createElement('div');
      bar.className = 'mana-curve-bar';
      bar.style.height = `${Math.max(n > 0 ? 8 : 2, Math.round((n / curveMax) * 36))}px`;
      const lab = document.createElement('div');
      lab.className = 'mana-curve-lab';
      lab.textContent = COST_BUCKETS[i].label;
      col.append(bar, lab);
      curve.append(col);
    }
    wrap.append(curve);
  }
  return wrap;
}

/**
 * 内容指纹直接用共享 contentFp（默认稳定哨兵 fp:err，不再令面板每帧 dirty 空转）。
 * IPC 连续 'state' 合并成一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建）。
 */
const { render, scheduleRender } = makeRenderScheduler(renderOverlayFrame);

function positionPanel(
  panel: HTMLElement,
  pos: { x: number; y: number },
  defX: number,
  defY: number,
): { x: number; y: number } | null {
  // 独立窗口单面板：由窗口本身定位，禁用绝对定位
  if (soloPanel) return null;
  // 与 overlayCounters.clampOverlayPanelPos 同口径
  const x = Math.max(0, Math.min(pos.x >= 0 ? pos.x : defX, innerWidth - 60));
  const y = Math.max(0, Math.min(pos.y >= 0 ? pos.y : defY, innerHeight - 60));
  panel.style.left = `${x}px`;
  panel.style.top = `${y}px`;
  return { x, y };
}

/** 宽默认 280；固定高夹进视口（与 overlayCounters.overlayPanelWidth / overlayPanelFixedHeight 同口径） */
function applySize(panel: HTMLElement, size: { w: number; h: number }, top?: number): void {
  const w = size.w > 0 ? size.w : 280;
  panel.style.width = `${w}px`;
  // h>0：面板整体固定高（内容随之缩放）；h<=0：自动高度（随内容，CSS 上限 82vh）
  if (size.h > 0) {
    const scale = state?.settings.overlayScale ?? 1;
    const y = top ?? panel.offsetTop;
    const maxH = (innerHeight - y) / scale;
    panel.style.height = `${Math.max(160, Math.min(size.h, maxH))}px`;
    panel.style.maxHeight = 'none';
  } else {
    panel.style.height = '';
    panel.style.maxHeight = '';
  }
}

/** 内容区自然高度（首尾子元素跨度 + 上下内边距）。scrollHeight 不会小于容器高，不能用于"内容比面板矮"的场景 */
function measureContentH(body: HTMLElement): number {
  const first = body.firstElementChild as HTMLElement | null;
  const last = body.lastElementChild as HTMLElement | null;
  if (!first || !last) return 0;
  const cs = getComputedStyle(body);
  const pad = parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom);
  return last.offsetTop + last.offsetHeight - first.offsetTop + pad; // measureContentSpan
}

/** 与 overlayCounters.clampBodyZoom 同口径：夹在 0.7–2.2 */
function clampBodyZoom(v: number): number {
  return Math.max(0.7, Math.min(v, 2.2));
}

/**
 * 固定高度面板：先全部写 zoom=1，再全部读自然高，再全部写目标 zoom，再校正。
 * 多面板同一帧内不交错读写，避免多次强制同步布局。
 */
function fitBodiesZoom(jobs: { panel: HTMLElement; explicitH: boolean }[]): void {
  const active: { panel: HTMLElement; body: HTMLElement }[] = [];
  for (const j of jobs) {
    const body = j.panel.querySelector('.panel-body') as HTMLElement | null;
    if (!body) continue;
    if (!j.explicitH) {
      j.panel.style.removeProperty('--body-zoom');
      continue;
    }
    active.push({ panel: j.panel, body });
  }
  if (active.length === 0) return;

  for (const a of active) a.panel.style.setProperty('--body-zoom', '1');

  const measured = active.map((a) => ({
    panel: a.panel,
    body: a.body,
    natural: measureContentH(a.body),
    avail: a.body.clientHeight,
  }));

  const second: { panel: HTMLElement; body: HTMLElement; z: number; avail: number }[] = [];
  for (const m of measured) {
    if (m.natural <= 0 || m.avail <= 0) {
      m.panel.style.removeProperty('--body-zoom');
      continue;
    }
    // 与 overlayCounters.bodyZoomFromMeasure 同口径
    const z = clampBodyZoom(m.avail / m.natural);
    m.panel.style.setProperty('--body-zoom', z.toFixed(3));
    second.push({ panel: m.panel, body: m.body, z, avail: m.avail });
  }

  const fixes: { panel: HTMLElement; z: number }[] = [];
  for (const m of second) {
    const now = measureContentH(m.body);
    // 与 overlayCounters.bodyZoomNeedsFix 同口径（偏差 > 2px 才二次校正）
    if (now > 0 && Math.abs(now - m.avail) > 2) {
      fixes.push({ panel: m.panel, z: clampBodyZoom((m.z * m.avail) / now) });
    }
  }
  for (const f of fixes) f.panel.style.setProperty('--body-zoom', f.z.toFixed(3));
}

function fitBodyZoom(panel: HTMLElement, explicitH: boolean): void {
  fitBodiesZoom([{ panel, explicitH }]);
}

/** 与 overlayCounters.overlayPanelZoomKey 同口径 */
function panelZoomKey(panel: HTMLElement, explicitH: boolean): string {
  const s = state?.settings;
  return `${explicitH ? 1 : 0}|${s?.overlayFontScale ?? 1}|${s?.overlayScale ?? 1}|${panel.style.width}|${panel.style.height}|${innerWidth}x${innerHeight}`;
}

function enqueueZoom(
  panel: HTMLElement,
  key: 'deck' | 'opp',
  dirty: boolean,
  explicitH: boolean,
  jobs: { panel: HTMLElement; explicitH: boolean }[],
): void {
  if (panel.classList.contains('hidden')) return;
  const zk = panelZoomKey(panel, explicitH);
  if (!dirty && zk === lastZoomKey[key]) return;
  lastZoomKey[key] = zk;
  if (!jobs.some((j) => j.panel === panel)) jobs.push({ panel, explicitH });
}

/** 卡图异步 load 后合并到下一帧再测缩放（load 不冒泡，用捕获） */
function scheduleFitFromLoad(panel: HTMLElement): void {
  if (panel.classList.contains('hidden')) return;
  zoomDirty.add(panel);
  if (zoomRaf) return;
  zoomRaf = requestAnimationFrame(() => {
    zoomRaf = 0;
    const s = state?.settings;
    const jobs: { panel: HTMLElement; explicitH: boolean }[] = [];
    for (const p of zoomDirty) {
      const explicitH =
        soloPanel === 'deck' || soloPanel === 'opp'
          ? true
          : p === deckPanel
            ? (s?.overlaySizeDeck.h ?? 0) > 0
            : p === oppPanel
              ? (s?.overlaySizeOpp.h ?? 0) > 0
              : false;
      jobs.push({ panel: p, explicitH });
    }
    zoomDirty.clear();
    fitBodiesZoom(jobs);
  });
}

function bindBodyLoadRefit(panel: HTMLElement): void {
  panel.addEventListener(
    'load',
    (e) => {
      if (!(e.target instanceof HTMLImageElement)) return;
      scheduleFitFromLoad(panel);
    },
    true,
  );
}

function renderOverlayFrame(): void {
  if (!state) return;
  const s = state.settings;
  document.documentElement.style.setProperty('--panel-alpha', String(s.overlayOpacity));

  // 根字号驱动面板内 em 文字缩放（布局尺寸仍用 px）
  const fontPx = `${Math.round(13 * (s.overlayFontScale ?? 1))}px`;
  deckPanel.style.fontSize = fontPx;
  oppPanel.style.fontSize = fontPx;
  if (bgPanel) bgPanel.style.fontSize = fontPx;
  if (arenaDraftPanel) arenaDraftPanel.style.fontSize = fontPx;

  // 双屏主播模式：extraWindows + streamerMode 时主进程保持全屏悬浮层可见，
  // 但它只承载主播遮罩贴片——deck/opp/bg/手牌标记全部隐藏（遮罩拖拽仍可用）。
  // 独立面板窗（soloPanel）不受影响。指纹不清空：面板重显时按内容指纹自行补渲染。
  if (!soloPanel && s.extraWindows && s.streamerMode) {
    deckPanel.classList.add('hidden');
    oppPanel.classList.add('hidden');
    if (bgPanel) bgPanel.classList.add('hidden');
    if (arenaDraftPanel) arenaDraftPanel.classList.add('hidden');
    if (handMarksStrip) {
      handMarksStrip.classList.add('hidden');
      // 与 renderHandMarks 的隐藏路径一致：清空 chips 与指纹
      const chipsHost = document.getElementById('hand-marks-chips');
      if (chipsHost?.childElementCount) chipsHost.innerHTML = '';
      lastContentFp.hand = '';
    }
    if (cardPopCtl.activeCardId()) hideCardPop();
    renderStreamerMasks();
    return;
  }

  let deckExplicitH = false;
  let oppExplicitH = false;

  if (soloPanel === 'deck' || soloPanel === 'opp' || soloPanel === 'bg' || soloPanel === 'arena') {
    const byPanel: Record<string, HTMLElement | null> = {
      deck: deckPanel,
      opp: oppPanel,
      bg: bgPanel,
      arena: arenaDraftPanel,
    };
    for (const [name, el] of Object.entries(byPanel)) {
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
    if (arenaDraftPanel) {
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

  const drafting = renderArenaDraftPanel();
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

  if (deckDirty || oppDirty || bgDirty || handDirty) reconcileCardPop();
  void applyMemHover();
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

/** 奥秘助手区块（左键排除/恢复） */
/** 预览模式的奥秘演示数据（不在对局中且开了预览时展示，便于确认样式与位置） */
/** 演示奥秘 ID 与 overlayCounters.DEMO_SECRET_IDS 同口径（不新造） */
function demoSecrets(): SecretVM {
  return {
    count: 1,
    candidates: [
      { cardId: 'CORE_EX1_294', name: t('overlay.secretsDemoMirror'), cost: 3, possible: true },
      { cardId: 'CORE_EX1_289', name: t('overlay.secretsDemoBarrier'), cost: 3, possible: true },
      { cardId: 'CORE_LOOT_101', name: t('overlay.secretsDemoRunes'), cost: 3, possible: false },
    ],
  };
}

function secretSection(): HTMLElement | null {
  if (!state) return null;
  const preview = !state.game.inGame && state.settings.overlayPreview && !state.secrets; // 与 overlayCounters.secretsUseDemo 同口径
  const sec = preview ? demoSecrets() : state.secrets;
  if (!sec) return null;
  const wrap = document.createElement('div');
  wrap.className = 'secret-block';
  const head = document.createElement('div');
  head.className = 'sep secret-head';
  // 竞技场未建模轮换池，助手用狂野全集——标题追加小注避免误导
  let secretsTitle = `${t('overlay.secrets')} ×${sec.count}`;
  if (preview) secretsTitle += ` ${t('overlay.secretsDemoNote')}`;
  else if (isArenaGameType(state?.game.gameType)) {
    secretsTitle += ` ${t('overlay.secretsArenaNote')}`;
  }
  head.textContent = `${overlayFoldMark('secrets')} ${secretsTitle}`;
  head.title = t('overlay.secretHint');
  bindOverlayFold(head, 'secrets');
  wrap.append(head);
  if (overlayFold.secrets) return wrap;
  for (const c of sec.candidates) {
    const row = mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId });
    row.classList.add('secret-row');
    if (!c.possible) row.classList.add('excluded');
    row.title = t('overlay.secretHint');
    makeKeyboardClickable(row);
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      // 乐观更新：点击即本地切换排除态，state 回推后以服务端结果为准重建
      row.classList.toggle('excluded');
      api.toggleSecret(c.cardId).catch(() => {
        // IPC 失败不会有 state 回推：回滚本地切换，避免显示与主进程排除态背离
        row.classList.toggle('excluded');
      });
    });
    wrap.append(row);
  }
  return wrap;
}

/** 与 overlayCounters.tribesForDisplay 同口径 */
function tribesForDisplay(
  available: readonly string[] | undefined,
  seen: readonly string[] | undefined,
): { races: string[]; approx: boolean } {
  const fromAvailable = (available ?? []).filter(Boolean);
  if (fromAvailable.length) {
    return { races: [...fromAvailable].sort((a, b) => a.localeCompare(b)), approx: false };
  }
  const fromSeen = (seen ?? []).filter(Boolean);
  return { races: [...fromSeen].sort((a, b) => a.localeCompare(b)), approx: fromSeen.length > 0 };
}

function gameChangersSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? state?.gameChangers?.mine : state?.gameChangers?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: OverlayFoldKey = side === 'mine' ? 'gcMine' : 'gcOpp';
  const wrap = document.createElement('div');
  wrap.className = 'effects-block game-changers-block';
  const head = document.createElement('div');
  head.className = 'sep effects-head';
  head.textContent = `${overlayFoldMark(foldKey)} ${t('overlay.gameChangers')}`;
  bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (overlayFold[foldKey]) return wrap;
  for (const e of list) {
    const row = mkRow({
      cost: e.cost,
      name: e.name,
      right: t(`overlay.gameChanger.${e.reason}`),
      cardId: e.cardId,
    });
    wrap.append(row);
  }
  return wrap;
}

/** 场上持续物：武器 / 任务进度 / 地标（紧凑小区块） */
function effectsSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? state?.effects?.mine : state?.effects?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: OverlayFoldKey = side === 'mine' ? 'fxMine' : 'fxOpp';
  const wrap = document.createElement('div');
  wrap.className = 'effects-block';
  const head = document.createElement('div');
  head.className = 'sep effects-head';
  head.textContent = `${overlayFoldMark(foldKey)} ${t('overlay.effects')}`;
  bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (overlayFold[foldKey]) return wrap;
  for (const e of list) {
    const right =
      e.kind === 'quest'
        ? fmt('overlay.questProgress', { x: e.progress ?? 0, y: e.total ?? 0 })
        : e.kind === 'weapon'
          ? (() => {
              const dur =
                e.durability != null ? Math.max(0, e.durability - (e.damage ?? 0)) : undefined;
              if (e.atk != null && dur != null) return `${e.atk}/${dur}`;
              if (e.atk != null) return String(e.atk);
              if (dur != null) return fmt('overlay.weaponDurability', { n: dur });
              return '';
            })()
          : e.kind === 'location'
            ? [
                e.uses != null ? fmt('overlay.locationUses', { n: e.uses }) : '',
                e.cooldown != null ? fmt('overlay.locationCooldown', { n: e.cooldown }) : '',
              ]
                .filter(Boolean)
                .join(' ')
            : '';
    wrap.append(mkRow({ cost: e.cost, name: e.name, right, cardId: e.cardId }));
  }
  return wrap;
}

/** 场上随从入场序（亡语触发顺序近似） */
function playOrderSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? state?.board?.mine : state?.board?.opp;
  if (!list || list.length === 0) return null;
  const foldKey: OverlayFoldKey = side === 'mine' ? 'poMine' : 'poOpp';
  const wrap = document.createElement('div');
  wrap.className = 'play-order-block';
  const head = document.createElement('div');
  head.className = 'sep play-order-head';
  head.textContent = `${overlayFoldMark(foldKey)} ${t(side === 'mine' ? 'overlay.playOrderMine' : 'overlay.playOrderOpp')}`;
  bindOverlayFold(head, foldKey);
  wrap.append(head);
  if (overlayFold[foldKey]) return wrap;
  for (const m of list) {
    const atkHp = m.atk != null || m.health != null ? `${m.atk ?? '?'}/${m.health ?? '?'}` : '';
    const marks = [
      m.taunt ? t('overlay.boardTaunt') : '',
      m.divineShield ? t('overlay.boardShield') : '',
      m.poisonous ? t('overlay.boardPoison') : '',
      m.reborn ? t('overlay.boardReborn') : '',
      m.windfury ? t('overlay.boardWindfury') : '',
      m.stealth ? t('overlay.boardStealth') : '',
      m.frozen ? t('overlay.boardFrozen') : '',
      m.dormant ? t('overlay.boardDormant') : '',
      m.lifesteal ? t('overlay.boardLifesteal') : '',
      m.silenced ? t('overlay.boardSilence') : '',
      m.immune ? t('overlay.boardImmune') : '',
      m.cantAttack ? t('overlay.boardCantAttack') : '',
    ].filter(Boolean);
    const titan = m.titanUsed != null ? fmt('overlay.titanAbilities', { n: m.titanUsed }) : '';
    const rightBits = [
      atkHp ? `${atkHp} #${m.playIndex}` : `#${m.playIndex}`,
      titan,
      ...marks,
    ].filter(Boolean);
    const row = mkRow({
      cost: m.cost,
      name: m.name,
      right: rightBits.join(' '),
      cardId: m.cardId,
    });
    if (marks.length || titan) row.title = rightBits.join(' · ');
    wrap.append(row);
  }
  return wrap;
}

function discoverSection(): HTMLElement | null {
  if (!state?.settings.showDiscover) return null;
  const d = state.discover;
  if (!d?.cards.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'discover-block';
  const head = document.createElement('div');
  head.className = 'sep discover-head';
  head.textContent = d.sourceName
    ? fmt('overlay.discoverFrom', { name: d.sourceName })
    : t('overlay.discover');
  wrap.append(head);
  for (const c of d.cards) {
    // 只信主进程 attachDiscoverWr 挂上的 wr；不回退 metaStats（样本库会把演示胜率画成真数）
    const wr = c.wr != null && Number.isFinite(c.wr) ? c.wr : undefined;
    const right = [
      c.inArenaPool ? t('overlay.discoverInPool') : '',
      wr != null ? fmt('overlay.discoverWr', { n: Math.round(wr) }) : '',
    ]
      .filter(Boolean)
      .join(' ');
    const row = mkRow({
      cost: c.cost,
      name: c.name,
      right,
      cardId: c.cardId,
    });
    if (c.inArenaPool) row.classList.add('arena-offer-best');
    if (wr != null) {
      row.title = c.wrN
        ? fmt('overlay.discoverWrSample', { n: Math.round(wr), s: c.wrN })
        : fmt('overlay.discoverWr', { n: Math.round(wr) });
    }
    wrap.append(row);
  }
  return wrap;
}

function patchHeroHp(): void {
  const g = state?.game;
  const fillHud = (
    id: 'deck-hp' | 'opp-hp',
    opts: {
      hp?: number;
      armor?: number;
      atk?: number;
      spellPower?: number;
      mana?: number;
      manaMax?: number;
    },
  ): void => {
    const el = document.getElementById(id);
    if (!el) return;
    if (!state?.game.inGame) {
      el.textContent = '';
      el.removeAttribute('title');
      return;
    }
    const hpText =
      opts.hp == null ? '' : (opts.armor ?? 0) > 0 ? `${opts.hp}+${opts.armor}` : String(opts.hp);
    const atkText = opts.atk && opts.atk > 0 ? `${t('overlay.heroAtk')} ${opts.atk}` : '';
    const spText =
      opts.spellPower && opts.spellPower > 0 ? `${t('overlay.spellPower')} ${opts.spellPower}` : '';
    const manaText =
      opts.mana == null && (opts.manaMax == null || opts.manaMax <= 0)
        ? ''
        : opts.mana == null
          ? String(opts.manaMax)
          : opts.manaMax == null || opts.manaMax <= 0
            ? String(opts.mana)
            : `${opts.mana}/${opts.manaMax}`;
    el.textContent = [hpText, atkText, spText, manaText].filter(Boolean).join(' · ');
    el.title = el.textContent;
  };
  fillHud('deck-hp', {
    hp: g?.myHeroHp,
    armor: g?.myHeroArmor,
    atk: g?.myHeroAtk,
    spellPower: g?.mySpellPower,
    mana: g?.myMana,
    manaMax: g?.myManaMax ?? state?.counters?.myMaxResources,
  });
  fillHud('opp-hp', {
    hp: g?.oppHeroHp,
    armor: g?.oppHeroArmor,
    atk: g?.oppHeroAtk,
    spellPower: g?.oppSpellPower,
    mana: g?.oppMana,
    manaMax: g?.oppManaMax ?? state?.counters?.oppMaxResources,
  });
}

function mySecretsSection(): HTMLElement | null {
  const list = state?.deck?.secrets;
  if (!list?.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'hand-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head';
  head.textContent = t('overlay.mySecrets');
  wrap.append(head);
  for (const c of list) {
    wrap.append(mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
  }
  return wrap;
}

function currentHandSection(): HTMLElement | null {
  if (!state?.game.inGame || state.game.turn <= 1) return null;
  const hand = state.deck?.hand;
  if (!hand?.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'hand-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head';
  head.textContent = t('overlay.hand');
  wrap.append(head);
  for (const c of hand) {
    wrap.append(mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
  }
  return wrap;
}

/** 调度助手：对局中 turn≤1 且有我方手牌时，列在卡组面板顶部 */
function mulliganSection(): HTMLElement | null {
  if (!state) return null;
  const mullPhase = !!(state.game.inGame && state.game.turn <= 1); // mulliganPhase
  const hand = state.deck?.mulliganHand;
  if (!mullPhase || !hand?.length) return null;

  const wrap = document.createElement('div');
  wrap.className = 'mull-block';
  const head = document.createElement('div');
  head.className = 'sep mull-head';
  head.textContent = t('overlay.mullTitle');
  wrap.append(head);

  for (const c of hand) {
    const meta = metaOf(c.cardId);
    const keepSource = metaSourceOf(c.cardId, 'mullKeep');
    let mullKeepBadge: string | undefined;
    let mullKeepTitle: string | undefined;
    let mullKeepTone: 'high' | 'mid' | 'low' | undefined;
    let advKey = 'overlay.mullNoData';
    let advCls = 'mull-adv-none';
    if (meta?.mullKeep != null) {
      const k = meta.mullKeep;
      mullKeepBadge = `${metaNum(k)}%`;
      mullKeepTitle =
        fmt('meta.keep', {
          mullKeep: metaNum(k),
          mullWr: meta.mullWr != null ? metaNum(meta.mullWr) : '—',
        }) +
        metaSampleSuffix(keepSource) +
        (meta.mullKeepN ? ` · ${fmt('meta.sampleN', { n: meta.mullKeepN })}` : '');
      if (
        state.metaStatsSample ||
        (keepSource === 'cloud' && state.cloud?.constructed?.aggregate) ||
        meta.mullKeepReliable !== true ||
        !meta.mullKeepN
      ) {
        // 演示、跨原型聚合、无样本口径或低样本数据：只展示数值，不伪装成可信建议。
        mullKeepTone = 'mid';
        advKey = state.metaStatsSample
          ? 'overlay.mullSample'
          : meta.mullKeepReliable !== true || !meta.mullKeepN
            ? 'overlay.mullLowSample'
            : 'overlay.mullAggregate';
        advCls = 'mull-adv-none';
      } else {
        mullKeepTone = k >= 55 ? 'high' : k <= 45 ? 'low' : 'mid'; // mullKeepTone（不是 arenaOfferWrTone）
        if (k >= 55) {
          advKey = 'overlay.mullAdvKeep';
          advCls = 'mull-adv-keep';
        } else if (k <= 45) {
          advKey = 'overlay.mullAdvSwap';
          advCls = 'mull-adv-swap';
        } else {
          advKey = 'overlay.mullAdvMid';
          advCls = 'mull-adv-mid';
        }
      }
    }
    const row = mkRow({
      cost: c.cost,
      name: c.name,
      right: '',
      cardId: c.cardId,
      mullKeepBadge,
      mullKeepTitle,
      mullKeepTone,
    });
    row.classList.add('mull-row');
    // 悬停整行给出留牌率/留牌胜率；无数据时不设 title，避免空提示
    if (mullKeepTitle) row.title = mullKeepTitle;
    const adv = document.createElement('div');
    adv.className = `mull-adv ${advCls}`;
    adv.textContent = t(advKey);
    row.append(adv);
    wrap.append(row);
  }
  return wrap;
}

/** 面板末尾的可折叠墓地区块 */
function graveSection(side: 'mine' | 'opp'): HTMLElement | null {
  const cards = side === 'mine' ? state?.grave?.mine : state?.grave?.opp;
  if (!cards || cards.length === 0) return null;
  const collapsed = side === 'mine' ? graveMineCollapsed : graveOppCollapsed;
  const total = cards.reduce((s, c) => s + c.count, 0); // graveTotalCount

  const wrap = document.createElement('div');
  wrap.className = 'grave-block';

  const head = document.createElement('div');
  head.className = 'sep grave-head';
  head.style.cursor = 'pointer';
  head.textContent = `${collapsed ? '▸' : '▾'} ${fmt('overlay.graveyard', { n: total })}`; // collapseChevron
  makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    if (side === 'mine') graveMineCollapsed = !graveMineCollapsed;
    else graveOppCollapsed = !graveOppCollapsed;
    render();
  });
  wrap.append(head);

  // 我方机制池徽章（可复活 / 亡语 / 鱼人）；仅 N>0 显示
  if (side === 'mine' && state?.grave?.pools) {
    const pools = state.grave.pools;
    const badges = document.createElement('div');
    badges.className = 'grave-pool-badges';
    const specs: { key: 'resurrect' | 'deathrattle' | 'murloc'; locale: string }[] = [
      { key: 'resurrect', locale: 'grave.pool.resurrect' },
      { key: 'deathrattle', locale: 'grave.pool.deathrattle' },
      { key: 'murloc', locale: 'grave.pool.murloc' },
    ];
    let any = false;
    for (const s of specs) {
      const p = pools[s.key];
      if (!p || p.count <= 0) continue;
      any = true;
      const b = document.createElement('span');
      b.className = 'grave-pool-badge';
      b.textContent = fmt(s.locale, { n: p.count });
      if (p.names.length) b.title = p.names.join(' · ');
      badges.append(b);
    }
    if (any) wrap.append(badges);
  }

  if (!collapsed) {
    if (side === 'mine' && state?.grave?.pools) {
      const pools = state.grave.pools;
      const specs: { key: 'resurrect' | 'deathrattle' | 'murloc'; locale: string }[] = [
        { key: 'resurrect', locale: 'grave.pool.resurrect' },
        { key: 'deathrattle', locale: 'grave.pool.deathrattle' },
        { key: 'murloc', locale: 'grave.pool.murloc' },
      ];
      for (const s of specs) {
        const p = pools[s.key];
        if (!p?.cards?.length) continue;
        const sub = document.createElement('div');
        sub.className = 'sep grave-sub';
        sub.textContent = fmt(s.locale, { n: p.count });
        wrap.append(sub);
        for (const c of p.cards) {
          wrap.append(
            mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }),
          ); // timesCountLabel
        }
      }
    }
    const died = cards.filter((c) => c.kind === 'died');
    const discarded = cards.filter((c) => c.kind === 'discarded');
    const milled = cards.filter((c) => c.kind === 'milled');
    for (const c of died) {
      wrap.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
    }
    if (discarded.length) {
      const sub = document.createElement('div');
      sub.className = 'sep grave-sub';
      sub.textContent = t('grave.discarded');
      wrap.append(sub);
      for (const c of discarded) {
        wrap.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
      }
    }
    if (milled.length) {
      const sub = document.createElement('div');
      sub.className = 'sep grave-sub';
      sub.textContent = t('grave.milled');
      wrap.append(sub);
      for (const c of milled) {
        wrap.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
      }
    }
  }
  return wrap;
}

/** 与 overlayCounters.formatMmSs 同口径：满小时 h:mm:ss，否则 m:ss */
function formatMmSs(totalSec: number): string {
  const sec = Math.max(0, Math.floor(totalSec));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
  return `${m}:${s.toString().padStart(2, '0')}`;
}

function updateTurnElapsed(): void {
  const el = document.getElementById('turn-elapsed');
  if (!el) return;
  const g = state?.game;
  if (!g?.inGame) {
    el.textContent = '';
    return;
  }
  const bits: string[] = [];
  if (g.matchStartedAt) bits.push(formatMmSs((Date.now() - g.matchStartedAt) / 1000));
  if (g.turnStartedAt) bits.push(`\u23F1 ${formatMmSs((Date.now() - g.turnStartedAt) / 1000)}`);
  el.textContent = bits.length ? ` ${bits.join(' · ')}` : '';
}

function ensureTurnElapsedTimer(): void {
  if (turnElapsedTimer) return;
  turnElapsedTimer = setInterval(updateTurnElapsed, 1000);
}

function badge(text: string): HTMLElement {
  const el = document.createElement('span');
  el.className = 'counter-badge';
  el.textContent = text;
  return el;
}

function counterVis(id: SpecialCounterId, side: 'mine' | 'opp', auto: boolean): boolean {
  const mode = state?.settings.counterModes?.[id]?.[side];
  // 与 specialCounters.shouldShowCounter 同口径
  if (mode === 'never') return false;
  if (mode === 'always') return true;
  return auto;
}

function renderCounters(hostId: 'deck-counters' | 'opp-counters', side: 'mine' | 'opp'): void {
  const host = document.getElementById(hostId);
  if (!host) return;
  host.innerHTML = '';
  const c = state?.counters;
  if (!c) return;

  const fatigue = side === 'mine' ? c.myFatigue : c.oppFatigue;
  const died = side === 'mine' ? c.myMinionsDied : c.oppMinionsDied;
  const schools = side === 'mine' ? c.mySpellSchools : c.oppSpellSchools;
  const deckLeft =
    side === 'mine' ? (state?.deck?.totalRemaining ?? 99) : (state?.opp.deckCount ?? 99);
  const klass = side === 'mine' ? state?.game.myClass : state?.opp.klass;
  const isDk = klass === 'DEATHKNIGHT';
  const bg = String(state?.game.gameType ?? '').startsWith('GT_BATTLEGROUNDS'); // 与 tracker.isBattlegroundsType 同口径
  // 与 overlayCounters.fatigueAutoVisible 同口径：任一方疲劳>0 或牌库≤6
  const showFatigue = c.myFatigue > 0 || c.oppFatigue > 0 || deckLeft <= 6;
  if (counterVis('fatigue', side, showFatigue && (fatigue > 0 || deckLeft <= 6))) {
    host.append(badge(`${t('counter.fatigue')} ${fatigue + 1}`)); // 下次伤害 = overlayCounters.fatigueNextDamage
  }
  const diedTurn =
    side === 'mine' ? (c.myMinionsDiedThisTurn ?? 0) : (c.oppMinionsDiedThisTurn ?? 0);
  if (counterVis('died', side, died > 0 || diedTurn > 0)) {
    host.append(
      badge(`${t('counter.died')} ${diedTurn > 0 ? `${died} (${diedTurn})` : String(died)}`),
    );
  }
  const drawn = side === 'mine' ? c.myCardsDrawn : (c.oppCardsDrawn ?? 0);
  const drawnTurn =
    side === 'mine' ? (c.myCardsDrawnThisTurn ?? 0) : (c.oppCardsDrawnThisTurn ?? 0);
  if (counterVis('drawn', side, drawn > 0 || drawnTurn > 0)) {
    host.append(
      badge(`${t('counter.drawn')} ${drawnTurn > 0 ? `${drawn} (${drawnTurn})` : String(drawn)}`),
    );
  }
  const played = side === 'mine' ? c.myCardsPlayedThisTurn : (c.oppCardsPlayedThisTurn ?? 0);
  // 与 overlayCounters.playedThisTurnVisible 同口径：结算画面不残留本回合出牌
  if (counterVis('played', side, !!state?.game.inGame && played > 0)) {
    host.append(badge(`${t('counter.played')} ${played}`));
  }
  const atk = side === 'mine' ? (c.myBoardAtk ?? 0) : (c.oppBoardAtk ?? 0);
  if (counterVis('atk', side, !!state?.game.inGame && !bg && atk > 0)) {
    host.append(badge(`${t('counter.atk')} ${atk}`));
  }
  const corpses = side === 'mine' ? (c.myCorpses ?? 0) : (c.oppCorpses ?? 0);
  const spent = side === 'mine' ? (c.myCorpsesSpent ?? 0) : (c.oppCorpsesSpent ?? 0);
  const corpsesSynergy = side === 'mine' ? !!c.myCorpsesSynergy : !!c.oppCorpsesSynergy;
  if (counterVis('corpses', side, isDk || corpses > 0 || spent > 0 || corpsesSynergy)) {
    host.append(badge(`${t('counter.corpses')} ${corpses}`));
  }
  if (counterVis('corpsesSpent', side, isDk || corpses > 0 || spent > 0 || corpsesSynergy)) {
    host.append(badge(`${t('counter.corpsesSpent')} ${spent}`));
  }
  const excavate = side === 'mine' ? (c.myExcavate ?? 0) : (c.oppExcavate ?? 0);
  const excavateSynergy = side === 'mine' ? !!c.myExcavateSynergy : !!c.oppExcavateSynergy;
  if (counterVis('excavate', side, excavate > 0 || excavateSynergy)) {
    host.append(badge(`${t('counter.excavate')} ${excavate}`));
  }
  const dragons = side === 'mine' ? (c.myDragonsPlayed ?? 0) : (c.oppDragonsPlayed ?? 0);
  const dragonsSynergy = side === 'mine' ? !!c.myDragonsSynergy : !!c.oppDragonsSynergy;
  if (counterVis('dragons', side, dragons > 0 || dragonsSynergy)) {
    host.append(badge(`${t('counter.dragons')} ${dragons}`));
  }
  const maxRes = side === 'mine' ? (c.myMaxResources ?? 0) : (c.oppMaxResources ?? 0);
  if (counterVis('maxResources', side, !!state?.game.inGame && !bg && maxRes > 0)) {
    host.append(badge(`${t('counter.maxResources')} ${maxRes}`));
  }
  if (
    counterVis(
      'schools',
      side,
      schools.length > 0 || !!(side === 'mine' ? c.mySchoolsSynergy : c.oppSchoolsSynergy),
    )
  ) {
    const parts =
      schools.length > 0
        ? schools.map((s) => `${tEnum('school', s.school)}×${s.count}`).join(' ')
        : '0';
    host.append(badge(`${t('counter.schools')} ${parts}`));
  }
  const owed = side === 'mine' ? (c.myOverloadOwed ?? 0) : (c.oppOverloadOwed ?? 0);
  const locked = side === 'mine' ? (c.myOverloadLocked ?? 0) : (c.oppOverloadLocked ?? 0);
  const overloadSynergy = side === 'mine' ? !!c.myOverloadSynergy : !!c.oppOverloadSynergy;
  if (
    counterVis('overload', side, owed > 0 || locked > 0 || overloadSynergy || klass === 'SHAMAN')
  ) {
    host.append(badge(`${t('counter.overload')} ${owed}${locked ? `/${locked}` : ''}`));
  }
  const spellsNow = side === 'mine' ? (c.mySpellsThisTurn ?? 0) : (c.oppSpellsThisTurn ?? 0);
  const spellsLast = side === 'mine' ? (c.mySpellsLastTurn ?? 0) : (c.oppSpellsLastTurn ?? 0);
  if (counterVis('spells', side, spellsNow > 0 || spellsLast > 0)) {
    host.append(badge(`${t('counter.spells')} ${spellsNow}/${spellsLast}`));
  }
  const elNow = side === 'mine' ? (c.myElementalsThisTurn ?? 0) : (c.oppElementalsThisTurn ?? 0);
  const elLast = side === 'mine' ? (c.myElementalsLastTurn ?? 0) : (c.oppElementalsLastTurn ?? 0);
  const elSynergy = side === 'mine' ? !!c.myElementalsSynergy : !!c.oppElementalsSynergy;
  if (counterVis('elementals', side, elNow > 0 || elLast > 0 || elSynergy)) {
    host.append(badge(`${t('counter.elementals')} ${elNow}/${elLast}`));
  }
  const hpUsed = side === 'mine' ? (c.myHeroPower ?? 0) : (c.oppHeroPower ?? 0);
  if (counterVis('heroPower', side, hpUsed > 0)) {
    host.append(badge(`${t('counter.heroPower')} ${hpUsed}`));
  }
  const tribes = side === 'mine' ? (c.myTribes ?? []) : (c.oppTribes ?? []);
  if (counterVis('menagerie', side, tribes.length >= 2)) {
    host.append(
      badge(`${t('counter.menagerie')} ${tribes.map((r) => tEnum('race', r)).join(' ')}`),
    );
  }
  const classPlayed = side === 'mine' ? (c.myClassPlayed ?? 0) : (c.oppClassPlayed ?? 0);
  // 与 overlayCounters.classPlayedAutoVisible 同口径，现走 Auto/Always/Never
  if (counterVis('classPlayed', side, !bg && classPlayed > 0)) {
    host.append(badge(`${t('counter.classPlayed')} ${classPlayed}`));
  }
  const cthunAtk = side === 'mine' ? (c.myCthunAtk ?? 0) : (c.oppCthunAtk ?? 0);
  const cthunHp = side === 'mine' ? (c.myCthunHp ?? 0) : (c.oppCthunHp ?? 0);
  const cthunSynergy = side === 'mine' ? !!c.myCthunSynergy : !!c.oppCthunSynergy;
  if (counterVis('cthun', side, !bg && (cthunAtk > 0 || cthunHp > 0 || cthunSynergy))) {
    const atk = 6 + Math.max(0, cthunAtk); // overlayCounters.cthunBodyStats
    const hp = 6 + Math.max(0, cthunHp);
    host.append(badge(`${t('counter.cthun')} ${atk}/${hp}`));
  }
  const jade = side === 'mine' ? (c.myJade ?? 0) : (c.oppJade ?? 0);
  const jadeSynergy = side === 'mine' ? !!c.myJadeSynergy : !!c.oppJadeSynergy;
  if (counterVis('jade', side, !bg && (jade > 0 || jadeSynergy))) {
    const n = Math.max(0, jade) + 1; // overlayCounters.nextJadeSize
    host.append(badge(`${t('counter.jade')} ${n}/${n}`));
  }
  const galakrond = side === 'mine' ? (c.myGalakrond ?? 0) : (c.oppGalakrond ?? 0);
  const galakrondSynergy = side === 'mine' ? !!c.myGalakrondSynergy : !!c.oppGalakrondSynergy;
  if (counterVis('galakrond', side, !bg && (galakrond > 0 || galakrondSynergy))) {
    host.append(badge(`${t('counter.galakrond')} ${galakrond}`));
  }
  const pieces = side === 'mine' ? (c.myCthunPieces ?? 0) : (c.oppCthunPieces ?? 0);
  const shatteredSynergy =
    side === 'mine' ? !!c.myCthunShatteredSynergy : !!c.oppCthunShatteredSynergy;
  if (counterVis('cthunShattered', side, !bg && (pieces > 0 || shatteredSynergy))) {
    host.append(badge(`${t('counter.cthunShattered')} ${pieces}/4`));
  }
  const pogo = side === 'mine' ? (c.myPogo ?? 0) : (c.oppPogo ?? 0);
  const pogoSynergy = side === 'mine' ? !!c.myPogoSynergy : !!c.oppPogoSynergy;
  if (counterVis('pogo', side, !bg && (pogo > 0 || pogoSynergy))) {
    host.append(badge(`${t('counter.pogo')} ${pogo}`));
  }
  const watchPost = side === 'mine' ? (c.myWatchPost ?? 0) : (c.oppWatchPost ?? 0);
  const watchPostSynergy = side === 'mine' ? !!c.myWatchPostSynergy : !!c.oppWatchPostSynergy;
  if (counterVis('watchPost', side, !bg && (watchPost > 0 || watchPostSynergy))) {
    host.append(badge(`${t('counter.watchPost')} ${watchPost}`));
  }
  const libram = side === 'mine' ? (c.myLibram ?? 0) : (c.oppLibram ?? 0);
  const libramSynergy = side === 'mine' ? !!c.myLibramSynergy : !!c.oppLibramSynergy;
  if (counterVis('libram', side, !bg && (libram > 0 || libramSynergy))) {
    host.append(badge(`${t('counter.libram')} ${libram}`));
  }
  const relic = side === 'mine' ? (c.myRelic ?? 0) : (c.oppRelic ?? 0);
  const relicSynergy = side === 'mine' ? !!c.myRelicSynergy : !!c.oppRelicSynergy;
  if (counterVis('relic', side, !bg && (relic > 0 || relicSynergy))) {
    host.append(badge(`${t('counter.relic')} ${relic}`));
  }
  const abyssal = side === 'mine' ? c.myAbyssalCurse : c.oppAbyssalCurse;
  // 与 overlayCounters.abyssalAutoVisible 同口径；缺 TAG_SCRIPT_DATA_NUM_1 整侧隐藏（含 Always）
  if (abyssal != null && counterVis('abyssalCurse', side, !bg && abyssal > 0)) {
    host.append(badge(`${t('counter.abyssalCurse')} ${abyssal}`));
  }
  const imbue = side === 'mine' ? (c.myImbue ?? 0) : (c.oppImbue ?? 0);
  const imbueSynergy = side === 'mine' ? !!c.myImbueSynergy : !!c.oppImbueSynergy;
  if (counterVis('imbue', side, !bg && (imbue > 0 || imbueSynergy))) {
    host.append(badge(`${t('counter.imbue')} ${imbue}`));
  }
  const starship = side === 'mine' ? (c.myStarship ?? 0) : (c.oppStarship ?? 0);
  const starshipSynergy = side === 'mine' ? !!c.myStarshipSynergy : !!c.oppStarshipSynergy;
  if (counterVis('starship', side, !bg && (starship > 0 || starshipSynergy))) {
    host.append(badge(`${t('counter.starship')} ${starship}`));
  }
  const secrets = side === 'mine' ? (c.mySecrets ?? 0) : (c.oppSecrets ?? 0);
  const secretsSynergy = side === 'mine' ? !!c.mySecretsSynergy : !!c.oppSecretsSynergy;
  if (counterVis('secrets', side, !bg && (secrets > 0 || secretsSynergy))) {
    host.append(badge(`${t('counter.secrets')} ${secrets}`));
  }
  const holy = side === 'mine' ? (c.myHoly ?? 0) : (c.oppHoly ?? 0);
  const holySynergy = side === 'mine' ? !!c.myHolySynergy : !!c.oppHolySynergy;
  if (counterVis('holy', side, !bg && (holy > 0 || holySynergy))) {
    host.append(badge(`${t('counter.holy')} ${holy}`));
  }
  const starshipPieces = side === 'mine' ? (c.myStarshipPieces ?? 0) : (c.oppStarshipPieces ?? 0);
  if (counterVis('starshipPieces', side, !bg && (starshipPieces > 0 || starshipSynergy))) {
    host.append(badge(`${t('counter.starshipPieces')} ${starshipPieces}`));
  }
}

function thinkLineText(): string | null {
  const game = state?.game;
  // 与 overlayCounters.thinkLineShouldShow 同口径
  if (!state?.settings.showTimer) return null;
  if (!game || (!game.inGame && !game.result)) return null;
  if ((game.myThinkSec ?? 0) === 0 && (game.oppThinkSec ?? 0) === 0 && !game.inGame) return null;
  return fmt('counter.think', {
    my: formatMmSs(game.myThinkSec ?? 0),
    opp: formatMmSs(game.oppThinkSec ?? 0),
  });
}

function fillFooterThink(foot: HTMLElement): void {
  const text = thinkLineText();
  if (!text) return;
  const think = document.createElement('div');
  think.className = 'think-line';
  think.textContent = text;
  foot.title = text;
  foot.append(think);
}

/** 跳过整面板重建时，只刷新思考时间这一行（每秒变，不进内容指纹） */
function patchFooterThink(foot: HTMLElement): void {
  const text = thinkLineText();
  const el = foot.querySelector('.think-line') as HTMLElement | null;
  if (!text) {
    el?.remove();
    return;
  }
  if (el) {
    if (el.textContent !== text) {
      el.textContent = text;
      foot.title = text;
    }
  } else {
    // 面板跳过重建期间思考时间从无到有：走创建逻辑补上节点
    fillFooterThink(foot);
  }
}

function metaForIds(ids: string[]): unknown {
  if (!state?.metaStats) return null;
  const out: Record<string, MetaCardVM> = {};
  let any = false;
  for (const id of ids) {
    if (!id || out[id]) continue;
    const m = metaOf(id);
    if (m) {
      out[id] = m;
      any = true;
    }
  }
  return any ? out : null;
}

function metaSourcesForIds(ids: string[]): unknown {
  if (!state?.metaStatsSources) return null;
  const out: Record<string, NonNullable<AppState['metaStatsSources']>[string]> = {};
  for (const id of ids) {
    if (!id || out[id]) continue;
    const norm = id.replace(/^(CORE_|VAN_)/i, '');
    const sources =
      state.metaStatsSources[id] ??
      state.metaStatsSources[norm] ??
      state.metaStatsSources[`CORE_${norm}`];
    if (sources) out[id] = sources;
  }
  return Object.keys(out).length > 0 ? out : null;
}

/**
 * 跳过整面板重建时只刷新计数器徽章。
 * 计数器数值（含场攻、疲劳、亡语数等）一律不进面板内容指纹：
 * 徽章位于 .panel-body 之外，每帧在此独立刷新，面板 body 不读 counters。
 */
function patchCounters(): { deck: boolean; opp: boolean } {
  const changed = { deck: false, opp: false };
  const patchHost = (
    hostId: 'deck-counters' | 'opp-counters',
    side: 'mine' | 'opp',
    key: 'deck' | 'opp',
  ) => {
    const host = document.getElementById(hostId);
    if (!host) return;
    const prev = { count: host.childElementCount, height: host.offsetHeight };
    if (state?.settings.showCounters) renderCounters(hostId, side);
    else host.innerHTML = '';
    const next = { count: host.childElementCount, height: host.offsetHeight };
    // 与 overlayCounters.counterHostNeedsRefit 同口径
    if (prev.count !== next.count || prev.height !== next.height) changed[key] = true;
  };
  if (soloPanel !== 'opp') patchHost('deck-counters', 'mine', 'deck');
  if (soloPanel !== 'deck') patchHost('opp-counters', 'opp', 'opp');
  return changed;
}

/**
 * 卡组面板两级指纹（P2-15b）：
 * - 结构指纹：行集合/顺序与静态展示位（名称/费用/稀有度/品质）、各区块显隐、
 *   语言与 meta 数据——变化走整面板重建；
 * - 数值指纹：每行 remaining、totalRemaining、handSize——变化走原位 patch
 *   （改行内文本与 depleted 类，DOM 不重建，滚动/悬停锚点天然保持）。
 * 原 slice 中的 counters 子切片已移除：徽章位于 .panel-body 之外，
 * 每帧由 patchCounters 独立刷新，面板 body 内容不读 counters，无需随其重建。
 */
function deckStructureSlice(): unknown {
  const s = state!;
  const st = s.settings;
  const deck = s.deck;
  const ids: string[] = [];
  if (deck) {
    for (const c of deck.cards) ids.push(c.cardId);
    for (const c of deck.createdCards) ids.push(c.cardId);
    for (const g of deck.sideboards) for (const c of g.cards) ids.push(c.cardId);
    if (deck.mulliganHand) for (const c of deck.mulliganHand) ids.push(c.cardId);
    if (deck.hand) for (const c of deck.hand) ids.push(c.cardId);
    if (deck.secrets) for (const c of deck.secrets) ids.push(c.cardId);
  }
  if (st.showGrave && s.grave?.mine) for (const c of s.grave.mine) ids.push(c.cardId);
  if (st.showEffects && s.effects?.mine) for (const e of s.effects.mine) ids.push(e.cardId);
  if (st.showEffects && s.gameChangers?.mine)
    for (const e of s.gameChangers.mine) ids.push(e.cardId);
  const secretsOnDeck = st.showSecrets && !st.showOpponentPanel;
  if (secretsOnDeck && s.secrets) for (const c of s.secrets.candidates) ids.push(c.cardId);

  return {
    lang: s.lang,
    solo: soloPanel,
    deck: deck
      ? {
          name: deck.name,
          source: deck.source,
          code: deck.code ?? null,
          unknownCount: deck.unknownCount,
          runes: deck.runes ?? null,
          drawOddsUnreliable: deck.drawOddsUnreliable ?? null,
          sideboards: deck.sideboards,
          createdCards: deck.createdCards,
          mulliganHand: deck.mulliganHand ?? null,
          hand: deck.hand ?? null,
          secrets: deck.secrets ?? null,
          // 主列表行的结构面：id/名称/费用/稀有度/品质/初始张数（remaining 走数值指纹）
          cards: deck.cards.map((c) => [
            c.cardId,
            c.name,
            c.cost,
            c.rarity ?? '',
            c.premium ?? 0,
            c.initial,
          ]),
          // 抽牌概率区块显隐是结构性的（区块内数值变化由原位 patch 整块换新）
          hasDrawStats: !!(s.game.inGame && deck.totalRemaining > 0 && !deck.drawOddsUnreliable),
          pendingOverflow: !!s.game.pendingOverflow,
          record: deck.record ?? null,
        }
      : null,
    game: {
      inGame: s.game.inGame,
      turn: s.game.turn,
      myTurn: s.game.myTurn,
      gameType: s.game.gameType,
      myClass: s.game.myClass,
      result: s.game.result,
      turnStartedAt: s.game.turnStartedAt,
    },
    secrets: secretsOnDeck ? s.secrets : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.mine ?? null) : null,
    gameChangers: st.showEffects ? (s.gameChangers?.mine ?? null) : null,
    session: st.showSession ? (s.session ?? null) : null,
    board: st.showPlayOrder ? (s.board?.mine ?? null) : null,
    grave: st.showGrave ? { mine: s.grave?.mine ?? null, pools: s.grave?.pools ?? null } : null,
    showTimer: st.showTimer,
    showSecrets: st.showSecrets,
    showOpponentPanel: st.showOpponentPanel,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showGrave: st.showGrave,
    overlayFold: { ...overlayFold },
    metaSample: s.metaStatsSample,
    metaSources: metaSourcesForIds(ids),
    cloudConstructed: s.cloud?.constructed ?? null,
    graveCollapsed: graveMineCollapsed,
    drawCollapsed: drawStatsCollapsed,
    meta: metaForIds(ids),
  };
}

/** 卡组面板数值指纹切片：行序由结构指纹锁定，remaining 按下标对应 */
function deckValueSlice(): unknown {
  const deck = state?.deck;
  if (!deck) return null;
  return {
    r: deck.cards.map((c) => c.remaining),
    total: deck.totalRemaining,
    hand: deck.handSize,
    // 对手生成/衍生物可能牌变化时原位刷新「卡组联动」高亮
    link: state?.opp ? oppCreatedLinkKeys(state.opp) : [],
  };
}
/** 卡组面板上次数值指纹 */
let lastDeckValueFp = '';

function oppContentSlice(): unknown {
  const s = state!;
  const st = s.settings;
  const opp = s.opp;
  const archStat =
    opp.archetype && s.cloud?.archetypes
      ? lookupArchetypeStat(opp.archetype.name, s.cloud.archetypes)
      : undefined;

  return {
    lang: s.lang,
    solo: soloPanel,
    opp: {
      klass: opp.klass,
      name: opp.name,
      handSize: opp.handSize,
      deckCount: opp.deckCount,
      played: opp.played,
      summoned: opp.summoned,
      hand: st.showOppHand ? opp.hand : null,
      mulliganCount: opp.mulliganCount,
      deck: st.showOppDeckGuess ? opp.deck : null,
      deckImported: opp.deckImported,
      deckModelReliable: opp.deckModelReliable,
      holdModelReliable: opp.holdModelReliable,
      holdUnknownHand: opp.holdUnknownHand,
      holdPool: opp.holdPool,
      archetype: opp.archetype,
      guess: st.showOppDeckGuess ? opp.guess : null,
      history: opp.history,
    },
    inGame: s.game.inGame,
    gameType: s.game.gameType,
    secrets: st.showSecrets ? s.secrets : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.opp ?? null) : null,
    gameChangers: st.showEffects ? (s.gameChangers?.opp ?? null) : null,
    board: st.showPlayOrder ? (s.board?.opp ?? null) : null,
    grave: st.showGrave ? (s.grave?.opp ?? null) : null,
    showOpponentPanel: st.showOpponentPanel,
    showSecrets: st.showSecrets,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showOppHand: st.showOppHand,
    showOppDeckGuess: st.showOppDeckGuess,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    graveCollapsed: graveOppCollapsed,
    overlayFold: { ...overlayFold },
    archStat: archStat ?? null,
  };
}

/** 战棋主区（英雄/战斗）指纹切片；随从池有独立指纹，不进这里 */
function bgContentSlice(): unknown {
  const s = state!;
  const st = s.settings;
  return {
    lang: s.lang,
    bg: s.bg,
    showBgPanel: st.showBgPanel,
    showBgSim: st.showBgSim,
    bgCombatCollapsed,
    bgResimMode,
    bgResimMine,
    bgResimOpp,
    bgResimOdds,
    bgBoardIoOpen,
    bgBoardIoText,
    bgBoardIoMsg,
  };
}

/** bgPoolFp 的引用 memo：state 每次广播都是新对象，同一份 bgPool 内重复 render 不重算 */
let bgPoolFpRef: BgPoolVM | null = null;
let bgPoolFpMemo = '';

/**
 * 随从池结构签名：对每 tier 的 cardId 序列做 31 进制滚动 hash（mod 2^32）。
 * 旧版只取 tier:count:首:末，中段替换且数量不变时签名不变、池 UI 停滞；
 * 现签名覆盖整段序列，O(池大小)，且按 bgPool 引用 memo，只在引用变化时重算。
 * 签名本体与 overlayCounters.bgPoolSignature 同口径。
 */
function bgPoolFp(pool: BgPoolVM): string {
  if (pool === bgPoolFpRef) return bgPoolFpMemo;
  let sig = '';
  for (const g of pool.tiers) {
    let h = 0;
    for (const m of g.minions) {
      const id = m.cardId;
      for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
      h = (h * 31 + 0x7c) >>> 0; // '|' 作 id 间分隔，避免相邻 id 拼接歧义
    }
    sig += `${g.tier}:${g.minions.length}:${h.toString(36)};`;
  }
  bgPoolFpRef = pool;
  bgPoolFpMemo = sig;
  return sig;
}

/** 卡组面板顶栏 DK 符文色块：血=红 / 霜=蓝 / 邪=绿，各带数量（总计≤3）；非 DK 卡组清空（可见性与 overlayCounters.deckRunesVisible 同口径） */
function renderDeckRunes(deck: DeckVM | null): void {
  const host = document.getElementById('deck-runes');
  if (!host) return;
  host.innerHTML = '';
  const runes = deck?.runes;
  if (!runes || (runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0)) {
    host.removeAttribute('title');
    return;
  }
  host.title = tOr('deck.runes', 'Runes');
  const items: [cls: 'blood' | 'frost' | 'unholy', n: number][] = [
    ['blood', runes.blood],
    ['frost', runes.frost],
    ['unholy', runes.unholy],
  ];
  for (const [cls, n] of items) {
    if (n <= 0) continue;
    const chip = document.createElement('span');
    chip.className = `rune-chip rune-${cls}`;
    chip.textContent = String(n);
    host.append(chip);
  }
}

/** overlay 胜率色阶（与 arenaPickScore.arenaOfferWrTone 同口径）：≥56 高 / ≥45 中 / 其余低 */
function arenaOfferWrTone(wr: number): string {
  if (wr >= 56) return 'wr-high';
  if (wr >= 45) return 'wr-mid';
  return 'wr-low';
}

/** 选秀中显示三选一评分，并隐藏对局面板。返回是否处于选秀。 */
function renderArenaDraftPanel(): boolean {
  if (!arenaDraftPanel || !state) return false;
  if (soloPanel && soloPanel !== 'arena') return false;
  const offer = state.hs.arenaOffer;
  const drafting = state.hs.scene === 'DRAFT' || !!offer?.cards.length; // arenaDraftActive
  if (!drafting || state.game.inGame) {
    arenaDraftPanel.classList.add('hidden');
    lastContentFp.arena = '';
    return false;
  }
  deckPanel.classList.add('hidden');
  oppPanel.classList.add('hidden');
  if (bgPanel) bgPanel.classList.add('hidden');
  if (handMarksStrip) handMarksStrip.classList.add('hidden');
  arenaDraftPanel.classList.remove('hidden');
  arenaDraftPanel.style.fontSize = `${Math.round(13 * (state.settings.overlayFontScale ?? 1))}px`;

  const fp = contentFp({
    lang: state.lang,
    offer,
    mem: !!state.settings.memoryReaderEnabled,
    cloud: !!state.settings.cloudStatsEnabled,
  });
  if (fp === lastContentFp.arena) return true;
  lastContentFp.arena = fp;

  $('#arena-draft-title').textContent = t('overlay.arenaDraft');
  const sub = $('#arena-draft-sub');
  const modeLabel =
    offer?.statsMode === 'normal'
      ? t('arena.mode.normal')
      : offer?.statsMode === 'underground'
        ? t('arena.mode.underground')
        : '';
  const ctxLabel =
    offer?.statsContext && offer.statsContext !== 'global'
      ? fmt('arena.statsClass', { klass: t(`class.${offer.statsContext.toUpperCase()}`) })
      : offer?.cards.length
        ? t('arena.statsGlobal')
        : '';
  sub.textContent = [modeLabel, ctxLabel].filter(Boolean).join(' · ');
  const body = $('#arena-draft-body');
  body.innerHTML = '';
  if (!offer?.cards.length) {
    const empty = document.createElement('p');
    empty.className = 'empty-state';
    empty.textContent = state.settings.memoryReaderEnabled
      ? t('arena.offerWaiting')
      : t('overlay.arenaDraftNeedMemory');
    body.append(empty);
    return true;
  }
  for (const p of offer.cards) {
    const row = mkRow({
      cost: p.cost,
      name: p.name || p.cardId,
      right: p.recommended
        ? t('arena.offerRecommended')
        : p.rankScore != null
          ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) })
          : '',
      pct: p.wr != null ? fmt('cloud.wr', { n: Math.round(p.wr) }) : '',
      cardId: p.cardId,
    });
    if (p.wr != null) {
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        pct.classList.add(arenaOfferWrTone(p.wr));
        pct.title = [
          p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
          p.n != null ? fmt('meta.sampleN', { n: p.n }) : '',
          p.playedWr != null
            ? `${t('arena.refPlayedWr')} ${Math.round(p.playedWr)}%${p.playedN != null ? ` (${p.playedN})` : ''}`
            : '',
          p.pickRate != null ? `${t('arena.refPickRate')} ${Math.round(p.pickRate)}%` : '',
          p.pickRateHighWins != null
            ? `${t('arena.refPickRateHigh')} ${Math.round(p.pickRateHighWins)}%`
            : '',
          p.pickRateImpact != null
            ? fmt('arena.offerPickRateImpact', { n: p.pickRateImpact.toFixed(1) })
            : '',
          p.deckImpact != null ? fmt('arena.offerDeckImpact', { n: p.deckImpact.toFixed(1) }) : '',
          p.projectedDeckScore != null
            ? fmt('arena.offerProjected', { n: p.projectedDeckScore.toFixed(1) })
            : '',
          p.rankScore != null ? fmt('arena.offerScore', { n: p.rankScore.toFixed(1) }) : '',
          p.deckAdj ? fmt('arena.offerDeckAdj', { n: p.deckAdj }) : '',
          p.synergies?.length
            ? fmt('arena.offerSynergy', {
                n: p.synergies
                  .map((s) => {
                    const tr = t(`arena.synergy.${s}`);
                    return tr === `arena.synergy.${s}` ? s : tr;
                  })
                  .join(', '),
              })
            : '',
          p.lowData ? t('arena.offerLowData') : '',
        ]
          .filter(Boolean)
          .join(' · ');
      }
    }
    if (p.recommended) row.classList.add('arena-offer-best');
    if (p.lowData) row.classList.add('arena-offer-low-data');
    if (p.isPackageCard) {
      row.classList.add('arena-offer-package');
      const mark = document.createElement('span');
      mark.className = 'arena-offer-package-mark';
      mark.textContent = t('arena.offerPackage');
      row.append(mark);
    }
    body.append(row);
  }
  return true;
}

function renderDeckPanel(): boolean {
  if (!state) return false;
  if (soloPanel && soloPanel !== 'deck') return false;
  // 战棋对局：卡组面板无意义，隐藏（不更新指纹，回来时若 VM 未变可直接复用 DOM）
  if (state.bg && !soloPanel) {
    // deckPanelHiddenForBg
    deckPanel.classList.add('hidden');
    return false;
  }
  if (!soloPanel) deckPanel.classList.remove('hidden');

  const fp = contentFp(deckStructureSlice());
  const valueFp = contentFp(deckValueSlice());
  if (fp === lastContentFp.deck) {
    if (valueFp === lastDeckValueFp) return false;
    // 结构未变、仅 remaining/pct/计数数值变：原位 patch，不整面板重建
    // （行高不变，无需 refit/reconcile；patch 失败则落回整建兜底）
    if (state.deck && patchDeckPanelValues(state.deck)) {
      lastDeckValueFp = valueFp;
      return false;
    }
  }

  const deck = state.deck;
  const game = state.game;

  $('#deck-title').textContent = displayDeckName(deck?.name, game.gameType, t('overlay.myDeck'));
  const subBits: string[] = [];
  if (game.myClass) subBits.push(tEnum('class', game.myClass));
  if (game.formatType) subBits.push(tEnum('ft', game.formatType));
  if (game.coinPlay === 'play') subBits.push(t('overlay.goesFirst'));
  if (game.coinPlay === 'coin') subBits.push(t('overlay.goesSecond'));
  if (deck?.record) {
    subBits.push(
      fmt('decklib.record', { w: deck.record.w, l: deck.record.l, rate: deck.record.rate }),
    );
  }
  $('#deck-sub').textContent = subBits.join(' · ');
  renderDeckRunes(deck);

  const turnLine = $('#turn-line');
  turnLine.innerHTML = '';
  if (game.result) {
    turnLine.append(document.createTextNode(tEnum('result', game.result)));
    turnLine.className = 'panel-turn ' + (game.result === 'WON' ? 'my-turn' : '');
  } else if (game.inGame && game.turn > 0) {
    turnLine.append(
      document.createTextNode(
        `${fmt('overlay.turn', { n: Math.ceil(game.turn / 2) })} · ${
          game.myTurn ? t('overlay.myTurn') : t('overlay.oppTurn')
        }`,
      ),
    );
    turnLine.className = 'panel-turn' + (game.myTurn ? ' my-turn' : '');
  } else {
    turnLine.className = 'panel-turn';
  }
  if (state.settings.showTimer && game.inGame && (game.turnStartedAt || game.matchStartedAt)) {
    // turnElapsedShouldShow / matchStartedAt
    const elapsed = document.createElement('span');
    elapsed.id = 'turn-elapsed';
    turnLine.append(elapsed);
    updateTurnElapsed();
    ensureTurnElapsedTimer();
  }
  const body = $('#deck-body');
  // 重建会瞬时清空 body 使滚动位置钳到 0：重建前记录、各出口恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）；各出口清空
  deckTiles.reset();
  activeTileLoader = deckTiles;

  if (game.unsupportedMode) {
    const warn = document.createElement('div');
    warn.className = 'placeholder';
    warn.textContent = t(`overlay.unsupported.${game.unsupportedMode}`);
    body.append(warn);
  }
  if (game.inGame && game.pendingOverflow) {
    // pendingOverflowShouldShow
    const warn = document.createElement('div');
    warn.className = 'placeholder';
    warn.textContent = t('overlay.pendingOverflow');
    body.append(warn);
  }
  if (deck?.drawOddsUnreliable) {
    const warn = document.createElement('div');
    warn.className = 'placeholder';
    warn.textContent = t('overlay.drawOddsUnreliable');
    body.append(warn);
  }

  const mull = mulliganSection();
  if (mull) body.append(mull);
  const handNow = currentHandSection();
  if (handNow) body.append(handNow);
  const mineSecrets = mySecretsSection();
  if (mineSecrets) body.append(mineSecrets);
  const disc = discoverSection();
  if (disc) body.append(disc);
  if (state.settings.showSession && state.session) {
    const recap = document.createElement('div');
    recap.className = 'sep session-recap';
    const bits = [
      fmt('session.today', { w: state.session.wins, l: state.session.losses }),
      state.session.bgAvgPlace != null ? fmt('session.bgAvg', { n: state.session.bgAvgPlace }) : '',
      state.session.bgTop1 != null ? fmt('session.bgTop1', { n: state.session.bgTop1 }) : '',
      state.session.bgTop4 != null ? fmt('session.bgTop4', { n: state.session.bgTop4 }) : '',
      state.session.bgRatingDelta != null
        ? fmt('session.bgRating', {
            n: `${state.session.bgRatingDelta > 0 ? '+' : ''}${state.session.bgRatingDelta}`,
          })
        : '',
    ].filter(Boolean);
    recap.textContent = bits.join(' · ');
    body.append(recap);
  }

  // 对手面板被关闭时，奥秘助手退而显示在卡组面板顶部
  if (state.settings.showSecrets && !state.settings.showOpponentPanel) {
    // secretsFallbackToDeck
    const sec = secretSection();
    if (sec) body.append(sec);
  }

  if (state.settings.showEffects) {
    const gcMine = gameChangersSection('mine');
    if (gcMine) body.append(gcMine);
    const fxMine = effectsSection('mine');
    if (fxMine) body.append(fxMine);
  }
  if (state.settings.showPlayOrder) {
    const po = playOrderSection('mine');
    if (po) body.append(po);
  }

  if (!deck || deck.cards.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.noDeck');
    body.append(ph);
    if (state.settings.showGrave) {
      const gEmpty = graveSection('mine');
      if (gEmpty) body.append(gEmpty);
    }
    const footEmpty = $('#deck-footer');
    footEmpty.innerHTML = '';
    if (state.settings.showTimer) fillFooterThink(footEmpty);
    activeTileLoader = null;
    restoreScrollTop(body, prevScroll);
    lastContentFp.deck = fp;
    lastDeckValueFp = valueFp;
    return true;
  }

  const stats = drawStatsSection(deck);
  if (stats) body.append(stats);

  const N = deck.totalRemaining;
  // 调度阶段：对局中且回合 ≤1（换牌/起手揭示期）
  const mullPhase = !!(state.game.inGame && state.game.turn <= 1);
  const linkKeys = oppCreatedLinkKeys(state.opp);
  for (const c of deck.cards) {
    const { pct, pctTitle } = deckRowPct(c, N);
    const meta = metaOf(c.cardId);
    const keepSource = metaSourceOf(c.cardId, 'mullKeep');
    let mullKeepBadge: string | undefined;
    let mullKeepTitle: string | undefined;
    let mullKeepTone: 'high' | 'mid' | 'low' | undefined;
    if (mullPhase && meta?.mullKeep != null) {
      const k = meta.mullKeep;
      mullKeepBadge = `${metaNum(k)}%`;
      mullKeepTitle =
        fmt('meta.keep', {
          mullKeep: metaNum(k),
          mullWr: meta.mullWr != null ? metaNum(meta.mullWr) : '—',
        }) +
        metaSampleSuffix(keepSource) +
        (meta.mullKeepN ? ` · ${fmt('meta.sampleN', { n: meta.mullKeepN })}` : '');
      // 可信时走 overlayCounters.mullKeepTone（≥55/≤45）；演示或聚合压成 mid
      mullKeepTone =
        state.metaStatsSample ||
        (keepSource === 'cloud' &&
          (state.cloud?.constructed?.aggregate || meta.mullKeepReliable !== true))
          ? 'mid'
          : k >= 55
            ? 'high'
            : k <= 45
              ? 'low'
              : 'mid';
    }
    const rowEl = mkRow({
      cost: c.cost,
      name: c.name,
      right: `×${c.remaining}`,
      pct,
      pctTitle,
      cardId: c.cardId,
      rarity: c.rarity,
      depleted: c.remaining === 0,
      premium: c.premium,
      mullKeepBadge,
      mullKeepTitle,
      mullKeepTone,
    });
    // 主列表行标记：数值指纹变化时按此定位做原位 patch（区别于备牌/衍生/墓地行）
    rowEl.dataset.deckMain = '1';
    if (c.remaining > 0 && cardLinkedToOpp(c.cardId, linkKeys)) {
      rowEl.classList.add('linked');
      rowEl.title = rowEl.title ? `${t('overlay.linked')} · ${rowEl.title}` : t('overlay.linked');
    }
    body.append(rowEl);
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    body.append(sep);
    for (const c of g.cards) {
      body.append(
        mkRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.remaining}`,
          cardId: c.cardId,
          rarity: c.rarity,
        }),
      );
    }
  }
  if (deck.createdCards.length || deck.unknownCount > 0) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.created');
    body.append(sep);
    for (const c of deck.createdCards) {
      body.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
    }
    if (deck.unknownCount > 0) body.append(unknownRow(deck.unknownCount));
  }
  if (state.settings.showGrave) {
    const g = graveSection('mine');
    if (g) body.append(g);
  }
  renderDeckFooter(deck);
  activeTileLoader = null;
  restoreScrollTop(body, prevScroll);
  lastContentFp.deck = fp;
  lastDeckValueFp = valueFp;
  return true;
}

/** 卡组行 pct 列与悬停提示（整建与原位 patch 共用，保证两条路径输出一致） */
function deckRowPct(c: CardVM, N: number): { pct: string; pctTitle?: string } {
  const inGame = !!state?.game.inGame;
  const oddsOk = inGame && !state?.deck?.drawOddsUnreliable; // drawOddsColumnVisible
  // 顶牌概率用实时牌库张数 N（含未知/获得牌），不用「仅列表 remaining 之和」
  const pct = oddsOk && c.remaining > 0 && N > 0 ? `${Math.round((c.remaining / N) * 100)}%` : '';
  let pctTitle = oddsOk && c.remaining > 0 && N > 0 ? drawCumHint(N, c.remaining) : undefined;
  const meta = metaOf(c.cardId);
  const wrSource = metaSourceOf(c.cardId, 'wr');
  if (meta?.wr != null) {
    const wrHint =
      fmt('meta.wr', { wr: metaNum(meta.wr) }) +
      metaSampleSuffix(wrSource) +
      (meta.wrN ? ` · ${fmt('meta.sampleN', { n: meta.wrN })}` : '');
    pctTitle = pctTitle ? `${pctTitle}\n${wrHint}` : wrHint;
  }
  return { pct, pctTitle };
}

/** 卡组面板底栏（整建与原位 patch 共用） */
function renderDeckFooter(deck: DeckVM): void {
  const foot = $('#deck-footer');
  foot.innerHTML = '';
  const row = document.createElement('div');
  row.style.display = 'flex';
  row.style.justifyContent = 'space-between';
  row.style.width = '100%';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.deck')} ${deck.totalRemaining}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.hand')} ${deck.handSize}`;
  row.append(left, right);
  foot.append(row);
  if (state?.settings.showTimer) fillFooterThink(foot);
}

/**
 * 数值指纹变化时的原位 patch（P2-15b）：行集合与顺序由结构指纹保证不变，
 * 只回写每行 ×remaining / pct / depleted、抽牌概率区块与底栏计数。
 * DOM 与 VM 对不上（防御性兜底）时返回 false，调用方落回整面板重建。
 */
function patchDeckPanelValues(deck: DeckVM): boolean {
  // 空卡组走占位分支（底栏为空），与主列表路径结构不同：交回整建处理
  if (deck.cards.length === 0) return false;
  const body = $('#deck-body');
  const rows = body.querySelectorAll<HTMLElement>('.row[data-deck-main]');
  if (rows.length !== deck.cards.length) return false;
  const N = deck.totalRemaining;
  for (let i = 0; i < deck.cards.length; i++) {
    const c = deck.cards[i]!;
    const row = rows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const cnt = row.querySelector<HTMLElement>('.cnt');
    const pctEl = row.querySelector<HTMLElement>('.pct');
    if (!cnt || !pctEl) return false;
    cnt.textContent = `×${c.remaining}`;
    const { pct, pctTitle } = deckRowPct(c, N);
    pctEl.textContent = pct;
    if (pctTitle) pctEl.title = pctTitle;
    else pctEl.removeAttribute('title');
    row.classList.toggle('depleted', c.remaining === 0);
    const linkKeys = state?.opp ? oppCreatedLinkKeys(state.opp) : [];
    const linked = c.remaining > 0 && cardLinkedToOpp(c.cardId, linkKeys);
    row.classList.toggle('linked', linked);
  }
  // 抽牌概率区块依赖 remaining 分布：整块原位换新（元素结构固定，高度不变）。
  // 显隐翻转属结构指纹（hasDrawStats），此处新旧必然同侧。
  const oldStats = body.querySelector<HTMLElement>('.draw-stats-block');
  if (oldStats) {
    const fresh = drawStatsSection(deck);
    if (fresh) oldStats.replaceWith(fresh);
  }
  renderDeckFooter(deck);
  return true;
}

/** 构造一个对手手牌标记 chip（面板内与顶部标记条共用） */
function buildHandChip(c: OppHandCardVM): HTMLElement {
  // 卡图 URL 与 overlayCounters.hsArtTileUrl 同口径
  const tileBg = (cardId: string) =>
    `linear-gradient(rgba(10,8,20,.5),rgba(10,8,20,.5)), url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(cardId)}.png)`;
  const chip = document.createElement('div');
  chip.className = 'hand-chip';
  if (c.origin === 'created') chip.classList.add('origin-created');
  else if (c.origin === 'start') chip.classList.add('origin-start');
  // 与 overlayCounters.handChipDerived 同口径：生成入手或带创建者的抽到复制
  const derived = c.origin === 'created' || !!c.creatorCardId;
  if (derived) {
    chip.classList.add('derived');
    chip.title = fmt('overlay.createdBy', { name: c.creatorName ?? c.creatorCardId ?? '?' });
  }
  if (c.pos != null && c.pos > 0) {
    // handChipSlotLabel
    chip.dataset.slot = String(c.pos);
    const slot = fmt('overlay.oppHandSlot', { n: c.pos });
    chip.title = chip.title ? `${slot} · ${chip.title}` : slot;
  }
  if (c.turnsInHand && c.turnsInHand > 0) {
    const held = fmt('overlay.turnsInHand', { n: c.turnsInHand });
    chip.title = chip.title ? `${held} · ${chip.title}` : held;
  }
  if (c.forged) {
    chip.classList.add('forged');
    const tag = t('overlay.forged');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.stolen) {
    chip.classList.add('stolen');
    const tag = t('overlay.stolen');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.gift) {
    chip.classList.add('gift');
    const tag = t('overlay.gift');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.poolKey) {
    chip.classList.add('pool');
    const tag = tOr(`pool.${c.poolKey}`, c.poolKey);
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.buffs?.length) {
    chip.classList.add('buffed');
    const tag = c.buffs.map((b) => b.name).join(' · ');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  if (c.possibleCards?.length) {
    chip.dataset.possiblePool = '1';
    chip.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
    chip.dataset.possibleJson = JSON.stringify(c.possibleCards);
    const pool = fmt('overlay.possibleCount', { n: c.possibleCards.length });
    chip.title = chip.title ? `${pool} · ${chip.title}` : pool;
  }
  if (c.markers?.length) {
    const labels = c.markers.map((m) => t(`marker.${m}`)).join(' ');
    chip.title = chip.title ? `${labels} · ${chip.title}` : labels;
  }
  const deckKeys = remainingDeckLinkKeys(state?.deck?.cards);
  if (chipLinkedToDeck(c, deckKeys)) {
    chip.classList.add('linked');
    const tag = t('overlay.linked');
    chip.title = chip.title ? `${tag} · ${chip.title}` : tag;
  }
  let label: string;
  if (c.cardId) {
    chip.classList.add('known');
    const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
    chip.title = chip.title ? `${own} · ${chip.title}` : own;
    chip.dataset.cardId = c.cardId;
    label = String(c.cost ?? '?');
    chip.style.backgroundImage = tileBg(c.cardId);
  } else if (derived) {
    // 未知生成牌：✦ + 可能张数；悬停展示创建者大图与可能牌池
    const n = c.possibleCards?.length ?? 0;
    label = n > 0 ? `✦${n}` : '✦';
    if (c.creatorCardId && !chip.dataset.cardId) {
      chip.style.backgroundImage = tileBg(c.creatorCardId);
      chip.dataset.cardId = c.creatorCardId;
      chip.dataset.possiblePool = '1';
    }
  } else {
    label = String(Math.ceil(c.turn / 2)); // handChipTurnLabel / bgRound
  }
  const main = document.createElement('span');
  main.className = 'chip-label';
  main.textContent = label;
  chip.append(main);
  const markBits: string[] = [];
  if (c.markers?.length) markBits.push(...c.markers.map((m) => t(`marker.${m}`)));
  if (c.poolKey) markBits.push(tOr(`pool.${c.poolKey}`, c.poolKey));
  if (c.buffs?.length) markBits.push(fmt('overlay.handBuffs', { n: c.buffs.length }));
  if (markBits.length) {
    const marks = document.createElement('span');
    marks.className = 'chip-marks';
    marks.textContent = markBits.join('');
    chip.append(marks);
  }
  return chip;
}

/** 游戏画面顶部的对手手牌标记条：按实际手牌左右顺序（ZONE_POSITION）逐张对应 */
function renderHandMarks(): boolean {
  const strip = handMarksStrip;
  if (!strip || !state) return false;
  // chips 写进独立子容器，拖动手柄常驻不被重建
  const chipsHost = document.getElementById('hand-marks-chips') ?? strip;
  const s = state.settings;
  const hand = state.opp.hand ?? [];
  const show =
    !soloPanel && s.overlayEnabled && s.showOppHandMarks && state.game.inGame && hand.length > 0; // handMarksShouldShow
  strip.classList.toggle('hidden', !show);
  if (!show) {
    if (chipsHost.childElementCount) chipsHost.innerHTML = '';
    lastContentFp.hand = '';
    return false;
  }
  const fp = contentFp({
    lang: state.lang,
    hand,
    inGame: state.game.inGame,
    overlayEnabled: s.overlayEnabled,
    showOppHandMarks: s.showOppHandMarks,
    deckLink: remainingDeckLinkKeys(state.deck?.cards),
  });
  const skipped = fp === lastContentFp.hand;
  if (!skipped) {
    chipsHost.innerHTML = '';
    for (const c of hand) chipsHost.append(buildHandChip(c));
    const handle = document.getElementById('hand-marks-handle');
    if (handle) handle.title = tOr('overlay.dragHandle', '');
    lastContentFp.hand = fp;
  }
  // 位置/缩放每次都应用（开销小）；默认顶部中央对准对手手牌扇形
  const w = strip.offsetWidth || hand.length * 30;
  positionPanel(
    strip,
    s.overlayPosHandMarks ?? { x: -1, y: -1 },
    Math.max(0, (innerWidth - w) / 2),
    6,
  ); // handMarksDefaultX
  strip.style.transform = `scale(${s.overlayScale})`;
  return !skipped;
}

/** 遮罩贴片定位：位置为屏幕比例（0–1），-1 用默认；夹紧到视口内 */
function positionMaskTile(
  el: HTMLElement,
  pos: { x: number; y: number } | undefined,
  def: { x: number; y: number },
): void {
  // 与 overlayCounters.maskTileRatio / maskTilePixel 同口径
  const xr = pos && pos.x >= 0 && pos.x <= 1 ? pos.x : def.x;
  const yr = pos && pos.y >= 0 && pos.y <= 1 ? pos.y : def.y;
  el.style.left = `${Math.max(0, Math.min(Math.round(xr * innerWidth), innerWidth - 48))}px`;
  el.style.top = `${Math.max(0, Math.min(Math.round(yr * innerHeight), innerHeight - 24))}px`;
}

/**
 * 主播模式遮罩贴片：
 * - 主贴片盖 VS 加载画面对手名区域；默认档对局开始约 20 秒后收起，常驻档整局显示；
 * - 战棋贴片盖左侧排行榜名字浮窗区域，战棋对局内整局显示（跟随 streamerMode 开关）；
 * - overlayPreview 预览时两块都显示，便于拖拽定位。
 */
function renderStreamerMasks(): void {
  if (!streamerMask || !streamerMaskBg || !state) return;
  const s = state.settings;
  const inGame = state.game.inGame;
  const enabled = !soloPanel && s.overlayEnabled && !!s.streamerMode;
  const preview = !inGame && !!s.overlayPreview;
  // 与 streamerMode.streamerMaskWithinWindow / streamerMaskMainVisible / streamerMaskBgVisible 同口径
  const now = Date.now();
  const withinWindow =
    streamerMaskGameStart > 0 && now - streamerMaskGameStart < STREAMER_MASK_SHOW_MS;
  const showMain = enabled && (preview || (inGame && (!!s.streamerMaskAlways || withinWindow)));
  const showBg = enabled && (preview || (inGame && !!state.bg));
  streamerMask.classList.toggle('hidden', !showMain);
  streamerMaskBg.classList.toggle('hidden', !showBg);
  // 默认档：窗口期内挂一只到期重绘的定时器把遮罩收起（render 自愈重挂，幂等）
  if (showMain && inGame && !s.streamerMaskAlways && !streamerMaskTimer) {
    // 与 streamerMode.streamerMaskTimerDelay 同口径
    const left = Math.max(250, streamerMaskGameStart + STREAMER_MASK_SHOW_MS - now + 250);
    streamerMaskTimer = setTimeout(() => {
      streamerMaskTimer = null;
      scheduleRender();
    }, left);
  }
  if (!showMain && !showBg) {
    lastContentFp.streamer = '';
    return;
  }
  const fp = contentFp({ lang: state.lang });
  if (fp !== lastContentFp.streamer) {
    lastContentFp.streamer = fp;
    streamerMask.textContent = tOr('overlay.yourOpponent', 'Your Opponent');
    streamerMaskBg.textContent = t('overlay.opponent');
    const tip = tOr('overlay.streamerMaskTip', '');
    streamerMask.title = tip;
    streamerMaskBg.title = tip;
  }
  // 位置每次渲染都应用（开销小），窗口 resize 后按比例自动跟随
  if (showMain) positionMaskTile(streamerMask, s.overlayPosStreamerMask, STREAMER_MASK_DEF);
  if (showBg) positionMaskTile(streamerMaskBg, s.overlayPosStreamerMaskBg, STREAMER_MASK_BG_DEF);
}

function renderOppPanel(): boolean {
  if (!state) return false;
  const s = state.settings;
  const opp = state.opp;
  // 独立对手窗口始终显示本面板；全屏模式仍尊重 showOpponentPanel
  if (soloPanel === 'opp') {
    oppPanel.classList.remove('hidden');
  } else if (soloPanel) {
    return false;
  } else {
    oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
    if (!s.showOpponentPanel) return false;
  }

  const fp = contentFp(oppContentSlice());
  if (fp === lastContentFp.opp) return false;

  $('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : ''; // battleTagNick
  const parts = [klass, name].filter(Boolean);
  if (opp.archetype) {
    const label = fmtOr('overlay.archetypeCount', '{label} ({n})', {
      label: fmt('overlay.archetype', { name: opp.archetype.name }),
      n: opp.archetype.matchedCount,
    });
    parts.push(label);
  }
  if (opp.history) {
    parts.push(
      fmtOr('overlay.rematchBadge', '⚔ {text}', {
        text: fmt('overlay.rematch', { w: opp.history.wins, l: opp.history.losses }),
      }),
    );
  }
  const oppSub = $('#opp-sub');
  const subText = parts.join(' · ');
  oppSub.textContent = subText;
  // 副标题窄时省略号截断：完整信息（职业+昵称+疑似套路+历史战绩）常驻 title；
  // 云端原型环境胜率有数据时追加一行（按英文 slug / 本地名双向尝试）
  let subTitle = subText;
  if (opp.archetype && state.cloud?.archetypes) {
    const stat = lookupArchetypeStat(opp.archetype.name, state.cloud.archetypes);
    if (stat) {
      const wrLine = fmt('cloud.archetypeWrSample', {
        wr: stat.wr.toFixed(1),
        n: stat.n,
      });
      subTitle = subTitle ? `${subTitle}\n${wrLine}` : wrLine;
      const source = state.cloud.constructed;
      if (source) {
        subTitle += `\n${fmt('cloud.slice', {
          source: source.source,
          format: source.format,
          rank: source.rank,
          time: source.time,
        })}`;
      }
    }
  }
  if (subTitle) oppSub.title = subTitle;
  else oppSub.removeAttribute('title');

  const body = $('#opp-body');
  // 重建前记录滚动位置，重建后恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）
  oppTiles.reset();
  activeTileLoader = oppTiles;

  if (s.showSecrets) {
    const sec = secretSection();
    if (sec) body.append(sec);
  }

  if (s.showEffects) {
    const gcOpp = gameChangersSection('opp');
    if (gcOpp) body.append(gcOpp);
    const fxOpp = effectsSection('opp');
    if (fxOpp) body.append(fxOpp);
  }
  if (s.showPlayOrder) {
    const po = playOrderSection('opp');
    if (po) body.append(po);
  }

  // 对手手牌 chips（在「已使用的牌」之前）
  const hand = opp.hand ?? [];
  if (s.showOppHand && (hand.length > 0 || opp.mulliganCount > 0)) {
    // oppHandSectionVisible
    const head = document.createElement('div');
    head.className = 'sep hand-head';
    const title = document.createElement('span');
    title.textContent = fmt('overlay.oppHand', { n: hand.length });
    head.append(title);
    // 生成/衍生牌计数徽章（含带创建者标记的抽到复制）
    const createdN = hand.filter((c) => c.origin === 'created' || c.creatorCardId).length; // oppCreatedHandCount
    if (createdN > 0) {
      const cr = document.createElement('span');
      cr.className = 'hand-created-count';
      cr.textContent = fmt('overlay.oppCreatedCount', { n: createdN });
      head.append(cr);
    }
    if (opp.mulliganCount > 0) {
      const mul = document.createElement('span');
      mul.className = 'hand-mulligan';
      mul.textContent = fmt('overlay.oppMulligan', { n: opp.mulliganCount });
      head.append(mul);
    }
    body.append(head);

    if (hand.length > 0) {
      const chips = document.createElement('div');
      chips.className = 'hand-chips';
      for (const c of hand) chips.append(buildHandChip(c));
      body.append(chips);
    }
  }

  if (s.showOppDeckGuess && (opp.deckImported || (opp.guess?.length ?? 0) > 0)) {
    // oppDeckGuessVisible
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppDeckGuess');
    if (opp.archetype?.confidence != null) {
      sep.title = fmt('overlay.archetypeConfidence', {
        n: Math.round(opp.archetype.confidence * 100),
      });
    }
    if (opp.deckImported && !opp.deckModelReliable)
      sep.title = t('overlay.oppDrawChanceUnreliable');
    body.append(sep);
    if (opp.guess?.length && !opp.deckImported) {
      for (const g of opp.guess) {
        const row = mkRow({
          cost: g.cost,
          name: g.name,
          right: g.seen ? t('overlay.guessSeen') : t('overlay.guessUnseen'),
          cardId: g.cardId,
          depleted: g.seen,
        });
        body.append(row);
      }
    }
    if (opp.deckImported && !opp.deckModelReliable) {
      const warning = document.createElement('div');
      warning.className = 'placeholder';
      warning.textContent = t('overlay.oppDrawChanceUnreliable');
      body.append(warning);
    }
    if (opp.deckImported) {
      const holdOf = (c: CardVM) => (opp.holdModelReliable ? c.holdChance : undefined);
      const alive = opp.deck.filter((c) => c.remaining > 0);
      const inHand = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) === 100);
      const gone = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) !== 100);
      for (const c of [...alive, ...inHand, ...gone]) {
        const drawChance =
          opp.deckModelReliable && opp.deckCount > 0 && c.remaining > 0
            ? Math.min(100, Math.round((c.remaining / opp.deckCount) * 100))
            : 0; // oppDeckDrawPct
        const holdChance = holdOf(c);
        // 格子只放一种含义（与 overlayPolicy.oppDeckRowPctKind 一致）：有剩余显示下一抽，已揭示在手用短标记，持有%只进 tooltip
        const pct =
          c.remaining > 0 && opp.deckModelReliable
            ? `${drawChance}%`
            : c.remaining === 0 && holdChance === 100
              ? t('overlay.oppHoldInHandShort')
              : '';
        let pctTitle: string | undefined;
        if (opp.deckModelReliable && c.remaining > 0 && holdChance != null) {
          pctTitle = fmt('overlay.oppDrawHoldChance', {
            draw: drawChance,
            count: opp.deckCount,
            hold: holdChance,
          });
        } else if (opp.deckModelReliable && c.remaining > 0) {
          pctTitle = fmt('overlay.oppDrawChance', { n: drawChance, count: opp.deckCount });
        } else if (holdChance === 100 && c.remaining === 0) {
          pctTitle = t('overlay.oppHoldChanceKnown');
        } else if (holdChance != null) {
          pctTitle = fmt('overlay.oppHoldChance', {
            n: holdChance,
            hand: opp.holdUnknownHand,
            pool: opp.holdPool,
          });
        }
        body.append(
          mkRow({
            cost: c.cost,
            name: c.name,
            right: opp.deckModelReliable
              ? `×${c.remaining}`
              : c.remaining > 0
                ? `≤${c.remaining}`
                : '',
            cardId: c.cardId,
            rarity: c.rarity,
            depleted: opp.deckModelReliable && c.remaining === 0 && holdChance !== 100,
            pct,
            pctTitle,
          }),
        );
      }
    }
  }

  if (opp.played.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.played') + ' —';
    body.append(ph);
  } else {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.played');
    body.append(sep);
    for (const c of opp.played) {
      body.append(
        mkRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.count}`,
          cardId: c.cardId,
          premium: c.premium,
        }),
      );
    }
  }
  // 衍生/召唤进场的牌（非从手牌打出）：token、复活、从牌库拉出
  if (opp.summoned.length) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppSummoned');
    body.append(sep);
    for (const c of opp.summoned) {
      const marks = (c.markers ?? []).map((m) => t(`marker.${m}`)).join('');
      const right = [c.gift ? t('overlay.gift') : '', marks, `×${c.count}`]
        .filter(Boolean)
        .join(' ');
      const row = mkRow({ cost: c.cost, name: c.name, right, cardId: c.cardId });
      if (c.possibleCards?.length) {
        row.dataset.possiblePool = '1';
        row.dataset.possibleIds = c.possibleCards.map((p) => p.cardId).join(',');
        row.dataset.possibleJson = JSON.stringify(c.possibleCards);
      }
      if (c.gift) row.classList.add('gift');
      const bits = [
        c.creatorName ? fmt('overlay.createdBy', { name: c.creatorName }) : '',
        marks,
      ].filter(Boolean);
      if (bits.length) row.title = bits.join(' · ');
      body.append(row);
    }
  }
  if (s.showGrave) {
    const gOpp = graveSection('opp');
    if (gOpp) body.append(gOpp);
  }
  $('#opp-footer').innerHTML = '';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.hand')} ${opp.handSize}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.deck')} ${opp.deckCount}`;
  $('#opp-footer').append(left, right);
  activeTileLoader = null;
  restoreScrollTop(body, prevScroll);
  lastContentFp.opp = fp;
  return true;
}

/** 酒馆战棋英雄面板 */
function renderBgPanel(): boolean {
  if (!bgPanel || !state) return false;
  if (soloPanel && soloPanel !== 'bg') {
    bgPanel.classList.add('hidden');
    return false;
  }
  const bg = state.bg;
  const show = !!bg && state.settings.showBgPanel !== false; // bgPanelShouldShow
  bgPanel.classList.toggle('hidden', !show);
  if (!show || !bg) {
    lastContentFp.bg = '';
    lastContentFp.bgPool = '';
    // 离开战棋：断开 tile 懒加载观察器并清空随从池 DOM，不留 detached 观察目标
    bgPoolTiles.reset();
    const poolHost = $('#bg-pool-host');
    if (poolHost.childElementCount) poolHost.innerHTML = '';
    return false;
  }

  let dirty = false;
  // 主区或随从池任一重建都会把 #bg-body 滚动位置钳到 0：重建前记录、重建后恢复（P2-15a）
  const bgBody = $('#bg-body');
  const prevScroll = bgBody.scrollTop;
  const fp = contentFp(bgContentSlice());
  if (fp !== lastContentFp.bg) {
    dirty = true;
    renderBgMain(bg);
    lastContentFp.bg = fp;
  }
  if (renderBgPoolIfChanged()) dirty = true;
  if (dirty) restoreScrollTop(bgBody, prevScroll);
  return dirty;
}

/** 战棋主区：环境行 + 英雄列表 + 上次战斗（写入 #bg-main，不碰随从池宿主） */
function renderBgMain(bg: BgVM): void {
  $('#bg-title').textContent = t('overlay.bgTitle');
  $('#bg-sub').textContent = '';
  const body = $('#bg-main');
  body.innerHTML = '';

  // 头部下方：异常 / 饰品 / 本局种族（无数据不渲染）
  renderBgEnvRow(body, bg);

  // 空态占位：刚进战棋、英雄列表还没解析出来时不留一块空面板
  if (bg.heroes.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = tOr('bg.waiting', '…');
    body.append(ph);
  }

  for (const h of bg.heroes) {
    const row = document.createElement('div');
    row.className = 'bg-hero-row' + (h.isNextOpponent ? ' next-opp' : '');
    if (h.heroCardId) {
      row.dataset.cardId = h.heroCardId;
      row.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(h.heroCardId)}.png)`;
    }
    const shade = document.createElement('div');
    shade.className = 'shade';

    const mark = document.createElement('div');
    mark.className = 'bg-mark';
    mark.textContent = h.isNextOpponent ? '▶' : '';
    mark.title = h.isNextOpponent ? t('bg.nextOpp') : '';

    const name = document.createElement('div');
    name.className = 'name';
    const placeStr = h.place != null ? `#${h.place} ` : ''; // bgHeroPlacePrefix
    name.textContent = `${placeStr}${h.name}`;
    name.title = h.name;

    // 对手已获得饰品：整行与名字 title 追加饰品名列表（日志可见时才有）
    if (h.trinkets && h.trinkets.length > 0) {
      const trinketLine = `${t('bg.trinkets')}: ${h.trinkets.map((x) => x.name).join(' · ')}`;
      row.title = trinketLine;
      name.title = `${h.name}\n${trinketLine}`;
    }

    const meta = document.createElement('div');
    meta.className = 'bg-meta';
    const hp = document.createElement('span');
    hp.textContent = h.armor > 0 ? `${h.health}+${h.armor}` : String(h.health); // bgHeroHpText
    meta.append(hp);
    if (h.techLevel != null) {
      const tier = document.createElement('span');
      tier.className = 'bg-tier';
      tier.textContent = '⭐'.repeat(Math.max(1, Math.min(h.techLevel, 7))); // bgTierStars
      tier.title = fmt('bg.tier', { n: h.techLevel });
      meta.append(tier);
    }
    if (h.tierUps && h.tierUps.length > 0) {
      const up = document.createElement('span');
      up.className = 'bg-tier-ups';
      const last = h.tierUps[h.tierUps.length - 1]!;
      up.textContent = fmt('bg.tierUp', { tier: last.tier, turn: bgRound(last.turn) });
      up.title = h.tierUps
        .map((u) => fmt('bg.tierUp', { tier: u.tier, turn: bgRound(u.turn) }))
        .join('\n');
      meta.append(up);
    }
    // Firestone 公开场均（设置开启且有数据时）
    const avg = h.avgPlace ?? h.cloudAvgPlace;
    const top4 = h.top4Pct ?? h.cloudTop4;
    if (avg != null && Number.isFinite(avg)) {
      const cloud = document.createElement('span');
      cloud.className = 'bg-cloud-avg';
      cloud.textContent = fmt('cloud.avgPlace', { n: avg.toFixed(2) });
      const details: string[] = [];
      if (top4 != null) details.push(fmt('cloud.top4', { n: top4.toFixed(1) }));
      if (h.cloudN != null) details.push(fmt('meta.sampleN', { n: h.cloudN }));
      details.push(
        fmt('cloud.bgSlice', {
          source: 'Firestone',
          mmr: state?.settings.bgMmrSlice ?? 'mmr-100',
          time: state?.settings.bgTimeSlice ?? 'last-patch',
        }),
      );
      cloud.title = details.join('\n');
      meta.append(cloud);
    }

    row.append(shade, mark, name, meta);

    // 悬停展开交手阵容：最近一次 + 最近 2–3 次历史 + 交手次数
    const hasLast = !!(h.lastBoard && h.lastBoard.length > 0);
    const boards = h.boards && h.boards.length > 0 ? h.boards : undefined;
    if (hasLast || boards) {
      const board = document.createElement('div');
      board.className = 'bg-last-board hidden';
      const head = document.createElement('div');
      head.className = 'sep';
      head.textContent = t('bg.lastBoard');
      board.append(head);
      const latestCards = h.lastBoard?.length
        ? h.lastBoard
        : [...(boards ?? [])].sort((a, b) => b.turn - a.turn)[0]?.cards;
      if (latestCards) {
        for (const c of latestCards) {
          board.append(mkRow({ cost: c.cost, name: c.name, right: '', cardId: c.cardId }));
        }
      }
      // 多条历史：按回合倒序展示最近 2–3 次（紧凑：标题 + 随从名）
      if (boards && boards.length > 1) {
        const recent = [...boards].sort((a, b) => b.turn - a.turn).slice(0, 3); // bgRecentBoards
        for (const snap of recent) {
          const turnHead = document.createElement('div');
          turnHead.className = 'sep bg-board-turn';
          turnHead.textContent = fmt('bg.turnLabel', { n: bgRound(snap.turn) });
          board.append(turnHead);
          const names = document.createElement('div');
          names.className = 'bg-board-names';
          names.textContent = snap.cards.map((c) => c.name).join(' · ') || '—';
          board.append(names);
        }
      }
      const nEnc = boards?.length ?? (hasLast ? 1 : 0);
      if (nEnc > 0) {
        const foot = document.createElement('div');
        foot.className = 'bg-encounters';
        foot.textContent = fmt('bg.encounters', { n: nEnc });
        board.append(foot);
      }
      // hero 行与阵容包进同一 hover 容器：从行移到阵容不再触发 mouseleave 秒隐藏；
      // 离开整个容器后短延时收起，斜向滑出/短暂越界也不会闪没
      const group = document.createElement('div');
      group.className = 'bg-hero-group';
      group.append(row, board);
      let hideTimer: ReturnType<typeof setTimeout> | null = null;
      group.addEventListener('mouseenter', () => {
        if (hideTimer) {
          clearTimeout(hideTimer);
          hideTimer = null;
        }
        board.classList.remove('hidden');
      });
      group.addEventListener('mouseleave', () => {
        if (hideTimer) clearTimeout(hideTimer);
        hideTimer = setTimeout(() => {
          hideTimer = null;
          board.classList.add('hidden');
        }, 150);
      });
      body.append(group);
    } else {
      body.append(row);
    }
  }

  // 可折叠「上次战斗」双方快照
  renderBgLastCombatSection(body);
}

/** 随从池独立指纹渲染：只有池结构 / 折叠态 / 筛选 / 展开 tier / 语言变了才重建 */
function renderBgPoolIfChanged(): boolean {
  const poolHost = $('#bg-pool-host');
  const pool = state?.bgPool;
  if (!pool) {
    lastContentFp.bgPool = '';
    if (poolHost.childElementCount) {
      bgPoolTiles.reset();
      poolHost.innerHTML = '';
      return true;
    }
    return false;
  }
  const pfp = [
    state?.lang ?? '',
    bgPoolCollapsed ? 1 : 0,
    bgPoolRaceFilter ?? '',
    [...bgPoolOpenTiers].sort((a, b) => a - b).join(','),
    bgPoolFp(pool),
  ].join('|'); // bgPoolRenderKey
  if (pfp === lastContentFp.bgPool) return false;
  renderBgPoolSection(poolHost, pool);
  lastContentFp.bgPool = pfp;
  return true;
}

/** 与 overlayCounters.bgBaseMinionId / bgShopCompletesTriple 同口径 */
function bgBaseMinionId(cardId: string): string {
  return cardId.replace(/^(CORE_|VAN_)/i, '').replace(/_G$/i, '');
}
function bgShopCompletesTriple(
  shopCardId: string,
  near: readonly { cardId: string }[] | undefined,
): boolean {
  if (!shopCardId || !near?.length) return false;
  const want = bgBaseMinionId(shopCardId);
  if (!want) return false;
  return near.some((n) => n.cardId && bgBaseMinionId(n.cardId) === want);
}

/** 战棋环境信息：异常名（悬停大图）+ 饰品小行 + 种族 chips；无数据不渲染 */
function renderBgEnvRow(body: HTMLElement, bg: BgVM): void {
  const hasAnomaly = !!bg.anomaly;
  const hasTrinkets = !!(bg.myTrinkets && bg.myTrinkets.length > 0);
  const tribes = tribesForDisplay(bg.availableRaces, bg.seenRaces);
  const hasRaces = tribes.races.length > 0;
  const hasTriples = !!(bg.triplesNear && bg.triplesNear.length > 0);
  const hasGold =
    bg.gold != null || bg.goldNext != null || bg.bloodGemAtk != null || bg.bloodGemHealth != null;
  const hasCurve = !!(bg.hpCurve && bg.hpCurve.length);
  const hasShop = !!(bg.shop && bg.shop.length);
  const hasMmr = !!(bg.oppMmr && bg.oppMmr.length);
  if (
    !hasAnomaly &&
    !hasTrinkets &&
    !hasRaces &&
    !hasTriples &&
    !hasGold &&
    !hasCurve &&
    !hasShop &&
    !hasMmr
  ) {
    return;
  } // bgEnvRowShouldShow

  const env = document.createElement('div');
  env.className = 'bg-env';

  if (hasAnomaly && bg.anomaly) {
    const row = document.createElement('div');
    row.className = 'bg-env-anomaly';
    row.dataset.cardId = bg.anomaly.cardId;
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.anomaly');
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = bg.anomaly.name;
    row.append(lab, name);
    env.append(row);
  }

  if (hasTrinkets && bg.myTrinkets) {
    const row = document.createElement('div');
    row.className = 'bg-env-trinkets';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.trinkets');
    row.append(lab);
    for (const tr of bg.myTrinkets) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = tr.cardId;
      chip.textContent = tr.name;
      chip.title = tr.name;
      row.append(chip);
    }
    env.append(row);
  }

  if (hasRaces) {
    const row = document.createElement('div');
    row.className = 'bg-env-races bg-env-tribes' + (tribes.approx ? ' approx' : '');
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t(tribes.approx ? 'bg.races' : 'bg.tribes');
    if (tribes.approx) {
      lab.title = t('bg.racesApprox');
      row.title = t('bg.racesApprox');
    }
    row.append(lab);
    for (const race of tribes.races) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-race-chip';
      chip.textContent = tEnum('race', race) || race;
      row.append(chip);
    }
    env.append(row);
  }

  if (hasTriples && bg.triplesNear) {
    const row = document.createElement('div');
    row.className = 'bg-env-triples';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.tripleNear');
    lab.title = t('bg.tripleNearHint');
    row.title = t('bg.tripleNearHint');
    row.append(lab);
    for (const m of bg.triplesNear) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = m.cardId;
      chip.textContent = m.name;
      chip.title = m.name;
      row.append(chip);
    }
    env.append(row);
  }

  if (hasGold) {
    const row = document.createElement('div');
    row.className = 'bg-env-races';
    const bits = [
      bg.gold != null ? fmt('bg.gold', { n: bg.gold }) : '',
      bg.goldNext != null ? fmt('bg.goldNext', { n: bg.goldNext }) : '',
      bg.bloodGemAtk != null || bg.bloodGemHealth != null
        ? fmt('bg.bloodGem', { atk: bg.bloodGemAtk ?? 0, hp: bg.bloodGemHealth ?? 0 })
        : '',
    ].filter(Boolean);
    row.textContent = bits.join(' · ');
    env.append(row);
  }
  if (hasCurve && bg.hpCurve) {
    const row = document.createElement('div');
    row.className = 'bg-hp-curve';
    row.title = t('bg.hpCurve');
    const maxHp = Math.max(1, ...bg.hpCurve.map((p) => Math.max(p.mine, p.opp ?? 0)));
    for (const p of bg.hpCurve) {
      const col = document.createElement('span');
      col.className = 'bg-hp-col';
      const mineBar = document.createElement('i');
      mineBar.className = 'mine';
      mineBar.style.height = `${Math.round((p.mine / maxHp) * 100)}%`;
      col.append(mineBar);
      if (p.opp != null) {
        const oppBar = document.createElement('i');
        oppBar.className = 'opp';
        oppBar.style.height = `${Math.round((p.opp / maxHp) * 100)}%`;
        col.append(oppBar);
      }
      row.append(col);
    }
    env.append(row);
  }
  if (hasShop && bg.shop) {
    const row = document.createElement('div');
    row.className = 'bg-env-triples';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.shop');
    row.append(lab);
    for (const m of bg.shop) {
      const chip = document.createElement('span');
      chip.className = 'bg-env-trinket';
      chip.dataset.cardId = m.cardId;
      chip.textContent = m.name;
      if (bgShopCompletesTriple(m.cardId, bg.triplesNear)) {
        chip.classList.add('want');
        chip.title = t('bg.shopTriple');
      }
      row.append(chip);
    }
    env.append(row);
  }
  if (hasMmr && bg.oppMmr) {
    const row = document.createElement('div');
    row.className = 'bg-env-races';
    row.textContent = bg.oppMmr
      .map((m) => fmt('bg.oppMmr', { name: m.name, n: m.rating }))
      .join(' · ');
    env.append(row);
  }

  body.append(env);
}

/** 与 overlayCounters.pickOppCombatBoard 同口径（最新盘用 latestHeroBoard） */
function pickOppCombatBoard(
  bg: BgVM,
): { turn: number; cards: BgBoardCardVM[]; label: string } | null {
  const next = bg.heroes.find((h) => h.isNextOpponent);
  const lastCombat = bg.heroes.find((h) => h.isLastCombatOpponent);
  const withBoards = bg.heroes
    .filter((h) => h.boards && h.boards.length > 0)
    .map((h) => {
      const latest = [...h.boards!].sort((a, b) => b.turn - a.turn)[0];
      return { hero: h, latest };
    })
    .sort((a, b) => b.latest.turn - a.latest.turn);
  const pick =
    (lastCombat?.boards && lastCombat.boards.length
      ? {
          hero: lastCombat,
          latest: [...lastCombat.boards].sort((a, b) => b.turn - a.turn)[0],
        }
      : null) ??
    (next?.boards && next.boards.length
      ? { hero: next, latest: [...next.boards].sort((a, b) => b.turn - a.turn)[0] }
      : null) ??
    withBoards[0] ??
    (next?.lastBoard?.length ? { hero: next, latest: { turn: 0, cards: next.lastBoard } } : null) ??
    (() => {
      const h = bg.heroes.find((x) => x.lastBoard && x.lastBoard.length > 0);
      return h?.lastBoard ? { hero: h, latest: { turn: 0, cards: h.lastBoard } } : null;
    })();
  if (!pick) return null;
  return {
    turn: pick.latest.turn,
    cards: pick.latest.cards,
    label: pick.hero.name,
  };
}

/** 整段指纹与 overlayCounters.bgCombatSignature 同口径；字段序走 bgCombatCardFields */
function bgCombatSignature(
  bg: BgVM,
  mine: BgBoardSnapVM | null | undefined,
  opp: { turn: number; cards: BgBoardCardVM[]; label: string } | null,
): string {
  const me = bg.heroes.find((h) => h.isMine);
  const opponent =
    bg.heroes.find((h) => h.isLastCombatOpponent) ?? bg.heroes.find((h) => h.isNextOpponent);
  const cards = (list: BgBoardCardVM[] | undefined) =>
    (list ?? []).map((c) => [
      c.cardId,
      c.atk,
      c.health,
      c.taunt,
      c.divineShield,
      c.poisonous,
      c.venomous,
      c.windfury,
      c.reborn,
      c.cleave,
      c.megaWindfury,
    ]);
  return JSON.stringify({
    mine: [mine?.turn, cards(mine?.cards)],
    opp: [opp?.label, opp?.turn, cards(opp?.cards)],
    duo: [
      bg.duoBoards?.myTeammate?.playerId,
      bg.duoBoards?.myTeammate?.heroCardId,
      bg.duoBoards?.myTeammate?.board.turn,
      cards(bg.duoBoards?.myTeammate?.board.cards),
      bg.duoBoards?.oppTeammate?.playerId,
      bg.duoBoards?.oppTeammate?.heroCardId,
      bg.duoBoards?.oppTeammate?.board.turn,
      cards(bg.duoBoards?.oppTeammate?.board.cards),
    ],
    heroes: [
      me?.heroCardId,
      me?.health,
      me?.armor,
      me?.techLevel,
      opponent?.heroCardId,
      opponent?.health,
      opponent?.armor,
      opponent?.techLevel,
    ],
    unsupported: bg.simUnsupportedReason,
    simContext: bg.simContext,
  });
}

/** 与 overlayCounters.bgHeroMine 同口径 */
function bgHeroMine(bg: BgVM): BgHeroVM | undefined {
  return bg.heroes.find((h) => h.isMine);
}

/** 与 overlayCounters.bgHeroOpp 同口径 */
function bgHeroOpp(bg: BgVM): BgHeroVM | undefined {
  return bg.heroes.find((h) => h.isLastCombatOpponent) ?? bg.heroes.find((h) => h.isNextOpponent);
}

/** overlay VM 剩余生命+护甲（与 overlayCounters.bgHeroEffectiveHealth 同口径；不是 tracker 的 tag 公式） */
function bgHeroEffectiveHealth(h: BgHeroVM | undefined): number | undefined {
  if (!h || h.health <= 0) return undefined;
  return h.health + h.armor;
}

/** 与 overlayCounters.bgTierFromHeroes 同口径 */
function bgTierFromHeroes(bg: BgVM, mine: boolean): number {
  if (bg.simTiers) return mine ? bg.simTiers.mine : bg.simTiers.opp;
  const hero = mine ? bgHeroMine(bg) : bgHeroOpp(bg);
  return hero?.techLevel && hero.techLevel > 0 ? hero.techLevel : 1;
}

/** overlay 侧盘面 JSON（主进程 simulate-bg-battle 仍会再 sanitize） */
function parseOverlayBoardJson(
  text: string,
): { mine: BgBoardCardVM[]; opp: BgBoardCardVM[] } | null {
  const t = text.trim();
  if (!t || t[0] !== '{') return null;
  let src: unknown;
  try {
    src = JSON.parse(t) as unknown;
  } catch {
    return null;
  }
  if (!src || typeof src !== 'object' || Array.isArray(src)) return null;
  const obj = src as Record<string, unknown>;
  const mapBoard = (raw: unknown): BgBoardCardVM[] => {
    if (!Array.isArray(raw)) return [];
    const out: BgBoardCardVM[] = [];
    for (const item of raw) {
      if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
      const row = item as Record<string, unknown>;
      if (typeof row.cardId !== 'string' || !row.cardId) continue;
      const atk = Number(row.atk);
      const health = Number(row.health);
      out.push({
        cardId: row.cardId.slice(0, 80),
        name: typeof row.name === 'string' && row.name ? row.name.slice(0, 200) : row.cardId,
        cost: Number.isFinite(Number(row.cost)) ? Number(row.cost) : 0,
        atk: Number.isFinite(atk) ? atk : 0,
        health: Number.isFinite(health) ? health : 0,
        taunt: row.taunt === true,
        divineShield: row.divineShield === true,
        poisonous: row.poisonous === true,
        venomous: row.venomous === true,
        windfury: row.windfury === true,
        reborn: row.reborn === true,
        techLevel: Number.isFinite(Number(row.techLevel)) ? Number(row.techLevel) : undefined,
        cleave: row.cleave === true,
        megaWindfury: row.megaWindfury === true,
      });
      if (out.length >= 7) break;
    }
    return out;
  };
  const mine = mapBoard(obj.mine);
  const opp = mapBoard(obj.opp);
  if (!mine.length && !opp.length) return null;
  return { mine, opp };
}

/** 与 bgSimSanitize.boardToSimPayload 同口径（主进程仍会再 sanitize） */
function toSimPayload(cards: BgBoardCardVM[]) {
  return cards.map((c) => ({
    cardId: c.cardId,
    atk: c.atk ?? 0,
    health: c.health ?? 0,
    cost: c.cost,
    taunt: c.taunt,
    divineShield: c.divineShield,
    poisonous: c.poisonous,
    venomous: c.venomous,
    windfury: c.windfury,
    reborn: c.reborn,
    // 与自动模拟同一契约：真实酒馆等级与顺劈/超级风怒不丢失（重摆精度对齐）
    techLevel: c.techLevel,
    cleave: c.cleave,
    megaWindfury: c.megaWindfury,
  }));
}

/** 与 overlayCounters.bgResimAllowed 同口径 */
async function rerunBgResim(bg: BgVM, oppCards: BgBoardCardVM[]): Promise<void> {
  if (
    bg.simUnsupportedReason ||
    bg.duoBoards ||
    !bgResimMine?.length ||
    !(bgResimOpp ?? oppCards).length ||
    !api.simulateBgBattle
  ) {
    return;
  }
  const requestSeq = ++bgResimRequestSeq;
  const signature = bgResimSignature;
  bgResimOdds = null;
  bgResimStatus = 'loading';
  render();
  try {
    const mine = bgHeroMine(bg);
    const opponent = bgHeroOpp(bg);
    const r = await api.simulateBgBattle({
      mine: toSimPayload(bgResimMine),
      opp: toSimPayload(bgResimOpp ?? oppCards),
      myTier: bgTierFromHeroes(bg, true),
      oppTier: bgTierFromHeroes(bg, false),
      // 英雄上下文：pro 引擎可用英雄技能/特性提高重摆精度
      myHero: mine?.heroCardId,
      oppHero: opponent?.heroCardId,
      myHealth: bgHeroEffectiveHealth(mine),
      oppHealth: bgHeroEffectiveHealth(opponent),
      currentTurn: bg.simContext?.currentTurn,
      numberOfPlayersAlive: bg.simContext?.numberOfPlayersAlive,
    });
    if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
    bgResimOdds = r;
    bgResimStatus = r ? 'idle' : 'error';
    render();
  } catch {
    if (requestSeq !== bgResimRequestSeq || signature !== bgResimSignature) return;
    bgResimOdds = null;
    bgResimStatus = 'error';
    render();
  }
}

/** 可折叠「上次战斗」：我方 myCombatBoard + 对手最新 boards + 胜率估算 / 重摆 */
function renderBgLastCombatSection(body: HTMLElement): void {
  if (!state?.bg) return;
  const bg = state.bg;
  const mine = bg.myCombatBoard;
  const opp = pickOppCombatBoard(bg);
  if (!mine && !opp) return; // bgLastCombatShouldShow
  const signature = bgCombatSignature(bg, mine, opp);
  if (signature !== bgResimSignature) {
    bgResimSignature = signature;
    bgResimRequestSeq++;
    bgResimMode = false;
    bgResimMine = null;
    bgResimOpp = null;
    bgResimOdds = null;
    bgResimStatus = 'idle';
    bgBoardIoOpen = false;
    bgBoardIoText = '';
    bgBoardIoMsg = '';
  }

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';

  const head = document.createElement('div');
  head.className = 'sep bg-combat-head';
  head.style.cursor = 'pointer';
  const odds = bgResimMode ? bgResimOdds : bg.simResult;
  let headText = `${bgCombatCollapsed ? '▸' : '▾'} ${t('bg.lastCombat')}`;
  if (odds && state.settings.showBgSim !== false) {
    // bgSimUiEnabled
    const simKey = odds.engine === 'pro' ? 'bg.simPro' : 'bg.simEstimate';
    headText += ' · ' + fmt(simKey, { w: odds.win, t: odds.tie, l: odds.loss });
    if (odds.unknown) headText += ` · ${fmt('bg.simUnknown', { n: odds.unknown })}`;
    if (odds.trinketsUnknown) headText += ` · ${t('bg.simTrinketsUnknown')}`;
  } else if (bg.simUnsupportedReason && state.settings.showBgSim !== false) {
    headText += ` · ${t(`bg.simUnsupported.${bg.simUnsupportedReason}`)}`;
  }
  if (bgResimMode && bgResimStatus === 'loading') headText += ` · ${t('bg.resimLoading')}`;
  else if (bgResimMode && bgResimStatus === 'error') headText += ` · ${t('bg.resimError')}`;
  head.textContent = headText;
  head.title = bg.simUnsupportedReason
    ? t(
        bg.simUnsupportedReason === 'duo' ||
          bg.simUnsupportedReason === 'trinket' ||
          bg.simUnsupportedReason === 'dark-gift' ||
          bg.simUnsupportedReason === 'anomaly'
          ? `bg.simUnsupported.${bg.simUnsupportedReason}`
          : 'bg.simUnsupported.unknown',
      )
    : odds?.trinketsUnknown
      ? t('bg.simTrinketsUnknown')
      : t(odds?.engine === 'pro' ? 'bg.simNotePro' : 'bg.simNoteBasic');
  makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgCombatCollapsed = !bgCombatCollapsed;
    render();
  });
  wrap.append(head);

  if (!bgCombatCollapsed && odds && state.settings.showBgSim !== false) {
    const parts: string[] = [];
    if (odds.unknown) parts.push(fmt('bg.simUnknown', { n: odds.unknown }));
    if (odds.avgDamageDealt != null) {
      const key =
        odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageDealtPctl' : 'bg.simDamageDealt';
      parts.push(
        fmt(key, {
          avg: odds.avgDamageDealt,
          min: odds.minDamageDealt ?? odds.avgDamageDealt,
          max: odds.maxDamageDealt ?? odds.avgDamageDealt,
        }),
      );
    }
    if (odds.lethalFor != null) parts.push(fmt('bg.simLethalFor', { n: odds.lethalFor }));
    if (odds.avgDamageTaken != null) {
      const key =
        odds.damageRangeKind === 'p10-p90' ? 'bg.simDamageTakenPctl' : 'bg.simDamageTaken';
      parts.push(
        fmt(key, {
          avg: odds.avgDamageTaken,
          min: odds.minDamageTaken ?? odds.avgDamageTaken,
          max: odds.maxDamageTaken ?? odds.avgDamageTaken,
        }),
      );
    }
    if (odds.lethalAgainst != null) {
      parts.push(fmt('bg.simLethalAgainst', { n: odds.lethalAgainst }));
    }
    if (parts.length) {
      const detail = document.createElement('div');
      detail.className = 'bg-sim-detail';
      detail.textContent = parts.join(' · ');
      wrap.append(detail);
    }
  }

  // 重摆按钮（有我方阵容且开启模拟时）
  if (
    !bgCombatCollapsed &&
    mine?.cards.length &&
    opp?.cards.length &&
    !bg.simUnsupportedReason &&
    !bg.duoBoards &&
    state.settings.showBgSim !== false
  ) {
    // bgResimButtonVisible
    const tools = document.createElement('div');
    tools.className = 'bg-combat-tools';
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'bg-resim-btn';
    btn.textContent = bgResimMode ? t('bg.resimDone') : t('bg.resim');
    btn.title = t('bg.simNoteBasic');
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (bgResimMode) {
        bgResimRequestSeq++;
        bgResimMode = false;
        bgResimMine = null;
        bgResimOdds = null;
        bgResimStatus = 'idle';
        render();
      } else {
        bgResimMode = true;
        bgCombatCollapsed = false;
        bgResimMine = mine.cards.map((c) => ({ ...c }));
        bgResimOdds = null;
        bgResimStatus = 'idle';
        render();
      }
    });
    tools.append(btn);
    const best = document.createElement('button');
    best.type = 'button';
    best.className = 'bg-resim-btn';
    best.textContent = t('bg.bestPos');
    best.addEventListener('click', async (e) => {
      e.stopPropagation();
      if (!api.simulateBgBattle || !mine?.cards.length || !opp?.cards.length) return;
      bgResimMode = true;
      bgResimMine = mine.cards.map((c) => ({ ...c }));
      bgResimStatus = 'loading';
      render();
      try {
        const r = await api.simulateBgBattle({
          mine: toSimPayload(bgResimMine),
          opp: toSimPayload(bgResimOpp ?? opp.cards),
          myTier: bgTierFromHeroes(bg, true),
          oppTier: bgTierFromHeroes(bg, false),
          myHero: bgHeroMine(bg)?.heroCardId,
          oppHero: bgHeroOpp(bg)?.heroCardId,
          myHealth: bgHeroEffectiveHealth(bgHeroMine(bg)),
          oppHealth: bgHeroEffectiveHealth(bgHeroOpp(bg)),
          currentTurn: bg.simContext?.currentTurn,
          numberOfPlayersAlive: bg.simContext?.numberOfPlayersAlive,
          searchBest: true,
        });
        bgResimOdds = r;
        bgResimStatus = r ? 'idle' : 'error';
        if (r?.bestMine?.length) {
          const unused = bgResimMine.slice();
          bgResimMine = r.bestMine.map((m) => {
            const idx = unused.findIndex((c) => c.cardId === m.cardId);
            const prev = idx >= 0 ? unused.splice(idx, 1)[0] : undefined;
            return prev
              ? { ...prev, atk: m.atk, health: m.health }
              : {
                  cardId: m.cardId,
                  name: m.cardId,
                  cost: 0,
                  atk: m.atk,
                  health: m.health,
                };
          });
        }
      } catch {
        bgResimStatus = 'error';
      }
      render();
    });
    tools.append(best);
    const exp = document.createElement('button');
    exp.type = 'button';
    exp.className = 'bg-resim-btn';
    exp.textContent = t('bg.exportBoard');
    exp.addEventListener('click', (e) => {
      e.stopPropagation();
      const named = {
        v: 1,
        mine: (bgResimMine ?? mine.cards).map((c) => ({ ...toSimPayload([c])[0], name: c.name })),
        opp: (bgResimOpp ?? opp.cards).map((c) => ({ ...toSimPayload([c])[0], name: c.name })),
        myHero: bgHeroMine(bg)?.heroCardId,
        oppHero: bgHeroOpp(bg)?.heroCardId,
        myTier: bgTierFromHeroes(bg, true),
        oppTier: bgTierFromHeroes(bg, false),
      };
      bgBoardIoText = JSON.stringify(named);
      bgBoardIoOpen = true;
      bgBoardIoMsg = t('bg.exportOk');
      void navigator.clipboard.writeText(bgBoardIoText).catch(() => {
        /* 剪贴板失败仍保留文本框 */
      });
      render();
    });
    tools.append(exp);
    const imp = document.createElement('button');
    imp.type = 'button';
    imp.className = 'bg-resim-btn';
    imp.textContent = t('bg.importBoard');
    imp.addEventListener('click', (e) => {
      e.stopPropagation();
      bgBoardIoOpen = !bgBoardIoOpen;
      bgBoardIoMsg = '';
      render();
    });
    tools.append(imp);
    wrap.append(tools);
    if (bgBoardIoOpen) {
      const io = document.createElement('div');
      io.className = 'bg-board-io';
      const ta = document.createElement('textarea');
      ta.value = bgBoardIoText;
      ta.addEventListener('click', (e) => e.stopPropagation());
      ta.addEventListener('input', () => {
        bgBoardIoText = ta.value;
      });
      const apply = document.createElement('button');
      apply.type = 'button';
      apply.className = 'bg-resim-btn';
      apply.textContent = t('bg.importApply');
      apply.addEventListener('click', (e) => {
        e.stopPropagation();
        const parsed = parseOverlayBoardJson(bgBoardIoText || ta.value);
        if (!parsed) {
          bgBoardIoMsg = t('bg.importFail');
          render();
          return;
        }
        bgResimMode = true;
        bgCombatCollapsed = false;
        bgResimMine = parsed.mine;
        bgResimOpp = parsed.opp;
        bgBoardIoMsg = '';
        void rerunBgResim(bg, parsed.opp);
        render();
      });
      io.append(ta, apply);
      if (bgBoardIoMsg) {
        const msg = document.createElement('div');
        msg.className = 'bg-sim-detail';
        msg.textContent = bgBoardIoMsg;
        io.append(msg);
      }
      wrap.append(io);
    }
  }

  if (!bgCombatCollapsed) {
    const cols = document.createElement('div');
    cols.className = 'bg-combat-cols';

    const mkCol = (
      title: string,
      snap: { turn: number; cards: BgBoardCardVM[] } | null | undefined,
      opts?: { reorder?: boolean },
    ) => {
      const col = document.createElement('div');
      col.className = 'bg-combat-col';
      const th = document.createElement('div');
      th.className = 'sep bg-combat-col-title';
      th.textContent =
        snap && snap.turn > 0
          ? `${title} · ${fmt('bg.turnLabel', { n: bgRound(snap.turn) })}`
          : title;
      col.append(th);
      const cards = opts?.reorder && bgResimMine ? bgResimMine : snap?.cards;
      if (cards && cards.length) {
        cards.forEach((c, idx) => {
          const row = mkRow({
            cost: c.cost,
            name: c.name,
            right: c.atk != null && c.health != null ? `${c.atk}/${c.health}` : '', // bgCombatAtkHp
            cardId: c.cardId,
          });
          if (opts?.reorder && bgResimMine) {
            const moves = document.createElement('span');
            moves.className = 'bg-resim-moves';
            const up = document.createElement('button');
            up.type = 'button';
            up.textContent = '▲';
            up.title = t('bg.resimUp');
            up.disabled = idx === 0;
            up.addEventListener('click', (e) => {
              e.stopPropagation();
              if (idx <= 0 || !bgResimMine) return;
              const tmp = bgResimMine[idx - 1];
              bgResimMine[idx - 1] = bgResimMine[idx];
              bgResimMine[idx] = tmp;
              void rerunBgResim(bg, opp?.cards ?? []);
              render();
            });
            const down = document.createElement('button');
            down.type = 'button';
            down.textContent = '▼';
            down.title = t('bg.resimDown');
            down.disabled = idx >= bgResimMine.length - 1;
            down.addEventListener('click', (e) => {
              e.stopPropagation();
              if (!bgResimMine || idx >= bgResimMine.length - 1) return;
              const tmp = bgResimMine[idx + 1];
              bgResimMine[idx + 1] = bgResimMine[idx];
              bgResimMine[idx] = tmp;
              void rerunBgResim(bg, opp?.cards ?? []);
              render();
            });
            moves.append(up, down);
            row.append(moves);
          }
          col.append(row);
        });
      } else {
        const empty = document.createElement('div');
        empty.className = 'bg-board-names';
        empty.textContent = '—';
        col.append(empty);
      }
      return col;
    };

    cols.append(
      mkCol(t('bg.myBoard'), mine, { reorder: bgResimMode }),
      ...(bg.duoBoards?.myTeammate
        ? [
            mkCol(
              `${t('bg.myTeammateBoard')} · ${bg.duoBoards.myTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.myTeammate.board,
            ),
          ]
        : []),
      mkCol(
        opp ? `${t('bg.oppBoard')} · ${opp.label}` : t('bg.oppBoard'),
        bgResimOpp ? { turn: opp?.turn ?? 0, cards: bgResimOpp } : opp,
      ),
      ...(bg.duoBoards?.oppTeammate
        ? [
            mkCol(
              `${t('bg.oppTeammateBoard')} · ${bg.duoBoards.oppTeammate.heroName ?? t('misc.unknown')}`,
              bg.duoBoards.oppTeammate.board,
            ),
          ]
        : []),
    );
    wrap.append(cols);
  }

  body.append(wrap);
}

/** 战棋随从池：种族 chips + 按酒馆等级手风琴（默认收起，展开的 tier 才建行 DOM） */
function renderBgPoolSection(host: HTMLElement, pool: BgPoolVM): void {
  // tile 懒加载走共享 bgPoolTiles（P2-15c）：重建前断开旧观察目标
  bgPoolTiles.reset();
  host.innerHTML = '';

  const raceSet = new Set<string>();
  for (const t of pool.tiers) {
    for (const m of t.minions) for (const r of m.races) raceSet.add(r);
  }
  const races = [...raceSet].sort((a, b) => a.localeCompare(b));
  const selected = bgPoolRaceFilter && bgPoolRaceFilter !== 'ALL' ? bgPoolRaceFilter : null; // bgPoolSelectedRace

  const wrap = document.createElement('div');
  wrap.className = 'bg-pool-block';

  const head = document.createElement('div');
  head.className = 'sep bg-pool-head';
  head.style.cursor = 'pointer';
  head.textContent = `${bgPoolCollapsed ? '▸' : '▾'} ${t('overlay.bgPool')}`;
  makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgPoolCollapsed = !bgPoolCollapsed;
    render();
  });
  wrap.append(head);

  if (!bgPoolCollapsed) {
    const chips = document.createElement('div');
    chips.className = 'bg-pool-chips';
    const allChip = document.createElement('button');
    allChip.type = 'button';
    allChip.className = 'bg-pool-chip' + (selected == null ? ' active' : '');
    allChip.textContent = t('race.ALL');
    allChip.addEventListener('click', (e) => {
      e.stopPropagation();
      bgPoolRaceFilter = 'ALL';
      render();
    });
    chips.append(allChip);
    for (const race of races) {
      const chip = document.createElement('button');
      chip.type = 'button';
      chip.className = 'bg-pool-chip' + (selected === race ? ' active' : '');
      chip.textContent = tEnum('race', race) || race;
      chip.addEventListener('click', (e) => {
        e.stopPropagation();
        bgPoolRaceFilter = race;
        render();
      });
      chips.append(chip);
    }
    wrap.append(chips);

    activeTileLoader = bgPoolTiles;
    for (const group of pool.tiers) {
      const minions =
        selected == null ? group.minions : group.minions.filter((m) => m.races.includes(selected));
      if (minions.length === 0) continue;

      // tier 手风琴：只有展开的等级才生成随从行，避免整池全量 DOM
      const opened = bgPoolOpenTiers.has(group.tier);
      const tierHead = document.createElement('div');
      tierHead.className = 'sep bg-pool-tier';
      tierHead.style.cursor = 'pointer';
      tierHead.textContent = `${opened ? '▾' : '▸'} ${fmt('bg.tier', { n: group.tier })} ×${minions.length}`;
      makeKeyboardClickable(tierHead);
      tierHead.addEventListener('click', (e) => {
        e.stopPropagation();
        if (bgPoolOpenTiers.has(group.tier)) bgPoolOpenTiers.delete(group.tier);
        else bgPoolOpenTiers.add(group.tier);
        render();
      });
      wrap.append(tierHead);
      if (!opened) continue;

      for (const m of minions) {
        // gem 显示酒馆等级（战棋随从 cost 多为 0）；tile 背景经 activeTileLoader 懒加载
        wrap.append(
          mkRow({
            cost: group.tier,
            name: m.name,
            right:
              m.remaining != null
                ? fmt('overlay.bgPoolLeft', { n: m.remaining, seen: m.seen ?? 0 })
                : '',
            cardId: m.cardId,
          }),
        );
      }
    }
  }
  activeTileLoader = null;

  host.append(wrap);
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

function applyDeckSynergy(
  cardId: string,
  det: {
    related: { cardId: string }[];
    parents: { cardId: string }[];
    dynamic?: { cards?: { cardId: string }[] } | null;
  },
  possibleIds: string,
  opts?: { includeSelf?: boolean },
): void {
  const keyOf = (id: string) => id.replace(/^(CORE_|VAN_)/i, '');
  const hoverKey = keyOf(cardId);
  const ids = new Set<string>([hoverKey]);
  for (const c of det.related) ids.add(keyOf(c.cardId));
  for (const c of det.parents) ids.add(keyOf(c.cardId));
  for (const c of det.dynamic?.cards ?? []) ids.add(keyOf(c.cardId));
  for (const id of possibleIds.split(',')) {
    if (id) ids.add(keyOf(id));
  }
  document.querySelectorAll<HTMLElement>('[data-card-id]').forEach((el) => {
    const id = el.dataset.cardId;
    if (!id) {
      el.classList.remove('synergy');
      return;
    }
    const poolKeys = (el.dataset.possibleIds ?? '').split(',').filter(Boolean).map(keyOf);
    const selfOk = opts?.includeSelf || keyOf(id) !== hoverKey;
    const linked = (ids.has(keyOf(id)) && selfOk) || poolKeys.includes(hoverKey);
    el.classList.toggle('synergy', linked);
  });
}

let lastMemHover = '';
let lastMemHoverDet: {
  related: { cardId: string }[];
  parents: { cardId: string }[];
  dynamic?: { cards?: { cardId: string }[] } | null;
} | null = null;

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
    lastMemHoverDet = null;
  },
  // 卡图异步加载：onload 后重新按视口裁剪+定位（否则加载前测得偏矮而溢出）
  asyncArt: true,
  // 未知生成牌（✦ chip）：用创建者 related 作「可能的牌」池
  possiblePool: true,
  buildMetaLine: buildPopMetaLine,
  // 详情返回时锚点已脱离 DOM：收起，避免大图按旧矩形跳位
  hideWhenDetailAnchorLost: true,
});

function hideCardPop(): void {
  cardPopCtl.hide();
}

async function applyMemHover(): Promise<void> {
  if (!state || cardPopCtl.activeCardId()) return;
  const id = state.hs.memReader?.hoverCardId;
  if (!id) {
    if (lastMemHover) {
      lastMemHover = '';
      lastMemHoverDet = null;
      document.querySelectorAll('.synergy').forEach((el) => el.classList.remove('synergy'));
    }
    return;
  }
  // DOM 重建后 .synergy 会丢：同一张卡用缓存重涂，避免每帧 IPC
  if (id === lastMemHover && lastMemHoverDet) {
    applyDeckSynergy(id, lastMemHoverDet, '', { includeSelf: true });
    return;
  }
  if (id !== lastMemHover) {
    document.querySelectorAll('.synergy').forEach((el) => el.classList.remove('synergy'));
    lastMemHoverDet = null;
    lastMemHover = id;
  }
  try {
    const det = await api.getCardDetails(id, 0);
    if (lastMemHover !== id || cardPopCtl.activeCardId()) return;
    lastMemHoverDet = det;
    applyDeckSynergy(id, det, '', { includeSelf: true });
  } catch {
    if (lastMemHover === id) lastMemHoverDet = null;
  }
}

/**
 * 把弹窗内容压进视口高度：弹窗大体鼠标穿透无法滚动，故超高时
 * 先把相关卡网格切成双列，再从尾部逐行裁掉并累加到「还有 N 张」提示。
 * 生成池浏览器已分页，禁止再裁行，以免搜索/分页失效。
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
  const genHost = cardPop.querySelector('.pop-gen-search');
  const isGenGrid = (grid: HTMLElement): boolean =>
    !!genHost && !!grid.closest('.pop-related-wrap')?.contains(genHost);
  // 2) 仍超高：按行高估算需删行数后批量删（不在 while 里反复读 offsetHeight 强制同步布局）
  const grids = [...cardPop.querySelectorAll('.pop-rel-grid')].filter(
    (g) => !isGenGrid(g as HTMLElement),
  ) as HTMLElement[];
  let trimmed = 0;
  for (let gi = grids.length - 1; gi >= 0 && h > limit; gi--) {
    const grid = grids[gi];
    const items = grid.children.length;
    if (items === 0) continue;
    const cols = grid.classList.contains('two-col') ? 2 : 1;
    const firstRow = grid.firstElementChild as HTMLElement | null;
    const rowH = (firstRow?.offsetHeight || 26) + 3; // 3 = 网格 gap
    // 与 overlayCounters.fitPopKeepItems 同口径
    const rows = Math.ceil(items / cols);
    const needRows = Math.min(rows, Math.ceil((h - limit) / rowH));
    const keepItems = Math.max(0, Math.min(items, (rows - needRows) * cols));
    for (let i = items; i > keepItems; i--) {
      const last = grid.lastElementChild;
      if (!last) break;
      grid.removeChild(last);
      trimmed++;
    }
    h -= needRows * rowH;
  }
  // 3) 估算误差校正：通常 0–1 轮，最多再删几行兜底
  let guard = 8;
  while (guard-- > 0 && cardPop.offsetHeight > limit) {
    const grid = grids.filter((g) => g.children.length > 0).pop();
    if (!grid) break;
    const cols = grid.classList.contains('two-col') ? 2 : 1;
    for (let i = 0; i < cols; i++) {
      const last = grid.lastElementChild;
      if (!last) break;
      grid.removeChild(last);
      trimmed++;
    }
  }
  if (trimmed > 0) {
    const wrap = cardPop.querySelector('.pop-related-wrap') ?? cardPop;
    let more = wrap.querySelector('.pop-rel-more.fit-more') as HTMLElement | null;
    if (!more) {
      more = document.createElement('div');
      more.className = 'pop-rel-more fit-more';
      wrap.append(more);
    }
    more.textContent = fmt('pop.more', { n: trimmed });
  }
  // 生成池仍超高：压缩卡图，不裁池
  const art = cardPop.querySelector('.pop-art img') as HTMLElement | null;
  if (art) {
    let mh = 52;
    while (cardPop.offsetHeight > limit && mh > 16) {
      mh -= 6;
      art.style.maxHeight = `${mh}vh`;
    }
  }
}

function positionPop(anchor: HTMLElement): void {
  fitPopToViewport();
  const ar = anchor.getBoundingClientRect();
  const popW = cardPop.offsetWidth || 270;
  const popH = cardPop.offsetHeight || 360;
  // 与 overlayCounters.cardPopPosition(prefer: 'left') 同口径
  let x = ar.left - popW - 10;
  if (x < 8) x = ar.right + 10;
  if (x + popW > innerWidth - 8) x = Math.max(8, innerWidth - popW - 8);
  let y = ar.top;
  if (y + popH > innerHeight - 8) y = Math.max(8, innerHeight - popH - 8);
  if (y < 8) y = 8;
  cardPop.style.left = `${x}px`;
  cardPop.style.top = `${y}px`;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
function unknownRow(count: number): HTMLElement {
  return buildUnknownRow('row', count);
}

/* ---------- 拖拽 / 拉伸 / 鼠标穿透 ---------- */
function setIgnore(ignore: boolean): void {
  // 独立窗口不走鼠标穿透
  if (soloPanel) return;
  const finalIgnore = state?.settings.clickThroughLocked ? true : ignore;
  if (finalIgnore === lastIgnoreSent) return;
  lastIgnoreSent = finalIgnore;
  void api.overlaySetIgnore(finalIgnore);
}

/** 以指针捕获开始拖拽：指针移出窗口仍持续收到 move/up，不会卡在拖拽态 */
function startDrag(
  panel: HTMLElement,
  key: DragPosKey,
  captureEl: HTMLElement,
  e: PointerEvent,
): void {
  try {
    captureEl.setPointerCapture(e.pointerId);
  } catch {
    // 指针已失效等场景：退化为无捕获拖拽，仍有 buttons 自愈兜底
  }
  drag = {
    el: panel,
    key,
    dx: e.clientX - panel.offsetLeft,
    dy: e.clientY - panel.offsetTop,
    pointerId: e.pointerId,
    captureEl,
  };
}

function bindDrag(panel: HTMLElement, key: DragPosKey, handle?: HTMLElement): void {
  // 独立窗口用标题栏拖动窗口本身（-webkit-app-region），禁用面板绝对拖拽
  if (soloPanel) return;
  // 默认用标题栏作把手；显式传入 handle（如手牌标记条的专属手柄）时只有手柄可拖
  const header = handle ?? (panel.querySelector('.panel-header') as HTMLElement) ?? panel;
  header.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    startDrag(panel, key, header, e);
  });
}

function bindResize(panel: HTMLElement, key: 'overlaySizeDeck' | 'overlaySizeOpp'): void {
  const grip = document.createElement('div');
  grip.className = 'resize-grip';
  grip.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    try {
      grip.setPointerCapture(e.pointerId);
    } catch {
      // 同 startDrag：捕获失败仍可拖，靠自愈兜底
    }
    resize = {
      el: panel,
      key,
      startX: e.clientX,
      startY: e.clientY,
      startW: panel.offsetWidth,
      startH: panel.offsetHeight,
      hTouched: false,
      fixedH: panel.style.height !== '',
      pointerId: e.pointerId,
      captureEl: grip,
    };
  });
  panel.append(grip);
}

function releaseCapture(pointerId?: number, captureEl?: HTMLElement): void {
  if (pointerId == null || !captureEl) return;
  try {
    captureEl.releasePointerCapture(pointerId);
  } catch {
    // 指针已由浏览器自动释放
  }
}

/** 提交拖拽（保存位置）。pointerup / blur / 丢失 up 的自愈路径统一走这里，幂等 */
function commitDrag(): void {
  if (!drag) return;
  const { el, key, pointerId, captureEl } = drag;
  drag = null;
  releaseCapture(pointerId, captureEl);
  // 主播遮罩按屏幕比例（0–1）记忆，分辨率无关；其余面板沿用像素坐标
  const pos = RATIO_POS_KEYS.has(key)
    ? {
        x: Math.max(0, Math.min(1, el.offsetLeft / Math.max(1, innerWidth))),
        y: Math.max(0, Math.min(1, el.offsetTop / Math.max(1, innerHeight))),
      }
    : { x: el.offsetLeft, y: el.offsetTop };
  void api.setSetting({ [key]: pos } as Partial<AppSettings>);
}

/** 提交拉伸（保存尺寸），与 commitDrag 同为统一出口 */
function commitResize(): void {
  if (!resize) return;
  const { el, key, hTouched, pointerId, captureEl } = resize;
  resize = null;
  releaseCapture(pointerId, captureEl);
  const w = Math.max(220, Math.min(el.offsetWidth, 420));
  const prev =
    key === 'overlaySizeDeck' ? state?.settings.overlaySizeDeck : state?.settings.overlaySizeOpp;
  const h = hTouched ? Math.max(160, el.offsetHeight) : (prev?.h ?? -1);
  void api.setSetting({ [key]: { w, h } } as Partial<AppSettings>);
}

function commitPointerOps(): void {
  commitDrag();
  commitResize();
}

function updateIgnoreAt(x: number, y: number): void {
  const el = document.elementFromPoint(x, y);
  // 与 overlayCounters.OVERLAY_IGNORE_CLOSEST_SEL 同口径
  setIgnore(
    !el?.closest('.panel, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip'),
  );
}

document.addEventListener('pointermove', (e) => {
  if (drag || resize) {
    // 左键已松开却仍处于拖拽态（如出窗时丢了 up 事件）：就地提交，面板不再黏住指针
    if ((e.buttons & 1) === 0) {
      commitPointerOps();
      return;
    }
  }
  if (drag) {
    // 与 overlayCounters.overlayDragPos 同口径（边距 60）
    const x = Math.max(0, Math.min(e.clientX - drag.dx, innerWidth - 60));
    const y = Math.max(0, Math.min(e.clientY - drag.dy, innerHeight - 60));
    drag.el.style.left = `${x}px`;
    drag.el.style.top = `${y}px`;
    return;
  }
  if (resize) {
    const scale = state?.settings.overlayScale ?? 1;
    const dw = (e.clientX - resize.startX) / scale;
    const dh = (e.clientY - resize.startY) / scale;
    // 与 overlayCounters.overlayResizeWidth 同口径（220–420）
    const w = Math.max(220, Math.min(resize.startW + dw, 420));
    resize.el.style.width = `${w}px`;
    if (Math.abs(dh) >= 3) resize.hTouched = true;
    if (resize.hTouched) {
      const maxH = (innerHeight - resize.el.offsetTop) / scale;
      const h = Math.max(160, Math.min(resize.startH + dh, maxH));
      resize.el.style.height = `${h}px`;
      resize.el.style.maxHeight = 'none';
    }
    // 固定高度下拖拽时实时缩放内容，跟手
    if (resize.hTouched || resize.fixedH) fitBodyZoom(resize.el, true);
    return;
  }
  updateIgnoreAt(e.clientX, e.clientY);
});

// 兜底：仅收到转发 mouse-move 的穿透场景下，穿透开关仍能切换（setIgnore 幂等去重）
document.addEventListener('mousemove', (e) => {
  if (drag || resize) return;
  updateIgnoreAt(e.clientX, e.clientY);
});

// up / cancel / 窗口失焦：统一提交，杜绝拖拽态残留
document.addEventListener('pointerup', commitPointerOps);
document.addEventListener('pointercancel', commitPointerOps);
document.addEventListener('mouseup', commitPointerOps);
window.addEventListener('blur', commitPointerOps);

document.addEventListener('mouseleave', (e) => {
  // 按住左键出窗时指针捕获仍在跟踪，不提交；松开状态下出窗才收尾并恢复穿透
  if ((e.buttons & 1) === 0) commitPointerOps();
  if (!drag && !resize) setIgnore(true);
});

async function main(): Promise<void> {
  // 单面板独立窗口：隐藏另一侧，标题栏可拖动窗口
  if (soloPanel === 'deck' || soloPanel === 'opp') {
    document.body.classList.add('solo-panel');
    if (soloPanel === 'deck') oppPanel.classList.add('hidden');
    else deckPanel.classList.add('hidden');
  }
  state = await api.getState();
  lastOverlayMyTurn = !!(state.game.inGame && state.game.myTurn);
  noteStreamerGameFlow(state.game.inGame, !!state.settings.streamerMode);
  bindDrag(deckPanel, 'overlayPosDeck');
  bindDrag(oppPanel, 'overlayPosOpp');
  if (bgPanel) bindDrag(bgPanel, 'overlayPosBg');
  if (arenaDraftPanel) bindDrag(arenaDraftPanel, 'overlayPosArena');
  if (streamerMask) bindDrag(streamerMask, 'overlayPosStreamerMask');
  if (streamerMaskBg) bindDrag(streamerMaskBg, 'overlayPosStreamerMaskBg');
  if (handMarksStrip) {
    // 标记条只经专属手柄拖动，chip 区域不再整条抢占；Alt+左键在条上任意处仍可拖
    const handle = document.getElementById('hand-marks-handle');
    bindDrag(handMarksStrip, 'overlayPosHandMarks', handle ?? undefined);
    if (!soloPanel) {
      handMarksStrip.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || !e.altKey || drag) return;
        e.preventDefault();
        startDrag(handMarksStrip, 'overlayPosHandMarks', handMarksStrip, e);
      });
    }
    document.getElementById('hand-marks-chips')?.addEventListener('pointerdown', (e) => {
      // chip 悬停/按下不触发拖拽；按住 Alt 时放行给标记条的整体拖拽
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
  ensureTurnElapsedTimer();
  render();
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
  });
  api.rendererReady();
}

/** WebAudio 两声提示：880Hz / 1320Hz 各 120ms，音量随设置（默认 0.5） */
let chimeCtx: AudioContext | null = null;

function playTurnChime(): void {
  try {
    // 与 overlayCounters.turnChimeVolume 同口径（缺省 0.5，夹在 0.05–1）
    const vol = Math.min(1, Math.max(0.05, state?.settings.turnSoundVolume ?? 0.5));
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

void main();
