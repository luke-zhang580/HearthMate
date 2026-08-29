/**
 * 主窗收藏 / 组卡器。
 */
import { currentState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { mkCurveChart, reloadDeckLib } from './appDeckLib.js';
import { contentFp as contentFpWith } from './shared/schedule.js';
import { fillSelect } from './shared/dom.js';
import { tEnum } from './shared/format.js';

export interface AppBuilderHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
}

let ui: AppBuilderHost;

export function initAppBuilder(h: AppBuilderHost): void {
  ui = h;
}

function liveState(): AppState | null {
  return currentState();
}

function contentFp(slice: unknown): string {
  return contentFpWith(slice, () => `err:${Date.now()}`);
}

type BuilderCard = { cardId: string; name: string; cost: number; dbfId: number; count: number };
const builderCards: BuilderCard[] = [];
let collectionCache: Awaited<ReturnType<MainApi['getCollection']>> | null = null;
let collectionFp = '';

export async function renderCollection(force = false): Promise<void> {
  const host = document.getElementById('collection-list');
  const meta = document.getElementById('collection-meta');
  if (!host || !meta) return;
  if (force || !collectionCache) {
    collectionCache = await ui.api.getCollection();
  }
  const q = (document.getElementById('collection-search') as HTMLInputElement | null)?.value
    .trim()
    .toLowerCase();
  const klass =
    (document.getElementById('collection-class') as HTMLSelectElement | null)?.value ?? '';
  const rarity =
    (document.getElementById('collection-rarity') as HTMLSelectElement | null)?.value ?? '';
  const type =
    (document.getElementById('collection-type') as HTMLSelectElement | null)?.value ?? '';
  const fp = contentFp({
    lang: liveState()?.lang,
    data: collectionCache,
    q: q ?? '',
    klass,
    rarity,
    type,
  });
  if (!force && fp === collectionFp) return;
  collectionFp = fp;
  const data = collectionCache;
  const classSel = document.getElementById('collection-class') as HTMLSelectElement | null;
  if (classSel) {
    const classes = [
      ...new Set(data.cards.map((c) => c.cardClass).filter((v): v is string => !!v)),
    ].sort();
    fillSelect(
      classSel,
      [
        { value: '', label: t('matches.filter.all') },
        ...classes.map((v) => ({ value: v, label: tEnum('class', v) })),
      ],
      klass,
    );
  }
  const raritySel = document.getElementById('collection-rarity') as HTMLSelectElement | null;
  if (raritySel) {
    fillSelect(
      raritySel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'COMMON', label: t('analysis.rarity.common') },
        { value: 'RARE', label: t('analysis.rarity.rare') },
        { value: 'EPIC', label: t('analysis.rarity.epic') },
        { value: 'LEGENDARY', label: t('analysis.rarity.legendary') },
      ],
      rarity,
    );
  }
  const typeSel = document.getElementById('collection-type') as HTMLSelectElement | null;
  if (typeSel) {
    fillSelect(
      typeSel,
      [
        { value: '', label: t('matches.filter.all') },
        { value: 'MINION', label: t('analysis.minion') },
        { value: 'SPELL', label: t('analysis.spell') },
        { value: 'WEAPON', label: t('analysis.weapon') },
        { value: 'LOCATION', label: t('analysis.location') },
      ],
      type,
    );
  }
  const rarityBucket = (raw?: string): string => {
    const u = (raw ?? '').toUpperCase();
    return u === 'FREE' ? 'COMMON' : u;
  };
  const cards = data.cards.filter((c) => {
    if (q && !c.name.toLowerCase().includes(q) && !c.cardId.toLowerCase().includes(q)) return false;
    if (klass && c.cardClass !== klass) return false;
    if (rarity && rarityBucket(c.rarity) !== rarity) return false;
    if (type && (c.type ?? '').toUpperCase() !== type) return false;
    return true;
  });
  meta.textContent = fmt('collection.meta', {
    decks: data.deckCount,
    matches: data.matchCount,
    n: cards.length,
  });
  host.innerHTML = '';
  // 渲染上限：卡牌履历过滤后仍可能上千行，一次性建 DOM 影响性能；超出提示细化筛选
  const CARD_LEDGER_RENDER_CAP = 300;
  const shown = cards.slice(0, CARD_LEDGER_RENDER_CAP);
  for (const c of shown) {
    const row = document.createElement('div');
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    row.textContent = `${c.cost} ${c.name} · ${fmt('collection.counts', { decks: c.fromDecks, matches: c.fromMatches })}`;
    host.append(row);
  }
  if (cards.length > shown.length) {
    const more = document.createElement('div');
    more.className = 'card-row card-ledger-more';
    more.textContent = fmt('collection.more', { n: cards.length - shown.length });
    host.append(more);
  }
}

