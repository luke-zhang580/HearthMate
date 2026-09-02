/**
 * 主窗实时卡组页。
 */
import { currentState } from './shared/context.js';
import { t, fmt, displayDeckName } from './shared/i18n.js';
import { contentFp as contentFpWith } from './shared/schedule.js';
import { preserveScrollTop, makeTileLazyLoader, type TileLazyLoader } from './shared/dom.js';
import { buildUnknownRow, type CardRowOpts } from './shared/cardRow.js';
import {
  hasDeckAnalysis,
  peekDeckAnalysis,
  rememberDeckAnalysis,
  renderDeckMatchup,
  reloadDeckLib,
  setDeckLibMsg,
} from './appDeckLib.js';

export interface AppDeckHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  mkDeckRow(opts: CardRowOpts): HTMLElement;
  setActiveTileLoader(loader: TileLazyLoader | null): void;
  reconcileMainCardPop(): void;
  syncActionButtons(): void;
}

let ui: AppDeckHost;
const lastFp = { deck: '', deckValue: '' };
const deckTiles = makeTileLazyLoader();

export function initAppDeck(h: AppDeckHost): void {
  ui = h;
}

function liveState(): AppState | null {
  return currentState();
}

function contentFp(slice: unknown): string {
  return contentFpWith(slice, () => `err:${Date.now()}`);
}



/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
export function unknownDeckRow(count: number): HTMLElement {
  return buildUnknownRow('deck-row', count);
}


export function renderDeck(): void {
  if (!liveState()) return;
  const code = liveState()!.deck?.code;
  const deck = liveState()!.deck;
  /**
   * 两级指纹（P2-15b）：
   * - 结构指纹：行集合/顺序与静态展示位（名称/费用/稀有度/品质）、来源/分析状态——变化整页重建；
   * - 数值指纹：每行 remaining、totalRemaining、handSize——变化只做原位 patch。
   */
  const fp = contentFp({
    lang: liveState()!.lang,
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
          cards: deck.cards.map((c) => [
            c.cardId,
            c.name,
            c.cost,
            c.rarity ?? '',
            c.premium ?? 0,
            c.initial,
          ]),
        }
      : null,
    game: {
      inGame: liveState()!.game.inGame,
      result: liveState()!.game.result ?? null,
      gameType: liveState()!.game.gameType ?? null,
    },
    analysis: code
      ? hasDeckAnalysis(code)
        ? (peekDeckAnalysis(code) ?? 'failed')
        : 'pending'
      : null,
    record: deck?.record ?? null,
  });
  const valueFp = contentFp(
    deck
      ? { r: deck.cards.map((c) => c.remaining), total: deck.totalRemaining, hand: deck.handSize }
      : null,
  );
  if (fp === lastFp.deck) {
    if (valueFp === lastFp.deckValue) return;
    // 结构未变、仅数值变：原位 patch（滚动与悬停锚点天然保持）；失败落回整建
    if (deck && patchDeckContentValues(deck)) {
      lastFp.deckValue = valueFp;
      return;
    }
  }
  lastFp.deck = fp;
  lastFp.deckValue = valueFp;
  // 重建会瞬时清空列表使 #content 滚动位置钳到 0：重建前后保持（P2-15a）
  preserveScrollTop(ui.$('#content'), renderDeckContent);
  ui.reconcileMainCardPop();
}


/** 卡组元信息行文本（整建与原位 patch 共用）；分析结果只读缓存，不发 IPC */
export function deckMetaRestText(deck: DeckVM): string {
  const sourceLabel = deck.source === 'manual' ? t('deck.source.manual') : t('deck.source.auto');
  const inMatch = !!liveState() && (liveState()!.game.inGame || !!liveState()!.game.result); // deckMetaInMatch
  const metaParts = [sourceLabel];
  if (inMatch) {
    // 对局中：显示实时剩余与手牌
    metaParts.push(
      fmt('deck.remaining', { n: deck.totalRemaining }),
      fmt('deck.hand', { n: deck.handSize }),
    );
  } else {
    // 非对局：显示卡组总张数
    metaParts.push(fmt('deck.cards', { n: deck.cards.reduce((s, c) => s + c.initial, 0) })); // deckInitialTotal
  }
  // 有卡组码且分析已缓存时追加尘成本与 DK 符文
  const code = deck.code;
  if (code && hasDeckAnalysis(code)) {
    const a = peekDeckAnalysis(code);
    if (a) {
      metaParts.push(`💨 ${a.dust}`);
      if (a.runes.blood > 0 || a.runes.frost > 0 || a.runes.unholy > 0) {
        const runeBits: string[] = [];
        if (a.runes.blood > 0) runeBits.push(`${t('rune.blood')}${a.runes.blood}`);
        if (a.runes.frost > 0) runeBits.push(`${t('rune.frost')}${a.runes.frost}`);
        if (a.runes.unholy > 0) runeBits.push(`${t('rune.unholy')}${a.runes.unholy}`);
        metaParts.push(runeBits.join(' '));
      }
    }
  }
  if (deck.record) {
    metaParts.push(
      fmt('decklib.record', { w: deck.record.w, l: deck.record.l, rate: deck.record.rate }),
    );
  }
  return `　${metaParts.join(' · ')}`;
}


