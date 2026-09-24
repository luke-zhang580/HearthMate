/**
 * 面板显示口径：回合行 / 墓地 / 奥秘 / 调度 / 场面 / 卡组联动等「显不显示、显示成什么字」的规则。
 * 与 geometry 的分界：这里不算像素，只回答显隐与文案。
 */
import { isTheCoin, stripSetPrefix } from '../cardId.js';
import { sameDeckList } from '../deckFingerprint.js';
import { isSoloPanelName, type SoloPanelName } from './geometry.js';

/** 结算/非对局不显示「本回合出牌」 */
export function playedThisTurnVisible(inGame: boolean, played: number): boolean {
  return inGame && played > 0;
}

/**
 * 玩家感知的「回合数」。
 *
 * 炉石日志的 TURN tag 与卡牌的 NUM_TURNS_IN_HAND 都是**双方各计一步**：一个玩家回合 +1。
 * 而界面上说的「回合 N」是双方各走一次算一轮，所以一律除 2 上取整。
 *
 * 两处都必须过这个函数，否则会出现「回合 5」与「在手 10 回合」这种同屏两套单位
 * ——那正是真机上报过的一个 bug。
 */
export function gameRound(turn: number): number {
  return Math.ceil(turn / 2);
}

/** 战绩时长：mm:ss，满小时 hh:mm:ss；分钟也补零，便于 tabular-nums 对齐 */
export function formatPaddedMmSs(sec: number): string {
  const n = Math.max(0, Math.floor(sec));
  const h = Math.floor(n / 3600);
  const m = Math.floor((n % 3600) / 60);
  const s = n % 60;
  if (h > 0) {
    return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  }
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

/** overlay 页脚思考时间：开了计时、有对局或结算、且非「局外双 0」 */
export function thinkLineShouldShow(opts: {
  showTimer: boolean;
  inGame?: boolean;
  result?: string | null;
  myThinkSec?: number;
  oppThinkSec?: number;
}): boolean {
  if (!opts.showTimer) return false;
  if (!opts.inGame && !opts.result) return false;
  if ((opts.myThinkSec ?? 0) === 0 && (opts.oppThinkSec ?? 0) === 0 && !opts.inGame) return false;
  return true;
}

/** 卡组名：有字用原名；竞技场无名字时用模式名；否则空兜底 */
export function overlayDeckDisplayName(
  name: string | undefined | null,
  arenaFallback: string | undefined,
  emptyFallback = '',
): string {
  const trimmed = (name ?? '').trim();
  if (trimmed) return trimmed;
  if (arenaFallback) return arenaFallback;
  return emptyFallback;
}

/** 数值展示：整数原样，否则一位小数 */
export function overlayMetaNum(n: number): string {
  return Number.isInteger(n) ? String(n) : String(Math.round(n * 10) / 10);
}

/** 场景 i18n：无 raw 用 misc.unknown；有 raw 用 scene.{raw}（缺键由 renderer 回退 scene.unknown） */
export function sceneI18nKey(raw?: string): string {
  return raw ? `scene.${raw}` : 'misc.unknown';
}

export function deckRunesVisible(
  runes?: { blood: number; frost: number; unholy: number } | null,
): boolean {
  return !!runes && (runes.blood > 0 || runes.frost > 0 || runes.unholy > 0);
}

/** 非对局且开预览、又没有真实奥秘时用演示数据 */
export function secretsUseDemo(
  inGame: boolean,
  overlayPreview: boolean,
  hasSecrets: boolean,
): boolean {
  return !inGame && overlayPreview && !hasSecrets;
}

/** 演示奥秘：镜像实体 / 寒冰护体 / 爆炸符文（已有 CORE 复刻，不新造 ID） */
export const DEMO_SECRET_IDS = ['CORE_EX1_294', 'CORE_EX1_289', 'CORE_LOOT_101'] as const;

/** locale 枚举键：`prefix.raw`；无 raw 由调用方自己回退 */
function i18nEnumKey(prefix: string, raw?: string): string | undefined {
  return raw ? `${prefix}.${raw}` : undefined;
}

export function i18nEnumValue(
  i18n: Record<string, string> | undefined,
  prefix: string,
  raw: string | undefined,
  emptyFallback: string,
): string {
  const key = i18nEnumKey(prefix, raw);
  if (!key || !raw) return emptyFallback;
  return i18n?.[key] ?? raw;
}

/** 主窗短时间：月/日 时:分（本地时区） */
export const FMT_TIME_OPTS: Intl.DateTimeFormatOptions = {
  month: 'numeric',
  day: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
};

/** i18n 缺键时回退原文（`t(key) === key`） */
export function i18nKeyOrRaw(translated: string, key: string, raw: string): string {
  return translated === key ? raw : translated;
}

/**
 * 留牌贴牌舞台。
 * - duringMulligan===true：BEGIN_MULLIGAN，必贴
 * - duringMulligan===false：已离开换牌（MAIN_*），必收
 * - 尚未收到 STEP 事件：仍按 turn≤1 的调度手牌窗口贴，避免画面上有牌、层上空白
 */
export function mulliganSectionVisible(
  inGame: boolean,
  duringMulligan: boolean | undefined,
  offerLen: number,
  turn = 0,
): boolean {
  if (!inGame || offerLen <= 0) return false;
  if (duringMulligan === true) return true;
  if (duringMulligan === false) return false;
  return turn <= 1;
}

/**
 * 贴在游戏展示牌上的调度候选：去掉幸运币（后手币不在换牌区），
 * 按 ZONE_POSITION 对齐画面。3 张或 4 张即可出，多的截到 4。
 */
export function mulliganOfferCards<
  T extends { cardId: string; pos?: number; cost?: number; name?: string },
>(hand: readonly T[] | undefined): T[] {
  const cards = (hand ?? []).filter((c) => !isTheCoin(c.cardId));
  cards.sort((a, b) => {
    const pos = (a.pos ?? 99) - (b.pos ?? 99);
    if (pos) return pos;
    const cost = (a.cost ?? 0) - (b.cost ?? 0);
    if (cost) return cost;
    return (a.name ?? '').localeCompare(b.name ?? '');
  });
  if (cards.length >= 4) return cards.slice(0, 4);
  if (cards.length >= 3) return cards;
  return [];
}

/**
 * 调度留牌色阶：≥55 高 / ≤45 低 / 其余中。
 * 不是 arenaOfferWrTone（≥56 / ≥45）。
 */
export function mullKeepTone(keep: number): 'high' | 'mid' | 'low' {
  if (keep >= 55) return 'high';
  if (keep <= 45) return 'low';
  return 'mid';
}

/** 演示 / 跨原型聚合 / 未标可靠 / 无样本数 → 不当可信建议 */
export function mullKeepAdviceTrusted(opts: {
  sample: boolean;
  cloudAggregate: boolean;
  reliable?: boolean;
  n?: number;
  /** 从非切片顶层补回的指标不得当切片可信建议 */
  sliced?: boolean;
}): boolean {
  return (
    !opts.sample &&
    !opts.cloudAggregate &&
    opts.reliable === true &&
    !!opts.n &&
    opts.sliced !== false
  );
}

function playOrderIndexLabel(playIndex: number): string {
  return `#${playIndex}`;
}

export function boardAtkHp(atk: number | undefined, health: number | undefined): string {
  if (atk == null && health == null) return '';
  if (atk == null) return `?/${health}`;
  if (health == null) return `${atk}/?`;
  return `${atk}/${health}`;
}

export function playOrderRight(playIndex: number, atkHp: string): string {
  const idx = playOrderIndexLabel(playIndex);
  return atkHp ? `${atkHp} ${idx}` : idx;
}

type BoardKeywordMark =
  | 'taunt'
  | 'shield'
  | 'poison'
  | 'reborn'
  | 'windfury'
  | 'stealth'
  | 'frozen'
  | 'dormant'
  | 'lifesteal'
  | 'silence'
  | 'immune'
  | 'cantAttack';

/** 入场序行右侧可见关键词短标（完整列表仍可放 title） */
export function boardKeywordMarks(flags: {
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  reborn?: boolean;
  windfury?: boolean;
  stealth?: boolean;
  frozen?: boolean;
  dormant?: boolean;
  lifesteal?: boolean;
  silenced?: boolean;
  immune?: boolean;
  cantAttack?: boolean;
}): BoardKeywordMark[] {
  const out: BoardKeywordMark[] = [];
  if (flags.taunt) out.push('taunt');
  if (flags.divineShield) out.push('shield');
  if (flags.poisonous) out.push('poison');
  if (flags.reborn) out.push('reborn');
  if (flags.windfury) out.push('windfury');
  if (flags.stealth) out.push('stealth');
  if (flags.frozen) out.push('frozen');
  if (flags.dormant) out.push('dormant');
  if (flags.lifesteal) out.push('lifesteal');
  if (flags.silenced) out.push('silence');
  if (flags.immune) out.push('immune');
  if (flags.cantAttack) out.push('cantAttack');
  return out;
}

/** 关键词短标 → i18n 键（渲染层按此取文案，不再各自手拼 overlay.boardXxx） */
export const BOARD_MARK_I18N: Readonly<Record<BoardKeywordMark, string>> = {
  taunt: 'overlay.boardTaunt',
  shield: 'overlay.boardShield',
  poison: 'overlay.boardPoison',
  reborn: 'overlay.boardReborn',
  windfury: 'overlay.boardWindfury',
  stealth: 'overlay.boardStealth',
  frozen: 'overlay.boardFrozen',
  dormant: 'overlay.boardDormant',
  lifesteal: 'overlay.boardLifesteal',
  silence: 'overlay.boardSilence',
  immune: 'overlay.boardImmune',
  cantAttack: 'overlay.boardCantAttack',
};

export function graveTotalCount(cards: readonly { count: number }[]): number {
  return cards.reduce((s, c) => s + c.count, 0);
}

/**
 * 墓地不是专家专属：普通模式（含「简洁」档）必显；专家模式才认 showGrave 开关。
 * 与留牌舞台同一产品口径——记牌信息不能藏进专家档。
 */
export function gravePanelVisible(uiMode: string | undefined, showGrave: boolean): boolean {
  if (uiMode !== 'expert') return true;
  return showGrave;
}

export const GRAVE_POOL_KEYS = ['resurrect', 'deathrattle', 'murloc'] as const;

export function gravePoolBadgeVisible(count: number | undefined): boolean {
  return (count ?? 0) > 0;
}

export function timesCountLabel(count: number): string {
  return `×${count}`;
}

/**
 * 我方记牌器主列表的两档（设置项 `overlayShowDrawn`，docs/12 §4.2）：
 *   · 灰显（默认）：remaining=0 的牌**留在原位**压暗，回答「我已经抽过什么」。
 *     位置是记忆锚点，抽一张就让整列上移会让人对错行；列表长度恒定也不再随抽牌抖动。
 *   · 隐藏：只留仍在牌库里的牌（旧行为）。面板高度吃紧、或只想看「还剩什么」时用。
 * 两档都不会合并同名卡：同名还有剩余时那一行本来就还在。
 */
export function deckTrackerVisibleCards<T extends { remaining: number }>(
  cards: readonly T[],
  showDrawn = false,
): T[] {
  return showDrawn ? [...cards] : cards.filter((c) => c.remaining > 0);
}

export function pendingOverflowShouldShow(inGame: boolean, overflow?: boolean): boolean {
  return inGame && !!overflow;
}

/**
 * 悬浮层面板文字要不要加光晕（UI-07）：按**实际**面板不透明度（皮肤钳制后的 `--panel-alpha`）判，
 * 低于 .7 时半透明底会透出亮色游戏画面，一级文字对比度掉到 2.4:1 上下。独立面板窗整窗不透明，不加。
 * 取不到数（皮肤未注入）时不加——缺省底 .86。
 */
export function overlayTextHaloOn(panelAlpha: number, solo: boolean): boolean {
  return !solo && Number.isFinite(panelAlpha) && panelAlpha < 0.7;
}

/**
 * 「整局视图可能不可信」三条告警的口径单源（IR-F-07）：本地玩家未解析（L-23）、日志追赶丢事件、
 * 日志摄入异常（B1-13）。它们说的是日志链路本身，不是哪一块面板的数据——卡组面板、战棋面板、
 * 独立对手窗都要有出口。此前只接了卡组面板：战棋局卡组面板整块隐藏、双屏时对手窗单独一扇，
 * 格式漂移时这两处照常显示错数，没有任何提示。
 * 返回告警态与文案键（顺序即同级告警的上行顺序），文案由渲染层取。
 */
export function ingestAlertKeys(opts: {
  inGame: boolean;
  localUnresolved?: boolean;
  pendingOverflow?: boolean;
  logIngestError?: string | null;
}): { state: 'err' | 'warn'; key: string }[] {
  const out: { state: 'err' | 'warn'; key: string }[] = [];
  if (opts.localUnresolved) out.push({ state: 'err', key: 'overlay.localUnresolved' });
  if (pendingOverflowShouldShow(opts.inGame, opts.pendingOverflow)) {
    out.push({ state: 'warn', key: 'overlay.pendingOverflow' });
  }
  if (opts.logIngestError) out.push({ state: 'err', key: 'overlay.logIngest' });
  return out;
}

export function statusProcessKind(running: boolean, detectError?: boolean): 'ok' | 'err' | '' {
  if (detectError && !running) return 'err';
  return running ? 'ok' : '';
}

export function cloudStatusDegraded(enabled: boolean, degraded?: boolean): boolean {
  return enabled && !!degraded;
}

/** 状态行时钟：优先数据源自报；缺省时用本地抓取时刻，避免成功后永远「拉取中」。 */
export function cloudStatusClock(sourceUpdatedAt?: number, fetchedAt?: number): number | undefined {
  if (sourceUpdatedAt != null && Number.isFinite(sourceUpdatedAt) && sourceUpdatedAt > 0) {
    return sourceUpdatedAt;
  }
  if (fetchedAt != null && Number.isFinite(fetchedAt) && fetchedAt > 0) {
    return fetchedAt;
  }
  return undefined;
}

export function arenaOfferScoreLabel(rankScore?: number): string | undefined {
  return rankScore != null && Number.isFinite(rankScore) ? rankScore.toFixed(1) : undefined;
}

export function isArenaLiveGameType(gameType?: string): boolean {
  return gameType === 'GT_ARENA' || gameType === 'GT_UNDERGROUND_ARENA';
}

/**
 * 竞技场协同提示的 i18n 键（P2-22）。
 *
 * arenaPickScore 往 synergies 里塞的是 `race.toUpperCase()`（MURLOC / DRAGON…）
 * 外加一个 'RELATED'；locales 只有 arena.synergy.RELATED 一个键，
 * 其余种族走现成的 race.* 字典，缺键时由 tOr 回退原 slug。
 */
export function arenaSynergyI18nKey(slug: string): string {
  return slug === 'RELATED' ? 'arena.synergy.RELATED' : `race.${slug}`;
}

/** 对手面板关着时，奥秘助手退到卡组面板 */
export function secretsFallbackToDeck(showSecrets: boolean, showOpponentPanel: boolean): boolean {
  return showSecrets && !showOpponentPanel;
}

export function turnLineMode(opts: {
  result?: string;
  inGame: boolean;
  turn: number;
}): 'result' | 'turn' | 'idle' {
  if (opts.result) return 'result';
  if (opts.inGame && opts.turn > 0) return 'turn';
  return 'idle';
}

/**
 * 结算画面（§6.13 结算态）：对局已结束（inGame=false、胜负已写好），炉石还停在 GAMEPLAY。
 * 这段时间不是「局间等待」——卡组面板要留着这一局的牌表与 `#turn-line` 的「胜 / 负」行；
 * 回到主界面（scene 换掉）才算进入等待态（IR-F-04-r1）。
 */
export function overlaySettling(opts: {
  inGame: boolean;
  result?: string;
  scene?: string;
}): boolean {
  return !opts.inGame && !!opts.result && opts.scene === 'GAMEPLAY';
}

/**
 * 悬浮层阶段（§6.13）：`body[data-phase]` 的取值，空串 = 不挂阶段标记（隐藏规则只作用于卡组面板，IR-F-04）。
 * 只在预览或独立卡组窗里设；竞技场选秀、只承载 opp / bg / arena 的独立窗、战棋局（卡组面板整块隐藏）
 * 与结算画面（IR-F-04-r1）都不设。局外 = waiting，局内无卡组 = nodeck。
 */
export function overlayPhase(opts: {
  /** 预览开着或本窗口是独立面板窗 */
  previewable: boolean;
  drafting: boolean;
  /** 本窗口承载卡组面板（全屏层，或 ?panel=deck） */
  deckHosted: boolean;
  inGame: boolean;
  settling: boolean;
  noDeck: boolean;
  bgGame: boolean;
}): '' | 'waiting' | 'nodeck' {
  if (!opts.previewable || opts.drafting || !opts.deckHosted || opts.settling) return '';
  if (!opts.inGame) return 'waiting';
  return opts.noDeck && !opts.bgGame ? 'nodeck' : '';
}

export function turnElapsedShouldShow(
  showTimer: boolean,
  inGame: boolean,
  turnStartedAt?: number,
  matchStartedAt?: number,
): boolean {
  return showTimer && inGame && !!(turnStartedAt || matchStartedAt);
}

export function turnElapsedSec(now: number, startedAt: number): number {
  return (now - startedAt) / 1000;
}

export function deckMetaInMatch(inGame: boolean, hasResult: boolean): boolean {
  return inGame || hasResult;
}

export function deckInitialTotal(cards: readonly { initial: number }[]): number {
  return cards.reduce((s, c) => s + c.initial, 0);
}

export type OppLinkCard = {
  origin?: string;
  cardId?: string;
  creatorCardId?: string;
  possibleCards?: readonly { cardId: string }[];
};

/** 对手生成/衍生物可能牌 → 我方剩余卡组联动键（CORE_/VAN_ 归一）。 */
export function oppCreatedLinkKeys(opp: {
  hand?: readonly OppLinkCard[];
  summoned?: readonly OppLinkCard[];
}): string[] {
  const keys = new Set<string>();
  const add = (id?: string) => {
    if (id) keys.add(stripSetPrefix(id));
  };
  const visit = (c: OppLinkCard, created: boolean) => {
    if (!created && !c.creatorCardId && !(c.possibleCards && c.possibleCards.length)) return;
    add(c.cardId);
    add(c.creatorCardId);
    for (const p of c.possibleCards ?? []) add(p.cardId);
  };
  for (const h of opp.hand ?? []) visit(h, h.origin === 'created');
  for (const s of opp.summoned ?? []) visit(s, true);
  return [...keys];
}

export function remainingDeckLinkKeys(
  cards: readonly { cardId: string; remaining: number }[] | undefined,
): string[] {
  const keys: string[] = [];
  const seen = new Set<string>();
  for (const c of cards ?? []) {
    if (c.remaining <= 0) continue;
    const k = stripSetPrefix(c.cardId);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    keys.push(k);
  }
  return keys;
}

export function cardLinkedToOpp(cardId: string, linkKeys: readonly string[]): boolean {
  const key = stripSetPrefix(cardId);
  return !!key && linkKeys.includes(key);
}

export function oppDeckGuessVisible(
  showOppDeckGuess: boolean,
  deckImported: boolean,
  hasGuess = false,
): boolean {
  return showOppDeckGuess && (deckImported || hasGuess);
}

export function appVersionLabel(raw: string): string {
  return `v${raw.replace(/^v/i, '')}`;
}

/**
 * 回合提示音量：缺省 0.5，夹在 0.1–1——与宿主 `SETTING_NUM_RANGES` 的 `turnSoundVolume` 同一范围
 * （IR2-A-11：原先下沿写 0.05，宿主早把设置值夹到 ≥0.1，0.05 是死分支还误导读者；
 * `toolchainConfig.test.ts` 读 settings.rs 对拍）。
 */
export const TURN_CHIME_VOLUME_MIN = 0.1;
export function turnChimeVolume(raw: number | undefined): number {
  return Math.min(1, Math.max(TURN_CHIME_VOLUME_MIN, raw ?? 0.5));
}

/* ---- 回合计时预算（renderer overlayMath 同口径） ---- */
/** 炉石单回合 75 秒；最后 20 秒拉绳。计时自日志读到 TURN 起算，与客户端有数秒偏差 */
export const TURN_BUDGET_SEC = 75;

export const TURN_ROPE_WARN_SEC = 20;

export type TurnTimerTone = 'ok' | 'warn' | 'rope';

export function turnTimerTone(elapsedSec: number): TurnTimerTone {
  if (elapsedSec >= TURN_BUDGET_SEC) return 'rope';
  if (elapsedSec >= TURN_BUDGET_SEC - TURN_ROPE_WARN_SEC) return 'warn';
  return 'ok';
}

/** 回合进度条百分比（0–100，超时封顶） */
export function turnProgressPct(elapsedSec: number): number {
  if (!Number.isFinite(elapsedSec) || elapsedSec <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((elapsedSec / TURN_BUDGET_SEC) * 100)));
}

