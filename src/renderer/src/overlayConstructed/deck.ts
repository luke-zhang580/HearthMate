/**
 * 卡组面板：结构/数值双指纹、抽牌概率区块、DK 符文、主列表与备牌/衍生行、原位数值 patch。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, tOr, displayDeckName } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader } from '../shared/dom.js';
import { withTileLoader } from '../shared/tileLoader.js';
import {
  cardLinkedToOppSet,
  deckPanelHiddenForBg,
  deckRunesVisible,
  drawBucketPct,
  drawBucketUnknownRemaining,
  drawOddsColumnVisible,
  drawStatsVisible,
  mullKeepTone as mullKeepToneOf,
  oppCreatedLinkKeySet,
  pendingOverflowShouldShow,
  secretsFallbackToDeck,
  timesCountLabel,
  turnElapsedShouldShow,
  turnLineMode,
} from '../../../shared/overlay.js';
import {
  COST_BUCKETS,
  drawCumHint,
  oppCreatedLinkKeys,
  metaOf,
  metaNum,
  metaSourceOf,
  metaSampleSuffix,
} from '../overlayMath.js';
import { costBucketIndex } from '../../../shared/format.js';
import { ui, lastFp } from './state.js';
import { setTip, setTipKv } from '../ui/tip.js';
import {
  chevronize,
  fallbackAlertPlaceholders,
  footPill,
  renderAlertLine,
  renderSubChips,
  setOrder,
  orderAll,
  DECK_ORDER,
  type AlertItem,
  type SubChip,
} from './ui.js';

let drawStatsCollapsed = false;
const deckTiles = makeTileLazyLoader();

/** 抽牌概率块折叠态（工具条「区块」弹层与本模块共用同一本地键，不写 show*） */
export function getDrawStatsCollapsed(): boolean {
  return drawStatsCollapsed;
}

export function setDrawStatsCollapsed(v: boolean): void {
  drawStatsCollapsed = v;
}

