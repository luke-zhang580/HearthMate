/**
 * 主窗组卡器。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt } from './shared/i18n.js';
import { mkCurveChart, reloadDeckLib } from './appDeckLib.js';
import { fillSelect, onAsync } from './shared/dom.js';
import { tEnum } from './shared/format.js';
import { picksToCurve } from '../../shared/curve.js';
import {
  DECK_MAX_SIZE,
  builderCanAdd,
  builderCanEncode,
  builderCapFor,
  builderDraftProblems,
  builderEncodeProblem,
  builderIsLegalDeck,
  builderMaxCopies,
  builderStandardSetsStaleVisible,
  builderTotal as builderTotalOf,
} from '../../shared/deckBuilder.js';

export interface AppBuilderHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
}

let ui: AppBuilderHost;

export function initAppBuilder(h: AppBuilderHost): void {
  ui = h;
}

type BuilderCard = {
  cardId: string;
  name: string;
  cost: number;
  dbfId: number;
  count: number;
  cardClass?: string;
  rarity?: string;
};
const builderCards: BuilderCard[] = [];
let builderDraftRev = 0;
let builderCodeRev = -1;

function builderTotal(): number {
  return builderTotalOf(builderCards);
}

function setBuilderMsg(text: string): void {
  const msg = document.getElementById('builder-msg');
  if (msg) msg.textContent = text;
}

/** 组卡器行：.gem 费用 + .name 卡名子节点（悬停弹层卡图失败时回退读取，R-23） */
function builderRowBody(row: HTMLElement, cost: number, name: string, suffix = ''): void {
  row.replaceChildren();
  const gem = document.createElement('span');
  gem.className = 'gem';
  gem.textContent = String(cost);
  const nameEl = document.createElement('span');
  nameEl.className = 'name';
  nameEl.textContent = suffix ? `${name} ${suffix}` : name;
  nameEl.title = name;
  row.dataset.cardName = name;
  row.dataset.cardCost = String(cost);
  row.append(gem, nameEl);
}

function renderBuilderList(): void {
  const host = document.getElementById('builder-list');
  if (!host) return;
  host.innerHTML = '';
  for (const c of builderCards) {
    const row = document.createElement('div');
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    builderRowBody(row, c.cost, c.name, `×${c.count}`);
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
      invalidateBuilderCode();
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
    // 分母随总量：≤30 标准卡组，超过按 40 张（雷纳索尔）；硬上限 DECK_MAX_SIZE（R-11）
    count.textContent = fmt('builder.count', { n, cap: builderCapFor(n) });
    meta.append(count);
    // 每张按 count 展开进曲线（与 analyzeDeck.curve 同桶）
    const expanded = builderCards.flatMap((c) => Array.from({ length: c.count }, () => c));
    if (n > 0) meta.append(mkCurveChart(picksToCurve(expanded), 'analysis.curve'));
  }
}

const BUILDER_CLASSES = [
  'WARRIOR',
  'SHAMAN',
  'ROGUE',
  'PALADIN',
  'HUNTER',
  'DRUID',
  'WARLOCK',
  'MAGE',
  'PRIEST',
  'DEMONHUNTER',
  'DEATHKNIGHT',
] as const;

function invalidateBuilderCode(): void {
  builderDraftRev++;
  const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
  if (ta) ta.value = '';
}

export function fillBuilderHeroSelect(): void {
  const sel = document.getElementById('builder-hero') as HTMLSelectElement | null;
  if (!sel) return;
  const keep = sel.value || liveState()?.game.myClass || '';
  fillSelect(
    sel,
    BUILDER_CLASSES.map((k) => ({ value: k, label: tEnum('class', k) })),
    keep,
  );
}

