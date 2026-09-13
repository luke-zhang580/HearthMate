/**
 * 主窗实时卡组页。
 */
import { currentState as liveState } from './shared/context.js';
import { t, fmt, displayDeckName } from './shared/i18n.js';
import { contentFpVolatile as contentFp } from './shared/schedule.js';
import { preserveScrollTop, makeTileLazyLoader, onAsync } from './shared/dom.js';
import { withTileLoader } from './shared/tileLoader.js';
import { tEnum } from './shared/format.js';
import { buildUnknownRow, type CardRowOpts } from './shared/cardRow.js';
import { setTip } from './ui/tip.js';
import { toast, setButtonLoading } from './ui/toast.js';
import { confirmByKey } from './ui/modal.js';
import { deckPanelStructureSlice, deckPanelValueSlice } from '../../shared/fpSlices.js';
import { deckInitialTotal, deckMetaInMatch } from '../../shared/overlay.js';
import {
  getDeckStatsRev,
  hasDeckAnalysis,
  peekDeckAnalysis,
  rememberDeckAnalysis,
  renderDeckMatchup,
  reloadDeckLib,
  setDeckLibMsg,
  mkChip,
  mkIcon,
  mkKlassTile,
  mkNote,
  mkRuneChips,
  wrShapeClass,
} from './appDeckLib.js';
import { getMatchesRev, getMatchesSummaryKey } from './appMatches.js';

export interface AppDeckHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  mkDeckRow(opts: CardRowOpts): HTMLElement;
  reconcileMainCardPop(): void;
  syncActionButtons(): void;
}

let ui: AppDeckHost;
const lastFp = { deck: '', deckValue: '' };
const deckTiles = makeTileLazyLoader();

export function initAppDeck(h: AppDeckHost): void {
  ui = h;
}

/** 「未知牌 ×N」行（裂魂者敌方复制、隐藏洗入等；无具体 cardId 故不带悬停） */
export function unknownDeckRow(count: number): HTMLElement {
  const row = buildUnknownRow('deck-row', count);
  row.classList.add('hm-cardrow');
  return row;
}

/** 卡组页行：`.deck-row` 之外再挂 `.hm-cardrow` 34px 规范类（§6.3；`.deck-row` 保留不动） */
function deckRow(opts: CardRowOpts): HTMLElement {
  const row = ui.mkDeckRow(opts);
  row.classList.add('hm-cardrow');
  return row;
}

/** 备牌 / 获得洗入分隔（§5.3：`.deck-sep` → `.sep` 20px 11/600，旧类保留给边框与间距） */
function deckSep(text: string): HTMLElement {
  const sep = document.createElement('div');
  sep.className = 'deck-sep sep';
  sep.textContent = text;
  return sep;
}