/** 奥秘候选排序：可能的在前（保持池内原序），已排除沉底 */
export function sortSecretCandidates<T extends { possible: boolean }>(list: readonly T[]): T[] {
  const possible = list.filter((c) => c.possible);
  const excluded = list.filter((c) => !c.possible);
  return [...possible, ...excluded];
}

/** 奥秘助手标题计数：可能 x / 总 y */
export function secretPossibleCount(list: readonly { possible: boolean }[]): {
  possible: number;
  total: number;
} {
  return { possible: list.filter((c) => c.possible).length, total: list.length };
}

/**
 * O-16：回合秒表下一跳的延时——对齐到 startedAt 的整秒边界（而非 setInterval 漂移），
 * 显示秒数恰在跨秒瞬间翻转，不跳秒不停两拍。无起点则按墙钟整秒。
 */
export function turnTickDelayMs(now: number, startedAt?: number | null): number {
  const base = startedAt && startedAt > 0 ? startedAt : 0;
  const phase = ((now - base) % 1000) + (now - base < 0 ? 1000 : 0);
  const delay = 1000 - phase;
  return delay <= 0 || delay > 1000 ? 1000 : delay;
}

/** O-16：秒表定时器是否该活着（局外 / 不显示计时 / 无起点都停） */
export function turnTimerShouldRun(opts: {
  inGame: boolean;
  showTimer: boolean;
  turnStartedAt?: number | null;
  matchStartedAt?: number | null;
}): boolean {
  if (!opts.inGame || !opts.showTimer) return false;
  return !!(opts.turnStartedAt || opts.matchStartedAt);
}

