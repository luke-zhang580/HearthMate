export {};

/** 独立窗口单面板：?panel=deck|opp；全屏悬浮层为空 */
const soloPanel = new URLSearchParams(location.search).get('panel');

let state: AppState | null = null;
let lastIgnoreSent: boolean | null = null;
type DragPosKey = 'overlayPosDeck' | 'overlayPosOpp' | 'overlayPosBg' | 'overlayPosHandMarks';
let drag: { el: HTMLElement; key: DragPosKey; dx: number; dy: number } | null = null;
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
let bgResimOdds: { win: number; tie: number; loss: number; engine?: 'pro' | 'basic' } | null = null;
/** 战棋随从池种族筛选：null/'ALL' = 全部 */
let bgPoolRaceFilter: string | null = null;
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
} | null = null;

let hoverTimer: ReturnType<typeof setTimeout> | null = null;
let hoverCardId: string | null = null;
let hoverAnchor: HTMLElement | null = null;
let turnElapsedTimer: ReturnType<typeof setInterval> | null = null;

/** 按本地原型名查找云端胜率（精确 / 忽略大小写 / slug 化） */
function lookupArchetypeWr(name: string, map: Record<string, number>): number | undefined {
  if (!name || !map) return undefined;
  if (typeof map[name] === 'number') return map[name];
  const lower = name.toLowerCase();
  if (typeof map[lower] === 'number') return map[lower];
  const slug = lower.replace(/\s+/g, '-');
  if (typeof map[slug] === 'number') return map[slug];
  // 反向：云端 slug 含本地英文词时（如 pure-paladin ↔ Paladin）不强制猜，避免误配
  return undefined;
}
/** 上一帧 myTurn（对局中），用于回合提示音 */
let lastOverlayMyTurn = false;

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;
const deckPanel = $('#deck-panel');
const oppPanel = $('#opp-panel');
const bgPanel = $('#bg-panel');
const cardPop = $('#card-pop');

function t(key: string): string {
  return state?.i18n[key] ?? key;
}

function fmt(key: string, vars: Record<string, string | number>): string {
  let s = t(key);
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** 本地 meta 查询（CORE_ 归一化，与主进程 MetaStatsDb.get 一致） */
function metaOf(cardId: string): { wr?: number; mullKeep?: number; mullWr?: number } | undefined {
  const map = state?.metaStats;
  if (!map) return undefined;
  if (map[cardId]) return map[cardId];
  const norm = cardId.replace(/^CORE_/, '');
  if (map[norm]) return map[norm];
  const withCore = `CORE_${norm}`;
  if (map[withCore]) return map[withCore];
  return undefined;
}

/** 数值展示：去掉多余尾零 */
function metaNum(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Math.round(n * 10) / 10);
}

function tEnum(prefix: string, raw?: string): string {
  if (!raw) return '';
  return state?.i18n[`${prefix}.${raw}`] ?? raw;
}

function isArenaGameType(gt?: string): boolean {
  return gt === 'GT_ARENA' || gt === 'GT_UNDERGROUND_ARENA';
}

/** 卡组名展示：竞技场/地下竞技场 Decks.log ### 行无名字时用模式名兜底 */
function displayDeckName(name: string | undefined | null, gameType?: string, emptyFallback = ''): string {
  const trimmed = (name ?? '').trim();
  if (trimmed) return trimmed;
  if (isArenaGameType(gameType)) return tEnum('gt', gameType);
  return emptyFallback;
}

/** state.lang → 卡图 CDN 路径段 */
function artLocale(): string {
  return state?.lang === 'en-US' ? 'enUS' : 'zhCN';
}

const QUALITY_GLYPH: Record<number, string> = { 1: '★', 2: '◆', 3: '✦' };

/**
 * 超几何：牌库剩 N 张、该牌剩 r 张，抽 k 张至少抽到 1 张的概率。
 * P = 1 − C(N−r,k)/C(N,k)；N<k 时按抽完牌库计；N=0 / r=0 / k≤0 返回 0。
 */