function builderTotal(): number {
  return builderCards.reduce((s, c) => s + c.count, 0);
}

function renderBuilderList(): void {
  const host = document.getElementById('builder-list');
  if (!host) return;
  host.innerHTML = '';
  for (const c of builderCards) {
    const row = document.createElement('div');
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    row.textContent = `${c.cost} ${c.name} ×${c.count}`;
    const minus = document.createElement('button');
    minus.type = 'button';
    minus.className = 'btn ghost';
    minus.textContent = '−';
    minus.addEventListener('click', () => {
      c.count -= 1;
      if (c.count <= 0) {
        const i = builderCards.indexOf(c);
        if (i >= 0) builderCards.splice(i, 1);
      }
      renderBuilderList();
    });
    row.append(minus);
    host.append(row);
  }
  const meta = document.getElementById('builder-meta');
  if (meta) {
    meta.innerHTML = '';
    const n = builderTotal();
    const count = document.createElement('div');
    count.className = 'hint';
    count.textContent = fmt('builder.count', { n, cap: 30 });
    meta.append(count);
    const curve = [0, 0, 0, 0, 0, 0, 0, 0];
    for (const c of builderCards) {
      const bucket = !Number.isFinite(c.cost) || c.cost < 0 ? 0 : Math.min(7, Math.floor(c.cost));
      curve[bucket] += c.count;
    }
    if (n > 0) meta.append(mkCurveChart(curve, 'analysis.curve'));
  }
}

const BUILDER_HERO_ID: Record<string, string> = {
  WARRIOR: 'HERO_01',
  SHAMAN: 'HERO_02',
  ROGUE: 'HERO_03',
  PALADIN: 'HERO_04',
  HUNTER: 'HERO_05',
  DRUID: 'HERO_06',
  WARLOCK: 'HERO_07',
  MAGE: 'HERO_08',
  PRIEST: 'HERO_09',
  DEMONHUNTER: 'HERO_10',
  DEATHKNIGHT: 'HERO_11',
};

export function fillBuilderHeroSelect(): void {
  const sel = document.getElementById('builder-hero') as HTMLSelectElement | null;
  if (!sel) return;
  const keep = sel.value || liveState()?.game.myClass || '';
  fillSelect(
    sel,
    Object.keys(BUILDER_HERO_ID).map((k) => ({ value: k, label: tEnum('class', k) })),
    keep,
  );
}

function builderMaxCopies(rarity: string | undefined): number {
  return (rarity ?? '').toUpperCase() === 'LEGENDARY' ? 1 : 2;
}