export function renderDeck(): void {
  if (!liveState()) return;
  const code = liveState()!.deck?.code;
  const deck = liveState()!.deck;
  /**
   * 两级指纹（P2-15b；切片是 src/shared/fpSlices 的纯函数，表驱动测试锁「改字段 → 指纹必变」）：
   * - 结构指纹：行集合/顺序与静态展示位（名称/费用/稀有度/品质）、来源/分析状态、
   *   战绩版本（对阵分布读 matchesCache / matchesSummary，R-15）、
   *   卡组统计缓存版本（对阵分布读 ensureDeckStats，回包到达必须触发重建，X-03）——变化整页重建；
   * - 数值指纹：每行 remaining、totalRemaining、handSize——变化只做原位 patch。
   */
  const fp = contentFp(
    deckPanelStructureSlice({
      lang: liveState()!.lang,
      deck,
      game: liveState()!.game,
      analysis: code
        ? hasDeckAnalysis(code)
          ? (peekDeckAnalysis(code) ?? 'failed')
          : 'pending'
        : null,
      matchesRev: getMatchesRev(),
      summaryKey: getMatchesSummaryKey(),
      deckStatsRev: getDeckStatsRev(),
    }),
  );
  const valueFp = contentFp(deckPanelValueSlice(deck));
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
  // DeckVM.source 是三态：'none' 表示既没有手动导入、也没自动识别到卡组码
  //（对局中只靠手牌立起来的临时卡组也会走到这里）。此前被收窄成两态，
  // 'none' 一律显示「自动检测」，把「什么都没检测到」说成「已自动检测」（P3）。
  const sourceLabel =
    deck.source === 'manual'
      ? t('deck.source.manual')
      : deck.source === 'auto'
        ? t('deck.source.auto')
        : t('deck.source.none');
  const inMatch =
    !!liveState() && deckMetaInMatch(liveState()!.game.inGame, !!liveState()!.game.result);
  const metaParts = [sourceLabel];
  if (inMatch) {
    // 对局中：显示实时剩余与手牌
    metaParts.push(
      fmt('deck.remaining', { n: deck.totalRemaining }),
      fmt('deck.hand', { n: deck.handSize }),
    );
  } else {
    // 非对局：显示卡组总张数
    metaParts.push(fmt('deck.cards', { n: deckInitialTotal(deck.cards) }));
  }
  // 有卡组码且分析已缓存时追加尘成本与 DK 符文
  const code = deck.code;
  if (code && hasDeckAnalysis(code)) {
    const a = peekDeckAnalysis(code);
    if (a) {
      metaParts.push(`${t('analysis.dust')} ${a.dust}`);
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
 * `.deck-meta-rest` 的第三档形态（§5.3）：来源 / 职业 tile + 职业名 / 格式 / 张数 /
 * 剩余 / 手牌 / 尘 / DK 三枚 `.rune-chip` / 本机战绩 W-L 胶囊，全部走 `.chip` 序列。
 * 整行的纯文本版（deckMetaRestText）留作 aria-label，读屏仍是一句话。
 */
function fillDeckMetaRest(rest: HTMLElement, deck: DeckVM): void {
  rest.replaceChildren();
  rest.setAttribute('aria-label', deckMetaRestText(deck).trim());
  const game = liveState()?.game;
  const sourceLabel =
    deck.source === 'manual'
      ? t('deck.source.manual')
      : deck.source === 'auto'
        ? t('deck.source.auto')
        : t('deck.source.none');
  rest.append(mkChip(sourceLabel, deck.source === 'none' ? 'unknown' : ''));

  if (game?.myClass) {
    const chip = mkChip(tEnum('class', game.myClass));
    chip.prepend(mkKlassTile(game.myClass, 'sm'));
    rest.append(chip);
  }
  if (game?.formatType) rest.append(mkChip(tEnum('ft', game.formatType)));

  const inMatch = !!game && deckMetaInMatch(game.inGame, !!game.result);
  if (inMatch) {
    rest.append(mkChip(fmt('deck.remaining', { n: deck.totalRemaining })));
    rest.append(mkChip(fmt('deck.hand', { n: deck.handSize })));
  } else {
    rest.append(mkChip(fmt('deck.cards', { n: deckInitialTotal(deck.cards) })));
  }

  const code = deck.code;
  if (code && hasDeckAnalysis(code)) {
    const a = peekDeckAnalysis(code);
    if (a) {
      const dust = mkChip(String(a.dust));
      dust.prepend(mkIcon('i-sparkle', 'ic xs'));
      setTip(dust, t('analysis.dust'));
      rest.append(dust);
      const runes = mkRuneChips(a.runes);
      if (runes) rest.append(runes);
    }
  }

  if (deck.record) {
    const pill = document.createElement('span');
    pill.className = 'pill';
    pill.textContent = fmt('arena.record', { w: deck.record.w, l: deck.record.l });
    const rate = document.createElement('span');
    rate.className = `shape ${wrShapeClass(deck.record.rate)}`;
    rate.textContent = fmt('cloud.wr', { n: deck.record.rate });
    pill.append(rate);
    setTip(
      pill,
      fmt('decklib.record', { w: deck.record.w, l: deck.record.l, rate: deck.record.rate }),
    );
    rest.append(pill);
  }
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
  const rest = document.getElementById('deck-meta')?.querySelector<HTMLElement>('.deck-meta-rest');
  if (rest) fillDeckMetaRest(rest, deck);
  return true;
}

export function renderDeckContent(): void {
  if (!liveState()) return;
  // 本列表 build 期间 mkDeckRow 全部走懒加载（P2-15c）；作用域槽位 try/finally 保证出口恢复（R-08）
  deckTiles.reset();
  withTileLoader(deckTiles, renderDeckContentInner);
}

/** 无卡组时的空态切换（§5.3）：`#deck-empty` 出场，卡组信息 / 列表两张卡收起。缺节点就跳过 */
function toggleDeckEmpty(empty: boolean): void {
  document.getElementById('deck-empty')?.classList.toggle('hidden', !empty);
  document.getElementById('deck-info')?.classList.toggle('hidden', empty);
  document.getElementById('deck-cards-card')?.classList.toggle('hidden', empty);
}

function renderDeckContentInner(): void {
  const meta = ui.$('#deck-meta');
  const list = ui.$('#deck-cards');
  list.innerHTML = '';
  const deck = liveState()!.deck;
  if (!deck) {
    meta.textContent = t('deck.none');
    meta.classList.add('is-empty');
    toggleDeckEmpty(true);
    const muEmpty = document.getElementById('deck-matchup');
    if (muEmpty) muEmpty.innerHTML = '';
    const sample = document.getElementById('deck-matchup-sample');
    if (sample) sample.textContent = '';
    return;
  }
  toggleDeckEmpty(false);
  meta.classList.remove('is-empty');
  meta.innerHTML = '';
  const nameB = document.createElement('b');
  nameB.textContent = displayDeckName(deck.name, liveState()!.game.gameType, t('overlay.myDeck'));
  setTip(nameB, nameB.textContent);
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

  fillDeckMetaRest(rest, deck);
  meta.append(nameB, rest);
  renderDeckMatchup(deck);
  // 概率不可靠（§4.2 N14 分派表）：unknown 态「不可靠 · 原因」，不再是灰 hint
  if (deck.drawOddsUnreliable) meta.append(mkNote('unknown', t('deck.unreliable')));

  // 顶牌概率分母与悬浮层一致：deck.totalRemaining（含未知/获得牌），两处百分比一致
  const total = deck.totalRemaining;
  for (const c of deck.cards) {
    const pct =
      c.remaining > 0 && total > 0 && liveState()!.game.inGame && !deck.drawOddsUnreliable
        ? `${Math.round((c.remaining / total) * 100)}%`
        : '';
    const rowEl = deckRow({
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
    list.append(deckSep(`${g.ownerName} · ${t('deck.sideboard')}`));
    for (const c of g.cards) {
      list.append(
        deckRow({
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
    list.append(deckSep(t('overlay.created')));
    for (const c of deck.createdCards) {
      list.append(deckRow({ cost: c.cost, name: c.name, right: `×${c.count}`, cardId: c.cardId }));
    }
    // 未知牌行的宝石写「?」（buildUnknownRow 单源，§3.2 gem-unknown）
    if (deck.unknownCount > 0) list.append(unknownDeckRow(deck.unknownCount));
  }
}

/** 卡组页表单提示（#import-msg / #opp-import-msg）；§4.1：成功与失败不能长得一样 */
function setFormMsg(sel: string, ok: boolean, text: string): void {
  const msg = document.querySelector<HTMLElement>(sel);
  if (!msg) return;
  msg.className = 'form-msg ' + (ok ? 'ok' : 'err');
  msg.replaceChildren(mkIcon(ok ? 'i-ok-f' : 'i-err-f'));
  const span = document.createElement('span');
  span.textContent = text;
  msg.append(span);
}

/** 空态主动作：滚到导入卡并聚焦 textarea（§5.3） */
function focusDeckImport(sel = '#deck-import'): void {
  const ta = document.querySelector<HTMLTextAreaElement>(sel);
  if (!ta) return;
  (ta.closest('.card') ?? ta).scrollIntoView({ block: 'center' });
  ta.focus();
}

/**
 * 卡组页与卡组库：导入/清除/入库 + 输入联动按钮可用态。
 * 四个高频按钮的 IPC 拒绝路径统一走 catch 写提示（与 appMatches/io.ts 同范式，R-07）。
 */
export function bindDeckEvents(): void {
  document.getElementById('btn-deck-paste')?.addEventListener('click', () => focusDeckImport());

  onAsync(ui.$('#btn-import'), 'click', async () => {
    const ta = ui.$('#deck-import') as HTMLTextAreaElement;
    const btn = ui.$('#btn-import') as HTMLButtonElement;
    if (!ta.value.trim()) return;
    setButtonLoading(btn, true);
    try {
      const res = await ui.api.importDeck(ta.value);
      setFormMsg('#import-msg', res.ok, res.ok ? t('deck.import.ok') : t('deck.import.err'));
      toast(res.ok ? 'ok' : 'err', res.ok ? t('toast.imported') : t('deck.import.err'));
      if (res.ok) ta.value = '';
    } catch {
      setFormMsg('#import-msg', false, t('deck.import.err'));
      toast('err', t('deck.import.err'));
    } finally {
      setButtonLoading(btn, false);
      ui.syncActionButtons();
    }
  });
  // 破坏性动作：danger + modal 二次确认（§4.3，替换 confirm()）
  onAsync(ui.$('#btn-clear-manual'), 'click', async () => {
    if (!(await confirmByKey('clearDeck'))) return;
    try {
      await ui.api.clearDeck();
      toast('ok', t('toast.cleared'));
    } catch {
      setFormMsg('#import-msg', false, t('deck.import.err'));
      toast('err', t('deck.import.err'));
    }
  });

  onAsync(ui.$('#btn-import-opp'), 'click', async () => {
    const ta = ui.$('#opp-deck-import') as HTMLTextAreaElement;
    const btn = ui.$('#btn-import-opp') as HTMLButtonElement;
    if (!ta.value.trim()) return;
    setButtonLoading(btn, true);
    try {
      const res = await ui.api.importOppDeck(ta.value);
      setFormMsg('#opp-import-msg', res.ok, res.ok ? t('oppdeck.ok') : t('oppdeck.err'));
      toast(res.ok ? 'ok' : 'err', res.ok ? t('toast.imported') : t('oppdeck.err'));
      if (res.ok) ta.value = '';
    } catch {
      setFormMsg('#opp-import-msg', false, t('oppdeck.err'));
      toast('err', t('oppdeck.err'));
    } finally {
      setButtonLoading(btn, false);
      ui.syncActionButtons();
    }
  });
  onAsync(ui.$('#btn-clear-opp'), 'click', async () => {
    if (!(await confirmByKey('clearOppDeck'))) return;
    try {
      await ui.api.clearOppDeck();
      toast('ok', t('toast.cleared'));
    } catch {
      setFormMsg('#opp-import-msg', false, t('oppdeck.err'));
      toast('err', t('oppdeck.err'));
    }
  });

  ui.$('#btn-decklib-retry')?.addEventListener('click', () => {
    void reloadDeckLib();
  });
  onAsync(ui.$('#btn-decklib-add'), 'click', async () => {
    const name = (ui.$('#decklib-name') as HTMLInputElement).value.trim();
    const code = (ui.$('#decklib-code') as HTMLTextAreaElement).value;
    const btn = ui.$('#btn-decklib-add') as HTMLButtonElement;
    if (!code.trim()) return;
    setButtonLoading(btn, true);
    try {
      const res = await ui.api.deckLibSave({ name, code });
      if (res.ok) {
        (ui.$('#decklib-name') as HTMLInputElement).value = '';
        (ui.$('#decklib-code') as HTMLTextAreaElement).value = '';
        setDeckLibMsg(true, t('decklib.saved'));
        toast('ok', t('toast.saved'));
        await reloadDeckLib({ force: true });
      } else {
        const errKey = res.error === 'badcode' ? 'decklib.err.badcode' : 'decklib.err';
        setDeckLibMsg(false, t(errKey));
        toast('err', t(errKey));
      }
    } catch {
      setDeckLibMsg(false, t('decklib.err'));
      toast('err', t('decklib.err'));
    } finally {
      setButtonLoading(btn, false);
      ui.syncActionButtons();
    }
  });

  onAsync(ui.$('#btn-decklib-save-current'), 'click', async () => {
    const btn = ui.$('#btn-decklib-save-current') as HTMLButtonElement;
    setButtonLoading(btn, true);
    try {
      const res = await ui.api.deckLibSaveCurrent();
      if (res.ok) {
        setDeckLibMsg(true, t('decklib.saved'));
        toast('ok', t('toast.saved'));
        await reloadDeckLib({ force: true });
      } else {
        const errKey = res.error === 'nodeck' ? 'decklib.err.nodeck' : 'decklib.err';
        setDeckLibMsg(false, t(errKey));
        toast('err', t(errKey));
      }
    } catch {
      setDeckLibMsg(false, t('decklib.err'));
      toast('err', t('decklib.err'));
    } finally {
      setButtonLoading(btn, false);
      ui.syncActionButtons();
    }
  });

  // 卡组库空态的两个主动作代理到表单里现成的按钮（§5.4）
  document.getElementById('btn-decklib-empty-add')?.addEventListener('click', () => {
    const input = document.getElementById('decklib-code');
    (input?.closest('.card') ?? input)?.scrollIntoView({ block: 'center' });
    (input as HTMLTextAreaElement | null)?.focus();
  });
  document.getElementById('btn-decklib-empty-save-current')?.addEventListener('click', () => {
    document.getElementById('btn-decklib-save-current')?.click();
  });

  // 输入内容联动按钮可用态
  for (const id of ['#deck-import', '#opp-deck-import', '#decklib-code']) {
    ui.$(id).addEventListener('input', () => ui.syncActionButtons());
  }
}
