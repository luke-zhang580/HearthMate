/**
 * 卡组面板：结构/数值双指纹、抽牌概率区块、DK 符文、主列表与备牌/衍生行、原位数值 patch。
 */
import { currentState as liveState } from '../shared/context.js';
import { t, fmt, fmtPlural, tOr, displayDeckName, isArenaGameType } from '../shared/i18n.js';
import { contentFp } from '../shared/schedule.js';
import { restoreScrollTop, makeTileLazyLoader } from '../shared/dom.js';
import { withTileLoader } from '../shared/tileLoader.js';
import {
  cardLinkedToOppSet,
  drawOddsFor,
  formatDrawPct,
  deckPanelHiddenForBg,
  deckTrackerVisibleCards,
  deckRunesVisible,
  gameRound,
  spareFoldKey,
  gravePanelVisible,
  oppCreatedLinkKeySet,
  ownHandCostDelta,
  ownHandSource,
  ownHandTurnLabel,
  OWN_HAND_SOURCE_ICON,
  OWN_HAND_SOURCE_I18N,
  ingestAlertKeys,
  secretsFallbackToDeck,
  timesCountLabel,
  turnElapsedShouldShow,
  turnLineMode,
} from '../../../shared/overlay.js';
import {
  oppCreatedLinkKeys,
  metaOf,
  metaNum,
  metaSourceOf,
  metaSampleSuffix,
} from '../overlayMath.js';
import type { RowMark } from '../shared/cardRow.js';
import { ui, lastFp } from './state.js';
import { appendSectionHost, renderSectionHost } from './sections.js';
import { buildDeckKnownSection } from './deckKnown.js';
import { setTip, setTipKv } from '../ui/tip.js';
import {
  fallbackAlertPlaceholders,
  footPill,
  renderAlertLine,
  renderSubChips,
  setOrder,
  orderAll,
  DECK_ORDER,
  chevronize,
  type AlertItem,
  type SubChip,
} from './ui.js';

const deckTiles = makeTileLazyLoader();

/**
 * 内容指纹直接用共享 contentFp（默认稳定哨兵 fp:err，不再令面板每帧 dirty 空转）。
 * IPC 连续 'state' 合并成一帧一次 render，始终以最新 state 为准（共享 rAF 合并基建）。
 *
 * DeckStructureMustCover：renderDeckPanel 及其 section 实际读取、且必须触发整建的字段清单。
 * coverDeckStructure 锁死漏项（切片可多字段）；思考时间 / 英雄血量 / 计数器走 overlay.ts 原位 patch，
 * 回合行走 renderTurnLine 自己的指纹，都不进本清单。
 */
