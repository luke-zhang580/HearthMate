export {};

let state: AppState | null = null;
let lastIgnoreSent: boolean | null = null;
let drag: { el: HTMLElement; key: 'overlayPosDeck' | 'overlayPosOpp'; dx: number; dy: number } | null = null;
let resize: {
  el: HTMLElement;
  key: 'overlaySizeDeck' | 'overlaySizeOpp';
  mode: 's' | 'e' | 'se';
  startX: number;
  startY: number;
  startW: number;
  startH: number;
} | null = null;

const $ = <T extends HTMLElement = HTMLElement>(sel: string): T => document.querySelector(sel) as T;
const deckPanel = $('#deck-panel');
const oppPanel = $('#opp-panel');
const cardPop = $('#card-pop');

function t(key: string): string {
  return state?.i18n[key] ?? key;
}

function fmt(key: string, vars: Record<string, string | number>): string {
  let s = t(key);
  for (const [k, v] of Object.entries(vars)) s = s.split(`{${k}}`).join(String(v));
  return s;
}

function tEnum(prefix: string, raw?: string): string {
  if (!raw) return '';
  return state?.i18n[`${prefix}.${raw}`] ?? raw;
}

function dbLocale(): string {
  return state?.cardsDb.locale ?? 'zhCN';
}

function mkRow(opts: {
  cost: number;
  name: string;
  right: string;
  pct?: string;
  cardId?: string;
  rarity?: string;
  depleted?: boolean;
  clickable?: boolean;
}): HTMLElement {
  const row = document.createElement('div');
  row.className = 'row' + (opts.depleted ? ' depleted' : '');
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
  name.title = opts.name;
  const cnt = document.createElement('div');
  cnt.className = 'cnt';
  cnt.textContent = opts.right;
  const pct = document.createElement('div');
  pct.className = 'pct';
  pct.textContent = opts.pct ?? '';
  row.append(shade, gem, name, cnt, pct);
  if (opts.clickable && opts.cardId) {
    row.classList.add('clickable');
    row.addEventListener('click', (e) => {
      e.stopPropagation();
      void showCardPop(opts.cardId!, row);
    });
  }
  return row;
}

function positionPanel(panel: HTMLElement, pos: { x: number; y: number }, defX: number, defY: number): void {
  const x = pos.x >= 0 ? pos.x : defX;
  const y = pos.y >= 0 ? pos.y : defY;
  panel.style.left = `${Math.max(0, Math.min(x, innerWidth - 60))}px`;
  panel.style.top = `${Math.max(0, Math.min(y, innerHeight - 60))}px`;
}

function applySize(panel: HTMLElement, size: { w: number; h: number }): void {
  panel.style.width = `${size.w > 0 ? size.w : 280}px`;
  if (size.h > 0) {
    panel.style.height = `${size.h}px`;
    panel.style.maxHeight = 'none';
  } else {
    panel.style.height = '';
    panel.style.maxHeight = '';
  }
}

function render(): void {
  if (!state) return;
  const s = state.settings;
  document.documentElement.style.setProperty('--panel-alpha', String(s.overlayOpacity));

  const deckW = (s.overlaySizeDeck.w > 0 ? s.overlaySizeDeck.w : 280) * s.overlayScale;
  positionPanel(deckPanel, s.overlayPosDeck, innerWidth - deckW - 28, 110);
  positionPanel(oppPanel, s.overlayPosOpp, 28, 110);
  applySize(deckPanel, s.overlaySizeDeck);
  applySize(oppPanel, s.overlaySizeOpp);
  deckPanel.style.transform = `scale(${s.overlayScale})`;
  oppPanel.style.transform = `scale(${s.overlayScale})`;

  renderDeckPanel();
  renderOppPanel();
}

/** 奥秘助手区块（左键排除/恢复，右键查看卡牌详情） */
function secretSection(): HTMLElement | null {
  if (!state?.secrets) return null;
  const sec = state.secrets;
  const wrap = document.createElement('div');
  wrap.className = 'secret-block';
  const head = document.createElement('div');
  head.className = 'sep secret-head';
  head.textContent = `${t('overlay.secrets')} ×${sec.count}`;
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
    row.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      e.stopPropagation();
      void showCardPop(c.cardId, row);
    });
    wrap.append(row);
  }
  return wrap;
}