/** O-14：联动键 Set 版（原位 patch 每行 O(1)） */
export function oppCreatedLinkKeySet(opp: {
  hand?: readonly OppLinkCard[];
  summoned?: readonly OppLinkCard[];
}): ReadonlySet<string> {
  return new Set(oppCreatedLinkKeys(opp));
}

export function cardLinkedToOppSet(cardId: string, linkKeys: ReadonlySet<string>): boolean {
  const key = stripSetPrefix(cardId);
  return !!key && linkKeys.has(key);
}

/* ---- 牌库已知牌（`OppVM.deckKnown` / `DeckVM.topKnown` / `DeckVM.bottomKnown`）---- */

/** 已知来源 → 文案键（`DeckKnownCardVM.source` 五值齐全，缺一个会显示成裸键名） */
export const DECK_KNOWN_SOURCE_I18N: Readonly<Record<string, string>> = {
  reveal: 'overlay.deckKnown.reveal',
  joust: 'overlay.deckKnown.joust',
  copied: 'overlay.deckKnown.copied',
  shuffledByMe: 'overlay.deckKnown.shuffledByMe',
  dredge: 'overlay.deckKnown.dredge',
};

/**
 * 牌库位置标签的形态：牌库顶 / 牌库底是效果显式指定的，序号是日志里的原始位置。
 * 返回 null 表示「位置不可知」——不写一个假的序号，那会被当成抽牌顺序读。
 */