/**
 * 数值指纹变化时的原位 patch（P2-15b）：行集合与顺序由结构指纹保证不变，
 * 只回写每行 ×remaining / pct / depleted 与元信息行。对不上时返回 false 落回整建。
 */
export function patchDeckContentValues(deck: DeckVM): boolean {
  const list = ui.$('#deck-cards');
  const rows = list.querySelectorAll<HTMLElement>('.deck-row[data-deck-main]');
  if (rows.length !== deck.cards.length) return false;
  const total = deck.totalRemaining;
  for (let i = 0; i < deck.cards.length; i++) {
    const c = deck.cards[i]!;
    const row = rows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const cnt = row.querySelector<HTMLElement>('.cnt');
    const pctEl = row.querySelector<HTMLElement>('.pct');
    if (!cnt || !pctEl) return false;
    cnt.textContent = `×${c.remaining}`;
    pctEl.textContent =
      c.remaining > 0 && total > 0 && liveState()?.game.inGame && !deck.drawOddsUnreliable
        ? `${Math.round((c.remaining / total) * 100)}%`
        : '';
    row.classList.toggle('depleted', c.remaining === 0);
  }
  const rest = ui.$('#deck-meta').querySelector<HTMLElement>('.deck-meta-rest');
  if (rest) rest.textContent = deckMetaRestText(deck);
  return true;
}