function renderDeckPanel(): void {
  if (!state) return;
  const deck = state.deck;
  const game = state.game;

  $('#deck-title').textContent = deck?.name || t('overlay.myDeck');
  $('#deck-sub').textContent = game.myClass ? tEnum('class', game.myClass) : '';

  const turnLine = $('#turn-line');
  if (game.result) {
    turnLine.textContent = tEnum('result', game.result);
    turnLine.className = 'panel-turn ' + (game.result === 'WON' ? 'my-turn' : '');
  } else if (game.inGame && game.turn > 0) {
    turnLine.textContent = `${fmt('overlay.turn', { n: Math.ceil(game.turn / 2) })} · ${
      game.myTurn ? t('overlay.myTurn') : t('overlay.oppTurn')
    }`;
    turnLine.className = 'panel-turn' + (game.myTurn ? ' my-turn' : '');
  } else {
    turnLine.textContent = '';
    turnLine.className = 'panel-turn';
  }

  const body = $('#deck-body');
  body.innerHTML = '';

  // 对手面板被关闭时，奥秘助手退而显示在卡组面板顶部
  if (!state.settings.showOpponentPanel) {
    const sec = secretSection();
    if (sec) body.append(sec);
  }

  if (!deck || deck.cards.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.noDeck');
    body.append(ph);
    $('#deck-footer').textContent = '';
    return;
  }

  const total = deck.cards.reduce((sum, c) => sum + c.remaining, 0);
  for (const c of deck.cards) {
    const pct = state.game.inGame && c.remaining > 0 && total > 0 ? `${Math.round((c.remaining / total) * 100)}%` : '';
    body.append(
      mkRow({
        cost: c.cost,
        name: c.name,
        right: `×${c.remaining}`,
        pct,
        cardId: c.cardId,
        rarity: c.rarity,
        depleted: c.remaining === 0,
        clickable: true,
      }),
    );
  }
  if (deck.createdCards.length) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.created');
    body.append(sep);
    for (const c of deck.createdCards) {
      body.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId, clickable: true }));
    }
  }
  $('#deck-footer').innerHTML = '';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.deck')} ${deck.totalRemaining}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.hand')} ${deck.handSize}`;
  $('#deck-footer').append(left, right);
}

function renderOppPanel(): void {
  if (!state) return;
  const s = state.settings;
  const opp = state.opp;
  oppPanel.classList.toggle('hidden', !s.showOpponentPanel);
  if (!s.showOpponentPanel) return;

  $('#opp-title').textContent = t('overlay.opponent');
  const klass = opp.klass ? tEnum('class', opp.klass) : '';
  const name = opp.name ? opp.name.split('#')[0] : '';
  $('#opp-sub').textContent = [klass, name].filter(Boolean).join(' · ');

  const body = $('#opp-body');
  body.innerHTML = '';

  const sec = secretSection();
  if (sec) body.append(sec);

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
      body.append(mkRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId, clickable: true }));
    }
  }
  $('#opp-footer').innerHTML = '';
  const left = document.createElement('span');
  left.textContent = `${t('overlay.hand')} ${opp.handSize}`;
  const right = document.createElement('span');
  right.textContent = `${t('overlay.deck')} ${opp.deckCount}`;
  $('#opp-footer').append(left, right);
}

/* ---------- 卡牌详情弹层（大图 + 衍生卡） ---------- */
function cardImg(cardId: string, name: string, big: boolean): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = big ? 'pop-main' : 'pop-rel-card';
  const img = document.createElement('img');
  img.src = `https://art.hearthstonejson.com/v1/render/latest/${dbLocale()}/256x/${encodeURIComponent(cardId)}.png`;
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
      void showCardPop(cardId, wrap);
    });
  }
  wrap.append(img);
  return wrap;
}