export function deckKnownPositionLabel(
  position?: 'top' | 'bottom' | number,
): { kind: 'top' } | { kind: 'bottom' } | { kind: 'nth'; n: number } | null {
  if (position === 'top') return { kind: 'top' };
  if (position === 'bottom') return { kind: 'bottom' };
  if (typeof position === 'number' && Number.isFinite(position)) {
    return { kind: 'nth', n: position };
  }
  return null;
}

/* ---- 悬浮层折叠键族与场景默认展开集（overlay.ts applyDefaultBlockSets） ---- */

/** 四场景（§6.4）：等待 / 调度 / 我方回合 / 对方回合；`''` = 本局尚未落过场景 */
export type ScenePhase = 'wait' | 'mull' | 'mine' | 'opp';

export interface AutoExpandInput {
  phase: ScenePhase;
  /** 上一帧场景；跨局重置后为 `''` */
  prevPhase: ScenePhase | '';
  expert: boolean;
  locked: boolean;
  showEffects: boolean;
  showPlayOrder: boolean;
  /** 本局已自动展开过的键（含被豁免的族基键，如 spare / myHand） */
  autoExpanded: ReadonlySet<string>;
  /** 当前存在的全部折叠键（含按组动态追加的 `spare:<ownerCardId>`） */
  keys: readonly string[];
}