async function heroDbfForBuilder(): Promise<number | undefined> {
  const klass = (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value;
  const st = liveState();
  if (klass && st?.game.myClass === klass && st.deck?.heroDbf) return st.deck.heroDbf;
  const id = klass ? BUILDER_HERO_ID[klass] : undefined;
  if (id) {
    const hits = await ui.api.searchCards(id);
    const hit = hits.find((h) => h.cardId === id);
    if (hit?.dbfId) return hit.dbfId;
  }
  return liveState()?.deck?.heroDbf;
}

async function runBuilderSearch(): Promise<void> {
  const results = document.getElementById('builder-results');
  if (!results) return;
  const query =
    (document.getElementById('builder-search') as HTMLInputElement | null)?.value.trim() ?? '';
  const cardClass =
    (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
  const rarity =
    (document.getElementById('builder-rarity') as HTMLSelectElement | null)?.value ?? '';
  const type = (document.getElementById('builder-type') as HTMLSelectElement | null)?.value ?? '';
  const cost = (document.getElementById('builder-cost') as HTMLSelectElement | null)?.value ?? '';
  results.innerHTML = '';
  if (query.length < 2 && !cardClass) return;
  const hits = await ui.api.searchCards({ query, cardClass, rarity, type, cost });
  for (const c of hits) {
    if (!c.dbfId) continue;
    const row = document.createElement('button');
    row.type = 'button';
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    const klass = c.cardClass ? tEnum('class', c.cardClass) : '';
    row.textContent = [String(c.cost), c.name, klass].filter(Boolean).join(' ');
    row.addEventListener('click', () => {
      const cap = builderMaxCopies(c.rarity);
      const exist = builderCards.find((x) => x.dbfId === c.dbfId);
      if (exist) exist.count = Math.min(cap, exist.count + 1);
      else
        builderCards.push({
          cardId: c.cardId,
          name: c.name,
          cost: c.cost,
          dbfId: c.dbfId!,
          count: 1,
        });
      renderBuilderList();
    });
    results.append(row);
  }
}

export function bindBuilderEvents(): void {
  fillBuilderHeroSelect();
  const search = document.getElementById('builder-search') as HTMLInputElement | null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      void runBuilderSearch();
    }, 200);
  };
  search?.addEventListener('input', schedule);
  for (const id of ['#builder-hero', '#builder-type', '#builder-rarity', '#builder-cost']) {
    document.querySelector(id)?.addEventListener('change', () => {
      void runBuilderSearch();
    });
  }
  const encode = async (): Promise<string | undefined> => {
    const msg = document.getElementById('builder-msg');
    const hero = await heroDbfForBuilder();
    if (!hero || !builderCards.length) {
      if (msg) msg.textContent = t('builder.needCards');
      return undefined;
    }
    const format =
      Number((document.getElementById('builder-format') as HTMLSelectElement | null)?.value) || 2;
    const res = await ui.api.encodeDeck({
      format,
      heroes: [hero],
      cards: builderCards.map((c) => [c.dbfId, c.count]),
    });
    const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
    if (res.ok && res.code && ta) {
      ta.value = res.code;
      if (msg) msg.textContent = t('builder.encoded');
      return res.code;
    }
    if (msg) msg.textContent = t('builder.encodeFail');
    return undefined;
  };
  document.getElementById('btn-builder-encode')?.addEventListener('click', () => {
    void encode();
  });
  document.getElementById('btn-builder-save')?.addEventListener('click', async () => {
    const msg = document.getElementById('builder-msg');
    const code = await encode();
    if (!code) return;
    const klass =
      (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
    const name = tEnum('class', klass) || t('builder.title');
    const saved = await ui.api.deckLibSave({ name, code, tags: [], notes: '' });
    if (msg) msg.textContent = saved.ok ? t('builder.saved') : t('builder.saveFail');
    if (saved.ok) void reloadDeckLib();
  });
  document.getElementById('btn-builder-copy')?.addEventListener('click', async () => {
    const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
    if (!ta?.value) return;
    try {
      await navigator.clipboard.writeText(ta.value);
    } catch {
      /* ignore */
    }
  });
  const collectionSearch = document.getElementById('collection-search');
  let collectionTimer: ReturnType<typeof setTimeout> | null = null;
  collectionSearch?.addEventListener('input', () => {
    if (collectionTimer) clearTimeout(collectionTimer);
    collectionTimer = setTimeout(() => {
      collectionFp = '';
      void renderCollection();
    }, 200);
  });
  document.getElementById('collection-class')?.addEventListener('change', () => {
    collectionFp = '';
    void renderCollection();
  });
  document.getElementById('collection-rarity')?.addEventListener('change', () => {
    collectionFp = '';
    void renderCollection();
  });
  document.getElementById('collection-type')?.addEventListener('change', () => {
    collectionFp = '';
    void renderCollection();
  });
}

function heroDbfFromCurrentDeck(): number | undefined {
  return liveState()?.deck?.heroDbf;
}

/** 设置页：语言、data-setting 驱动的声明式绑定、HTTP 浏览器源与复位按钮 */