async function showCardPop(cardId: string, anchor: HTMLElement): Promise<void> {
  if (cardPop.dataset.cardId === cardId && !cardPop.classList.contains('hidden')) {
    hideCardPop();
    return;
  }
  const det = await window.api.getCardDetails(cardId);
  cardPop.dataset.cardId = cardId;
  cardPop.innerHTML = '';

  cardPop.append(cardImg(cardId, det.card?.name ?? cardId, true));
  if (det.related.length) {
    const title = document.createElement('div');
    title.className = 'pop-title';
    title.textContent = t('overlay.related');
    const grid = document.createElement('div');
    grid.className = 'pop-related';
    for (const r of det.related.slice(0, 12)) grid.append(cardImg(r.cardId, r.name, false));
    const box = document.createElement('div');
    box.append(title, grid);
    cardPop.append(box);
  }
  cardPop.classList.remove('hidden');

  // 定位：优先贴在面板外侧
  const panel = anchor.closest('.panel') as HTMLElement | null;
  const pr = panel?.getBoundingClientRect() ?? anchor.getBoundingClientRect();
  const ar = anchor.getBoundingClientRect();
  const popW = Math.min(cardPop.offsetWidth || 420, 600);
  const popH = cardPop.offsetHeight || 360;
  let x = pr.left - popW - 12;
  if (x < 8) x = pr.right + 12;
  if (x + popW > innerWidth - 8) x = Math.max(8, innerWidth - popW - 8);
  const y = Math.max(8, Math.min(ar.top - 60, innerHeight - popH - 8));
  cardPop.style.left = `${x}px`;
  cardPop.style.top = `${y}px`;
}

function hideCardPop(): void {
  cardPop.classList.add('hidden');
  cardPop.dataset.cardId = '';
}

/* ---------- 拖拽 / 拉伸 / 鼠标穿透 ---------- */
function setIgnore(ignore: boolean): void {
  const finalIgnore = state?.settings.clickThroughLocked ? true : ignore;
  if (finalIgnore === lastIgnoreSent) return;
  lastIgnoreSent = finalIgnore;
  void window.api.overlaySetIgnore(finalIgnore);
}

function bindDrag(panel: HTMLElement, key: 'overlayPosDeck' | 'overlayPosOpp'): void {
  const header = panel.querySelector('.panel-header') as HTMLElement;
  header.addEventListener('mousedown', (e) => {
    e.preventDefault();
    drag = { el: panel, key, dx: e.clientX - panel.offsetLeft, dy: e.clientY - panel.offsetTop };
  });
}

function bindResize(panel: HTMLElement, key: 'overlaySizeDeck' | 'overlaySizeOpp'): void {
  for (const mode of ['s', 'e', 'se'] as const) {
    const grip = document.createElement('div');
    grip.className = `grip-${mode}`;
    grip.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      resize = {
        el: panel,
        key,
        mode,
        startX: e.clientX,
        startY: e.clientY,
        startW: panel.offsetWidth,
        startH: panel.offsetHeight,
      };
    });
    panel.append(grip);
  }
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
    if (resize.mode === 'e' || resize.mode === 'se') {
      const w = Math.max(220, Math.min(resize.startW + dw, 640));
      resize.el.style.width = `${w}px`;
    }
    if (resize.mode === 's' || resize.mode === 'se') {
      const h = Math.max(200, Math.min(resize.startH + dh, innerHeight - 24));
      resize.el.style.height = `${h}px`;
      resize.el.style.maxHeight = 'none';
    }
    return;
  }
  const el = document.elementFromPoint(e.clientX, e.clientY);
  setIgnore(!el?.closest('.panel, #card-pop'));
});

document.addEventListener('mouseup', () => {
  if (drag) {
    const { el, key } = drag;
    drag = null;
    void window.api.setSetting({ [key]: { x: el.offsetLeft, y: el.offsetTop } } as Partial<AppSettings>);
    return;
  }
  if (resize) {
    const { el, key } = resize;
    resize = null;
    void window.api.setSetting({ [key]: { w: el.offsetWidth, h: el.offsetHeight } } as Partial<AppSettings>);
  }
});

document.addEventListener('mouseleave', () => setIgnore(true));

document.addEventListener('click', (e) => {
  const target = e.target as HTMLElement;
  if (!target.closest('#card-pop, .row')) hideCardPop();
});

async function main(): Promise<void> {
  state = await window.api.getState();
  bindDrag(deckPanel, 'overlayPosDeck');
  bindDrag(oppPanel, 'overlayPosOpp');
  bindResize(deckPanel, 'overlaySizeDeck');
  bindResize(oppPanel, 'overlaySizeOpp');
  render();
  window.api.onState((s) => {
    state = s;
    render();
  });
}

void main();