/**
 * 本帧应当**自动展开**哪些折叠键（§6.4）。
 *
 * 三条不变量：
 *   · 只增不减——返回的键一律置为展开，永远不返回「该折起」的键；
 *   · 每个键本局只自动展开一次——已在 `autoExpanded` 里的不再返回，于是用户手动
 *     折起的区块不会被下一次回合切换重新打开（此前专家 / 锁定态每换一次场景就
 *     `setAllFolds(false)` 一遍，那个开关关掉了又会自己回来）；
 *   · 备牌与我方手牌两族由调用方在跨局重置时预先登记进 `autoExpanded`，因此永不返回。
 *
 * 普通模式的补充（审阅 #11）：`showEffects` / `showPlayOrder` 开着时，
 * 在**第一次离开等待场景**（= 本局开打那一帧）把持续物 / 入场序各展开一次。
 * 此前普通模式在 mull / mine 直接早退，这两块的开关开着、面板里却永远是折叠标题。
 */
export function autoExpandKeys(input: AutoExpandInput): string[] {
  const fresh = (keys: readonly string[]): string[] =>
    keys.filter((k) => !input.autoExpanded.has(k) && !input.autoExpanded.has(overlayFoldFamily(k)));
  // 专家档与锁定穿透档都按 more 档渲染：本局还没自动展开过的键一次性展开
  if (input.expert || input.locked) return fresh(input.keys);
  const out: string[] = [];
  if ((input.prevPhase === '' || input.prevPhase === 'wait') && input.phase !== 'wait') {
    if (input.showEffects) out.push('fxMine', 'fxOpp');
    if (input.showPlayOrder) out.push('poMine', 'poOpp');
  }
  // 普通模式的助手区块（调度 / 抽牌概率 / 关键牌）根本不进面板，没有什么可自动展开；
  // 对方回合额外展开一次奥秘助手
  if (input.phase === 'opp') out.push('secrets');
  return fresh(out);
}