async function heroDbfForBuilder(): Promise<{ dbfId?: number; error?: string }> {
  const klass = (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value;
  if (!klass) return { error: 'no-class' };
  try {
    const res = await ui.api.heroDbfForClass(klass);
    if (res.ok && res.dbfId) return { dbfId: res.dbfId };
    return { error: res.error ?? 'hero-missing' };
  } catch {
    return { error: 'hero-missing' };
  }
}

function builderHeroClass(): string {
  return (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
}

function builderFormat(): number {
  return (
    Number((document.getElementById('builder-format') as HTMLSelectElement | null)?.value) || 2
  );
}

/**
 * 「标准过滤表可能已过期」提示（X-07）：格式为标准且卡牌库哨兵 degraded 时显示；
 * 文案走 data-i18n，这里只管显隐。state 推送（renderActivePanels）与格式切换都会调到。
 */
export function renderBuilderStandardStaleHint(): void {
  const hint = document.getElementById('builder-standard-stale');
  if (!hint) return;
  hint.classList.toggle(
    'hidden',
    !builderStandardSetsStaleVisible(builderFormat(), liveState()?.hs.cardSetsDegraded),
  );
}

function applyBuilderStatus(): void {
  const problems = builderDraftProblems(builderCards, builderHeroClass());
  if (!problems.length) return;
  if (problems.includes('classConflict')) setBuilderMsg(t('builder.classConflict'));
}

let builderSearchSeq = 0;

async function runBuilderSearch(): Promise<void> {
  const results = document.getElementById('builder-results');
  if (!results) return;
  const query =
    (document.getElementById('builder-search') as HTMLInputElement | null)?.value.trim() ?? '';
  const cardClass = builderHeroClass();
  const rarity =
    (document.getElementById('builder-rarity') as HTMLSelectElement | null)?.value ?? '';
  const type = (document.getElementById('builder-type') as HTMLSelectElement | null)?.value ?? '';
  const cost = (document.getElementById('builder-cost') as HTMLSelectElement | null)?.value ?? '';
  const format = builderFormat();
  const seq = ++builderSearchSeq;
  if (query.length < 2 && !cardClass) {
    results.innerHTML = '';
    return;
  }
  let hits: Awaited<ReturnType<MainApi['searchCards']>>;
  try {
    hits = await ui.api.searchCards({ query, cardClass, rarity, type, cost, format });
  } catch {
    if (seq === builderSearchSeq) setBuilderMsg(t('builder.searchFailed'));
    return;
  }
  if (seq !== builderSearchSeq) return;
  results.innerHTML = '';
  if (!hits.length) {
    setBuilderMsg(query.length >= 2 || cardClass ? t('builder.searchEmpty') : '');
    return;
  }
  if (hits.length >= 80) setBuilderMsg(t('builder.searchTruncated'));
  for (const c of hits) {
    if (!c.dbfId) continue;
    const dbfId = c.dbfId;
    const row = document.createElement('button');
    row.type = 'button';
    row.className = 'card-row';
    row.dataset.cardId = c.cardId;
    const klass = c.cardClass ? tEnum('class', c.cardClass) : '';
    builderRowBody(row, c.cost, c.name, klass);
    row.addEventListener('click', () => {
      // 总量与单卡份数上限（R-11）：满了给提示而不是静默不加
      const verdict = builderCanAdd(builderCards, dbfId, c.rarity);
      if (verdict === 'full') {
        setBuilderMsg(fmt('builder.full', { cap: DECK_MAX_SIZE }));
        return;
      }
      if (verdict === 'copies') {
        setBuilderMsg(t('builder.copiesCap'));
        return;
      }
      const exist = builderCards.find((x) => x.dbfId === dbfId);
      if (exist) exist.count = Math.min(builderMaxCopies(c.rarity), exist.count + 1);
      else
        builderCards.push({
          cardId: c.cardId,
          name: c.name,
          cost: c.cost,
          dbfId,
          count: 1,
          cardClass: c.cardClass,
          rarity: c.rarity,
        });
      invalidateBuilderCode();
      setBuilderMsg('');
      applyBuilderStatus();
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
  for (const id of [
    '#builder-hero',
    '#builder-type',
    '#builder-rarity',
    '#builder-cost',
    '#builder-format',
  ]) {
    document.querySelector(id)?.addEventListener('change', () => {
      if (id === '#builder-hero' || id === '#builder-format') invalidateBuilderCode();
      if (id === '#builder-format') renderBuilderStandardStaleHint();
      applyBuilderStatus();
      void runBuilderSearch();
    });
  }
  document.getElementById('btn-builder-clear')?.addEventListener('click', () => {
    builderCards.splice(0, builderCards.length);
    invalidateBuilderCode();
    setBuilderMsg(t('builder.cleared'));
    renderBuilderList();
  });
  const encode = async (): Promise<string | undefined> => {
    const problems = builderDraftProblems(builderCards, builderHeroClass());
    if (!builderCanEncode(problems)) {
      if (problems.includes('noClass')) setBuilderMsg(t('builder.needClass'));
      else if (problems.includes('empty')) setBuilderMsg(t('builder.needCards'));
      else if (problems.includes('tooMany') || problems.includes('tooManyKinds'))
        setBuilderMsg(fmt('builder.tooMany', { cap: DECK_MAX_SIZE }));
      else setBuilderMsg(t('builder.encodeFail'));
      return undefined;
    }
    const encodeProblem = builderEncodeProblem(builderCards);
    if (encodeProblem && encodeProblem !== 'empty') {
      setBuilderMsg(fmt('builder.tooMany', { cap: DECK_MAX_SIZE }));
      return undefined;
    }
    try {
      const hero = await heroDbfForBuilder();
      if (!hero.dbfId) {
        if (hero.error === 'no-class') setBuilderMsg(t('builder.needClass'));
        else if (hero.error === 'cards-unavailable') setBuilderMsg(t('builder.cardsUnavailable'));
        else setBuilderMsg(t('builder.heroMissing'));
        return undefined;
      }
      const res = await ui.api.encodeDeck({
        format: builderFormat(),
        heroes: [hero.dbfId],
        cards: builderCards.map((c) => [c.dbfId, c.count]),
      });
      const ta = document.getElementById('builder-code') as HTMLTextAreaElement | null;
      if (res.ok && res.code && ta) {
        ta.value = res.code;
        builderCodeRev = builderDraftRev;
        if (!builderIsLegalDeck(problems)) setBuilderMsg(t('builder.encodedDraft'));
        else setBuilderMsg(t('builder.encoded'));
        return res.code;
      }
    } catch {
      /* IPC 拒绝与编码失败同一提示（R-07） */
    }
    setBuilderMsg(t('builder.encodeFail'));
    return undefined;
  };
  document.getElementById('btn-builder-encode')?.addEventListener('click', () => {
    void encode();
  });
  onAsync(document.getElementById('btn-builder-save'), 'click', async () => {
    const code = await encode();
    if (!code) return;
    const klass =
      (document.getElementById('builder-hero') as HTMLSelectElement | null)?.value ?? '';
    const name = tEnum('class', klass) || t('builder.title');
    try {
      const saved = await ui.api.deckLibSave({ name, code, tags: [], notes: '' });
      setBuilderMsg(saved.ok ? t('builder.saved') : t('builder.saveFail'));
      if (saved.ok) void reloadDeckLib({ force: true });
    } catch {
      setBuilderMsg(t('builder.saveFail'));
    }
  });
  onAsync(document.getElementById('btn-builder-copy'), 'click', async () => {
    const msg = document.getElementById('builder-msg');
    let code: string | undefined;
    if (builderCodeRev === builderDraftRev) {
      code = (document.getElementById('builder-code') as HTMLTextAreaElement | null)?.value;
    }
    if (!code) code = await encode();
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code);
      if (msg) msg.textContent = t('settings.httpOverlay.copied');
    } catch {
      if (msg) msg.textContent = t('settings.httpOverlay.copyFailed');
    }
  });
}