export function drawStatsSection(deck: DeckVM): HTMLElement | null {
  const N = deck.totalRemaining;
  if (!drawStatsVisible(!!liveState()?.game.inGame, N, deck.drawOddsUnreliable)) return null;

  // 牌库内已知身份的牌按费用桶：卡组码牌 remaining + 洗入的生成牌 createdCards。
  // 两者都在牌库里、cost 都已知，必须与分母 N = deck.totalRemaining（日志牌库区实张数，
  // 含生成牌与未知牌）同口径；此前分子漏掉 createdCards，七档合计恒小于 100%，
  // 还和紧挨着的同名曲线柱对不上（P2-32）。曲线与徽章现在共用同一份桶。
  const deckBuckets = new Array(COST_BUCKETS.length).fill(0) as number[];
  for (const c of deck.cards) {
    if (c.remaining > 0) deckBuckets[costBucketIndex(c.cost)] += c.remaining;
  }
  for (const c of deck.createdCards) {
    if (c.count > 0) deckBuckets[costBucketIndex(c.cost)] += c.count;
  }
  const curveBuckets = deckBuckets;
  const curveMax = Math.max(1, ...curveBuckets);
  // 分母减去七档已知张数 = 身份未知的牌，单列一档补足 100%
  const unknownRemaining = drawBucketUnknownRemaining(N, deckBuckets);

  const wrap = document.createElement('div');
  wrap.className = 'draw-stats-block';

  const head = document.createElement('div');
  head.className = 'sep draw-stats-head';
  head.style.cursor = 'pointer';
  head.textContent = t('overlay.drawStats');
  chevronize(head, drawStatsCollapsed);
  ui.makeKeyboardClickable(head);
  head.addEventListener('click', (e) => {
    e.stopPropagation();
    drawStatsCollapsed = !drawStatsCollapsed;
    ui.render();
  });
  wrap.append(head);

  if (!drawStatsCollapsed) {
    const badges = document.createElement('div');
    badges.className = 'draw-stats-badges';
    for (let i = 0; i < COST_BUCKETS.length; i++) {
      const sum = deckBuckets[i];
      const pct = drawBucketPct(sum, N);
      const b = document.createElement('span');
      b.className = 'draw-stats-badge';
      b.textContent = `${COST_BUCKETS[i].label} ${pct}%`;
      setTip(b, fmt('overlay.manaLeft', { c: COST_BUCKETS[i].label, n: sum }));
      badges.append(b);
    }
    if (unknownRemaining > 0) {
      const b = document.createElement('span');
      b.className = 'draw-stats-badge is-unknown';
      b.textContent = `${t('deck.unknown')} ${drawBucketPct(unknownRemaining, N)}%`;
      setTip(b, `${t('deck.unknown')} · ${fmt('deck.remaining', { n: unknownRemaining })}`);
      badges.append(b);
    }
    wrap.append(badges);

    const curve = document.createElement('div');
    curve.className = 'mana-curve';
    for (let i = 0; i < COST_BUCKETS.length; i++) {
      const n = curveBuckets[i];
      const col = document.createElement('div');
      col.className = 'mana-curve-col';
      setTip(col, fmt('overlay.manaLeft', { c: COST_BUCKETS[i].label, n }));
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
 *
 * DeckStructureMustCover：renderDeckPanel 及其 section 实际读取、且必须触发整建的字段清单。
 * coverDeckStructure 锁死漏项（切片可多字段）；思考时间 / 英雄血量 / 计数器走 overlay.ts 原位 patch，不进本清单。
 */
type DeckStructureMustCover = {
  lang: string;
  solo: string | null;
  deck: {
    name: string;
    unknownCount: number;
    runes: DeckVM['runes'] | null;
    drawOddsUnreliable: boolean | null;
    sideboards: DeckVM['sideboards'];
    /** 普通模式整段不渲染「获得」分节，此时置 null（见 deckStructureSlice） */
    createdCards: DeckVM['createdCards'] | null;
    mulliganHand: NonNullable<DeckVM['mulliganHand']> | null;
    hand: NonNullable<DeckVM['hand']> | null;
    secrets: NonNullable<DeckVM['secrets']> | null;
    cards: unknown;
    hasDrawStats: boolean;
    record: NonNullable<DeckVM['record']> | null;
  } | null;
  game: {
    inGame: boolean;
    turn: number;
    myTurn: boolean;
    gameType: GameVM['gameType'];
    formatType: GameVM['formatType'];
    coinPlay: GameVM['coinPlay'];
    myClass: GameVM['myClass'];
    result: GameVM['result'];
    turnStartedAt: GameVM['turnStartedAt'];
    matchStartedAt: GameVM['matchStartedAt'];
    unsupportedMode: GameVM['unsupportedMode'];
    pendingOverflow: boolean;
    /** L-23：本地玩家未解析的告警行显隐是结构性的 */
    localUnresolved: boolean;
  };
  secrets: SecretVM | null;
  /** 身份已知的对手奥秘；漏进指纹会导致已确认列表静默不同步。 */
  secretsKnown: NonNullable<SecretVM['known']> | null;
  preview: boolean;
  effects: EffectVM[] | null;
  gameChangers: GameChangerVM[] | null;
  session: SessionRecapVM | null;
  board: BoardMinionVM[] | null;
  grave: { mine: GraveCardVM[] | null; pools: GravePoolsVM | null } | null;
  discover: DiscoverVM | null;
  showDiscover: boolean;
  showTimer: boolean;
  showSecrets: boolean;
  showOpponentPanel: boolean;
  showEffects: boolean;
  showPlayOrder: boolean;
  showGrave: boolean;
  overlayFold: Record<string, boolean>;
  metaSample: boolean;
  metaSources: unknown;
  cloudConstructed: NonNullable<AppState['cloud']>['constructed'] | null;
  graveCollapsed: boolean;
  drawCollapsed: boolean;
  meta: unknown;
};

function coverDeckStructure<T extends DeckStructureMustCover>(slice: T): T {
  return slice;
}

function deckStructureSlice(): unknown {
  const s = liveState()!;
  const st = s.settings;
  // 普通模式少渲染好几段：显隐是结构性的，必须进指纹，否则切模式后面板不重建
  const normal = s.settings.uiMode !== 'expert';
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
  if (st.showEffects && !normal && s.gameChangers?.mine)
    for (const e of s.gameChangers.mine) ids.push(e.cardId);
  const secretsOnDeck = st.showSecrets && !normal && !st.showOpponentPanel;
  if (secretsOnDeck && s.secrets) {
    for (const c of s.secrets.candidates) ids.push(c.cardId);
    for (const c of s.secrets.known ?? []) ids.push(c.cardId);
  }

  return coverDeckStructure({
    lang: s.lang,
    solo: ui.soloPanel,
    normal,
    deck: deck
      ? {
          name: deck.name,
          source: deck.source,
          code: deck.code ?? null,
          unknownCount: deck.unknownCount,
          runes: deck.runes ?? null,
          drawOddsUnreliable: deck.drawOddsUnreliable ?? null,
          sideboards: deck.sideboards,
          // 「获得」分节普通模式整段不出：留在指纹里会让每张衍生牌变化白重建整个面板
          createdCards: normal ? null : deck.createdCards,
          // 调度助手普通模式不出：手牌变化不该白重建整个面板
          mulliganHand: normal ? null : (deck.mulliganHand ?? null),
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
          hasDrawStats: !!(
            !normal &&
            s.game.inGame &&
            deck.totalRemaining > 0 &&
            !deck.drawOddsUnreliable
          ),
          record: deck.record ?? null,
        }
      : null,
    game: {
      inGame: s.game.inGame,
      turn: s.game.turn,
      myTurn: s.game.myTurn,
      gameType: s.game.gameType,
      formatType: s.game.formatType,
      coinPlay: s.game.coinPlay,
      myClass: s.game.myClass,
      result: s.game.result,
      turnStartedAt: s.game.turnStartedAt,
      matchStartedAt: s.game.matchStartedAt,
      unsupportedMode: s.game.unsupportedMode,
      pendingOverflow: !!s.game.pendingOverflow,
      localUnresolved: !!s.game.localUnresolved,
    },
    secrets: secretsOnDeck ? s.secrets : null,
    secretsKnown: secretsOnDeck ? (s.secrets?.known ?? null) : null,
    preview: st.overlayPreview,
    effects: st.showEffects ? (s.effects?.mine ?? null) : null,
    gameChangers: st.showEffects && !normal ? (s.gameChangers?.mine ?? null) : null,
    session: st.showSession ? (s.session ?? null) : null,
    board: st.showPlayOrder ? (s.board?.mine ?? null) : null,
    grave: st.showGrave ? { mine: s.grave?.mine ?? null, pools: s.grave?.pools ?? null } : null,
    // 发现区块：整段显隐 + 卡序 / 展示字段（sourceName、wr、inArenaPool）；不回退 metaStats
    discover: st.showDiscover ? (s.discover ?? null) : null,
    showDiscover: st.showDiscover,
    showTimer: st.showTimer,
    showSecrets: st.showSecrets,
    showOpponentPanel: st.showOpponentPanel,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showGrave: st.showGrave,
    overlayFold: { ...ui.overlayFold },
    metaSample: s.metaStatsSample,
    metaSources: ui.metaSourcesForIds(ids),
    cloudConstructed: s.cloud?.constructed ?? null,
    graveCollapsed: ui.graveMineCollapsed,
    drawCollapsed: drawStatsCollapsed,
    meta: ui.metaForIds(ids),
  });
}

/** 卡组面板数值指纹切片：行序由结构指纹锁定，remaining 按下标对应 */
function deckValueSlice(): unknown {
  const deck = liveState()?.deck;
  if (!deck) return null;
  return {
    r: deck.cards.map((c) => c.remaining),
    total: deck.totalRemaining,
    hand: deck.handSize,
    // 对手生成/衍生物可能牌变化时原位刷新「卡组联动」高亮
    link: liveState()?.opp ? oppCreatedLinkKeys(liveState()!.opp) : [],
  };
}

/** 卡组面板上次数值指纹 */
let lastDeckValueFp = '';

/** 卡组面板顶栏 DK 符文色块：血=红 / 霜=蓝 / 邪=绿，各带数量（总计≤3）；非 DK 卡组清空（可见性单源：shared/overlay.deckRunesVisible） */
function renderDeckRunes(deck: DeckVM | null): void {
  const host = document.getElementById('deck-runes');
  if (!host) return;
  host.innerHTML = '';
  const runes = deck?.runes;
  if (!runes || !deckRunesVisible(runes)) {
    setTip(host, '');
    return;
  }
  setTip(host, tOr('deck.runes', 'Runes'));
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

export function renderDeckPanel(): boolean {
  if (!liveState()) return false;
  if (ui.soloPanel && ui.soloPanel !== 'deck') return false;
  // 战棋对局：卡组面板无意义，隐藏（不更新指纹，回来时若 VM 未变可直接复用 DOM）
  if (deckPanelHiddenForBg(!!liveState()!.bg, !!ui.soloPanel)) {
    ui.deckPanel.classList.add('hidden');
    return false;
  }
  if (!ui.soloPanel) ui.deckPanel.classList.remove('hidden');

  const fp = contentFp(deckStructureSlice());
  const valueFp = contentFp(deckValueSlice());
  if (fp === lastFp.deck) {
    if (valueFp === lastDeckValueFp) return false;
    // 结构未变、仅 remaining/pct/计数数值变：原位 patch，不整面板重建
    // （行高不变，无需 refit/reconcile；patch 失败则落回整建兜底）
    const liveDeck = liveState()?.deck;
    if (liveDeck && patchDeckPanelValues(liveDeck)) {
      lastDeckValueFp = valueFp;
      return false;
    }
  }

  const deck = liveState()!.deck;
  const game = liveState()!.game;

  ui.$('#deck-title').textContent = displayDeckName(deck?.name, game.gameType, t('overlay.myDeck'));
  // §6.2 行 2：chip 化，各 ≤6 字；放不下时按「先后手 > W-L > 格式 > 职业」保留优先级截断
  const subChips: SubChip[] = [];
  if (game.myClass) subChips.push({ text: ui.tEnum('class', game.myClass), prio: 1 });
  if (game.formatType) subChips.push({ text: ui.tEnum('ft', game.formatType), prio: 2 });
  if (deck?.record) {
    subChips.push({
      text: fmt('decklib.record', { w: deck.record.w, l: deck.record.l, rate: deck.record.rate }),
      prio: 3,
    });
  }
  if (game.coinPlay === 'play') subChips.push({ text: t('overlay.goesFirst'), prio: 4 });
  if (game.coinPlay === 'coin') subChips.push({ text: t('overlay.goesSecond'), prio: 4 });
  renderSubChips(ui.$('#deck-sub'), subChips);
  // 面板职业色带（CSS [data-klass]）+ 行 1 职业点（我方实心圆）
  ui.deckPanel.dataset.klass = game.myClass ?? '';
  const dot = ui.deckPanel.querySelector<HTMLElement>('.klass-dot');
  if (dot) {
    dot.dataset.klass = game.myClass ?? '';
    setTip(dot, game.myClass ? ui.tEnum('class', game.myClass) : '');
  }
  renderDeckRunes(deck);

  const turnLine = ui.$('#turn-line');
  turnLine.innerHTML = '';
  turnLine.classList.remove('tone-warn', 'tone-rope');
  const lineMode = turnLineMode({ result: game.result, inGame: game.inGame, turn: game.turn });
  if (lineMode === 'result') {
    // §6.13 结算态：胜 ok / 负 err / 平中性，永远带字（不靠颜色单通道）
    const res = document.createElement('span');
    const tone = game.result === 'WON' ? 'win' : game.result === 'LOST' ? 'loss' : 'draw';
    res.className = `turn-result ${tone}`;
    res.textContent = ui.tEnum('result', game.result);
    turnLine.append(res);
    // my-turn 是 overlay.css 的既有类名，mine 是 tokens.css 第 2 档类名：两份样式并存期同写
    turnLine.className = 'panel-turn' + (game.result === 'WON' ? ' my-turn mine' : '');
  } else if (lineMode === 'turn') {
    const no = document.createElement('span');
    no.className = 'turn-no';
    no.textContent = fmt('overlay.turn', { n: Math.ceil(game.turn / 2) });
    const who = document.createElement('span');
    // 我方回合 = 「当前」用 accent（.my 旧类 / .mine 新类同写），对手回合空心圆
    who.className = game.myTurn ? 'turn-who my mine' : 'turn-who';
    who.textContent = game.myTurn ? t('overlay.myTurn') : t('overlay.oppTurn');
    turnLine.append(no, who);
    turnLine.className = 'panel-turn' + (game.myTurn ? ' my-turn mine' : '');
  } else {
    turnLine.className = 'panel-turn';
  }
  if (
    turnElapsedShouldShow(
      !!liveState()!.settings.showTimer,
      game.inGame,
      game.turnStartedAt,
      game.matchStartedAt,
    )
  ) {
    // 进度条按 75s 回合预算（shared/overlay.TURN_BUDGET_SEC）
    const elapsed = document.createElement('span');
    elapsed.id = 'turn-elapsed';
    // turn-clock 是 overlay.css 既有类名，turn-elapsed 是 tokens.css 第 2 档类名
    elapsed.className = 'turn-clock turn-elapsed';
    // 三条孤儿键（turnBudgetTip / turnRope / matchClock）的键值表由 updateTurnElapsed 写
    setTipKv(elapsed, [[t('overlay.turnRope'), t('overlay.turnBudgetTip')]]);
    turnLine.append(elapsed);
    const prog = document.createElement('div');
    prog.className = 'turn-progress';
    const fill = document.createElement('i');
    fill.id = 'turn-progress';
    prog.append(fill);
    turnLine.append(prog);
    ui.updateTurnElapsed();
    ui.ensureTurnElapsedTimer();
  }
  const body = ui.$('#deck-body');
  // 重建会瞬时清空 body 使滚动位置钳到 0：重建前记录、重建后恢复（P2-15a）
  const prevScroll = body.scrollTop;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）；withTileLoader 的 try/finally 保证出口恢复（O-11）
  deckTiles.reset();
  withTileLoader(deckTiles, () => buildDeckBody(body, deck, game));
  restoreScrollTop(body, prevScroll);
  lastFp.deck = fp;
  lastDeckValueFp = valueFp;
  return true;
}

function buildDeckBody(body: HTMLElement, deck: DeckVM | null, game: GameVM): void {
  // §6.4 告警：原先散落 body 的四条 .placeholder 合并成 header 下的一行（≤12 字 + 「+n」）
  const alerts: AlertItem[] = [];
  if (game.unsupportedMode) {
    alerts.push({ state: 'unknown', text: t(`overlay.unsupported.${game.unsupportedMode}`) });
  }
  // L-23：本地玩家未解析 → 整局事件被丢弃，面板为空不是「没牌」
  if (game.localUnresolved) alerts.push({ state: 'err', text: t('overlay.localUnresolved') });
  if (pendingOverflowShouldShow(game.inGame, game.pendingOverflow)) {
    alerts.push({ state: 'warn', text: t('overlay.pendingOverflow') });
  }
  if (deck?.drawOddsUnreliable) {
    alerts.push({ state: 'unknown', text: t('overlay.drawOddsUnreliable') });
  }
  if (!renderAlertLine(document.getElementById('deck-alert'), alerts, setTip)) {
    fallbackAlertPlaceholders(body, alerts, DECK_ORDER.placeholder);
  }

  // 普通模式只回答「牌库里还剩什么」：调度助手 / 抽牌概率 / 关键牌 / 奥秘候选 /
  // 衍生牌这几段一律不进面板——助手信息要么搬去贴屏竖条，要么只对专家有意义。
  // 早退放在渲染处，shared/overlay 的可见性纯函数（有测试锁）一个都不动。
  const normal = liveState()!.settings.uiMode !== 'expert';
  // §6.4 阶段区块（B 级，同一时刻最多 1 个）：调度 / 当前手牌 / 发现
  const mull = normal ? null : ui.mulliganSection();
  if (mull) {
    setOrder(mull, DECK_ORDER.stage);
    body.append(mull);
  }
  const handNow = ui.currentHandSection();
  if (handNow) {
    setOrder(handNow, DECK_ORDER.stage);
    body.append(handNow);
  }
  const mineSecrets = ui.mySecretsSection();
  if (mineSecrets) {
    setOrder(mineSecrets, DECK_ORDER.stage);
    body.append(mineSecrets);
  }
  const disc = ui.discoverSection();
  if (disc) {
    setOrder(disc, DECK_ORDER.stage);
    body.append(disc);
  }
  const session = liveState()?.session;
  if (liveState()?.settings.showSession && session) {
    const recap = document.createElement('div');
    recap.className = 'sep session-recap';
    const bits = [
      fmt('session.today', { w: session.wins, l: session.losses }),
      session.bgAvgPlace != null ? fmt('session.bgAvg', { n: session.bgAvgPlace }) : '',
      session.bgTop1 != null ? fmt('session.bgTop1', { n: session.bgTop1 }) : '',
      session.bgTop4 != null ? fmt('session.bgTop4', { n: session.bgTop4 }) : '',
      session.bgRatingDelta != null
        ? fmt('session.bgRating', {
            n: `${session.bgRatingDelta > 0 ? '+' : ''}${session.bgRatingDelta}`,
          })
        : '',
    ].filter(Boolean);
    recap.textContent = bits.join(' · ');
    setOrder(recap, DECK_ORDER.session);
    body.append(recap);
  }

  // 对手面板被关闭时，奥秘助手退而显示在卡组面板顶部
  if (
    !normal &&
    secretsFallbackToDeck(
      !!liveState()?.settings.showSecrets,
      !!liveState()?.settings.showOpponentPanel,
    )
  ) {
    const sec = ui.secretSection();
    if (sec) {
      setOrder(sec, DECK_ORDER.stage);
      body.append(sec);
    }
  }

  // §6.4 C 级折叠区块：关键牌 → 场上 → 入场序（抽牌概率 / 备牌 / 获得见下）
  if (liveState()!.settings.showEffects) {
    const gcMine = normal ? null : ui.gameChangersSection('mine');
    if (gcMine) {
      setOrder(gcMine, DECK_ORDER.keyCards);
      body.append(gcMine);
    }
    const fxMine = ui.effectsSection('mine');
    if (fxMine) {
      setOrder(fxMine, DECK_ORDER.board);
      body.append(fxMine);
    }
  }
  if (liveState()!.settings.showPlayOrder) {
    const po = ui.playOrderSection('mine');
    if (po) {
      setOrder(po, DECK_ORDER.playOrder);
      body.append(po);
    }
  }

  if (!deck || deck.cards.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.noDeck');
    setOrder(ph, DECK_ORDER.placeholder);
    body.append(ph);
    if (liveState()!.settings.showGrave) {
      const gEmpty = ui.graveSection('mine');
      if (gEmpty) {
        setOrder(gEmpty, DECK_ORDER.grave);
        body.append(gEmpty);
      }
    }
    const footEmpty = ui.$('#deck-footer');
    footEmpty.replaceChildren();
    if (liveState()!.settings.showTimer) ui.fillFooterThink(footEmpty);
    return;
  }

  const stats = normal ? null : drawStatsSection(deck);
  if (stats) {
    setOrder(stats, DECK_ORDER.drawStats);
    body.append(stats);
  }

  const N = deck.totalRemaining;
  // 调度阶段：对局中且回合 ≤1（换牌/起手揭示期）
  const mullPhase = !!(liveState()!.game.inGame && liveState()!.game.turn <= 1);
  const linkKeys = oppCreatedLinkKeySet(liveState()!.opp);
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
      // 可信时走 shared/overlay.mullKeepTone（≥55/≤45）；演示或聚合压成 mid
      mullKeepTone =
        liveState()!.metaStatsSample ||
        (keepSource === 'cloud' &&
          (liveState()!.cloud?.constructed?.aggregate || meta.mullKeepReliable !== true))
          ? 'mid'
          : mullKeepToneOf(k);
    }
    const rowEl = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right: timesCountLabel(c.remaining),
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
    if (c.remaining > 0 && cardLinkedToOppSet(c.cardId, linkKeys)) {
      rowEl.classList.add('linked');
      const prev = rowEl.getAttribute('title');
      setTip(rowEl, prev ? `${t('overlay.linked')} · ${prev}` : t('overlay.linked'));
    }
    setOrder(rowEl, DECK_ORDER.main);
    body.append(rowEl);
  }
  // 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）
  for (const g of deck.sideboards) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    const spare: HTMLElement[] = [sep];
    body.append(sep);
    for (const c of g.cards) {
      const row = ui.mkRow({
        cost: c.cost,
        name: c.name,
        right: timesCountLabel(c.remaining),
        cardId: c.cardId,
        rarity: c.rarity,
      });
      spare.push(row);
      body.append(row);
    }
    // 「.sep + 其下裸行」是同一区段：整段同 order，才不会被主列表行插花
    orderAll(spare, DECK_ORDER.spare);
  }
  if (normal) {
    // 「获得」分节整段不出；但未知身份的牌仍在牌库里，是「还剩什么」的一部分，
    // 保留成一条裸行（沿用 gained 档位，位置不动），否则底栏牌库数会对不上列表。
    if (deck.unknownCount > 0) {
      const unknown = ui.unknownRow(deck.unknownCount);
      setOrder(unknown, DECK_ORDER.gained);
      body.append(unknown);
    }
  } else if (deck.createdCards.length || deck.unknownCount > 0) {
    const sep = document.createElement('div');
    sep.className = 'sep';
    sep.textContent = t('overlay.created');
    const gained: HTMLElement[] = [sep];
    body.append(sep);
    for (const c of deck.createdCards) {
      const row = ui.mkRow({
        cost: c.cost,
        name: c.name,
        right: timesCountLabel(c.count),
        cardId: c.cardId,
      });
      gained.push(row);
      body.append(row);
    }
    if (deck.unknownCount > 0) {
      const unknown = ui.unknownRow(deck.unknownCount);
      gained.push(unknown);
      body.append(unknown);
    }
    orderAll(gained, DECK_ORDER.gained);
  }
  if (liveState()!.settings.showGrave) {
    const g = ui.graveSection('mine');
    if (g) {
      setOrder(g, DECK_ORDER.grave);
      body.append(g);
    }
  }
  renderDeckFooter(deck);
}

/** 卡组行 pct 列与悬停提示（整建与原位 patch 共用，保证两条路径输出一致） */
function deckRowPct(c: CardVM, N: number): { pct: string; pctTitle?: string } {
  const inGame = !!liveState()?.game.inGame;
  // 顶牌概率用实时牌库张数 N（含未知/获得牌），不用「仅列表 remaining 之和」
  const oddsOk =
    drawOddsColumnVisible(inGame, c.remaining, liveState()?.deck?.drawOddsUnreliable) && N > 0;
  const pct = oddsOk ? `${Math.round((c.remaining / N) * 100)}%` : '';
  let pctTitle = oddsOk ? drawCumHint(N, c.remaining) : undefined;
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
  const foot = ui.$('#deck-footer');
  foot.replaceChildren();
  // §6.1 槽⑦：牌库 / 手牌 / 今日 / 思考，四枚 .foot-pill（图标 + 数字）
  foot.append(footPill('i-deck', `${t('overlay.deck')} ${deck.totalRemaining}`, 'deck'));
  foot.append(footPill('i-hand', `${t('overlay.hand')} ${deck.handSize}`, 'hand'));
  const today = ui.sessionFootPill();
  if (today) foot.append(today);
  if (liveState()?.settings.showTimer) ui.fillFooterThink(foot);
}

/**
 * 数值指纹变化时的原位 patch（P2-15b）：行集合与顺序由结构指纹保证不变，
 * 只回写每行 ×remaining / pct / depleted、抽牌概率区块与底栏计数。
 * DOM 与 VM 对不上（防御性兜底）时返回 false，调用方落回整面板重建。
 */
export function patchDeckPanelValues(deck: DeckVM): boolean {
  // 空卡组走占位分支（底栏为空），与主列表路径结构不同：交回整建处理
  if (deck.cards.length === 0) return false;
  const body = ui.$('#deck-body');
  const rows = body.querySelectorAll<HTMLElement>('.row[data-deck-main]');
  if (rows.length !== deck.cards.length) return false;
  const N = deck.totalRemaining;
  // 联动键在循环外算一次、Set 查找（O-14；整建路径同口径）
  const liveOpp = liveState()?.opp;
  const linkKeys: ReadonlySet<string> = liveOpp ? oppCreatedLinkKeySet(liveOpp) : new Set();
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
    setTip(pctEl, pctTitle ?? '');
    row.classList.toggle('depleted', c.remaining === 0);
    const linked = c.remaining > 0 && cardLinkedToOppSet(c.cardId, linkKeys);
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