/* ---- 悬浮层折叠键族（overlay.ts overlayFold；备牌区按组动态追加） ---- */

/** 备牌区折叠键族的前缀：每组一把钥匙 `spare:<ownerCardId>` */
const SPARE_FOLD_PREFIX = 'spare:';

/**
 * 某一组备牌的折叠键。乐队经理 / 千变机甲可以同时存在多组，
 * 此前共用一把 `spare` 钥匙：折起其中一组，另外几组跟着一起没了。
 */
export function spareFoldKey(ownerCardId: string): string {
  return `${SPARE_FOLD_PREFIX}${ownerCardId}`;
}

/**
 * 折叠键所属的族。带后缀的动态键（`spare:<ownerCardId>`）归到基键 `spare` 下，
 * 于是「跨局重置」「场景默认展开集」这类按族处理的逻辑不必逐个枚举组。
 */
export function overlayFoldFamily(key: string): string {
  return key.startsWith(SPARE_FOLD_PREFIX) ? 'spare' : key;
}

/* ---- 对手手牌逐张（docs/12 §4.2「有数据无出口」）---- */

/**
 * 久持阈值：在手满 4 个**游戏回合**（双方各走一次算一回合）还没打出来的牌。
 * 对记牌的人来说这是最有用的一条推断——多半是打不出的高费牌、或在等某个条件，
 * 阈值太小（2）会把正常的留牌全标上，太大（6）基本等不到。
 *
 * 单位由契约 1 锁死：`turnsInHand` 在 Rust 侧就是游戏回合
 * （`max(0, gameRound(game.turn) − gameRound(enterTurn))`，NUM_TURNS_IN_HAND 折算后同口径），
 * 所以这里的 4 与回合行「回合 N」是同一把尺子，不再出现「回合 5 / 在手 10 回合」。
 */
export const OPP_HAND_AGED_TURNS = 4;

/** 对手手牌的来源四分类；`stolen` 优先于 origin，因为「从我这儿偷走的」是更强的信息 */
export type OppHandSource = 'start' | 'drawn' | 'created' | 'stolen';

export function oppHandSource(card: {
  origin: 'start' | 'drawn' | 'created';
  stolen?: boolean;
}): OppHandSource {
  if (card.stolen) return 'stolen';
  return card.origin;
}

/** 来源 → 文案键（i18n 侧四个键齐全，缺一个会显示成裸键名） */
export const OPP_HAND_SOURCE_I18N: Readonly<Record<OppHandSource, string>> = {
  start: 'overlay.oppHandStart',
  drawn: 'overlay.oppHandDrawn',
  created: 'legend.mark.created',
  stolen: 'legend.mark.stolen',
};

/**
 * 对手手牌「已预备」（B2-20）的标记图标：对手面板行、手牌标记层胶囊与图例三处同源（IR-F-16）。
 * 不用 `i-mana`——那是 HUD 法力胶囊的图标，同屏两种语义撞车。
 */
export const OPP_HAND_PREPARED_ICON = 'i-bolt';

/** 久持角标是否上屏；turnsInHand 单位为游戏回合（契约 1），缺省（刚入手 / 无 tag）按 0 计 */
export function oppHandAged(turnsInHand?: number): boolean {
  return (turnsInHand ?? 0) >= OPP_HAND_AGED_TURNS;
}

