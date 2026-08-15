export {};

/** 独立窗口单面板：?panel=deck|opp；全屏悬浮层为空 */
const soloPanel = new URLSearchParams(location.search).get('panel');

let state: AppState | null = null;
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
/** 抽牌概率区块折叠状态（默认展开，不进设置） */
let drawStatsCollapsed = false;
/** 战棋随从池区块折叠状态（默认折叠） */
let bgPoolCollapsed = true;
/** 战棋「上次战斗」区块折叠状态（默认折叠） */
let bgCombatCollapsed = true;
/** 战棋「重摆」模式：本地调整我方顺序并重跑模拟 */
let bgResimMode = false;
let bgResimMine: BgBoardCardVM[] | null = null;
let bgResimOdds: BgSimResultVM | null = null;
let bgResimStatus: 'idle' | 'loading' | 'error' = 'idle';
let bgResimSignature = '';
let bgResimRequestSeq = 0;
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

let hoverTimer: ReturnType<typeof setTimeout> | null = null;
let hoverCardId: string | null = null;
let hoverAnchor: HTMLElement | null = null;
let turnElapsedTimer: ReturnType<typeof setInterval> | null = null;

/** 按本地原型名查找云端胜率与样本（精确 / 忽略大小写 / slug 化） */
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

/** IPC 突发时合并到下一帧再渲染；始终读最新 state */
let renderRaf = 0;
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
/** 默认档显示时长：对局开始起约 20 秒，覆盖 VS 加载画面时段 */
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

/** 跟踪 inGame 与 streamerMode 的上升/下降沿，驱动「对局开始约 20 秒」窗口 */
function noteStreamerGameFlow(inGame: boolean, streamerModeOn: boolean): void {
  if (inGame) {
    if (!streamerMaskGameStart) {
      streamerMaskGameStart = Date.now();
    } else if (streamerModeOn && lastStreamerModeOn === false) {
      // 对局中途把 streamerMode 由关切开：重置窗口起点（视为新窗口开始），
      // 即使已过 20 秒，非常驻档也立即可见可拖，而非本局直接不显示
      streamerMaskGameStart = Date.now();
    }
  } else {
    streamerMaskGameStart = 0;
    // 对局结束：窗口期定时器随之作废，不在局外再触发多余重绘
    if (streamerMaskTimer) {
      clearTimeout(streamerMaskTimer);
      streamerMaskTimer = null;
    }
  }
  lastStreamerModeOn = streamerModeOn;
}

function t(key: string): string {
  return state?.i18n[key] ?? key;
}

function fmt(key: string, vars: Record<string, string | number>): string {
  let s = t(key);
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** t() 变体：locales 尚未收录该 key 时回退到给定文案（避免界面出现原始 key 名） */
function tOr(key: string, fallback: string): string {
  return state?.i18n[key] ?? fallback;
}

/** fmt() 变体：key 缺失时用回退模板做占位替换 */
function fmtOr(key: string, fallback: string, vars: Record<string, string | number>): string {
  let s = state?.i18n[key] ?? fallback;
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** 本地 meta 查询（CORE_ 归一化，与主进程 MetaStatsDb.get 一致） */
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
  return bits.length ? ` · ${bits.join(' · ')}` : '';
}

/** 战棋玩家感知的酒馆轮数（与 overlayCounters.bgRound 同口径：TURN tag 双方各计一步，除 2 上取整） */
function bgRound(turn: number): number {
  return Math.ceil(turn / 2);
}

function tEnum(prefix: string, raw?: string): string {
  if (!raw) return '';
  return state?.i18n[`${prefix}.${raw}`] ?? raw;
}

/** 与 arenaStore.isArenaMatchGameType 同口径：renderer 不能 import main */
function isArenaGameType(gt?: string): boolean {
  return gt === 'GT_ARENA' || gt === 'GT_UNDERGROUND_ARENA';
}

/** 卡组名展示：竞技场/地下竞技场 Decks.log ### 行无名字时用模式名兜底（与 overlayCounters.overlayDeckDisplayName 同口径） */
function displayDeckName(name: string | undefined | null, gameType?: string, emptyFallback = ''): string {
  const trimmed = (name ?? '').trim();
  if (trimmed) return trimmed;
  if (isArenaGameType(gameType)) return tEnum('gt', gameType);
  return emptyFallback;
}

/** state.lang → 卡图 CDN 路径段（与 overlayCounters.overlayArtLocale 同口径） */
function artLocale(): string {
  return state?.lang === 'en-US' ? 'enUS' : 'zhCN';
}

/** 与 overlayCounters.qualityGlyph 同口径：1/缺省 ★，2 ◆，3 ✦ */
const QUALITY_GLYPH: Record<number, string> = { 1: '★', 2: '◆', 3: '✦' };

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

function mkRow(opts: {
  cost: number;
  name: string;
  right: string;
  pct?: string;
  pctTitle?: string;
  cardId?: string;
  rarity?: string;
  depleted?: boolean;
  premium?: number;
  /** 调度期留牌率徽章文案（如 61%）；有值才渲染 */
  mullKeepBadge?: string;
  mullKeepTitle?: string;
  /** high≥55 / mid / low≤45 */
  mullKeepTone?: 'high' | 'mid' | 'low';
}): HTMLElement {
  const row = document.createElement('div');
  row.className = 'row' + (opts.depleted ? ' depleted' : '');
  if (opts.cardId) {
    row.dataset.cardId = opts.cardId;
    row.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(opts.cardId)}.png)`;
  }
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem' + (opts.rarity ? ` r-${opts.rarity}` : '');
  gem.textContent = String(opts.cost);
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = opts.name;
  name.title = opts.name;
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = opts.right;
  row.append(shade, gem, name, cnt);
  // 品质标识（1 金色 / 2 钻石 / 3 异画）
  const p = opts.premium ?? 0;
  if (p > 0) {
    row.classList.add(`q-${p}`);
    row.dataset.premium = String(p);
    const qm = document.createElement('div');
    qm.className = `qmark qm-${p}`;
    qm.textContent = QUALITY_GLYPH[p] ?? '★';
    qm.title = t(`quality.${p}`);
    row.append(qm);
    name.title = fmtOr('overlay.premiumName', '{name}（{quality}）', {
      name: opts.name,
      quality: t(`quality.${p}`),
    });
  }
  const pct = document.createElement('div');
  pct.className = 'pct';
  pct.textContent = opts.pct ?? '';
  if (opts.pctTitle) pct.title = opts.pctTitle;
  row.append(pct);
  // 调度指导：本地 meta 留牌率小徽章
  if (opts.mullKeepBadge) {
    const badge = document.createElement('div');
    badge.className = `meta-keep-badge meta-keep-${opts.mullKeepTone ?? 'mid'}`;
    badge.textContent = opts.mullKeepBadge;
    if (opts.mullKeepTitle) badge.title = opts.mullKeepTitle;
    row.append(badge);
  }
  return row;
}

/** 我方面板：top-deck 费用段概率 + 剩余法力曲线（可折叠） */
function drawStatsSection(deck: DeckVM): HTMLElement | null {
  const N = deck.totalRemaining;
  if (!state?.game.inGame || N <= 0) return null;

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
      const pct = Math.round((sum / N) * 100);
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

function contentFp(slice: unknown): string {
  try {
    return JSON.stringify(slice);
  } catch {
    // 不可序列化时返回稳定哨兵：不再用 Date.now() 令该面板每帧 dirty 空转
    return 'fp:err';
  }
}

/** IPC 连续 'state' 合并成一帧一次 render，始终以最新 state 为准 */
function scheduleRender(): void {
  if (renderRaf) return;
  renderRaf = requestAnimationFrame(() => {
    renderRaf = 0;
    render();
  });
}

function positionPanel(panel: HTMLElement, pos: { x: number; y: number }, defX: number, defY: number): { x: number; y: number } | null {
  // 独立窗口单面板：由窗口本身定位，禁用绝对定位
  if (soloPanel) return null;
  const x = Math.max(0, Math.min(pos.x >= 0 ? pos.x : defX, innerWidth - 60));
  const y = Math.max(0, Math.min(pos.y >= 0 ? pos.y : defY, innerHeight - 60));
  panel.style.left = `${x}px`;
  panel.style.top = `${y}px`;
  return { x, y };
}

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
  return last.offsetTop + last.offsetHeight - first.offsetTop + pad;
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
    const z = clampBodyZoom(m.avail / m.natural);
    m.panel.style.setProperty('--body-zoom', z.toFixed(3));
    second.push({ panel: m.panel, body: m.body, z, avail: m.avail });
  }

  const fixes: { panel: HTMLElement; z: number }[] = [];
  for (const m of second) {
    const now = measureContentH(m.body);
    if (now > 0 && Math.abs(now - m.avail) > 2) {
      fixes.push({ panel: m.panel, z: clampBodyZoom((m.z * m.avail) / now) });
    }
  }
  for (const f of fixes) f.panel.style.setProperty('--body-zoom', f.z.toFixed(3));
}

function fitBodyZoom(panel: HTMLElement, explicitH: boolean): void {
  fitBodiesZoom([{ panel, explicitH }]);
}

function panelZoomKey(panel: HTMLElement, explicitH: boolean): string {
  const s = state?.settings;
  return `${explicitH ? 1 : 0}|${s?.overlayFontScale ?? 1}|${s?.overlayScale ?? 1}|${panel.style.width}|${panel.style.height}|${innerWidth}x${innerHeight}`;
}

function enqueueZoom(panel: HTMLElement, key: 'deck' | 'opp', dirty: boolean, explicitH: boolean, jobs: { panel: HTMLElement; explicitH: boolean }[]): void {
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

function render(): void {
  if (renderRaf) {
    cancelAnimationFrame(renderRaf);
    renderRaf = 0;
  }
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
    if (hoverCardId) hideCardPop();
    renderStreamerMasks();
    return;
  }

  let deckExplicitH = false;
  let oppExplicitH = false;

  if (soloPanel === 'deck' || soloPanel === 'opp') {
    // 单面板填满独立窗口：不做绝对定位 / 缩放
    const active = soloPanel === 'deck' ? deckPanel : oppPanel;
    const other = soloPanel === 'deck' ? oppPanel : deckPanel;
    other.classList.add('hidden');
    if (bgPanel) bgPanel.classList.add('hidden');
    if (arenaDraftPanel) arenaDraftPanel.classList.add('hidden');
    active.classList.remove('hidden');
    active.style.transform = '';
    active.style.width = '100%';
    active.style.height = '100%';
    active.style.maxHeight = 'none';
    active.style.left = '';
    active.style.top = '';
    active.style.position = 'static';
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
      positionPanel(arenaDraftPanel, s.overlayPosArena ?? { x: -1, y: -1 }, Math.max(28, (innerWidth - 280) / 2), 28);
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
  if (!hoverCardId || cardPop.classList.contains('hidden')) return;
  const row = findCardRow(hoverCardId);
  if (row) {
    hoverAnchor = row;
    positionPop(row);
  } else {
    hideCardPop();
  }
}

/** 奥秘助手区块（左键排除/恢复） */
/** 预览模式的奥秘演示数据（不在对局中且开了预览时展示，便于确认样式与位置） */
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
  const preview = !state.game.inGame && state.settings.overlayPreview && !state.secrets;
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
  head.textContent = secretsTitle;
  head.title = t('overlay.secretHint');
  wrap.append(head);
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
      window.api.toggleSecret(c.cardId).catch(() => {
        // IPC 失败不会有 state 回推：回滚本地切换，避免显示与主进程排除态背离
        row.classList.toggle('excluded');
      });
    });
    wrap.append(row);
  }
  return wrap;
}

/** 场上持续物：武器 / 任务进度 / 地标（紧凑小区块） */
function effectsSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? state?.effects?.mine : state?.effects?.opp;
  if (!list || list.length === 0) return null;
  const wrap = document.createElement('div');
  wrap.className = 'effects-block';
  const head = document.createElement('div');
  head.className = 'sep effects-head';
  head.textContent = t('overlay.effects');
  wrap.append(head);
  for (const e of list) {
    const right =
      e.kind === 'quest'
        ? fmt('overlay.questProgress', { x: e.progress ?? 0, y: e.total ?? 0 })
        : '';
    wrap.append(mkRow({ cost: e.cost, name: e.name, right, cardId: e.cardId }));
  }
  return wrap;
}

/** 场上随从入场序（亡语触发顺序近似） */
function playOrderSection(side: 'mine' | 'opp'): HTMLElement | null {
  const list = side === 'mine' ? state?.board?.mine : state?.board?.opp;
  if (!list || list.length === 0) return null;
  const wrap = document.createElement('div');
  wrap.className = 'play-order-block';
  const head = document.createElement('div');
  head.className = 'sep play-order-head';
  head.textContent = t(side === 'mine' ? 'overlay.playOrderMine' : 'overlay.playOrderOpp');
  wrap.append(head);
  for (const m of list) {
    wrap.append(
      mkRow({
        cost: m.cost,
        name: m.name,
        right: `#${m.playIndex}`,
        cardId: m.cardId,
      }),
    );
  }
  return wrap;
}

