export {};

let state: AppState | null = null;
let matchesCache: MatchRecord[] = [];
let matchesKey = '';

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;

function t(key: string): string {
  return state?.i18n[key] ?? key;
}

function fmt(key: string, vars: Record<string, string | number>): string {
  let s = t(key);
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

/** 带前缀的枚举翻译（class.MAGE / gt.GT_RANKED / scene.HUB），缺失时显示原文 */
function tEnum(prefix: string, raw?: string): string {
  if (!raw) return t('misc.unknown');
  return state?.i18n[`${prefix}.${raw}`] ?? raw;
}

function applyI18n(): void {
  document.title = t('app.title');
  document.querySelectorAll<HTMLElement>('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n!);
  });
  document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-i18n-placeholder]').forEach((el) => {
    el.placeholder = t(el.dataset.i18nPlaceholder!);
  });
}

/* ---------- 状态页 ---------- */
function renderStatus(): void {
  if (!state) return;
  const hs = state.hs;

  const setV = (id: string, text: string, cls?: string) => {
    const el = $(id);
    el.textContent = text;
    el.className = 'v' + (cls ? ` ${cls}` : '');
  };

  setV('#st-hspath', hs.hsPath ?? t('status.notFound'), hs.hsPath ? '' : 'err');
  setV('#st-logsdir', hs.logsDir ?? t('status.notFound'), hs.logsDir ? '' : 'warn');
  setV('#st-process', hs.processRunning ? t('status.running') : t('status.notRunning'), hs.processRunning ? 'ok' : '');
  setV('#st-scene', tEnum('scene', hs.scene));
  setV('#st-logconfig', hs.logConfigChanged ? t('logConfig.changed') : t('logConfig.ok'), hs.logConfigChanged ? 'warn' : 'ok');

  const db = state.cardsDb;
  if (db.status === 'ready') setV('#st-cards', fmt('cards.ready', { count: db.count, locale: db.locale }), 'ok');
  else if (db.status === 'downloading') setV('#st-cards', t('cards.downloading'), 'warn');
  else if (db.status === 'error') setV('#st-cards', fmt('cards.error', { err: db.error ?? '?' }), 'err');
  else setV('#st-cards', t('cards.idle'));

  $('#btn-preview').textContent = state.settings.overlayPreview ? t('btn.overlayPreview.on') : t('btn.overlayPreview.off');
}

/* ---------- 卡组页 ---------- */
function mkDeckRow(opts: {
  cost: number;
  name: string;
  right: string;
  pct?: string;
  cardId?: string;
  rarity?: string;
  depleted?: boolean;
}): HTMLElement {
  const row = document.createElement('div');
  row.className = 'deck-row' + (opts.depleted ? ' depleted' : '');
  if (opts.cardId) {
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
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = opts.right;
  row.append(shade, gem, name, cnt);
  const pct = document.createElement('div');
  pct.className = 'pct';
  pct.textContent = opts.pct ?? '';
  row.append(pct);
  if (opts.cardId) {
    row.classList.add('clickable');
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      void showCardPop(opts.cardId!, e.clientX, e.clientY);
    });
  }
  return row;
}

/* ---------- 卡牌详情弹层（大图 + 衍生卡） ---------- */
function popCardImg(cardId: string, name: string, big: boolean): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = big ? 'pop-main' : 'pop-rel-card';
  const img = document.createElement('img');
  const locale = state?.cardsDb.locale ?? 'zhCN';
  img.src = `https://art.hearthstonejson.com/v1/render/latest/${locale}/256x/${encodeURIComponent(cardId)}.png`;
  img.title = name;
  img.alt = name;
  img.onerror = () => {
    wrap.innerHTML = '';
    const fb = document.createElement('div');
    fb.className = 'pop-fallback';
    fb.textContent = name;
    wrap.append(fb);
  };
  if (!big) {
    img.addEventListener('click', (e) => {
      e.stopPropagation();
      void showCardPop(cardId, e.clientX, e.clientY);
    });
  }
  wrap.append(img);
  return wrap;
}