type DeckStructureMustCover = {
  lang: string;
  solo: string | null;
  deck: {
    name: string;
    unknownCount: number;
    runes: DeckVM['runes'] | null;
    sideboards: DeckVM['sideboards'];
    /** 两档都渲染（普通模式只是不出分节标题，行仍在），见 buildDeckGained */
    createdCards: DeckVM['createdCards'];
    /** 牌库顶 / 底已知牌：行集合与顺序都是结构性的 */
    topKnown: DeckVM['topKnown'];
    bottomKnown: DeckVM['bottomKnown'];
    cards: unknown;
    /** B2-16：卡组模型已污染时整面板降级（上界计数、无概率列、告警行），是结构性的 */
    modelTainted: boolean;
    /** 我方手牌：张数 / 身份 / 来源 / 入手回合是结构性的（费用与久持走数值指纹） */
    hand: unknown;
    record: NonNullable<DeckVM['record']> | null;
  } | null;
  game: {
    inGame: boolean;
    gameType: GameVM['gameType'];
    formatType: GameVM['formatType'];
    coinPlay: GameVM['coinPlay'];
    myClass: GameVM['myClass'];
    result: GameVM['result'];
    matchStartedAt: GameVM['matchStartedAt'];
    unsupportedMode: GameVM['unsupportedMode'];
    pendingOverflow: boolean;
    /** L9 / C2-09：打出序列截断的告警行显隐是结构性的 */
    playTimelineTruncated: boolean;
    /** L-23：本地玩家未解析的告警行显隐是结构性的 */
    localUnresolved: boolean;
    /** B1-13：日志摄入异常（`hs.logIngestError`）的告警行显隐同理 */
    logIngest: boolean;
  };
  secrets: SecretVM | null;
  /** 身份已知的对手奥秘；漏进指纹会导致已确认列表静默不同步。 */
  secretsKnown: NonNullable<SecretVM['known']> | null;
  preview: boolean;
  /** 今日会话只有 W-L 上卡组面板（D2-24）：[wins, losses] */
  session: readonly [number, number] | null;
  board: BoardMinionVM[] | null;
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
  // meta（云端胜率）只被卡组行的 pct 提示消费（deckRowPct），所以查表 id 只收卡组自己的牌。
  // 此前把墓地 / 持续物 / 奥秘候选的 id 也收进来，于是「墓地多一张牌」会经 metaForIds
  // 改变结构指纹、整面板重建——独立宿主就白做了。
  const ids: string[] = [];
  if (deck) {
    for (const c of deck.cards) ids.push(c.cardId);
    for (const c of deck.createdCards) ids.push(c.cardId);
    for (const g of deck.sideboards) for (const c of g.cards) ids.push(c.cardId);
  }
  const showGrave = gravePanelVisible(s.settings.uiMode, st.showGrave);
  const secretsOnDeck = st.showSecrets && !normal && !st.showOpponentPanel;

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
          sideboards: deck.sideboards,
          // 普通模式不出分节标题，但衍生牌仍逐行渲染（否则列表张数与底栏「牌库 N」对不上），
          // 因此两档都要进指纹
          createdCards: deck.createdCards,
          topKnown: deck.topKnown ?? [],
          bottomKnown: deck.bottomKnown ?? [],
          // 主列表只渲染 remaining>0：抽光（在手/离库）进出列表是结构性的；
          // 仍可见行的张数变化走数值指纹。
          // 灰显档下 remaining=0 的行留在列表里：进出列表的口径由 overlayShowDrawn 决定，
          // 两个指纹与两条渲染路径必须用同一个值，否则整建与原位 patch 会对不上行
          cards: deckTrackerVisibleCards(deck.cards, st.overlayShowDrawn).map((c) => [
            c.cardId,
            c.name,
            c.cost,
            c.rarity ?? '',
            c.premium ?? 0,
            c.initial,
          ]),
          // 手牌区：进出手牌、身份与来源变化都要整建；当前费用 / 久持回合数走数值指纹原位 patch
          hand: (deck.hand ?? []).map((c) => [
            c.cardId,
            c.name,
            ownHandSource(c),
            c.forged ? 1 : 0,
            c.creatorName ?? '',
            c.turn ?? -1,
          ]),
          record: deck.record ?? null,
          modelTainted: !!deck.modelTainted,
        }
      : null,
    game: {
      inGame: s.game.inGame,
      // turn / myTurn / turnStartedAt **不在**结构指纹里：它们只影响 #turn-line 一行，
      // 放进来等于每次回合切换把 30 个卡条连同卡图背景整建一遍（docs/12 §4.4）。
      // 那一行由 renderTurnLine 按自己的指纹重建。
      gameType: s.game.gameType,
      formatType: s.game.formatType,
      coinPlay: s.game.coinPlay,
      myClass: s.game.myClass,
      result: s.game.result,
      matchStartedAt: s.game.matchStartedAt,
      unsupportedMode: s.game.unsupportedMode,
      pendingOverflow: !!s.game.pendingOverflow,
      playTimelineTruncated: !!s.game.playTimelineTruncated,
      localUnresolved: !!s.game.localUnresolved,
      logIngest: !!s.hs?.logIngestError,
    },
    secrets: secretsOnDeck ? s.secrets : null,
    secretsKnown: secretsOnDeck ? (s.secrets?.known ?? null) : null,
    preview: st.overlayPreview,
    // effects / grave 的内容不进结构指纹：它们各有常驻宿主与自己的指纹（sections.ts）。
    // 开关仍要进——关掉时宿主虽在、内容为空，但空宿主折 0 高不影响布局，
    // 留着开关是为了让「关掉时其它区块的 order 计算」这类未来改动不至于悄悄失效。
    // 只有 W-L 上这块面板（战棋四项在战棋面板，D2-24）：四项变了不必整建卡组列表
    session: st.showSession && s.session ? ([s.session.wins, s.session.losses] as const) : null,
    board: st.showPlayOrder ? (s.board?.mine ?? null) : null,
    // 发现区块：整段显隐 + 卡序 / 展示字段（sourceName、wr、inArenaPool）；不回退 metaStats
    discover: st.showDiscover ? (s.discover ?? null) : null,
    showDiscover: st.showDiscover,
    showTimer: st.showTimer,
    showSecrets: st.showSecrets,
    showOpponentPanel: st.showOpponentPanel,
    showEffects: st.showEffects,
    showPlayOrder: st.showPlayOrder,
    showGrave,
    overlayShowDrawn: !!st.overlayShowDrawn,
    // 概率列的有无会改变行的子节点结构，必须走整建而不是原位 patch
    overlayDrawOdds: !!st.overlayDrawOdds,
    overlayFold: { ...ui.overlayFold },
    metaSample: s.metaStatsSample,
    metaSources: ui.metaSourcesForIds(ids),
    cloudConstructed: s.cloud?.constructed ?? null,
    meta: ui.metaForIds(ids),
  });
}