function drawAtLeastOneProb(N: number, r: number, k: number): number {
  if (N <= 0 || r <= 0 || k <= 0) return 0;
  const kk = k > N ? N : k;
  const rr = r > N ? N : r;
  // 非目标牌不足 kk 张 → 必然抽到
  if (N - rr < kk) return 1;
  let miss = 1;
  for (let i = 0; i < kk; i++) miss *= (N - rr - i) / (N - i);
  return 1 - miss;
}

/** 累计抽到提示：「2 张内 X% · 3 张内 Y%」 */
function drawCumHint(N: number, r: number): string {
  if (N <= 0 || r <= 0) return '';
  const p2 = Math.round(drawAtLeastOneProb(N, r, 2) * 100);
  const p3 = Math.round(drawAtLeastOneProb(N, r, 3) * 100);
  return `${fmt('overlay.drawWithin', { k: 2, p: p2 })} · ${fmt('overlay.drawWithin', { k: 3, p: p3 })}`;
}

/** 费用桶：0-1 / 2 / 3 / 4 / 5 / 6 / 7+ */
const COST_BUCKETS: { label: string; min: number; max: number }[] = [
  { label: '0-1', min: 0, max: 1 },
  { label: '2', min: 2, max: 2 },
  { label: '3', min: 3, max: 3 },
  { label: '4', min: 4, max: 4 },
  { label: '5', min: 5, max: 5 },
  { label: '6', min: 6, max: 6 },
  { label: '7+', min: 7, max: 99 },
];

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
    name.title = `${opts.name}（${t(`quality.${p}`)}）`;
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

function positionPanel(panel: HTMLElement, pos: { x: number; y: number }, defX: number, defY: number): void {
  // 独立窗口单面板：由窗口本身定位，禁用绝对定位
  if (soloPanel) return;
  const x = pos.x >= 0 ? pos.x : defX;
  const y = pos.y >= 0 ? pos.y : defY;
  panel.style.left = `${Math.max(0, Math.min(x, innerWidth - 60))}px`;
  panel.style.top = `${Math.max(0, Math.min(y, innerHeight - 60))}px`;
}