export function renderDeckContent(): void {
  if (!liveState()) return;
  const meta = ui.$('#deck-meta');
  const list = ui.$('#deck-cards');
  list.innerHTML = '';
  // 本列表 build 期间 mkDeckRow 全部走懒加载（P2-15c）；各出口清空
  deckTiles.reset();
  ui.setActiveTileLoader(deckTiles);
  const deck = liveState()!.deck;
  if (!deck) {
    meta.textContent = t('deck.none');
    meta.classList.add('is-empty');
    const muEmpty = document.getElementById('deck-matchup');
    if (muEmpty) muEmpty.innerHTML = '';
    ui.setActiveTileLoader(null);
    return;
  }
  meta.classList.remove('is-empty');
  meta.innerHTML = '';
  const nameB = document.createElement('b');
  nameB.textContent = displayDeckName(deck.name, liveState()!.game.gameType, t('overlay.myDeck'));
  nameB.title = nameB.textContent;
  const rest = document.createElement('span');
  rest.className = 'deck-meta-rest';

  // 分析缓存未命中时发起一次 IPC（模块级缓存，避免每次 render 重复请求），返回后按指纹补渲染
  const code = deck.code;
  if (code && !hasDeckAnalysis(code)) {
    void ui.api.analyzeDeck(code).then(
      (a) => {
        rememberDeckAnalysis(code, a);
        if (liveState()?.deck?.code === code) renderDeck();
      },
      () => {
        rememberDeckAnalysis(code, null);
        if (liveState()?.deck?.code === code) renderDeck();
      },
    );
  }

  rest.textContent = deckMetaRestText(deck);
  meta.append(nameB, rest);
  renderDeckMatchup(deck);
  if (deck.drawOddsUnreliable) {
    const warn = document.createElement('p');
    warn.className = 'hint';
    warn.textContent = t('overlay.drawOddsUnreliable');
    meta.append(warn);
  }

  // 顶牌概率分母与悬浮层一致：deck.totalRemaining（含未知/获得牌），两处百分比一致
  const total = deck.totalRemaining;
  for (const c of deck.cards) {
    const pct =
      c.remaining > 0 && total > 0 && liveState()!.game.inGame && !deck.drawOddsUnreliable
        ? `${Math.round((c.remaining / total) * 100)}%`
        : '';
    const rowEl = ui.mkDeckRow({
      cost: c.cost,
      name: c.name,
      right: `×${c.remaining}`,
      pct,
      cardId: c.cardId,
      rarity: c.rarity,
      depleted: c.remaining === 0,
      premium: c.premium,
    });
    // 主列表行标记：数值指纹变化时按此定位做原位 patch（区别于备牌/衍生行）
    rowEl.dataset.deckMain = '1';
    list.append(rowEl);
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'deck-sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    list.append(sep);
    for (const c of g.cards) {
      list.append(
        ui.mkDeckRow({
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
    sep.className = 'deck-sep';
    sep.textContent = t('overlay.created');
    list.append(sep);
    for (const c of deck.createdCards) {
      list.append(
        ui.mkDeckRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }),
      );
    }
    if (deck.unknownCount > 0) list.append(unknownDeckRow(deck.unknownCount));
  }
  ui.setActiveTileLoader(null);
}


/** 卡组页与卡组库：导入/清除/入库 + 输入联动按钮可用态 */
export function bindDeckEvents(): void {
  ui.$('#btn-import').addEventListener('click', async () => {
    const ta = ui.$('#deck-import') as HTMLTextAreaElement;
    const btn = ui.$('#btn-import') as HTMLButtonElement;
    if (!ta.value.trim()) return;
    btn.disabled = true;
    try {
      const res = await ui.api.importDeck(ta.value);
      const msg = ui.$('#import-msg');
      msg.textContent = res.ok ? t('deck.import.ok') : t('deck.import.err');
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) ta.value = '';
    } finally {
      ui.syncActionButtons();
    }
  });
  ui.$('#btn-clear-manual').addEventListener('click', () => {
    if (!confirm(t('deck.clearConfirm'))) return;
    void ui.api.clearDeck();
  });

  ui.$('#btn-import-opp').addEventListener('click', async () => {
    const ta = ui.$('#opp-deck-import') as HTMLTextAreaElement;
    const btn = ui.$('#btn-import-opp') as HTMLButtonElement;
    if (!ta.value.trim()) return;
    btn.disabled = true;
    try {
      const res = await ui.api.importOppDeck(ta.value);
      const msg = ui.$('#opp-import-msg');
      msg.textContent = res.ok ? t('oppdeck.ok') : t('oppdeck.err');
      msg.className = 'form-msg ' + (res.ok ? 'ok' : 'err');
      if (res.ok) ta.value = '';
    } finally {
      ui.syncActionButtons();
    }
  });
  ui.$('#btn-clear-opp').addEventListener('click', () => {
    if (!confirm(t('oppdeck.clearConfirm'))) return;
    void ui.api.clearOppDeck();
  });

  ui.$('#btn-decklib-add').addEventListener('click', async () => {
    const name = (ui.$('#decklib-name') as HTMLInputElement).value.trim();
    const code = (ui.$('#decklib-code') as HTMLTextAreaElement).value;
    const btn = ui.$('#btn-decklib-add') as HTMLButtonElement;
    if (!code.trim()) return;
    btn.disabled = true;
    try {
      const res = await ui.api.deckLibSave({ name, code });
      if (res.ok) {
        (ui.$('#decklib-name') as HTMLInputElement).value = '';
        (ui.$('#decklib-code') as HTMLTextAreaElement).value = '';
        setDeckLibMsg(true, t('decklib.saved'));
        await reloadDeckLib();
      } else {
        const errKey = res.error === 'badcode' ? 'decklib.err.badcode' : 'decklib.err';
        setDeckLibMsg(false, t(errKey));
      }
    } finally {
      ui.syncActionButtons();
    }
  });

  ui.$('#btn-decklib-save-current').addEventListener('click', async () => {
    const btn = ui.$('#btn-decklib-save-current') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await ui.api.deckLibSaveCurrent();
      if (res.ok) {
        setDeckLibMsg(true, t('decklib.saved'));
        await reloadDeckLib();
      } else {
        const errKey = res.error === 'nodeck' ? 'decklib.err.nodeck' : 'decklib.err';
        setDeckLibMsg(false, t(errKey));
      }
    } finally {
      ui.syncActionButtons();
    }
  });

  // 输入内容联动按钮可用态
  for (const id of ['#deck-import', '#opp-deck-import', '#decklib-code']) {
    ui.$(id).addEventListener('input', () => ui.syncActionButtons());
  }
}