/** 卡组面板数值指纹切片：行序由结构指纹锁定，remaining 按下标对应 */
function deckValueSlice(): unknown {
  const deck = liveState()?.deck;
  if (!deck) return null;
  return {
    r: deckTrackerVisibleCards(deck.cards, liveState()?.settings.overlayShowDrawn).map(
      (c) => c.remaining,
    ),
    total: deck.totalRemaining,
    hand: deck.handSize,
    // 手牌行的费用（减费/加费）与久持回合数：行集合不变，走原位 patch
    handRows: (deck.hand ?? []).map((c) => [c.cost, c.baseCost ?? -1, c.turnsInHand ?? 0]),
    // 对手生成/衍生物可能牌变化时原位刷新「卡组联动」高亮
    link: liveState()?.opp ? oppCreatedLinkKeys(liveState()!.opp) : [],
  };
}

/** 卡组面板上次数值指纹 */
let lastDeckValueFp = '';
/** 回合行上次指纹（独立于面板结构指纹） */
let lastTurnLineFp = '';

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

/**
 * 回合行（§6.2 行 3）单独一条指纹，**不进卡组面板结构指纹**。
 *
 * 此前 turn / myTurn / turnStartedAt 都在结构指纹里：每次回合切换整个面板
 * `innerHTML = ''` 重建一次（docs/12 §4.4）——30 行卡组就是每回合重建 30 个卡条、
 * 重设 30 张卡图背景，而真正变的只有这一行 24px 的文字。
 * 现在它按自己的指纹独立重建，回合切换只动这一个节点。
 *
 * turnStartedAt / matchStartedAt 只取「有没有」而不取值：秒表每秒推进一次，
 * 取值会让这条指纹每秒都脏；它们在这里只决定秒表节点造不造。
 */