function applySize(panel: HTMLElement, size: { w: number; h: number }): void {
  const w = size.w > 0 ? size.w : 280;
  panel.style.width = `${w}px`;
  // h>0：面板整体固定高（内容随之缩放）；h<=0：自动高度（随内容，CSS 上限 82vh）
  if (size.h > 0) {
    const scale = state?.settings.overlayScale ?? 1;
    const maxH = (innerHeight - panel.offsetTop) / scale;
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

/**
 * 面板为固定高度时，缩放内容区（卡牌行/字号，经 CSS 变量 --body-zoom）使其恰好填满：
 * 拉高 → 行变大铺满；压矮 → 行缩小，缩到下限后再滚动。自动高度模式则恢复 1:1。
 */
function fitBodyZoom(panel: HTMLElement, explicitH: boolean): void {
  const body = panel.querySelector('.panel-body') as HTMLElement | null;
  if (!body) return;
  if (!explicitH) {
    panel.style.removeProperty('--body-zoom');
    return;
  }
  const MIN = 0.7;
  const MAX = 2.2;
  const clampZ = (v: number): number => Math.max(MIN, Math.min(v, MAX));
  panel.style.setProperty('--body-zoom', '1');
  const natural = measureContentH(body);
  const avail = body.clientHeight;
  if (natural <= 0 || avail <= 0) {
    panel.style.removeProperty('--body-zoom');
    return;
  }
  let z = clampZ(avail / natural);
  panel.style.setProperty('--body-zoom', z.toFixed(3));
  // 内容区里仍有少量不随缩放的固定尺寸，按实际渲染结果再校正一次
  const now = measureContentH(body);
  if (now > 0 && Math.abs(now - avail) > 2) {
    z = clampZ((z * avail) / now);
    panel.style.setProperty('--body-zoom', z.toFixed(3));
  }
}

function render(): void {
  if (!state) return;
  const s = state.settings;
  document.documentElement.style.setProperty('--panel-alpha', String(s.overlayOpacity));

  // 根字号驱动面板内 em 文字缩放（布局尺寸仍用 px）
  const fontPx = `${Math.round(13 * (s.overlayFontScale ?? 1))}px`;
  deckPanel.style.fontSize = fontPx;
  oppPanel.style.fontSize = fontPx;
  if (bgPanel) bgPanel.style.fontSize = fontPx;

  if (soloPanel === 'deck' || soloPanel === 'opp') {
    // 单面板填满独立窗口：不做绝对定位 / 缩放
    const active = soloPanel === 'deck' ? deckPanel : oppPanel;
    const other = soloPanel === 'deck' ? oppPanel : deckPanel;
    other.classList.add('hidden');
    if (bgPanel) bgPanel.classList.add('hidden');
    active.classList.remove('hidden');
    active.style.transform = '';
    active.style.width = '100%';
    active.style.height = '100%';
    active.style.maxHeight = 'none';
    active.style.left = '';
    active.style.top = '';
    active.style.position = 'static';
  } else {
    const panelW = (s.overlaySizeDeck.w > 0 ? s.overlaySizeDeck.w : 280) * s.overlayScale;
    positionPanel(deckPanel, s.overlayPosDeck, innerWidth - panelW - 28, 110);
    positionPanel(oppPanel, s.overlayPosOpp, 28, 110);
    if (bgPanel) {
      positionPanel(bgPanel, s.overlayPosBg ?? { x: -1, y: -1 }, 28, 110);
      bgPanel.style.width = '280px';
      bgPanel.style.transform = `scale(${s.overlayScale})`;
    }
    applySize(deckPanel, s.overlaySizeDeck);
    applySize(oppPanel, s.overlaySizeOpp);
    deckPanel.style.transform = `scale(${s.overlayScale})`;
    oppPanel.style.transform = `scale(${s.overlayScale})`;
  }

  renderDeckPanel();
  renderOppPanel();
  renderBgPanel();
  renderHandMarks();
  if (soloPanel === 'deck' || soloPanel === 'opp') {
    const active = soloPanel === 'deck' ? deckPanel : oppPanel;
    fitBodyZoom(active, true);
  } else {
    fitBodyZoom(deckPanel, s.overlaySizeDeck.h > 0);
    fitBodyZoom(oppPanel, s.overlaySizeOpp.h > 0);
  }
  reconcileCardPop();
}

/**
 * 重渲染后维持卡牌大图弹窗：面板 body 每次重建会让原悬停行失效，
 * 若仍在悬停同一张牌就重新锚定并保持显示（对局中状态频繁广播时不再闪烁/秒消），
 * 该牌已从列表消失才隐藏。真正的鼠标移开由 mouseout 处理。
 */
function reconcileCardPop(): void {
  if (!hoverCardId || cardPop.classList.contains('hidden')) return;
  const sel = `[data-card-id="${(window.CSS?.escape ?? ((s: string) => s))(hoverCardId)}"]`;
  const row = document.querySelector(sel) as HTMLElement | null;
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
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      void window.api.toggleSecret(c.cardId);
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
  // 疲劳：下次伤害 = value+1；任一方疲劳>0 或牌库≤6 时显示
  const showFatigue = c.myFatigue > 0 || c.oppFatigue > 0 || deckLeft <= 6;
  if (showFatigue && (fatigue > 0 || deckLeft <= 6)) {
    host.append(badge(`${t('counter.fatigue')} ${fatigue + 1}`));
  }
  if (died > 0) host.append(badge(`${t('counter.died')} ${died}`));
  if (side === 'mine' && c.myCardsDrawn > 0) {
    host.append(badge(`${t('counter.drawn')} ${c.myCardsDrawn}`));
  }
  if (schools.length > 0) {
    const parts = schools.map((s) => `${tEnum('school', s.school)}×${s.count}`).join(' ');
    host.append(badge(`${t('counter.schools')} ${parts}`));
  }
}

function fillFooterThink(foot: HTMLElement): void {
  const game = state?.game;
  if (!game || (!game.inGame && !game.result)) return;
  if ((game.myThinkSec ?? 0) === 0 && (game.oppThinkSec ?? 0) === 0 && !game.inGame) return;
  const think = document.createElement('div');
  think.className = 'think-line';
  think.textContent = fmt('counter.think', {
    my: formatMmSs(game.myThinkSec ?? 0),
    opp: formatMmSs(game.oppThinkSec ?? 0),
  });
  foot.title = think.textContent;
  foot.append(think);
}

function renderDeckPanel(): void {
  if (!state) return;
  // 战棋对局：卡组面板无意义，隐藏
  if (state.bg && !soloPanel) {
    deckPanel.classList.add('hidden');
    return;
  }
  if (!soloPanel) deckPanel.classList.remove('hidden');
  const deck = state.deck;
  const game = state.game;

  $('#deck-title').textContent = displayDeckName(deck?.name, game.gameType, t('overlay.myDeck'));
  $('#deck-sub').textContent = game.myClass ? tEnum('class', game.myClass) : '';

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

  // 对手面板被关闭时，奥秘助手退而显示在卡组面板顶部
  if (state.settings.showSecrets && !state.settings.showOpponentPanel) {
    const sec = secretSection();
    if (sec) body.append(sec);
  }

  if (state.settings.showEffects) {
    const fxMine = effectsSection('mine');
    if (fxMine) body.append(fxMine);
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
    if (state.settings.showCounters) renderCounters('deck-counters', 'mine');
    else {
      const host = document.getElementById('deck-counters');
      if (host) host.innerHTML = '';
    }
    const footEmpty = $('#deck-footer');
    footEmpty.innerHTML = '';
    if (state.settings.showTimer) fillFooterThink(footEmpty);
    return;
  }

  const stats = drawStatsSection(deck);
  if (stats) body.append(stats);

  const N = deck.totalRemaining;
  const total = deck.cards.reduce((sum, c) => sum + c.remaining, 0);
  // 调度阶段：对局中且回合 ≤1（换牌/起手揭示期）
  const mullPhase = !!(state.game.inGame && state.game.turn <= 1);
  for (const c of deck.cards) {
    const pct = state.game.inGame && c.remaining > 0 && total > 0 ? `${Math.round((c.remaining / total) * 100)}%` : '';
    let pctTitle = state.game.inGame && c.remaining > 0 && N > 0 ? drawCumHint(N, c.remaining) : undefined;
    const meta = metaOf(c.cardId);
    if (meta?.wr != null) {
      const wrHint = fmt('meta.wr', { wr: metaNum(meta.wr) });
      pctTitle = pctTitle ? `${pctTitle}\n${wrHint}` : wrHint;
    }
    let mullKeepBadge: string | undefined;
    let mullKeepTitle: string | undefined;
    let mullKeepTone: 'high' | 'mid' | 'low' | undefined;
    if (mullPhase && meta?.mullKeep != null) {
      const k = meta.mullKeep;
      mullKeepBadge = `${metaNum(k)}%`;
      mullKeepTitle = fmt('meta.keep', {
        mullKeep: metaNum(k),
        mullWr: meta.mullWr != null ? metaNum(meta.mullWr) : '—',
      });
      mullKeepTone = k >= 55 ? 'high' : k <= 45 ? 'low' : 'mid';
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
  if (state.settings.showCounters) renderCounters('deck-counters', 'mine');
  else {
    const host = document.getElementById('deck-counters');
    if (host) host.innerHTML = '';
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
function renderHandMarks(): void {
  const strip = document.getElementById('hand-marks');
  if (!strip || !state) return;
  const s = state.settings;
  const hand = state.opp.hand ?? [];
  const show = !soloPanel && s.overlayEnabled && s.showOppHandMarks && state.game.inGame && hand.length > 0;
  strip.classList.toggle('hidden', !show);
  if (!show) return;
  strip.innerHTML = '';
  for (const c of hand) strip.append(buildHandChip(c));
  // 默认位置：顶部中央（对准对手手牌扇形），可拖动校准
  const w = strip.offsetWidth || hand.length * 30;
  positionPanel(strip as HTMLElement, s.overlayPosHandMarks ?? { x: -1, y: -1 }, Math.max(0, (innerWidth - w) / 2), 6);
  (strip as HTMLElement).style.transform = `scale(${s.overlayScale})`;
}

function renderOppPanel(): void {
  if (!state) return;
  const s = state.settings;
  const opp = state.opp;
  // 独立对手窗口始终显示本面板；全屏模式仍尊重 showOpponentPanel
  if (soloPanel === 'opp') {
    oppPanel.classList.remove('hidden');
  } else if (soloPanel === 'deck') {
    return;
  } else {
    oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
    if (!s.showOpponentPanel) return;
  }

  $('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : '';
  const parts = [klass, name].filter(Boolean);
  if (opp.archetype) {
    const label = `${fmt('overlay.archetype', { name: opp.archetype.name })}（${opp.archetype.matchedCount}）`;
    parts.push(label);
  }
  if (opp.history) {
    parts.push(`⚔ ${fmt('overlay.rematch', { w: opp.history.wins, l: opp.history.losses })}`);
  }
  const oppSub = $('#opp-sub');
  oppSub.textContent = parts.join(' · ');
  // 云端原型环境胜率 → title（按英文 slug / 本地名双向尝试）
  oppSub.removeAttribute('title');
  if (opp.archetype && state.cloud?.archetypes) {
    const wr = lookupArchetypeWr(opp.archetype.name, state.cloud.archetypes);
    if (wr != null) {
      oppSub.title = fmt('cloud.archetypeWr', { n: wr.toFixed(1) });
    }
  }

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
    body.append(sep);
    const alive = opp.deck.filter((c) => c.remaining > 0);
    const gone = opp.deck.filter((c) => c.remaining === 0);
    for (const c of [...alive, ...gone]) {
      body.append(
        mkRow({
          cost: c.cost,
          name: c.name,
          right: `×${c.remaining}`,
          cardId: c.cardId,
          rarity: c.rarity,
          depleted: c.remaining === 0,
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
  if (s.showCounters) renderCounters('opp-counters', 'opp');
  else {
    const host = document.getElementById('opp-counters');
    if (host) host.innerHTML = '';
  }
  $('#opp-footer').innerHTML = '';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.hand')} ${opp.handSize}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.deck')} ${opp.deckCount}`;
  $('#opp-footer').append(left, right);
}

/** 酒馆战棋英雄面板 */
function renderBgPanel(): void {
  if (!bgPanel || !state) return;
  if (soloPanel) {
    bgPanel.classList.add('hidden');
    return;
  }
  const bg = state.bg;
  const show = !!bg && state.settings.showBgPanel !== false;
  bgPanel.classList.toggle('hidden', !show);
  if (!show || !bg) return;

  $('#bg-title').textContent = t('overlay.bgTitle');
  $('#bg-sub').textContent = '';
  const body = $('#bg-body');
  body.innerHTML = '';

  // 头部下方：异常 / 饰品 / 本局种族（无数据不渲染）
  renderBgEnvRow(body, bg);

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
    // Firestone 公开场均（设置开启且有数据时）
    const avg = h.avgPlace ?? h.cloudAvgPlace;
    const top4 = h.top4Pct ?? h.cloudTop4;
    if (avg != null && Number.isFinite(avg)) {
      const cloud = document.createElement('span');
      cloud.className = 'bg-cloud-avg';
      cloud.textContent = fmt('cloud.avgPlace', { n: avg.toFixed(2) });
      if (top4 != null) cloud.title = fmt('cloud.top4', { n: top4.toFixed(1) });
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
          turnHead.textContent = fmt('bg.turnLabel', { n: snap.turn });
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
      row.addEventListener('mouseenter', () => board.classList.remove('hidden'));
      row.addEventListener('mouseleave', () => board.classList.add('hidden'));
      body.append(row, board);
    } else {
      body.append(row);
    }
  }

  // 可折叠「上次战斗」双方快照
  renderBgLastCombatSection(body);
  // 可折叠「随从池」浏览器（纯卡牌库）
  renderBgPoolSection(body);
}

/** 战棋环境信息：异常名（悬停大图）+ 饰品小行 + 种族 chips；无数据不渲染 */
function renderBgEnvRow(body: HTMLElement, bg: BgVM): void {
  const hasAnomaly = !!bg.anomaly;
  const hasTrinkets = !!(bg.myTrinkets && bg.myTrinkets.length > 0);
  const hasRaces = !!(bg.seenRaces && bg.seenRaces.length > 0);
  if (!hasAnomaly && !hasTrinkets && !hasRaces) return;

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

  body.append(env);
}

/** 挑选下个对手 / 最近对手的最新 boards 条目 */
function pickOppCombatBoard(bg: BgVM): { turn: number; cards: BgBoardCardVM[]; label: string } | null {
  const next = bg.heroes.find((h) => h.isNextOpponent);
  const withBoards = bg.heroes
    .filter((h) => h.boards && h.boards.length > 0)
    .map((h) => {
      const latest = [...h.boards!].sort((a, b) => b.turn - a.turn)[0];
      return { hero: h, latest };
    })
    .sort((a, b) => b.latest.turn - a.latest.turn);
  const pick =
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

function bgTierFromHeroes(bg: BgVM, mine: boolean): number {
  if (bg.simTiers) return mine ? bg.simTiers.mine : bg.simTiers.opp;
  if (mine) {
    const me = bg.heroes.find((h) => !h.isNextOpponent && h.techLevel != null);
    return me?.techLevel && me.techLevel > 0 ? me.techLevel : 1;
  }
  const opp = bg.heroes.find((h) => h.isNextOpponent);
  return opp?.techLevel && opp.techLevel > 0 ? opp.techLevel : 1;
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
    windfury: c.windfury,
    reborn: c.reborn,
  }));
}

async function rerunBgResim(bg: BgVM, oppCards: BgBoardCardVM[]): Promise<void> {
  if (!bgResimMine?.length || !oppCards.length || !window.api.simulateBgBattle) return;
  try {
    const r = await window.api.simulateBgBattle({
      mine: toSimPayload(bgResimMine),
      opp: toSimPayload(oppCards),
      myTier: bgTierFromHeroes(bg, true),
      oppTier: bgTierFromHeroes(bg, false),
    });
    bgResimOdds = r;
    renderBgPanel();
  } catch {
    // IPC 失败时保持原百分比
  }
}

/** 可折叠「上次战斗」：我方 myCombatBoard + 对手最新 boards + 胜率估算 / 重摆 */
function renderBgLastCombatSection(body: HTMLElement): void {
  if (!state?.bg) return;
  const bg = state.bg;
  const mine = bg.myCombatBoard;
  const opp = pickOppCombatBoard(bg);
  if (!mine && !opp) return;

  const wrap = document.createElement('div');
  wrap.className = 'bg-combat-block';

  const head = document.createElement('div');
  head.className = 'sep bg-combat-head';
  head.style.cursor = 'pointer';
  const odds = bgResimMode && bgResimOdds ? bgResimOdds : bg.simResult;
  let headText = `${bgCombatCollapsed ? '▸' : '▾'} ${t('bg.lastCombat')}`;
  if (odds && state.settings.showBgSim !== false) {
    const simKey = odds.engine === 'pro' ? 'bg.simPro' : 'bg.simEstimate';
    headText += ' · ' + fmt(simKey, { w: odds.win, t: odds.tie, l: odds.loss });
  }
  head.textContent = headText;
  head.title = t('bg.simNote');
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgCombatCollapsed = !bgCombatCollapsed;
    renderBgPanel();
  });
  wrap.append(head);

  // 重摆按钮（有我方阵容且开启模拟时）
  if (
    !bgCombatCollapsed &&
    mine?.cards.length &&
    opp?.cards.length &&
    state.settings.showBgSim !== false
  ) {
    const tools = document.createElement('div');
    tools.className = 'bg-combat-tools';
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'bg-resim-btn';
    btn.textContent = bgResimMode ? t('bg.resimDone') : t('bg.resim');
    btn.title = t('bg.simNote');
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      if (bgResimMode) {
        bgResimMode = false;
        bgResimMine = null;
        bgResimOdds = null;
        renderBgPanel();
      } else {
        bgResimMode = true;
        bgCombatCollapsed = false;
        bgResimMine = mine.cards.map((c) => ({ ...c }));
        bgResimOdds = bg.simResult ? { ...bg.simResult } : null;
        renderBgPanel();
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
        snap && snap.turn > 0 ? `${title} · ${fmt('bg.turnLabel', { n: snap.turn })}` : title;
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
              renderBgPanel();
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
              renderBgPanel();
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
      mkCol(opp ? `${t('bg.oppBoard')} · ${opp.label}` : t('bg.oppBoard'), opp),
    );
    wrap.append(cols);
  }

  body.append(wrap);
}

/** 战棋随从池：种族 chips + 按酒馆等级分组列表 */
function renderBgPoolSection(body: HTMLElement): void {
  if (!state?.bgPool) return;
  const pool = state.bgPool;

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
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    bgPoolCollapsed = !bgPoolCollapsed;
    renderBgPanel();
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
      renderBgPanel();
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
        renderBgPanel();
      });
      chips.append(chip);
    }
    wrap.append(chips);

    for (const group of pool.tiers) {
      const minions =
        selected == null
          ? group.minions
          : group.minions.filter((m) => m.races.includes(selected));
      if (minions.length === 0) continue;

      const tierHead = document.createElement('div');
      tierHead.className = 'sep bg-pool-tier';
      tierHead.textContent = fmt('bg.tier', { n: group.tier });
      wrap.append(tierHead);

      for (const m of minions) {
        // gem 显示酒馆等级（战棋随从 cost 多为 0）
        wrap.append(
          mkRow({
            cost: group.tier,
            name: m.name,
            right: '',
            cardId: m.cardId,
          }),
        );
      }
    }
  }

  body.append(wrap);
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

/**
 * 把弹窗内容压进视口高度：弹窗鼠标穿透无法滚动，故超高时
 * 先把相关卡网格切成双列，再从尾部逐行裁掉并累加到「还有 N 张」提示。
 */
function fitPopToViewport(): void {
  const limit = innerHeight - 16;
  if (cardPop.offsetHeight <= limit) return;
  // 1) 所有相关卡网格切双列（行数减半）
  cardPop.querySelectorAll('.pop-rel-grid:not(.two-col)').forEach((g) => g.classList.add('two-col'));
  if (cardPop.offsetHeight <= limit) return;
  // 2) 仍超高：从最后一个网格尾部逐行删，计入 more 提示
  const grids = [...cardPop.querySelectorAll('.pop-rel-grid')] as HTMLElement[];
  let trimmed = 0;
  for (let gi = grids.length - 1; gi >= 0 && cardPop.offsetHeight > limit; gi--) {
    const grid = grids[gi];
    while (grid.lastElementChild && cardPop.offsetHeight > limit) {
      grid.removeChild(grid.lastElementChild);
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

/** 对局动态关联区块：备牌区内容（ETC/千变机甲）或"受影响的牌"（神秘访客） */
function dynamicSection(det: CardDetailVM): HTMLElement | null {
  const dyn = det.dynamic;
  if (!dyn || (dyn.cards.length === 0 && !(dyn.unknownCount && dyn.unknownCount > 0))) return null;
  const wrap = document.createElement('div');
  wrap.className = 'pop-related-wrap';
  const title = dyn.kind === 'sideboard' ? t('pop.sideboard') : t('pop.affected');
  wrap.append(...popRelGroup(title, dyn.cards.slice(0, POP_REL_MAX), dyn.cards.length > 8));
  if (dyn.unknownCount && dyn.unknownCount > 0) {
    const u = document.createElement('div');
    u.className = 'pop-rel-more';
    u.textContent = fmt('pop.affectedUnknown', { n: dyn.unknownCount });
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
  img.src = `https://art.hearthstonejson.com/v1/render/latest/${artLocale()}/256x/${encodeURIComponent(cardId)}.png`;
  img.alt = rowName;
  // 卡图异步加载：加载完尺寸才确定，需重新按视口裁剪+定位（否则加载前测得偏矮而溢出）
  img.onload = () => {
    if (hoverCardId === cardId && hoverAnchor) positionPop(hoverAnchor);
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
    line.textContent = fmt('meta.line', {
      wr: meta.wr != null ? metaNum(meta.wr) : '—',
      mullKeep: meta.mullKeep != null ? metaNum(meta.mullKeep) : '—',
    });
    cardPop.append(line);
  }
  positionPop(anchor);
}

function bindCardHover(container: HTMLElement): void {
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
    // 移入另一张带 cardId 的行时由对方 mouseover 接管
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

function bindDrag(panel: HTMLElement, key: DragPosKey): void {
  // 独立窗口用标题栏拖动窗口本身（-webkit-app-region），禁用面板绝对拖拽
  if (soloPanel) return;
  // 无标题栏的元素（如手牌标记条）整体可拖
  const header = (panel.querySelector('.panel-header') as HTMLElement) ?? panel;
  header.addEventListener('mousedown', (e) => {
    e.preventDefault();
    drag = { el: panel, key, dx: e.clientX - panel.offsetLeft, dy: e.clientY - panel.offsetTop };
  });
}

function bindResize(panel: HTMLElement, key: 'overlaySizeDeck' | 'overlaySizeOpp'): void {
  const grip = document.createElement('div');
  grip.className = 'resize-grip';
  grip.addEventListener('mousedown', (e) => {
    e.preventDefault();
    e.stopPropagation();
    resize = {
      el: panel,
      key,
      startX: e.clientX,
      startY: e.clientY,
      startW: panel.offsetWidth,
      startH: panel.offsetHeight,
      hTouched: false,
      fixedH: panel.style.height !== '',
    };
  });
  panel.append(grip);
}

document.addEventListener('mousemove', (e) => {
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
  const el = document.elementFromPoint(e.clientX, e.clientY);
  // 可交互元素必须在 .panel 内；#card-pop 为 pointer-events:none
  setIgnore(!el?.closest('.panel'));
});

document.addEventListener('mouseup', () => {
  if (drag) {
    const { el, key } = drag;
    drag = null;
    void window.api.setSetting({ [key]: { x: el.offsetLeft, y: el.offsetTop } } as Partial<AppSettings>);
    return;
  }
  if (resize) {
    const { el, key, hTouched } = resize;
    resize = null;
    const w = Math.max(220, Math.min(el.offsetWidth, 420));
    const prev = key === 'overlaySizeDeck' ? state?.settings.overlaySizeDeck : state?.settings.overlaySizeOpp;
    const h = hTouched ? Math.max(160, el.offsetHeight) : (prev?.h ?? -1);
    void window.api.setSetting({ [key]: { w, h } } as Partial<AppSettings>);
  }
});

document.addEventListener('mouseleave', () => setIgnore(true));

async function main(): Promise<void> {
  // 单面板独立窗口：隐藏另一侧，标题栏可拖动窗口
  if (soloPanel === 'deck' || soloPanel === 'opp') {
    document.body.classList.add('solo-panel');
    if (soloPanel === 'deck') oppPanel.classList.add('hidden');
    else deckPanel.classList.add('hidden');
  }
  state = await window.api.getState();
  lastOverlayMyTurn = !!(state.game.inGame && state.game.myTurn);
  bindDrag(deckPanel, 'overlayPosDeck');
  bindDrag(oppPanel, 'overlayPosOpp');
  if (bgPanel) bindDrag(bgPanel, 'overlayPosBg');
  const handMarks = document.getElementById('hand-marks');
  if (handMarks) {
    bindDrag(handMarks, 'overlayPosHandMarks');
    bindCardHover(handMarks);
  }
  // 独立窗口由 OS 缩放，不再绑面板内拉伸把手
  if (!soloPanel) {
    bindResize(deckPanel, 'overlaySizeDeck');
    bindResize(oppPanel, 'overlaySizeOpp');
  }
  bindCardHover($('#deck-body'));
  bindCardHover($('#opp-body'));
  if (bgPanel) bindCardHover($('#bg-body'));
  ensureTurnElapsedTimer();
  render();
  window.api.onState((s) => {
    const prevTurn = lastOverlayMyTurn;
    state = s;
    const myTurn = !!(s.game.inGame && s.game.myTurn);
    if (s.settings.turnSound && myTurn && !prevTurn) playTurnChime();
    lastOverlayMyTurn = myTurn;
    render();
    updateTurnElapsed();
  });
}

/** WebAudio 两声提示：880Hz / 1320Hz 各 120ms，音量随设置（默认 0.5） */
function playTurnChime(): void {
  try {
    const vol = Math.min(1, Math.max(0.05, state?.settings.turnSoundVolume ?? 0.5));
    const Ctx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    const ctx = new Ctx();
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
    window.setTimeout(() => {
      void ctx.close();
    }, 500);
  } catch {
    /* 音频失败静默 */
  }
}

void main();