/** 调度助手：对局中 turn≤1 且有我方手牌时，列在卡组面板顶部 */
function mulliganSection(): HTMLElement | null {
  if (!state) return null;
  const mullPhase = !!(state.game.inGame && state.game.turn <= 1);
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
        mullKeepTone = k >= 55 ? 'high' : k <= 45 ? 'low' : 'mid';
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
  const total = cards.reduce((s, c) => s + c.count, 0);

  const wrap = document.createElement('div');
  wrap.className = 'grave-block';

  const head = document.createElement('div');
  head.className = 'sep grave-head';
  head.style.cursor = 'pointer';
  head.textContent = `${collapsed ? '▸' : '▾'} ${fmt('overlay.graveyard', { n: total })}`;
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
          wrap.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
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

/** 与 overlayCounters.formatMmSs 同口径：m:ss，分钟不补零 */
function formatMmSs(totalSec: number): string {
  const sec = Math.max(0, Math.floor(totalSec));
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${s.toString().padStart(2, '0')}`;
}

function updateTurnElapsed(): void {
  const el = document.getElementById('turn-elapsed');
  if (!el) return;
  const started = state?.game.turnStartedAt;
  if (!started || !state?.game.inGame) {
    el.textContent = '';
    return;
  }
  el.textContent = ` \u23F1 ${formatMmSs((Date.now() - started) / 1000)}`;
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

function counterVis(id: string, side: 'mine' | 'opp', auto: boolean): boolean {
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
  const deckLeft = side === 'mine' ? (state?.deck?.totalRemaining ?? 99) : (state?.opp.deckCount ?? 99);
  const klass = side === 'mine' ? state?.game.myClass : state?.opp.klass;
  const isDk = klass === 'DEATHKNIGHT';
  const bg = String(state?.game.gameType ?? '').startsWith('GT_BATTLEGROUNDS'); // 与 tracker.isBattlegroundsType 同口径
  // 疲劳：下次伤害 = value+1；任一方疲劳>0 或牌库≤6 时显示
  const showFatigue = c.myFatigue > 0 || c.oppFatigue > 0 || deckLeft <= 6;
  if (counterVis('fatigue', side, showFatigue && (fatigue > 0 || deckLeft <= 6))) {
    host.append(badge(`${t('counter.fatigue')} ${fatigue + 1}`));
  }
  if (counterVis('died', side, died > 0)) host.append(badge(`${t('counter.died')} ${died}`));
  const drawn = side === 'mine' ? c.myCardsDrawn : (c.oppCardsDrawn ?? 0);
  if (counterVis('drawn', side, drawn > 0)) {
    host.append(badge(`${t('counter.drawn')} ${drawn}`));
  }
  const played = side === 'mine' ? c.myCardsPlayedThisTurn : (c.oppCardsPlayedThisTurn ?? 0);
  // 与 overlayCounters.playedThisTurnVisible 同口径：结算画面不残留本回合出牌
  if (counterVis('played', side, !!state?.game.inGame && played > 0)) {
    host.append(badge(`${t('counter.played')} ${played}`));
  }
  const atk = side === 'mine' ? (c.myBoardAtk ?? 0) : (c.oppBoardAtk ?? 0);
  if (
    counterVis(
      'atk',
      side,
      !!state?.game.inGame && !bg && atk > 0,
    )
  ) {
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
  if (counterVis('schools', side, schools.length > 0 || !!(side === 'mine' ? c.mySchoolsSynergy : c.oppSchoolsSynergy))) {
    const parts =
      schools.length > 0
        ? schools.map((s) => `${tEnum('school', s.school)}×${s.count}`).join(' ')
        : '0';
    host.append(badge(`${t('counter.schools')} ${parts}`));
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

function countersSlice(side: 'mine' | 'opp'): unknown {
  const c = state?.counters;
  if (!c) return null;
  // 场攻不进切片：光环/buff 的 ATK 跳变不得让卡组/对手列表整表重建。
  // 徽章由 patchCounters 单独刷新。
  if (side === 'mine') {
    return {
      fatigue: c.myFatigue,
      oppFatigue: c.oppFatigue,
      died: c.myMinionsDied,
      drawn: c.myCardsDrawn,
      schools: c.mySpellSchools,
      deckLeft: state?.deck?.totalRemaining ?? 99,
    };
  }
  return {
    fatigue: c.oppFatigue,
    myFatigue: c.myFatigue,
    died: c.oppMinionsDied,
    schools: c.oppSpellSchools,
    deckLeft: state?.opp.deckCount ?? 99,
  };
}

/** 跳过整面板重建时只刷新计数器徽章（场攻高频变，不进内容指纹） */
function patchCounters(): { deck: boolean; opp: boolean } {
  const changed = { deck: false, opp: false };
  const patchHost = (hostId: 'deck-counters' | 'opp-counters', side: 'mine' | 'opp', key: 'deck' | 'opp') => {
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

function deckContentSlice(): unknown {
  const s = state!;
  const st = s.settings;
  const deck = s.deck;
  const ids: string[] = [];
  if (deck) {
    for (const c of deck.cards) ids.push(c.cardId);
    for (const c of deck.createdCards) ids.push(c.cardId);
    for (const g of deck.sideboards) for (const c of g.cards) ids.push(c.cardId);
    if (deck.mulliganHand) for (const c of deck.mulliganHand) ids.push(c.cardId);
  }
  if (st.showGrave && s.grave?.mine) for (const c of s.grave.mine) ids.push(c.cardId);
  if (st.showEffects && s.effects?.mine) for (const e of s.effects.mine) ids.push(e.cardId);
  const secretsOnDeck = st.showSecrets && !st.showOpponentPanel;
  if (secretsOnDeck && s.secrets) for (const c of s.secrets.candidates) ids.push(c.cardId);

  return {
    lang: s.lang,
    solo: soloPanel,
    deck,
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
    board: st.showPlayOrder ? (s.board?.mine ?? null) : null,
    grave: st.showGrave ? { mine: s.grave?.mine ?? null, pools: s.grave?.pools ?? null } : null,
    counters: st.showCounters ? countersSlice('mine') : null,
    showTimer: st.showTimer,
    showSecrets: st.showSecrets,
    showOpponentPanel: st.showOpponentPanel,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    metaSample: s.metaStatsSample,
    metaSources: metaSourcesForIds(ids),
    cloudConstructed: s.cloud?.constructed ?? null,
    graveCollapsed: graveMineCollapsed,
    drawCollapsed: drawStatsCollapsed,
    meta: metaForIds(ids),
  };
}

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
      history: opp.history,
    },
    inGame: s.game.inGame,
    gameType: s.game.gameType,
    secrets: st.showSecrets ? s.secrets : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.opp ?? null) : null,
    board: st.showPlayOrder ? (s.board?.opp ?? null) : null,
    grave: st.showGrave ? (s.grave?.opp ?? null) : null,
    counters: st.showCounters ? countersSlice('opp') : null,
    showOpponentPanel: st.showOpponentPanel,
    showSecrets: st.showSecrets,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showOppHand: st.showOppHand,
    showOppDeckGuess: st.showOppDeckGuess,
    showGrave: st.showGrave,
    showCounters: st.showCounters,
    graveCollapsed: graveOppCollapsed,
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
    bgResimOdds,
  };
}

/** bgPoolFp 的引用 memo：state 每次广播都是新对象，同一份 bgPool 内重复 render 不重算 */
let bgPoolFpRef: BgPoolVM | null = null;
let bgPoolFpMemo = '';

/**
 * 随从池结构签名：对每 tier 的 cardId 序列做 31 进制滚动 hash（mod 2^32）。
 * 旧版只取 tier:count:首:末，中段替换且数量不变时签名不变、池 UI 停滞；
 * 现签名覆盖整段序列，O(池大小)，且按 bgPool 引用 memo，只在引用变化时重算。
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

/** 卡组面板顶栏 DK 符文色块：血=红 / 霜=蓝 / 邪=绿，各带数量（总计≤3）；非 DK 卡组清空 */
function renderDeckRunes(deck: DeckVM | null): void {
  const host = document.getElementById('deck-runes');
  if (!host) return;
  host.innerHTML = '';
  const runes = deck?.runes;
  if (!runes || (runes.blood <= 0 && runes.frost <= 0 && runes.unholy <= 0)) {
    host.removeAttribute('title');
    return;
  }
  host.title = tOr('deck.runes', '符文');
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
  if (!arenaDraftPanel || !state || soloPanel) return false;
  const offer = state.hs.arenaOffer;
  const drafting = state.hs.scene === 'DRAFT' || !!offer?.cards.length;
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
  sub.textContent = offer?.statsMode === 'normal' ? t('arena.mode.normal') : offer?.statsMode === 'underground' ? t('arena.mode.underground') : '';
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
      right: p.recommended ? t('arena.offerRecommended') : '',
      pct: p.wr != null ? fmt('cloud.wr', { n: Math.round(p.wr) }) : '',
      cardId: p.cardId,
    });
    if (p.wr != null) {
      const pct = row.querySelector('.pct') as HTMLElement | null;
      if (pct) {
        pct.classList.add(arenaOfferWrTone(p.wr));
        pct.title = [
          p.wrKind === 'drawn' ? t('arena.refDrawnWr') : t('arena.refDeckWr'),
          p.pickRate != null ? `${t('arena.refPickRate')} ${Math.round(p.pickRate)}%` : '',
          p.deckAdj ? fmt('arena.offerDeckAdj', { n: p.deckAdj }) : '',
        ]
          .filter(Boolean)
          .join(' · ');
      }
    }
    if (p.recommended) row.classList.add('arena-offer-best');
    body.append(row);
  }
  return true;
}

function renderDeckPanel(): boolean {
  if (!state) return false;
  if (soloPanel === 'opp') return false;
  // 战棋对局：卡组面板无意义，隐藏（不更新指纹，回来时若 VM 未变可直接复用 DOM）
  if (state.bg && !soloPanel) {
    deckPanel.classList.add('hidden');
    return false;
  }
  if (!soloPanel) deckPanel.classList.remove('hidden');

  const fp = contentFp(deckContentSlice());
  if (fp === lastContentFp.deck) return false;

  const deck = state.deck;
  const game = state.game;

  $('#deck-title').textContent = displayDeckName(deck?.name, game.gameType, t('overlay.myDeck'));
  $('#deck-sub').textContent = game.myClass ? tEnum('class', game.myClass) : '';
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
  if (state.settings.showTimer && game.inGame && game.turnStartedAt) {
    const elapsed = document.createElement('span');
    elapsed.id = 'turn-elapsed';
    turnLine.append(elapsed);
    updateTurnElapsed();
    ensureTurnElapsedTimer();
  }

  const body = $('#deck-body');
  body.innerHTML = '';

  // 调度助手置顶：空卡组占位路径也会走到这里，避免被 early-return 吞掉
  const mull = mulliganSection();
  if (mull) body.append(mull);

  // 对手面板被关闭时，奥秘助手退而显示在卡组面板顶部
  if (state.settings.showSecrets && !state.settings.showOpponentPanel) {
    const sec = secretSection();
    if (sec) body.append(sec);
  }

  if (state.settings.showEffects) {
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
    lastContentFp.deck = fp;
    return true;
  }

  const stats = drawStatsSection(deck);
  if (stats) body.append(stats);

  const N = deck.totalRemaining;
  // 调度阶段：对局中且回合 ≤1（换牌/起手揭示期）
  const mullPhase = !!(state.game.inGame && state.game.turn <= 1);
  for (const c of deck.cards) {
    // 顶牌概率用实时牌库张数 N（含未知/获得牌），不用「仅列表 remaining 之和」
    const pct = state.game.inGame && c.remaining > 0 && N > 0 ? `${Math.round((c.remaining / N) * 100)}%` : '';
    let pctTitle = state.game.inGame && c.remaining > 0 && N > 0 ? drawCumHint(N, c.remaining) : undefined;
    const meta = metaOf(c.cardId);
    const wrSource = metaSourceOf(c.cardId, 'wr');
    const keepSource = metaSourceOf(c.cardId, 'mullKeep');
    if (meta?.wr != null) {
      const wrHint =
        fmt('meta.wr', { wr: metaNum(meta.wr) }) +
        metaSampleSuffix(wrSource) +
        (meta.wrN ? ` · ${fmt('meta.sampleN', { n: meta.wrN })}` : '');
      pctTitle = pctTitle ? `${pctTitle}\n${wrHint}` : wrHint;
    }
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
    body.append(
      mkRow({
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
      }),
    );
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    body.append(sep);
    for (const c of g.cards) {
      body.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.remaining}`, cardId: c.cardId, rarity: c.rarity }));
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
  if (state.settings.showTimer) fillFooterThink(foot);
  lastContentFp.deck = fp;
  return true;
}

