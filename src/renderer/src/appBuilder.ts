/**
 * 主窗组卡器。
 */
import { currentState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { mkCurveChart, reloadDeckLib } from './appDeckLib.js';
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

type BuilderCard = { cardId: string; name: string; cost: number; dbfId: number; count: number };
const builderCards: BuilderCard[] = [];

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

let builderSearchSeq = 0;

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
  const seq = ++builderSearchSeq;
  if (query.length < 2 && !cardClass) {
    results.innerHTML = '';
    return;
  }
  const hits = await ui.api.searchCards({ query, cardClass, rarity, type, cost });
  if (seq !== builderSearchSeq) return;
  results.innerHTML = '';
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
    const msg = document.getElementById('builder-msg');
    if (!ta?.value) return;
    try {
      await navigator.clipboard.writeText(ta.value);
      if (msg) msg.textContent = t('settings.httpOverlay.copied');
    } catch {
      if (msg) msg.textContent = t('settings.httpOverlay.copyFailed');
    }
  });
}