/**
 * 身份是否已知：cardId 与 name 都有才算。
 * 只有 cardId 没 name 说明卡库里查不到这张（新版本 / 裁剪快照），
 * 当成未知牌渲染比显示一个空卡名诚实。
 */
export function oppHandKnown(card: { cardId?: string; name?: string }): boolean {
  return !!card.cardId && !!card.name;
}

/**
 * 「入手回合」显示成什么：起手牌不写回合（它们不是某个回合抽到的），
 * 其余给出游戏回合数（TURN tag 是半回合，必须过 gameRound —— 真机报过「回合 5 / 在手 10 回合」）。
 */
export function oppHandTurnLabel(card: {
  origin: 'start' | 'drawn' | 'created';
  stolen?: boolean;
  turn: number;
}): { kind: 'start' } | { kind: 'turn'; round: number } {
  if (oppHandSource(card) === 'start') return { kind: 'start' };
  return { kind: 'turn', round: gameRound(card.turn) };
}

/* ---- 我方手牌逐张（`DeckVM.hand`；WP-3 手牌 → 记牌器高亮）---- */

/**
 * 我方手牌的来源四分类。优先级 偷取 > 生成 > 牌库外获得 > 正常抽到：
 * 「从对手那儿偷来的」比「是谁生成的」更强，而 `gained`（非本人牌库起始牌）是
 * 前两者都不成立时才剩下的兜底档（发现、卡组码外洗入等）。
 */
export type OwnHandSource = 'drawn' | 'gained' | 'created' | 'stolen';

export function ownHandSource(card: {
  gained?: boolean;
  creatorCardId?: string;
  creatorName?: string;
  stolen?: boolean;
}): OwnHandSource {
  if (card.stolen) return 'stolen';
  if (card.creatorCardId || card.creatorName) return 'created';
  return card.gained ? 'gained' : 'drawn';
}

/**
 * 来源 → `.marks` 槽图标。正常抽到是默认路径，不占标记位（空串 = 不加标记）。
 * `gained` 复用 `i-link`：它与「关联」同一枚图标、不同语境，故文案键另给一条。
 */
export const OWN_HAND_SOURCE_ICON: Readonly<Record<OwnHandSource, string>> = {
  drawn: '',
  gained: 'i-link',
  created: 'i-sparkle',
  stolen: 'i-steal',
};

/**
 * 来源 → 文案键。`drawn` 借用对手手牌那条：两边都只是「抽到」二字，文案与阵营无关，
 * 不为同一个词再开一个键。
 */
export const OWN_HAND_SOURCE_I18N: Readonly<Record<OwnHandSource, string>> = {
  drawn: 'overlay.oppHandDrawn',
  gained: 'legend.mark.gained',
  created: 'legend.mark.created',
  stolen: 'legend.mark.stolen',
};

/** 费用变化档（口径与 CardRowOpts.costDelta 一致）：没给 baseCost 或与当前费用相同都是 null */
export function ownHandCostDelta(card: { cost: number; baseCost?: number }): 'down' | 'up' | null {
  if (card.baseCost == null || card.baseCost === card.cost) return null;
  return card.cost < card.baseCost ? 'down' : 'up';
}

/**
 * 入手回合标签。TURN tag 是半回合，必须过 `gameRound`（与对手手牌同一个单位口径）；
 * 调度期入手（0）显示成「起手」而不是「回合 0」；没有该字段时不显示这一列。
 */
export function ownHandTurnLabel(card: {
  turn?: number;
}): { kind: 'start' } | { kind: 'turn'; round: number } | null {
  if (card.turn == null) return null;
  if (card.turn <= 0) return { kind: 'start' };
  return { kind: 'turn', round: gameRound(card.turn) };
}

/* ---- 对手手牌标记层（WP-2）：显示口径与胶囊文案 ---- */

/**
 * 标记层是否上屏。
 *
 * 与「对手面板里那份逐张列表」（`buildOppHandSection`）是两个出口，各有各的开关：
 * 面板里那份回答「对手手上有哪些牌」，标记层回答「**屏幕上那一张**是什么」。
 * 战棋没有对手手牌扇形（手牌是自己的酒馆牌），整块不出。
 * `soloPanel`（`?panel=` 独立面板窗）是一块普通窗口，贴不到游戏画面上，也不出。
 */
export function oppHandMarkersShouldShow(opts: {
  soloPanel: string | null;
  overlayEnabled: boolean;
  showOppHandMarkers: boolean;
  inGame: boolean;
  battlegrounds: boolean;
  handLen: number;
}): boolean {
  return (
    !opts.soloPanel &&
    opts.overlayEnabled &&
    opts.showOppHandMarkers &&
    opts.inGame &&
    !opts.battlegrounds &&
    opts.handLen > 0
  );
}

/**
 * 胶囊左端的入手回合标记。
 *
 * 起手牌与「turn 标签还没来得及落」的牌（`turn <= 0`）都归调度期：它们不是某个
 * 回合抽到的，写「回合 0」是假精度。其余给游戏回合数（TURN tag 是半回合，
 * 必须过 `gameRound`——真机报过「回合 5 / 在手 10 回合」那一类同屏两套单位）。
 */