function renderTurnLine(game: GameVM): void {
  const showTimer = !!liveState()!.settings.showTimer;
  const fp = contentFp({
    lang: liveState()!.lang,
    result: game.result,
    inGame: game.inGame,
    turn: game.turn,
    myTurn: game.myTurn,
    showTimer,
    hasTurnStart: game.turnStartedAt != null,
    hasMatchStart: game.matchStartedAt != null,
  });
  if (fp === lastTurnLineFp) return;
  lastTurnLineFp = fp;

  const turnLine = ui.$('#turn-line');
  turnLine.innerHTML = '';
  const lineMode = turnLineMode({ result: game.result, inGame: game.inGame, turn: game.turn });
  if (lineMode === 'result') {
    // §6.13 结算态：胜 ok / 负 err / 平中性，永远带字（不靠颜色单通道）
    const res = document.createElement('span');
    const tone = game.result === 'WON' ? 'win' : game.result === 'LOST' ? 'loss' : 'draw';
    res.className = `turn-result ${tone}`;
    res.textContent = ui.tEnum('result', game.result);
    turnLine.append(res);
    turnLine.className = 'panel-turn' + (game.result === 'WON' ? ' mine' : '');
  } else if (lineMode === 'turn') {
    const no = document.createElement('span');
    no.className = 'turn-no';
    no.textContent = fmt('overlay.turn', { n: gameRound(game.turn) });
    const who = document.createElement('span');
    // 我方回合 = 「当前」用 accent；对手回合空心圆
    who.className = game.myTurn ? 'turn-who mine' : 'turn-who';
    who.textContent = game.myTurn ? t('overlay.myTurn') : t('overlay.oppTurn');
    turnLine.append(no, who);
    turnLine.className = 'panel-turn' + (game.myTurn ? ' mine' : '');
  } else {
    turnLine.className = 'panel-turn';
  }
  if (turnElapsedShouldShow(showTimer, game.inGame, game.turnStartedAt, game.matchStartedAt)) {
    // 进度条按 75s 回合预算（shared/overlay.TURN_BUDGET_SEC）
    const elapsed = document.createElement('span');
    elapsed.id = 'turn-elapsed';
    elapsed.className = 'turn-elapsed';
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

  // 回合行与墓地 / 持续物都走自己的指纹，且必须在结构早退**之前**跑：
  // 面板不重建时，正是靠这几行让它们照常更新（docs/12 §4.4）
  renderTurnLine(liveState()!.game);
  renderSectionHost('grave', 'mine');
  renderSectionHost('effects', 'mine');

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

  const body = ui.$('#deck-body');
  // 重建会瞬时清空 body 使滚动位置钳到 0：重建前记录、重建后恢复（P2-15a）
  const prevScroll = body.scrollTop;
  // §6.13 等待卡是 overlay.html 里的常驻节点（overlay.ts 的 applyPhase 按阶段填内容、每帧
  // getElementById 找它）。整建时随列表一起清掉，applyPhase 此后每帧取到 null 早退，
  // body[data-phase] 又把其余子节点全藏了——预览 / 独立卡组窗只剩标题和底栏（D2-03）。
  // 与墓地 / 持续物的常驻宿主同一做法：清空前摘下，建完挂回（CSS order -3 负责落位）。
  const waiting = document.getElementById('deck-waiting');
  const keepWaiting = waiting?.parentElement === body ? waiting : null;
  body.innerHTML = '';
  // 本面板 build 期间 mkRow 全部走懒加载（P2-15c）；withTileLoader 的 try/finally 保证出口恢复（O-11）
  deckTiles.reset();
  withTileLoader(deckTiles, () => buildDeckBody(body, deck, game));
  if (keepWaiting) body.prepend(keepWaiting);
  restoreScrollTop(body, prevScroll);
  lastFp.deck = fp;
  lastDeckValueFp = valueFp;
  return true;
}

/**
 * §6.4 告警：原先散落 body 的四条 .placeholder 合并成 header 下的一行（≤12 字 + 「+n」）。
 * header 下那一行不存在（旧 HTML / 独立面板窗）时退回 body 里的 .placeholder。
 */
function buildDeckAlerts(body: HTMLElement, game: GameVM, deck: DeckVM | null): void {
  const alerts: AlertItem[] = [];
  if (game.unsupportedMode) {
    alerts.push({ state: 'unknown', text: t(`overlay.unsupported.${game.unsupportedMode}`) });
  }
  // L-23 本地玩家未解析（整局事件被丢弃，面板为空不是「没牌」）/ 追赶丢事件 / B1-13 日志读取降级、
  // 行格式漂移（记牌可能不准，明细在主窗状态页「日志摄入」一行）：口径单源，战棋面板与独立对手窗
  // 同用一份（IR-F-07）。三条之间的顺序与旧写法一致，告警行按严重度排序后上行
  for (const a of ingestAlertKeys({
    inGame: game.inGame,
    localUnresolved: game.localUnresolved,
    pendingOverflow: game.pendingOverflow,
    logIngestError: liveState()?.hs?.logIngestError,
  })) {
    alerts.push({ state: a.state, text: t(a.key) });
  }
  // L9 / C2-09：本局打出序列超长被截断——依赖「最早打出」的生成池条件不再可全信
  if (game.inGame && game.playTimelineTruncated) {
    alerts.push({ state: 'unknown', text: t('overlay.playTimelineTruncated') });
  }
  // B2-16：牌库整体变形 / 送进虚空后逐张剩余只是上界，概率列不再给（不拿错数冒充精度）
  if (deck?.modelTainted) {
    alerts.push({ state: 'unknown', text: t('overlay.deckModelTainted') });
  }
  if (!renderAlertLine(document.getElementById('deck-alert'), alerts, setTip)) {
    fallbackAlertPlaceholders(body, alerts, DECK_ORDER.placeholder);
  }
}

/**
 * 今日会话摘要（§6.4 B 级）：一行 `.sep`，只放 W-L。
 * 战棋四项（场均 / 吃鸡 / 前四 / 段位）原先也拼在这一行：构筑局里用不上、窄宽时把行尾硬裁成
 * 「MMI」，而战棋局里卡组面板又是隐藏的，四项反倒没有出口——现在只进战棋面板（D2-24，
 * overlayBg/session.ts）。文字进内层 span 以便省略号截断，完整内容挂 tip。
 */
function buildSessionRecap(body: HTMLElement): void {
  const session = liveState()?.session;
  if (!liveState()?.settings.showSession || !session) return;
  const recap = document.createElement('div');
  recap.className = 'sep session-recap';
  const text = fmt('session.today', { w: session.wins, l: session.losses });
  const span = document.createElement('span');
  span.className = 'txt';
  span.textContent = text;
  recap.append(span);
  setTip(recap, text);
  setOrder(recap, DECK_ORDER.session);
  body.append(recap);
}

/**
 * 主列表之前的区块：发现助手 → 今日会话 → 奥秘助手退路 → 持续物 / 入场顺序。
 *
 * 普通模式只回答「牌库里还剩什么」：奥秘候选 / 衍生牌不进面板。
 * 墓地两边都渲染（gravePanelVisible），不跟专家档绑在一起。
 * 我方手牌两档都渲染（buildDeckHandSection，紧跟在本段之后）：它是高亮的落点，
 * 「游戏里看得见」不等于「有一行可以悬停」。我方奥秘仍不展示；传说任务不得再冒充奥秘上屏。
 */
function buildDeckStageSections(body: HTMLElement, normal: boolean): void {
  // §6.4 阶段区块（B 级）：发现。调度助手已搬到换牌展示牌上方的贴牌舞台。
  const disc = ui.discoverSection();
  if (disc) {
    setOrder(disc, DECK_ORDER.stage);
    body.append(disc);
  }
  buildSessionRecap(body);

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

  // §6.4 C 级折叠区块：场上 → 入场序；备牌在主列表后，默认可收起。
  // 墓地与持续物走常驻宿主（sections.ts），内容按自己的指纹更新，不连累整面板重建。
  appendSectionHost(body, 'effects', 'mine', DECK_ORDER.board);
  if (liveState()!.settings.showPlayOrder) {
    const po = ui.playOrderSection('mine');
    if (po) {
      setOrder(po, DECK_ORDER.playOrder);
      body.append(po);
    }
  }
}

/** 手牌行右端：有费用变化时给「现费←原费」，否则给入手回合（都没有就留空） */
function deckHandRight(c: OwnHandCardVM): string {
  if (ownHandCostDelta(c) && c.baseCost != null) return `${c.cost}←${c.baseCost}`;
  const turn = ownHandTurnLabel(c);
  if (!turn) return '';
  return turn.kind === 'start' ? t('overlay.oppHandStart') : fmt('overlay.turn', { n: turn.round });
}

/** 手牌行的 tooltip 键值表（整建与原位 patch 共用，保证两条路径一致） */
function deckHandTipRows(c: OwnHandCardVM): [string, string][] {
  const rows: [string, string][] = [
    [t('overlay.oppHandSource'), t(OWN_HAND_SOURCE_I18N[ownHandSource(c)])],
  ];
  if (c.creatorName) {
    rows.push([t('legend.mark.created'), fmt('overlay.createdBy', { name: c.creatorName })]);
  }
  if (ownHandCostDelta(c) && c.baseCost != null) {
    rows.push([t('builder.cost'), `${c.cost} ← ${c.baseCost}`]);
  }
  const turn = ownHandTurnLabel(c);
  if (turn) {
    rows.push([
      t('overlay.oppHandEntered'),
      turn.kind === 'start' ? t('overlay.oppHandStart') : fmt('overlay.turn', { n: turn.round }),
    ]);
  }
  if (c.turnsInHand) rows.push([fmtPlural('overlay.oppHandAged', c.turnsInHand), '']);
  return rows;
}

/**
 * 我方手牌逐张（契约 `DeckVM.hand`）。
 *
 * 记牌器回答「牌库里还剩什么」，手上这几张游戏里本来看得见——单独成区不是为了再看一遍，
 * 而是为了给「悬停 / 钉住一张牌 → 记牌器里受影响的行发光」提供**可悬停、可定位的一行**：
 * 内存侧车上报的游戏内悬停与弹层钉住都要在这里找到对应行涂 `.synergy-src`（overlay.ts）。
 * 结构与对手手牌区（opp.ts buildOppHandSection）对称；普通 / 专家两档都渲染（对局事实类）。
 *
 * 一行读法：宝石 = 当前费用（变过费的走 `.cost-down` / `.cost-up` 角标），卡名，
 * marks = 来源（生成 / 偷取 / 牌库外获得）与锻造，右端 = 「现费←原费」或入手回合。
 */
function buildDeckHandSection(body: HTMLElement, deck: DeckVM): void {
  const hand = deck.hand ?? [];
  if (!hand.length) return;
  const collapsed = !!ui.overlayFold.myHand;
  const block: HTMLElement[] = [];
  const sep = document.createElement('div');
  sep.className = 'sep deck-hand-head';
  const label = document.createElement('span');
  label.className = 'sep-label';
  label.textContent = fmt('deck.hand', { n: hand.length });
  sep.append(label);
  setTipKv(sep, [[t('overlay.hand'), t('overlay.myHandTip')]]);
  chevronize(sep, collapsed);
  ui.bindOverlayFold(sep, 'myHand');
  block.push(sep);
  body.append(sep);
  if (collapsed) {
    orderAll(block, DECK_ORDER.hand);
    return;
  }
  for (const c of hand) {
    const source = ownHandSource(c);
    const marks: RowMark[] = [];
    const sourceIcon = OWN_HAND_SOURCE_ICON[source];
    // 正常抽到不占标记位（默认路径）；生成 / 偷取 / 牌库外获得各一枚，锻造再加一枚
    if (sourceIcon) marks.push({ id: sourceIcon, label: t(OWN_HAND_SOURCE_I18N[source]) });
    if (c.forged) marks.push({ id: 'i-forge', label: t('legend.mark.forged') });
    const row = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right: deckHandRight(c),
      cardId: c.cardId,
      marks,
      costDelta: ownHandCostDelta(c) ?? undefined,
    });
    // 手牌行标记：原位 patch 与用例都按它定位（区别于主列表 / 备牌 / 衍生行）
    row.dataset.myHand = '1';
    setTipKv(row, deckHandTipRows(c));
    block.push(row);
    body.append(row);
  }
  orderAll(block, DECK_ORDER.hand);
}