/** 构造一个对手手牌标记 chip（面板内与顶部标记条共用） */
function buildHandChip(c: OppHandCardVM): HTMLElement {
  const tileBg = (cardId: string) =>
    `linear-gradient(rgba(10,8,20,.5),rgba(10,8,20,.5)), url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(cardId)}.png)`;
  const chip = document.createElement('div');
  chip.className = 'hand-chip';
  if (c.origin === 'created') chip.classList.add('origin-created');
  else if (c.origin === 'start') chip.classList.add('origin-start');
  // 衍生标记独立于来源：生成入手 或 带创建者的抽到复制 都要提醒
  const derived = c.origin === 'created' || !!c.creatorCardId;
  if (derived) {
    chip.classList.add('derived');
    chip.title = fmt('overlay.createdBy', { name: c.creatorName ?? c.creatorCardId ?? '?' });
  }
  if (c.cardId) {
    chip.classList.add('known');
    const own = `${c.cost ?? 0} ${c.name ?? c.cardId}`;
    chip.title = derived ? `${own} · ${chip.title}` : own;
    chip.dataset.cardId = c.cardId;
    chip.textContent = String(c.cost ?? '?');
    chip.style.backgroundImage = tileBg(c.cardId);
  } else if (derived) {
    // 未知生成牌：✦ 标记 + 创建者卡图背景；悬停展示创建者大图与可能牌池
    chip.textContent = '✦';
    if (c.creatorCardId) {
      chip.style.backgroundImage = tileBg(c.creatorCardId);
      chip.dataset.cardId = c.creatorCardId;
      chip.dataset.possiblePool = '1';
    }
  } else {
    chip.textContent = String(Math.ceil(c.turn / 2));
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
  const show = !soloPanel && s.overlayEnabled && s.showOppHandMarks && state.game.inGame && hand.length > 0;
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
  positionPanel(strip, s.overlayPosHandMarks ?? { x: -1, y: -1 }, Math.max(0, (innerWidth - w) / 2), 6);
  strip.style.transform = `scale(${s.overlayScale})`;
  return !skipped;
}

/** 遮罩贴片定位：位置为屏幕比例（0–1），-1 用默认；夹紧到视口内 */
function positionMaskTile(el: HTMLElement, pos: { x: number; y: number } | undefined, def: { x: number; y: number }): void {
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
  const withinWindow =
    streamerMaskGameStart > 0 && Date.now() - streamerMaskGameStart < STREAMER_MASK_SHOW_MS;
  const showMain = enabled && (preview || (inGame && (!!s.streamerMaskAlways || withinWindow)));
  const showBg = enabled && (preview || (inGame && !!state.bg));
  streamerMask.classList.toggle('hidden', !showMain);
  streamerMaskBg.classList.toggle('hidden', !showBg);
  // 默认档：窗口期内挂一只到期重绘的定时器把遮罩收起（render 自愈重挂，幂等）
  if (showMain && inGame && !s.streamerMaskAlways && !streamerMaskTimer) {
    const left = Math.max(250, streamerMaskGameStart + STREAMER_MASK_SHOW_MS - Date.now() + 250);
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
  } else if (soloPanel === 'deck') {
    return false;
  } else {
    oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
    if (!s.showOpponentPanel) return false;
  }

  const fp = contentFp(oppContentSlice());
  if (fp === lastContentFp.opp) return false;

  $('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : '';
  const parts = [klass, name].filter(Boolean);
  if (opp.archetype) {
    const label = fmtOr('overlay.archetypeCount', '{label}（{n}）', {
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
  body.innerHTML = '';

  if (s.showSecrets) {
    const sec = secretSection();
    if (sec) body.append(sec);
  }

  if (s.showEffects) {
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
    const head = document.createElement('div');
    head.className = 'sep hand-head';
    const title = document.createElement('span');
    title.textContent = fmt('overlay.oppHand', { n: hand.length });
    head.append(title);
    // 生成/衍生牌计数徽章（含带创建者标记的抽到复制）
    const createdN = hand.filter((c) => c.origin === 'created' || c.creatorCardId).length;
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

  if (s.showOppDeckGuess && opp.deckImported) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppDeckGuess');
    if (!opp.deckModelReliable) sep.title = t('overlay.oppDrawChanceUnreliable');
    body.append(sep);
    if (!opp.deckModelReliable) {
      const warning = document.createElement('div');
      warning.className = 'placeholder';
      warning.textContent = t('overlay.oppDrawChanceUnreliable');
      body.append(warning);
    }
    const holdOf = (c: CardVM) => (opp.holdModelReliable ? c.holdChance : undefined);
    const alive = opp.deck.filter((c) => c.remaining > 0);
    const inHand = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) === 100);
    const gone = opp.deck.filter((c) => c.remaining === 0 && holdOf(c) !== 100);
    for (const c of [...alive, ...inHand, ...gone]) {
      const drawChance =
        opp.deckModelReliable && opp.deckCount > 0 && c.remaining > 0
          ? Math.min(100, Math.round((c.remaining / opp.deckCount) * 100))
          : 0;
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
          right: opp.deckModelReliable ? `×${c.remaining}` : c.remaining > 0 ? `≤${c.remaining}` : '',
          cardId: c.cardId,
          rarity: c.rarity,
          depleted: opp.deckModelReliable && c.remaining === 0 && holdChance !== 100,
          pct,
          pctTitle,
        }),
      );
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
      body.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId, premium: c.premium }));
    }
  }
  // 衍生/召唤进场的牌（非从手牌打出）：token、复活、从牌库拉出
  if (opp.summoned.length) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.oppSummoned');
    body.append(sep);
    for (const c of opp.summoned) {
      const row = mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId });
      if (c.creatorName) row.title = fmt('overlay.createdBy', { name: c.creatorName });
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
  lastContentFp.opp = fp;
  return true;
}