export function oppHandMarkerTurn(card: {
  origin: 'start' | 'drawn' | 'created';
  turn: number;
}): { kind: 'mulligan' } | { kind: 'turn'; round: number } {
  if (card.origin === 'start' || card.turn <= 0) return { kind: 'mulligan' };
  return { kind: 'turn', round: gameRound(card.turn) };
}

/**
 * 胶囊上的卡名缩写。
 *
 * 胶囊贴在游戏手牌扇形上，横向预算只有几个字：按「全宽字符记 1、其余记 0.5」
 * 的宽度预算裁剪，中文四字、英文八字符各自正好用满，不会一套长度把两种文字
 * 都裁坏。裁过就补省略号，提示「这不是完整卡名」——完整卡名在 tooltip 与卡图弹层里。
 */
export function oppHandMarkerName(name: string, budget = 4): string {
  const chars = [...name];
  let used = 0;
  let cut = 0;
  for (const ch of chars) {
    // 全宽区间：CJK 统一表意文字 / 假名 / 谚文 / 全角标点
    const wide =
      /[\u1100-\u115F\u2E80-\uA4CF\uAC00-\uD7A3\uF900-\uFAFF\uFE30-\uFE4F\uFF00-\uFF60\uFFE0-\uFFE6]/.test(
        ch,
      );
    const w = wide ? 1 : 0.5;
    if (used + w > budget) break;
    used += w;
    cut += 1;
  }
  if (cut >= chars.length) return name;
  return `${chars.slice(0, Math.max(1, cut)).join('')}…`;
}

/* ---- 悬浮层内切换卡组（docs/12 §4.3：OverlayApi 原本没有 deck 通道） ---- */

/**
 * 当前卡组在卡组库里的下标；不在库里返回 -1。
 *
 * 身份认**牌表**而不是名字，也不是码的文本：名字可以重复、可以随时改；同一张牌表的
 * 码可以有不止一种写法（多 owner 备牌区的排序、旧码缺尾部 0x00），按文本比会认不出
 * 组卡器存下的那一套（A3-07）。比较口径与 Rust `deck_list_fingerprint` 相同。
 */
export function deckIndexOf(
  decks: readonly { code: string }[],
  currentCode?: string | null,
): number {
  if (!currentCode) return -1;
  // 文本相同的先认（常见路径，不用解码）；认不出再按牌表指纹找
  const exact = decks.findIndex((d) => d.code === currentCode);
  if (exact >= 0) return exact;
  return decks.findIndex((d) => sameDeckList(d.code, currentCode));
}

/**
 * 「下一套」在卡组库里的下标。
 *
 * 当前这套不在库里（手动粘贴的临时牌表、竞技场套牌）时返回 0——此时「下一套」
 * 的唯一合理解释就是「库里的第一套」。空库返回 -1，调用方据此提示而不是假装成功。
 */
export function nextDeckIndex(
  decks: readonly { code: string }[],
  currentCode?: string | null,
): number {
  if (!decks.length) return -1;
  const at = deckIndexOf(decks, currentCode);
  return at < 0 ? 0 : (at + 1) % decks.length;
}

/* ---- 主进程 → 悬浮层的热键推送（WP-A 的 `overlay-hotkey` 通道，docs/12 §4.1 O5） ---- */

/**
 * 热键动作三种：切锁定穿透 / 逐面板显隐 / 切到下一套卡组。
 * 面板名复用 SOLO_PANEL_NAMES —— 逐面板热键能点的就是那四块。
 */
export const OVERLAY_HOTKEY_ACTIONS = ['toggle-lock', 'toggle-panel', 'next-deck'] as const;
export type OverlayHotkeyAction = (typeof OVERLAY_HOTKEY_ACTIONS)[number];

export interface OverlayHotkeyEvent {
  action: OverlayHotkeyAction;
  /** 仅 toggle-panel 有意义 */
  panel?: SoloPanelName;
}

const HOTKEY_ACTION_SET: ReadonlySet<string> = new Set(OVERLAY_HOTKEY_ACTIONS);

/**
 * 校验主进程推来的热键载荷。
 *
 * 渲染层不信任推送体：通道是主进程的，但版本可能对不齐（用户装了新主进程 / 旧渲染包，
 * 或反过来），一个不认识的 action 不该让 handler 抛错把整帧渲染带崩。
 * `toggle-panel` 缺面板名或面板名不认识时返回 null——「切换某个面板」缺了「某个」
 * 没有合理的默认值，猜一个只会切错东西。
 */
export function parseOverlayHotkey(raw: unknown): OverlayHotkeyEvent | null {
  if (!raw || typeof raw !== 'object') return null;
  const src = raw as { action?: unknown; panel?: unknown };
  if (typeof src.action !== 'string' || !HOTKEY_ACTION_SET.has(src.action)) return null;
  const action = src.action as OverlayHotkeyAction;
  if (action !== 'toggle-panel') return { action };
  if (!isSoloPanelName(typeof src.panel === 'string' ? src.panel : undefined)) return null;
  return { action, panel: src.panel as SoloPanelName };
}