function buildDeckBody(body: HTMLElement, deck: DeckVM | null, game: GameVM): void {
  buildDeckAlerts(body, game, deck);
  const normal = liveState()!.settings.uiMode !== 'expert';
  buildDeckStageSections(body, normal);
  // 手牌区在「无卡组」早退之前：牌库没解析出来（身份未知的对局）时，手上这几张仍是实打实的事实
  if (deck) buildDeckHandSection(body, deck);

  if (!deck || deck.cards.length === 0) {
    const ph = document.createElement('div');
    ph.className = 'placeholder';
    ph.textContent = t('overlay.noDeck');
    setOrder(ph, DECK_ORDER.placeholder);
    body.append(ph);
    appendSectionHost(body, 'grave', 'mine', DECK_ORDER.grave);
    const footEmpty = ui.$('#deck-footer');
    footEmpty.replaceChildren();
    if (liveState()!.settings.showTimer) ui.fillFooterThink(footEmpty);
    return;
  }

  const linkKeys = oppCreatedLinkKeySet(liveState()!.opp);
  const tainted = !!deck.modelTainted;
  const oddsOn = !!liveState()!.settings.overlayDrawOdds && !tainted;
  for (const c of deckTrackerVisibleCards(deck.cards, liveState()!.settings.overlayShowDrawn)) {
    const { pct, pctTitle } = deckRowPct(c, deck.totalRemaining, oddsOn);
    const rowEl = ui.mkRow({
      cost: c.cost,
      name: c.name,
      right: deckMainCountLabel(c.remaining, tainted),
      pct,
      pctTitle,
      cardId: c.cardId,
      rarity: c.rarity,
      depleted: !tainted && c.remaining === 0,
      premium: c.premium,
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
  // 牌库顶 / 底已知牌：主列表回答「还剩什么」，这两段回答「下一抽是什么」（顺序即抽到顺序）
  buildDeckKnownSection(body, deck.topKnown ?? [], {
    titleKey: 'overlay.deckTopKnown',
    order: DECK_ORDER.known,
    flag: 'top',
    preferSource: true,
  });
  buildDeckKnownSection(body, deck.bottomKnown ?? [], {
    titleKey: 'overlay.deckBottomKnown',
    order: DECK_ORDER.known,
    flag: 'bottom',
    preferSource: true,
  });
  buildDeckSideboards(body, deck);
  buildDeckGained(body, deck, normal);
  appendSectionHost(body, 'grave', 'mine', DECK_ORDER.grave);
  renderDeckFooter(deck);
}

/**
 * 备牌区（乐队经理 ETC 的乐队 / 千变机甲的模块）：C 级可折叠，默认展开。
 *
 * 每组一把折叠钥匙 `spare:<ownerCardId>`（shared/overlay.spareFoldKey）：
 * 一局里可以同时有好几组备牌，共用一把 `spare` 时折起其中一组、另外几组跟着一起没了。
 * 该组还没有自己的键时落回基键 `spare` —— 工具面板里那个「备牌」开关写的就是它，
 * 于是「全部折起」仍然是一次点击的事。
 */
function buildDeckSideboards(body: HTMLElement, deck: DeckVM): void {
  const spareDefault = !!ui.overlayFold.spare;
  for (const g of deck.sideboards) {
    const foldKey = spareFoldKey(g.ownerCardId);
    const spareCollapsed = ui.overlayFold[foldKey] ?? spareDefault;
    const wrap = document.createElement('div');
    wrap.className = 'sideboard-block';
    const sep = document.createElement('div');
    sep.className = 'sep sideboard-head';
    const remain = g.cards.reduce((sum, c) => sum + c.remaining, 0);
    const label = document.createElement('span');
    label.className = 'sep-label';
    label.textContent = `${g.ownerName} · ${t('deck.sideboard')}`;
    sep.append(label);
    const cnt = document.createElement('span');
    cnt.className = 'sep-count';
    cnt.textContent = timesCountLabel(remain);
    sep.append(cnt);
    chevronize(sep, spareCollapsed);
    ui.bindOverlayFold(sep, foldKey);
    sep.dataset.spareKey = foldKey;
    wrap.append(sep);
    if (!spareCollapsed) {
      for (const c of g.cards) {
        wrap.append(
          ui.mkRow({
            cost: c.cost,
            name: c.name,
            right: timesCountLabel(c.remaining),
            cardId: c.cardId,
            rarity: c.rarity,
            depleted: c.remaining === 0,
          }),
        );
      }
    }
    setOrder(wrap, DECK_ORDER.spare);
    body.append(wrap);
  }
}

/**
 * 「获得 / 洗入」分节；普通模式不出分节标题，但行要留。
 *
 * 衍生 / 洗入的牌**就在牌库里**，底栏「牌库 N」把它们算在内。普通模式此前整段不渲染，
 * 于是列表张数与底栏那个数对不上——用户唯一能做的解释是「记牌器漏了几张」。
 * 分节标题（B 级信息）仍然不出，行沿用 gained 档位裸着排，位置不动。
 */
function buildDeckGained(body: HTMLElement, deck: DeckVM, normal: boolean): void {
  if (normal) {
    for (const c of deck.createdCards) {
      const row = ui.mkRow({
        cost: c.cost,
        name: c.name,
        right: timesCountLabel(c.count),
        cardId: c.cardId,
      });
      row.dataset.deckGained = '1';
      setOrder(row, DECK_ORDER.gained);
      body.append(row);
    }
    // 未知身份的牌同理：也是「还剩什么」的一部分
    if (deck.unknownCount > 0) {
      const unknown = ui.unknownRow(deck.unknownCount);
      setOrder(unknown, DECK_ORDER.gained);
      body.append(unknown);
    }
    return;
  }
  if (!deck.createdCards.length && deck.unknownCount === 0) return;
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
    row.dataset.deckGained = '1';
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

/**
 * 主列表行的张数标签（整建与原位 patch 共用）。卡组模型已污染（B2-16）时剩余只是上界：
 * 写「≤n」，抽光的写空串（与对手侧「推算不可靠」同口径）。
 */
function deckMainCountLabel(remaining: number, tainted: boolean): string {
  if (!tainted) return timesCountLabel(remaining);
  return remaining > 0 ? `≤${remaining}` : '';
}

/**
 * 卡组行 pct 列与悬停提示（整建与原位 patch 共用，保证两条路径输出一致）。
 *
 * pct 列 = 下一抽抽到这张牌的概率（docs/12 §4.2：README 一直承诺，95c215e 删掉后
 * 这一格空着白占 34px）。分母是牌库剩余张数 `totalRemaining`，与底栏「牌库 N」同一个数；
 * 悬停再给 2 / 3 抽内的累计（超几何，纯函数在 shared/overlay/prob.ts）。
 * 已抽光的牌返回空串而不是 0.0%——灰显档下它还在列表里，写个 0 会让人以为还有机会。
 * 设置关掉时返回 `undefined`：buildCardRow 据此整列不造，34px 还给卡名。
 */
function deckRowPct(
  c: CardVM,
  deckLeft: number,
  oddsOn: boolean,
): { pct: string | undefined; pctTitle?: string } {
  const odds = oddsOn ? drawOddsFor(c.remaining, deckLeft) : null;
  const pct = oddsOn ? (odds ? formatDrawPct(odds.next) : '') : undefined;
  const lines: string[] = [];
  if (odds) {
    lines.push(`${t('overlay.drawNext')} ${formatDrawPct(odds.next)}`);
    for (const w of odds.within) {
      lines.push(`${fmt('overlay.drawWithin', { n: w.draws })} ${formatDrawPct(w.chance)}`);
    }
  }
  const meta = metaOf(c.cardId);
  const wrSource = metaSourceOf(c.cardId, 'wr');
  if (meta?.wr != null) {
    lines.push(
      fmt('meta.wr', { wr: metaNum(meta.wr) }) +
        metaSampleSuffix(wrSource) +
        (meta.wrN ? ` · ${fmt('meta.sampleN', { n: meta.wrN })}` : ''),
    );
  } else if (meta?.wrReliable === false && isArenaGameType(liveState()?.game.gameType)) {
    // IR-C-14：竞技场对局里 wr 只留竞技场口径——表外 / 样本不足的牌宿主已清掉构筑胜率并标
    // wrReliable=false：写「—」并注明竞技场样本不足，不挂任何构筑注记
    lines.push(
      t('meta.wrArenaLowSample') + (meta.wrN ? ` · ${fmt('meta.sampleN', { n: meta.wrN })}` : ''),
    );
  }
  return { pct, pctTitle: lines.length ? lines.join('\n') : undefined };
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
 * 手牌行的原位 patch：只回写当前费用（宝石数字与费用变化角标）、右端标签与 tooltip。
 * 行集合、顺序与来源标记由结构指纹保证不变；折叠态没有行可写，直接算通过。
 * DOM 与 VM 对不上时返回 false，由调用方落回整面板重建。
 */
function patchDeckHandRows(deck: DeckVM): boolean {
  const hand = deck.hand ?? [];
  const rows = ui.$('#deck-body').querySelectorAll<HTMLElement>('.row[data-my-hand]');
  if (rows.length === 0) return hand.length === 0 || !!ui.overlayFold.myHand;
  if (rows.length !== hand.length) return false;
  for (let i = 0; i < hand.length; i++) {
    const c = hand[i]!;
    const row = rows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const gem = row.querySelector<HTMLElement>('.gem');
    const cnt = row.querySelector<HTMLElement>('.cnt');
    if (!gem || !cnt) return false;
    gem.textContent = String(c.cost);
    const delta = ownHandCostDelta(c);
    gem.classList.toggle('cost-down', delta === 'down');
    gem.classList.toggle('cost-up', delta === 'up');
    cnt.textContent = deckHandRight(c);
    setTipKv(row, deckHandTipRows(c));
  }
  return true;
}

/**
 * 数值指纹变化时的原位 patch（P2-15b）：行集合与顺序由结构指纹保证不变，
 * 只回写每行 ×remaining / pct / depleted、抽牌概率区块与底栏计数。
 * DOM 与 VM 对不上（防御性兜底）时返回 false，调用方落回整面板重建。
 */
export function patchDeckPanelValues(deck: DeckVM): boolean {
  // 空卡组走占位分支（底栏为空），与主列表路径结构不同：交回整建处理
  if (deck.cards.length === 0) return false;
  if (!patchDeckHandRows(deck)) return false;
  const visible = deckTrackerVisibleCards(deck.cards, liveState()?.settings.overlayShowDrawn);
  const tainted = !!deck.modelTainted;
  const oddsOn = !!liveState()?.settings.overlayDrawOdds && !tainted;
  const body = ui.$('#deck-body');
  const rows = body.querySelectorAll<HTMLElement>('.row[data-deck-main]');
  if (rows.length !== visible.length) return false;
  // 联动键在循环外算一次、Set 查找（O-14；整建路径同口径）
  const liveOpp = liveState()?.opp;
  const linkKeys: ReadonlySet<string> = liveOpp ? oppCreatedLinkKeySet(liveOpp) : new Set();
  for (let i = 0; i < visible.length; i++) {
    const c = visible[i]!;
    const row = rows[i]!;
    if (row.dataset.cardId !== c.cardId) return false;
    const cnt = row.querySelector<HTMLElement>('.cnt');
    if (!cnt) return false;
    cnt.textContent = deckMainCountLabel(c.remaining, tainted);
    const { pct, pctTitle } = deckRowPct(c, deck.totalRemaining, oddsOn);
    const pctEl = row.querySelector<HTMLElement>('.pct');
    // 概率列的有无是结构性的（结构指纹里有 overlayDrawOdds）：两边对不上说明
    // 这次 patch 跨过了一次结构变化，交回整建而不是就地补一个槽出来
    if ((pct === undefined) !== (pctEl === null)) return false;
    if (pctEl && pct !== undefined) {
      pctEl.textContent = pct;
      setTip(pctEl, pctTitle ?? '');
    }
    row.classList.toggle('depleted', !tainted && c.remaining === 0);
    const linked = c.remaining > 0 && cardLinkedToOppSet(c.cardId, linkKeys);
    row.classList.toggle('linked', linked);
  }
  renderDeckFooter(deck);
  return true;
}