async function showCardPop(cardId: string, x: number, y: number): Promise<void> {
  const pop = $('#main-card-pop');
  if (pop.dataset.cardId === cardId && !pop.classList.contains('hidden')) {
    pop.classList.add('hidden');
    pop.dataset.cardId = '';
    return;
  }
  const det = await window.api.getCardDetails(cardId);
  pop.dataset.cardId = cardId;
  pop.innerHTML = '';
  pop.append(popCardImg(cardId, det.card?.name ?? cardId, true));
  if (det.related.length) {
    const title = document.createElement('div');
    title.className = 'pop-title';
    title.textContent = t('overlay.related');
    const grid = document.createElement('div');
    grid.className = 'pop-related';
    for (const r of det.related.slice(0, 12)) grid.append(popCardImg(r.cardId, r.name, false));
    const box = document.createElement('div');
    box.append(title, grid);
    pop.append(box);
  }
  pop.classList.remove('hidden');
  const w = Math.min(pop.offsetWidth || 420, 620);
  const h = pop.offsetHeight || 380;
  pop.style.left = `${Math.max(8, Math.min(x + 16, innerWidth - w - 8))}px`;
  pop.style.top = `${Math.max(8, Math.min(y - 40, innerHeight - h - 8))}px`;
}

function renderDeck(): void {
  if (!state) return;
  const meta = $('#deck-meta');
  const list = $('#deck-cards');
  list.innerHTML = '';
  const deck = state.deck;
  if (!deck) {
    meta.textContent = t('deck.none');
    return;
  }
  const sourceLabel = deck.source === 'manual' ? t('deck.source.manual') : t('deck.source.auto');
  meta.innerHTML = '';
  const nameB = document.createElement('b');
  nameB.textContent = deck.name || t('overlay.myDeck');
  const rest = document.createElement('span');
  rest.textContent = `　${sourceLabel} · ${fmt('deck.remaining', { n: deck.totalRemaining })} · ${fmt('deck.hand', {
    n: deck.handSize,
  })}`;
  meta.append(nameB, rest);

  const total = deck.cards.reduce((s, c) => s + c.remaining, 0);
  for (const c of deck.cards) {
    const pct = c.remaining > 0 && total > 0 && state.game.inGame ? `${Math.round((c.remaining / total) * 100)}%` : '';
    list.append(
      mkDeckRow({
        cost: c.cost,
        name: c.name,
        right: `×${c.remaining}`,
        pct,
        cardId: c.cardId,
        rarity: c.rarity,
        depleted: c.remaining === 0,
      }),
    );
  }
  if (deck.createdCards.length) {
    const sep = document.createElement('div');
    sep.className = 'deck-sep';
    sep.textContent = t('overlay.created');
    list.append(sep);
    for (const c of deck.createdCards) {
      list.append(mkDeckRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
    }
  }
}

/* ---------- 战绩页 ---------- */
function renderMatches(): void {
  if (!state) return;
  const body = $('#matches-body');
  body.innerHTML = '';
  const empty = $('#matches-empty');
  const wr = $('#winrate');
  const recs = [...matchesCache].reverse();
  empty.style.display = recs.length ? 'none' : '';

  const total = matchesCache.length;
  const won = matchesCache.filter((m) => m.result === 'WON').length;
  wr.textContent = total ? fmt('matches.winrate', { rate: Math.round((won / total) * 100), won, total }) : '';

  for (const m of recs.slice(0, 200)) {
    const tr = document.createElement('tr');
    const cells: [string, string?][] = [
      [new Date(m.ts).toLocaleString(state.lang, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })],
      [tEnum('gt', m.gameType)],
      [tEnum('class', m.myClass)],
      [`${tEnum('class', m.oppClass)}${m.oppName ? ` (${m.oppName.split('#')[0]})` : ''}`],
      [tEnum('result', m.result), m.result === 'WON' ? 'win' : m.result === 'LOST' ? 'loss' : ''],
      [String(m.turns)],
      [m.durationSec ? `${Math.floor(m.durationSec / 60)}:${String(m.durationSec % 60).padStart(2, '0')}` : '—'],
    ];
    for (const [text, cls] of cells) {
      const td = document.createElement('td');
      td.textContent = text;
      if (cls) td.className = cls;
      tr.append(td);
    }
    body.append(tr);
  }
}

async function maybeRefetchMatches(): Promise<void> {
  if (!state) return;
  const key = `${state.game.inGame}|${state.game.result ?? ''}`;
  if (key === matchesKey) return;
  matchesKey = key;
  matchesCache = await window.api.getMatches();
  renderMatches();
}