/** 酒馆战棋英雄面板 */
function renderBgPanel(): boolean {
  if (!bgPanel || !state) return false;
  if (soloPanel) {
    bgPanel.classList.add('hidden');
    return false;
  }
  const bg = state.bg;
  const show = !!bg && state.settings.showBgPanel !== false;
  bgPanel.classList.toggle('hidden', !show);
  if (!show || !bg) {
    lastContentFp.bg = '';
    lastContentFp.bgPool = '';
    // 离开战棋：断开 tile 懒加载观察器并清空随从池 DOM，不留 detached 观察目标
    bgTileObserver?.disconnect();
    const poolHost = $('#bg-pool-host');
    if (poolHost.childElementCount) poolHost.innerHTML = '';
    return false;
  }

  let dirty = false;
  const fp = contentFp(bgContentSlice());
  if (fp !== lastContentFp.bg) {
    dirty = true;
    renderBgMain(bg);
    lastContentFp.bg = fp;
  }
  if (renderBgPoolIfChanged()) dirty = true;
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
    const placeStr = h.place != null ? `#${h.place} ` : '';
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
    hp.textContent = h.armor > 0 ? `${h.health}+${h.armor}` : String(h.health);
    meta.append(hp);
    if (h.techLevel != null) {
      const tier = document.createElement('span');
      tier.className = 'bg-tier';
      tier.textContent = '⭐'.repeat(Math.max(1, Math.min(h.techLevel, 7)));
      tier.title = fmt('bg.tier', { n: h.techLevel });
      meta.append(tier);
    }
    if (h.tierUps && h.tierUps.length > 0) {
      const up = document.createElement('span');
      up.className = 'bg-tier-ups';
      const last = h.tierUps[h.tierUps.length - 1]!;
      up.textContent = fmt('bg.tierUp', { tier: last.tier, turn: bgRound(last.turn) });
      up.title = h.tierUps.map((u) => fmt('bg.tierUp', { tier: u.tier, turn: bgRound(u.turn) })).join('\n');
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
      details.push(fmt('cloud.bgSlice', { source: 'Firestone', mmr: 'mmr-100', time: 'last-patch' }));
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
        const recent = [...boards].sort((a, b) => b.turn - a.turn).slice(0, 3);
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
      bgTileObserver?.disconnect();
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
  ].join('|');
  if (pfp === lastContentFp.bgPool) return false;
  renderBgPoolSection(poolHost, pool);
  lastContentFp.bgPool = pfp;
  return true;
}

/** 战棋环境信息：异常名（悬停大图）+ 饰品小行 + 种族 chips；无数据不渲染 */
function renderBgEnvRow(body: HTMLElement, bg: BgVM): void {
  const hasAnomaly = !!bg.anomaly;
  const hasTrinkets = !!(bg.myTrinkets && bg.myTrinkets.length > 0);
  const hasRaces = !!(bg.seenRaces && bg.seenRaces.length > 0);
  const hasTriples = !!(bg.triplesNear && bg.triplesNear.length > 0);
  if (!hasAnomaly && !hasTrinkets && !hasRaces && !hasTriples) return;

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

  if (hasRaces && bg.seenRaces) {
    const row = document.createElement('div');
    row.className = 'bg-env-races';
    const lab = document.createElement('span');
    lab.className = 'bg-env-label';
    lab.textContent = t('bg.races');
    // 种族由已见随从渐进推导，可能不全
    lab.title = t('bg.racesApprox');
    row.title = t('bg.racesApprox');
    row.append(lab);
    for (const race of bg.seenRaces) {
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

  body.append(env);
}

/** 挑选下个对手 / 最近对手的最新 boards 条目 */
function pickOppCombatBoard(bg: BgVM): { turn: number; cards: BgBoardCardVM[]; label: string } | null {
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
    (next?.lastBoard?.length
      ? { hero: next, latest: { turn: 0, cards: next.lastBoard } }
      : null) ??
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

function bgCombatSignature(
  bg: BgVM,
  mine: BgBoardSnapVM | null | undefined,
  opp: { turn: number; cards: BgBoardCardVM[]; label: string } | null,
): string {
  const me = bg.heroes.find((h) => h.isMine);
  const opponent =
    bg.heroes.find((h) => h.isLastCombatOpponent) ??
    bg.heroes.find((h) => h.isNextOpponent);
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

function bgHeroMine(bg: BgVM): BgHeroVM | undefined {
  return bg.heroes.find((h) => h.isMine);
}

function bgHeroOpp(bg: BgVM): BgHeroVM | undefined {
  return bg.heroes.find((h) => h.isLastCombatOpponent) ?? bg.heroes.find((h) => h.isNextOpponent);
}

/** 与 tracker.bgEffectiveHealthForPlayer 同口径：HEALTH 未见（≤0）则生命未知 */
function bgHeroEffectiveHealth(h: BgHeroVM | undefined): number | undefined {
  if (!h || h.health <= 0) return undefined;
  return h.health + h.armor;
}

function bgTierFromHeroes(bg: BgVM, mine: boolean): number {
  if (bg.simTiers) return mine ? bg.simTiers.mine : bg.simTiers.opp;
  const hero = mine ? bgHeroMine(bg) : bgHeroOpp(bg);
  return hero?.techLevel && hero.techLevel > 0 ? hero.techLevel : 1;
}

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

async function rerunBgResim(bg: BgVM, oppCards: BgBoardCardVM[]): Promise<void> {
  if (
    bg.simUnsupportedReason ||
    bg.duoBoards ||
    !bgResimMine?.length ||
    !oppCards.length ||
    !window.api.simulateBgBattle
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
    const r = await window.api.simulateBgBattle({
      mine: toSimPayload(bgResimMine),
      opp: toSimPayload(oppCards),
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
  if (!mine && !opp) return;
  const signature = bgCombatSignature(bg, mine, opp);
  if (signature !== bgResimSignature) {
    bgResimSignature = signature;
    bgResimRequestSeq++;
    bgResimMode = false;
    bgResimMine = null;
    bgResimOdds = null;
    bgResimStatus = 'idle';
  }

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';

  const head = document.createElement('div');
  head.className = 'sep bg-combat-head';
  head.style.cursor = 'pointer';
  const odds = bgResimMode ? bgResimOdds : bg.simResult;
  let headText = `${bgCombatCollapsed ? '▸' : '▾'} ${t('bg.lastCombat')}`;
  if (odds && state.settings.showBgSim !== false) {
    const simKey = odds.engine === 'pro' ? 'bg.simPro' : 'bg.simEstimate';
    headText += ' · ' + fmt(simKey, { w: odds.win, t: odds.tie, l: odds.loss });
    if (odds.unknown) headText += ` · ${fmt('bg.simUnknown', { n: odds.unknown })}`;
  } else if (bg.simUnsupportedReason && state.settings.showBgSim !== false) {
    headText += ` · ${t(`bg.simUnsupported.${bg.simUnsupportedReason}`)}`;
  }
  if (bgResimMode && bgResimStatus === 'loading') headText += ` · ${t('bg.resimLoading')}`;
  else if (bgResimMode && bgResimStatus === 'error') headText += ` · ${t('bg.resimError')}`;
  head.textContent = headText;
  head.title = bg.simUnsupportedReason
    ? t(`bg.simUnsupported.${bg.simUnsupportedReason}`)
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
        odds.damageRangeKind === 'p10-p90'
          ? 'bg.simDamageDealtPctl'
          : 'bg.simDamageDealt';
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
        odds.damageRangeKind === 'p10-p90'
          ? 'bg.simDamageTakenPctl'
          : 'bg.simDamageTaken';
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
    wrap.append(tools);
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
        snap && snap.turn > 0 ? `${title} · ${fmt('bg.turnLabel', { n: bgRound(snap.turn) })}` : title;
      col.append(th);
      const cards = opts?.reorder && bgResimMine ? bgResimMine : snap?.cards;
      if (cards && cards.length) {
        cards.forEach((c, idx) => {
          const row = mkRow({
            cost: c.cost,
            name: c.name,
            right: c.atk != null && c.health != null ? `${c.atk}/${c.health}` : '',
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
      mkCol(opp ? `${t('bg.oppBoard')} · ${opp.label}` : t('bg.oppBoard'), opp),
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

/** 随从池 tile 图懒加载：行进入可视区（含 120px 预读）才写 background-image */
let bgTileObserver: IntersectionObserver | null = null;

function ensureBgTileObserver(): IntersectionObserver | null {
  if (typeof IntersectionObserver === 'undefined') return null;
  if (bgTileObserver) return bgTileObserver;
  bgTileObserver = new IntersectionObserver(
    (entries) => {
      for (const en of entries) {
        if (!en.isIntersecting) continue;
        const el = en.target as HTMLElement;
        const id = el.dataset.tileSrc;
        if (id) {
          el.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(id)}.png)`;
          delete el.dataset.tileSrc;
        }
        bgTileObserver?.unobserve(el);
      }
    },
    { root: $('#bg-body'), rootMargin: '120px' },
  );
  return bgTileObserver;
}

/** 战棋随从池：种族 chips + 按酒馆等级手风琴（默认收起，展开的 tier 才建行 DOM） */
function renderBgPoolSection(host: HTMLElement, pool: BgPoolVM): void {
  bgTileObserver?.disconnect();
  host.innerHTML = '';

  const raceSet = new Set<string>();
  for (const t of pool.tiers) {
    for (const m of t.minions) for (const r of m.races) raceSet.add(r);
  }
  const races = [...raceSet].sort((a, b) => a.localeCompare(b));
  const selected = bgPoolRaceFilter && bgPoolRaceFilter !== 'ALL' ? bgPoolRaceFilter : null;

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

    const obs = ensureBgTileObserver();
    for (const group of pool.tiers) {
      const minions =
        selected == null
          ? group.minions
          : group.minions.filter((m) => m.races.includes(selected));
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
        // gem 显示酒馆等级（战棋随从 cost 多为 0）
        const row = mkRow({
          cost: group.tier,
          name: m.name,
          right: '',
          cardId: m.cardId,
        });
        if (obs) {
          // 懒加载：清掉 mkRow 同步写入的 background-image，进入视口再回填
          row.style.backgroundImage = '';
          row.dataset.tileSrc = m.cardId;
          obs.observe(row);
        }
        wrap.append(row);
      }
    }
  }

  host.append(wrap);
}

/* ---------- 悬停卡牌大图 ---------- */
function hideCardPop(): void {
  if (hoverTimer) {
    clearTimeout(hoverTimer);
    hoverTimer = null;
  }
  hoverCardId = null;
  hoverAnchor = null;
  cardPop.classList.add('hidden');
  cardPop.innerHTML = '';
}

cardPop.addEventListener('mouseleave', (e) => {
  const to = e.relatedTarget as HTMLElement | null;
  if (to?.closest?.('[data-card-id]')) return;
  if (to?.closest?.('#card-pop')) return;
  hideCardPop();
});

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
  cardPop.querySelectorAll('.pop-rel-grid:not(.two-col)').forEach((g) => g.classList.add('two-col'));
  h = cardPop.offsetHeight;
  if (h <= limit) return;
  const genHost = cardPop.querySelector('.pop-gen-search');
  const isGenGrid = (grid: HTMLElement): boolean => !!genHost && !!grid.closest('.pop-related-wrap')?.contains(genHost);
  // 2) 仍超高：按行高估算需删行数后批量删（不在 while 里反复读 offsetHeight 强制同步布局）
  const grids = [...cardPop.querySelectorAll('.pop-rel-grid')].filter((g) => !isGenGrid(g as HTMLElement)) as HTMLElement[];
  let trimmed = 0;
  for (let gi = grids.length - 1; gi >= 0 && h > limit; gi--) {
    const grid = grids[gi];
    const items = grid.children.length;
    if (items === 0) continue;
    const cols = grid.classList.contains('two-col') ? 2 : 1;
    const firstRow = grid.firstElementChild as HTMLElement | null;
    const rowH = (firstRow?.offsetHeight || 26) + 3; // 3 = 网格 gap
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
  let x = ar.left - popW - 10;
  if (x < 8) x = ar.right + 10;
  if (x + popW > innerWidth - 8) x = Math.max(8, innerWidth - popW - 8);
  let y = ar.top;
  if (y + popH > innerHeight - 8) y = Math.max(8, innerHeight - popH - 8);
  if (y < 8) y = 8;
  cardPop.style.left = `${x}px`;
  cardPop.style.top = `${y}px`;
}

function fallbackText(name: string, cost: number | string): HTMLElement {
  const fb = document.createElement('div');
  fb.className = 'pop-fallback';
  fb.textContent = `${cost} ${name}`;
  return fb;
}

/** 弹窗一次最多展示的相关卡数量（弹窗不可滚动，超出部分以"还有 N 张"提示） */
const POP_REL_MAX = 16;
const GEN_PAGE = 16;

/** 与 overlayCounters.genPoolHeadingKey 同口径 */
function genPoolHeading(dyn: NonNullable<CardDetailVM['dynamic']>): string {
  switch (dyn.poolSource) {
    case 'deck':
      return t('pop.genPoolDeck');
    case 'hand':
      return t('pop.genPoolHand');
    case 'died':
      return t('pop.genPoolDied');
    case 'oppDied':
      return t('pop.genPoolOppDied');
    case 'oppDeck':
      return t('pop.genPoolOppDeck');
    case 'oppClass':
      return t('pop.genPoolOppClass');
    case 'played':
      return t('pop.genPoolPlayed');
    case 'oppPlayed':
      return t('pop.genPoolOppPlayed');
    case 'discarded':
      return t('pop.genPoolDiscarded');
    default:
      return t('pop.genPool');
  }
}

function genPoolBranchLabel(label: string): string {
  const key = `pop.pool_${label}`;
  const translated = t(key);
  return translated === key ? label : translated;
}

/** 与 overlayCounters.genPoolEmptyKey 同口径 */
function genPoolEmptyText(dyn: NonNullable<CardDetailVM['dynamic']>): string {
  if (dyn.poolSource === 'oppDeck') return t('pop.genPoolNeedOppDeck');
  if (dyn.poolSource === 'oppClass') return t('pop.genPoolNeedOppClass');
  if (dyn.poolSource === 'played') return t('pop.genPoolPlayedEmpty');
  if (dyn.poolSource === 'oppPlayed') return t('pop.genPoolOppPlayedEmpty');
  if (dyn.poolSource === 'discarded') return t('pop.genPoolDiscardedEmpty');
  return t('pop.genPoolEmpty');
}

function appendChip(
  host: HTMLElement,
  label: string,
  key: string,
  selected: string | null,
  onPick: (next: string | null) => void,
): void {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'pop-cost-chip' + (selected === key ? ' active' : '');
  btn.textContent = label;
  btn.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    onPick(selected === key ? null : key);
  });
  host.append(btn);
}

/** 相关卡"卡条"：卡图背景 + 法力水晶（稀有度配色）+ 卡名 */
function popRelRow(c: CardLiteVM): HTMLElement {
  const row = document.createElement('div');
  row.className = 'pop-rel-row';
  row.style.backgroundImage = `url(https://art.hearthstonejson.com/v1/tiles/${encodeURIComponent(c.cardId)}.png)`;
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem' + (c.rarity ? ` r-${c.rarity}` : '');
  gem.textContent = String(c.cost);
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = c.name;
  row.append(shade, gem, name);
  return row;
}

function popRelGroup(title: string, cards: CardLiteVM[], twoCol: boolean): HTMLElement[] {
  if (cards.length === 0) return [];
  const head = document.createElement('div');
  head.className = 'pop-title';
  head.textContent = title;
  const grid = document.createElement('div');
  grid.className = 'pop-rel-grid' + (twoCol ? ' two-col' : '');
  for (const c of cards) grid.append(popRelRow(c));
  return [head, grid];
}

function appendGenPoolSection(wrap: HTMLElement, dyn: NonNullable<CardDetailVM['dynamic']>): void {
  const branches = dyn.branches ?? [];
  let branchIdx = 0;
  let selectedCost: string | null = null;
  let selectedType: string | null = null;
  let selectedAtk: string | null = null;
  let selectedHp: string | null = null;
  let selectedMech: string | null = null;
  let query = '';
  let page = 0;

  const tabs = document.createElement('div');
  tabs.className = 'pop-cost-chips';
  const search = document.createElement('input');
  search.type = 'search';
  search.className = 'pop-gen-search';
  search.placeholder = t('pop.genPoolSearch');
  search.addEventListener('input', () => {
    query = search.value.trim();
    page = 0;
    paint();
  });
  search.addEventListener('click', (e) => e.stopPropagation());
  const chips = document.createElement('div');
  chips.className = 'pop-cost-chips';
  const listHost = document.createElement('div');
  const pager = document.createElement('div');
  pager.className = 'pop-gen-pager';

  const activeCards = (): CardLiteVM[] =>
    branches.length > 0 ? (branches[branchIdx]?.cards ?? []) : dyn.cards;

  const paint = (): void => {
    const cards = activeCards();
    let shown = cards;
    if (query) {
      const q = query.toLowerCase();
      shown = shown.filter(
        (c) => c.name.toLowerCase().includes(q) || c.cardId.toLowerCase().includes(q),
      );
    }
    if (selectedCost != null) {
      shown = shown.filter((c) => String(Math.max(0, Math.floor(c.cost))) === selectedCost);
    }
    if (selectedType) shown = shown.filter((c) => (c.type ?? '') === selectedType);
    if (selectedAtk) {
      shown = shown.filter((c) =>
        selectedAtk === '6+' ? (c.attack ?? -1) >= 6 : String(c.attack ?? '') === selectedAtk,
      );
    }
    if (selectedHp) {
      shown = shown.filter((c) =>
        selectedHp === '6+' ? (c.health ?? -1) >= 6 : String(c.health ?? '') === selectedHp,
      );
    }
    if (selectedMech) shown = shown.filter((c) => (c.mechanics ?? []).includes(selectedMech!));

    const pages = Math.max(1, Math.ceil(shown.length / GEN_PAGE));
    if (page >= pages) page = pages - 1;
    if (page < 0) page = 0;
    const slice = shown.slice(page * GEN_PAGE, page * GEN_PAGE + GEN_PAGE);
    const heading = `${genPoolHeading(dyn)} ×${shown.length}`;
    listHost.replaceChildren();
    if (slice.length > 0) {
      listHost.append(...popRelGroup(heading, slice, slice.length > 8));
    } else {
      const head = document.createElement('div');
      head.className = 'pop-title';
      head.textContent = heading;
      const empty = document.createElement('div');
      empty.className = 'pop-rel-more';
      empty.textContent = genPoolEmptyText(dyn);
      listHost.append(head, empty);
    }

    chips.replaceChildren();
    const costs = [...new Set(cards.map((c) => String(Math.max(0, Math.floor(c.cost)))))].sort(
      (a, b) => Number(a) - Number(b),
    );
    if (costs.length > 1) {
      appendChip(chips, t('pop.genPoolAll'), '', selectedCost ?? '', (next) => {
        selectedCost = next === '' ? null : next;
        page = 0;
        paint();
      });
      for (const cost of costs) {
        const n = cards.filter((c) => String(Math.max(0, Math.floor(c.cost))) === cost).length;
        appendChip(chips, `${cost}×${n}`, cost, selectedCost, (next) => {
          selectedCost = next;
          page = 0;
          paint();
        });
      }
    }
    const types = [...new Set(cards.map((c) => c.type).filter((x): x is string => !!x))].sort();
    if (types.length > 1) {
      for (const tp of types) {
        appendChip(chips, genPoolBranchLabel(tp.toLowerCase()), tp, selectedType, (next) => {
          selectedType = next;
          page = 0;
          paint();
        });
      }
    }
    const atks = [...new Set(cards.map((c) => c.attack).filter((n): n is number => n != null))];
    if (atks.length > 1) {
      const compact = atks.filter((n) => n < 6).sort((a, b) => a - b);
      for (const n of compact) {
        appendChip(chips, `ATK ${n}`, String(n), selectedAtk, (next) => {
          selectedAtk = next;
          page = 0;
          paint();
        });
      }
      if (atks.some((n) => n >= 6)) {
        appendChip(chips, 'ATK 6+', '6+', selectedAtk, (next) => {
          selectedAtk = next;
          page = 0;
          paint();
        });
      }
    }
    const hps = [...new Set(cards.map((c) => c.health).filter((n): n is number => n != null))];
    if (hps.length > 1) {
      const compact = hps.filter((n) => n < 6).sort((a, b) => a - b);
      for (const n of compact) {
        appendChip(chips, `HP ${n}`, String(n), selectedHp, (next) => {
          selectedHp = next;
          page = 0;
          paint();
        });
      }
      if (hps.some((n) => n >= 6)) {
        appendChip(chips, 'HP 6+', '6+', selectedHp, (next) => {
          selectedHp = next;
          page = 0;
          paint();
        });
      }
    }
    const mechCount = new Map<string, number>();
    for (const c of cards) {
      for (const m of c.mechanics ?? []) mechCount.set(m, (mechCount.get(m) ?? 0) + 1);
    }
    const mechs = [...mechCount.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
    for (const [m, n] of mechs) {
      appendChip(chips, `${m}×${n}`, m, selectedMech, (next) => {
        selectedMech = next;
        page = 0;
        paint();
      });
    }

    pager.replaceChildren();
    if (shown.length > GEN_PAGE) {
      const prev = document.createElement('button');
      prev.type = 'button';
      prev.className = 'pop-cost-chip';
      prev.textContent = t('pop.genPoolPrev');
      prev.disabled = page <= 0;
      prev.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        page -= 1;
        paint();
      });
      const info = document.createElement('span');
      info.className = 'pop-rel-more';
      info.textContent = fmt('pop.genPoolPage', { page: page + 1, pages });
      const next = document.createElement('button');
      next.type = 'button';
      next.className = 'pop-cost-chip';
      next.textContent = t('pop.genPoolNext');
      next.disabled = page >= pages - 1;
      next.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        page += 1;
        paint();
      });
      pager.append(prev, info, next);
    }

    if (branches.length > 1) {
      tabs.replaceChildren();
      branches.forEach((b, i) => {
        appendChip(tabs, `${genPoolBranchLabel(b.label)} ×${b.cards.length}`, String(i), String(branchIdx), (next) => {
          branchIdx = Number(next ?? 0);
          selectedCost = null;
          selectedType = null;
          selectedAtk = null;
          selectedHp = null;
          selectedMech = null;
          page = 0;
          paint();
        });
      });
    }
  };

  if (branches.length > 1) wrap.append(tabs);
  wrap.append(search, chips, listHost, pager);
  paint();
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
function unknownRow(count: number): HTMLElement {
  const row = document.createElement('div');
  row.className = 'row unknown';
  const shade = document.createElement('div');
  shade.className = 'shade';
  const gem = document.createElement('div');
  gem.className = 'gem';
  gem.textContent = '?';
  const name = document.createElement('div');
  name.className = 'name';
  name.textContent = t('deck.unknown');
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = `×${count}`;
  row.append(shade, gem, name, cnt);
  return row;
}

/** 与 overlayCounters.oraclePopKeys 同口径 */
function oraclePopKeys(kind?: DynamicRelatedVM['oracleKind']): { title: string; empty: string; unknown: string } {
  switch (kind) {
    case 'mixtape':
      return { title: 'pop.oracleMixtape', empty: 'pop.oracleMixtapeEmpty', unknown: 'pop.oracleMixtapeUnknown' };
    case 'held3':
      return { title: 'pop.oracleHeld', empty: 'pop.oracleHeldEmpty', unknown: 'pop.oracleIdUnknown' };
    case 'fizzle':
      return { title: 'pop.oracleFizzle', empty: 'pop.oracleFizzleEmpty', unknown: 'pop.oracleIdUnknown' };
    case 'macaw':
      return { title: 'pop.oracleMacaw', empty: 'pop.oracleMacawEmpty', unknown: 'pop.oracleIdUnknown' };
    default:
      return { title: 'pop.oracle', empty: 'pop.oracleEmpty', unknown: 'pop.oracleUnknown' };
  }
}

/** 对局动态关联区块：备牌区 / 受影响的牌 / 已知抽牌池 */
function dynamicSection(det: CardDetailVM): HTMLElement | null {
  const dyn = det.dynamic;
  if (!dyn) return null;
  const emptyOk =
    dyn.kind === 'drawpool' ||
    dyn.kind === 'oracle' ||
    dyn.kind === 'genpool' ||
    !!(dyn.unknownCount && dyn.unknownCount > 0);
  if (dyn.cards.length === 0 && !emptyOk) return null;
  const wrap = document.createElement('div');
  wrap.className = 'pop-related-wrap';
  const oracleKeys = oraclePopKeys(dyn.oracleKind);
  const title =
    dyn.kind === 'sideboard'
      ? t('pop.sideboard')
      : dyn.kind === 'drawpool'
        ? t('pop.drawPool')
        : dyn.kind === 'genpool'
          ? dyn.cards.length > 0
            ? `${t('pop.genPool')} ×${dyn.cards.length}`
            : t('pop.genPool')
          : dyn.kind === 'oracle'
            ? t(oracleKeys.title)
            : t('pop.affected');
  if (dyn.kind === 'genpool') {
    appendGenPoolSection(wrap, dyn);
  } else if (dyn.cards.length > 0) {
    wrap.append(...popRelGroup(title, dyn.cards.slice(0, POP_REL_MAX), dyn.cards.length > 8));
  } else if (dyn.kind === 'drawpool' || dyn.kind === 'oracle') {
    const head = document.createElement('div');
    head.className = 'pop-title';
    head.textContent = title;
    wrap.append(head);
    // 已观测但全部无法识别时只显示 unknown 行，避免与绝对空态并列
    if (!(dyn.unknownCount && dyn.unknownCount > 0)) {
      const empty = document.createElement('div');
      empty.className = 'pop-rel-more';
      empty.textContent = t(dyn.kind === 'oracle' ? oracleKeys.empty : 'pop.drawPoolEmpty');
      wrap.append(empty);
    }
  }
  if (dyn.unknownCount && dyn.unknownCount > 0) {
    const u = document.createElement('div');
    u.className = 'pop-rel-more';
    const unknownKey =
      dyn.kind === 'oracle' ? oracleKeys.unknown : 'pop.affectedUnknown';
    u.textContent = fmt(unknownKey, { n: dyn.unknownCount });
    wrap.append(u);
  }
  return wrap;
}

/** 衍生/相关卡区块：来源（母卡）与衍生物分组展示，长列表自动双列并截断 */
function relatedSection(det: CardDetailVM): HTMLElement | null {
  const parents = det.parents;
  const tokens = det.related;
  const total = parents.length + tokens.length;
  if (total === 0) return null;

  const wrap = document.createElement('div');
  wrap.className = 'pop-related-wrap';
  const twoCol = total > 8;
  const shownParents = parents.slice(0, POP_REL_MAX);
  const shownTokens = tokens.slice(0, POP_REL_MAX - shownParents.length);
  wrap.append(...popRelGroup(t('pop.sources'), shownParents, twoCol));
  const tokenTitle = tokens.length > 1 ? `${t('pop.related')} ×${tokens.length}` : t('pop.related');
  wrap.append(...popRelGroup(tokenTitle, shownTokens, twoCol));
  const hidden = total - shownParents.length - shownTokens.length;
  if (hidden > 0) {
    const more = document.createElement('div');
    more.className = 'pop-rel-more';
    more.textContent = fmt('pop.more', { n: hidden });
    wrap.append(more);
  }
  return wrap;
}

async function showCardPop(cardId: string, anchor: HTMLElement): Promise<void> {
  hoverCardId = cardId;
  hoverAnchor = anchor;
  const rowName = anchor.querySelector('.name')?.textContent ?? cardId;
  const rowCost = anchor.querySelector('.gem')?.textContent ?? '?';
  const premium = parseInt(anchor.dataset.premium ?? '0', 10) || 0;

  cardPop.innerHTML = '';
  const art = document.createElement('div');
  art.className = 'pop-art' + (premium > 0 ? ` pq-${premium}` : '');
  const img = document.createElement('img');
  img.decoding = 'async';
  img.src = `https://art.hearthstonejson.com/v1/render/latest/${artLocale()}/256x/${encodeURIComponent(cardId)}.png`;
  img.alt = rowName;
  // 卡图异步加载：加载完尺寸才确定，需重新按视口裁剪+定位（否则加载前测得偏矮而溢出）
  img.onload = () => {
    if (hoverCardId === cardId && hoverAnchor && document.contains(hoverAnchor)) positionPop(hoverAnchor);
  };
  img.onerror = () => {
    art.innerHTML = '';
    art.append(fallbackText(rowName, rowCost));
  };
  art.append(img);
  cardPop.append(art);
  if (premium > 0) {
    const q = document.createElement('div');
    q.className = `pop-quality qm-${premium}`;
    q.textContent = `${QUALITY_GLYPH[premium] ?? '★'} ${t(`quality.${premium}`)}`;
    cardPop.append(q);
  }
  cardPop.classList.remove('hidden');
  positionPop(anchor);

  const det = await window.api.getCardDetails(cardId, premium);
  if (hoverCardId !== cardId) return;
  // 金色卡：官网提供金色卡图时替换
  if (premium === 1 && det.goldImage) img.src = det.goldImage;

  const name = det.card?.name ?? rowName;
  const cost = det.card?.cost ?? rowCost;
  img.onerror = () => {
    art.innerHTML = '';
    art.append(fallbackText(name, cost));
  };
  img.alt = name;

  cardPop.querySelector('.pop-related-wrap')?.remove();
  // 未知生成牌：用创建者的 related 作为「可能的牌」池
  if (anchor.dataset.possiblePool === '1') {
    const pool = det.related;
    if (pool.length > 0) {
      const wrap = document.createElement('div');
      wrap.className = 'pop-related-wrap';
      const twoCol = pool.length > 8;
      const shown = pool.slice(0, POP_REL_MAX);
      wrap.append(...popRelGroup(t('pop.possiblePool'), shown, twoCol));
      const hidden = pool.length - shown.length;
      if (hidden > 0) {
        const more = document.createElement('div');
        more.className = 'pop-rel-more';
        more.textContent = fmt('pop.more', { n: hidden });
        wrap.append(more);
      }
      cardPop.append(wrap);
    }
  } else {
    const rel = relatedSection(det);
    if (rel) cardPop.append(rel);
  }
  const dyn = dynamicSection(det);
  if (dyn) cardPop.append(dyn);
  // 本地 meta 表现（有数据才显示）
  cardPop.querySelector('.pop-meta')?.remove();
  const meta = metaOf(cardId);
  if (meta && (meta.wr != null || meta.mullKeep != null)) {
    const line = document.createElement('div');
    line.className = 'pop-meta';
    const sample = state?.metaStatsSample ? ` · ${t('meta.sampleTag')}` : '';
    line.textContent =
      fmt('meta.line', {
        wr: meta.wr != null ? metaNum(meta.wr) : '—',
        mullKeep: meta.mullKeep != null ? metaNum(meta.mullKeep) : '—',
      }) + sample;
    cardPop.append(line);
  }
  // 等待详情期间面板可能已重建：闭包捕获的 anchor 可能已脱离 DOM（reconcileCardPop 已换新锚点），
  // 用最新 hoverAnchor 定位（对齐主窗口做法）；锚点丢失则收起，避免大图按旧矩形跳位
  if (hoverAnchor && document.contains(hoverAnchor)) positionPop(hoverAnchor);
  else hideCardPop();
}

function bindCardHover(container: HTMLElement): void {
  // 委托绑在稳定容器上（#deck-body 等），重建 innerHTML 不会累积监听器
  container.addEventListener('mouseover', (e) => {
    const row = (e.target as HTMLElement).closest('[data-card-id]') as HTMLElement | null;
    if (!row || !container.contains(row)) return;
    const from = e.relatedTarget as HTMLElement | null;
    if (from && row.contains(from)) return;
    const cardId = row.dataset.cardId!;
    if (hoverTimer) clearTimeout(hoverTimer);
    hoverTimer = setTimeout(() => {
      void showCardPop(cardId, row);
    }, 250);
  });
  container.addEventListener('mouseout', (e) => {
    const row = (e.target as HTMLElement).closest('[data-card-id]') as HTMLElement | null;
    if (!row || !container.contains(row)) return;
    const to = e.relatedTarget as HTMLElement | null;
    if (to && row.contains(to)) return;
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
    // 移入另一张带 cardId 的行时由对方 mouseover 接管；移入池浏览器控件则保持弹层
    if (to?.closest?.('#card-pop')) return;
    if (!to?.closest?.('[data-card-id]')) hideCardPop();
  });
  container.addEventListener('scroll', () => hideCardPop(), { passive: true });
}

/* ---------- 拖拽 / 拉伸 / 鼠标穿透 ---------- */
function setIgnore(ignore: boolean): void {
  // 独立窗口不走鼠标穿透
  if (soloPanel) return;
  const finalIgnore = state?.settings.clickThroughLocked ? true : ignore;
  if (finalIgnore === lastIgnoreSent) return;
  lastIgnoreSent = finalIgnore;
  void window.api.overlaySetIgnore(finalIgnore);
}

/** 以指针捕获开始拖拽：指针移出窗口仍持续收到 move/up，不会卡在拖拽态 */
function startDrag(panel: HTMLElement, key: DragPosKey, captureEl: HTMLElement, e: PointerEvent): void {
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
  const header = handle ?? ((panel.querySelector('.panel-header') as HTMLElement) ?? panel);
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
  void window.api.setSetting({ [key]: pos } as Partial<AppSettings>);
}

/** 提交拉伸（保存尺寸），与 commitDrag 同为统一出口 */
function commitResize(): void {
  if (!resize) return;
  const { el, key, hTouched, pointerId, captureEl } = resize;
  resize = null;
  releaseCapture(pointerId, captureEl);
  const w = Math.max(220, Math.min(el.offsetWidth, 420));
  const prev = key === 'overlaySizeDeck' ? state?.settings.overlaySizeDeck : state?.settings.overlaySizeOpp;
  const h = hTouched ? Math.max(160, el.offsetHeight) : (prev?.h ?? -1);
  void window.api.setSetting({ [key]: { w, h } } as Partial<AppSettings>);
}

function commitPointerOps(): void {
  commitDrag();
  commitResize();
}

function updateIgnoreAt(x: number, y: number): void {
  const el = document.elementFromPoint(x, y);
  // 可交互元素必须在 .panel 内；池浏览器控件挂在 #card-pop 上，单独放行点击
  setIgnore(!el?.closest('.panel, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip'));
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
  state = await window.api.getState();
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
    bindCardHover(handMarksStrip);
  }
  // 独立窗口由 OS 缩放，不再绑面板内拉伸把手
  if (!soloPanel) {
    bindResize(deckPanel, 'overlaySizeDeck');
    bindResize(oppPanel, 'overlaySizeOpp');
  }
  bindCardHover($('#deck-body'));
  bindCardHover($('#opp-body'));
  if (bgPanel) bindCardHover($('#bg-body'));
  if (arenaDraftPanel) bindCardHover($('#arena-draft-body'));
  // 捕获阶段监听 img load：卡条若改为 <img> 或弹窗外图片撑高时重测缩放（只绑一次）
  bindBodyLoadRefit(deckPanel);
  bindBodyLoadRefit(oppPanel);
  if (bgPanel) bindBodyLoadRefit(bgPanel);
  window.addEventListener('resize', () => scheduleRender());
  ensureTurnElapsedTimer();
  render();
  window.api.onState((s) => {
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
  window.api.rendererReady();
}

/** WebAudio 两声提示：880Hz / 1320Hz 各 120ms，音量随设置（默认 0.5） */
let chimeCtx: AudioContext | null = null;

function playTurnChime(): void {
  try {
    const vol = Math.min(1, Math.max(0.05, state?.settings.turnSoundVolume ?? 0.5));
    // 复用单例 AudioContext：每回合 new + close 会反复建销音频线程
    if (!chimeCtx) {
      const Ctx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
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