/* ---------- 设置页 ---------- */
function renderSettings(): void {
  if (!state) return;
  const s = state.settings;
  const setIfIdle = (el: HTMLInputElement | HTMLSelectElement, value: string) => {
    if (document.activeElement !== el) el.value = value;
  };
  setIfIdle($('#set-lang') as HTMLSelectElement, s.lang);
  ($('#set-overlay') as HTMLInputElement).checked = s.overlayEnabled;
  ($('#set-showopp') as HTMLInputElement).checked = s.showOpponentPanel;
  ($('#set-autodetect') as HTMLInputElement).checked = s.autoDetectDeck;
  ($('#set-clickthrough') as HTMLInputElement).checked = s.clickThroughLocked;
  setIfIdle($('#set-scale') as HTMLInputElement, String(s.overlayScale));
  setIfIdle($('#set-opacity') as HTMLInputElement, String(s.overlayOpacity));
  setIfIdle($('#set-hspath') as HTMLInputElement, s.hsPath);
  $('#set-scale-v').textContent = `${Math.round(s.overlayScale * 100)}%`;
  $('#set-opacity-v').textContent = `${Math.round(s.overlayOpacity * 100)}%`;
}

function render(): void {
  applyI18n();
  renderStatus();
  renderDeck();
  renderSettings();
  renderMatches();
  void maybeRefetchMatches();
}

function bindEvents(): void {
  document.querySelectorAll<HTMLButtonElement>('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
      document.querySelectorAll('.tab').forEach((s) => s.classList.remove('active'));
      btn.classList.add('active');
      $(`#tab-${btn.dataset.tab}`).classList.add('active');
    });
  });

  $('#btn-preview').addEventListener('click', () => {
    void window.api.setSetting({ overlayPreview: !state?.settings.overlayPreview });
  });
  $('#btn-refresh-cards').addEventListener('click', () => void window.api.refreshCards());
  $('#btn-open-logs').addEventListener('click', () => void window.api.openLogsDir());

  $('#btn-import').addEventListener('click', async () => {
    const ta = $('#deck-import') as HTMLTextAreaElement;
    const res = await window.api.importDeck(ta.value);
    const msg = $('#import-msg');
    msg.textContent = res.ok ? t('deck.import.ok') : t('deck.import.err');
    msg.className = res.ok ? 'ok' : 'err';
    if (res.ok) ta.value = '';
  });
  $('#btn-clear-manual').addEventListener('click', () => void window.api.clearDeck());

  $('#btn-import-opp').addEventListener('click', async () => {
    const ta = $('#opp-deck-import') as HTMLTextAreaElement;
    const res = await window.api.importOppDeck(ta.value);
    const msg = $('#opp-import-msg');
    msg.textContent = res.ok ? t('oppdeck.ok') : t('oppdeck.err');
    msg.className = res.ok ? 'ok' : 'err';
    if (res.ok) ta.value = '';
  });
  $('#btn-clear-opp').addEventListener('click', () => void window.api.clearOppDeck());

  ($('#set-lang') as HTMLSelectElement).addEventListener('change', (e) => {
    void window.api.setLang((e.target as HTMLSelectElement).value);
  });
  const bindCheck = (id: string, key: keyof AppSettings) => {
    ($(id) as HTMLInputElement).addEventListener('change', (e) => {
      void window.api.setSetting({ [key]: (e.target as HTMLInputElement).checked });
    });
  };
  bindCheck('#set-overlay', 'overlayEnabled');
  bindCheck('#set-showopp', 'showOpponentPanel');
  bindCheck('#set-autodetect', 'autoDetectDeck');
  bindCheck('#set-clickthrough', 'clickThroughLocked');

  ($('#set-scale') as HTMLInputElement).addEventListener('input', (e) => {
    void window.api.setSetting({ overlayScale: parseFloat((e.target as HTMLInputElement).value) });
  });
  ($('#set-opacity') as HTMLInputElement).addEventListener('input', (e) => {
    void window.api.setSetting({ overlayOpacity: parseFloat((e.target as HTMLInputElement).value) });
  });
  ($('#set-hspath') as HTMLInputElement).addEventListener('change', (e) => {
    void window.api.setSetting({ hsPath: (e.target as HTMLInputElement).value.trim() });
  });

  $('#btn-reset-overlay').addEventListener('click', () => {
    void window.api.setSetting({
      overlayPosDeck: { x: -1, y: -1 },
      overlayPosOpp: { x: -1, y: -1 },
      overlaySizeDeck: { w: 280, h: -1 },
      overlaySizeOpp: { w: 280, h: -1 },
    });
  });

  document.addEventListener('click', (e) => {
    const target = e.target as HTMLElement;
    if (!target.closest('#main-card-pop, .deck-row')) {
      const pop = $('#main-card-pop');
      pop.classList.add('hidden');
      pop.dataset.cardId = '';
    }
  });
}

async function main(): Promise<void> {
  state = await window.api.getState();
  bindEvents();
  render();
  matchesCache = await window.api.getMatches();
  renderMatches();
  window.api.onState((s) => {
    state = s;
    render();
  });
}

void main();
