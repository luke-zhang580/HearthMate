/**
 * 酒馆战棋视图口径：英雄 / 战斗 / 随从池 / 模拟闸门的纯函数。
 * 注意归属：本文件只放「怎么显示」，战棋模拟与卡池推断在 src/main/bg*.ts。
 */
import { stripSetPrefix } from '../cardId.js';
import { gameRound } from './panel.js';

/** 战棋玩家感知的酒馆轮数；与 gameRound 同口径，保留旧名给战棋调用点 */
export function bgRound(turn: number): number {
  return gameRound(turn);
}

export function bgHeroMine<T extends { isMine?: boolean }>(heroes: readonly T[]): T | undefined {
  return heroes.find((h) => h.isMine);
}

export function bgHeroOpp<T extends { isLastCombatOpponent?: boolean; isNextOpponent?: boolean }>(
  heroes: readonly T[],
): T | undefined {
  return heroes.find((h) => h.isLastCombatOpponent) ?? heroes.find((h) => h.isNextOpponent);
}

/** overlay VM：health 已是剩余生命；≤0 视为未见。与 tracker 读 tag 的 health−damage+armor 不同 */
export function bgHeroEffectiveHealth(
  h: { health: number; armor: number } | undefined,
): number | undefined {
  if (!h || h.health <= 0) return undefined;
  return h.health + h.armor;
}

export function bgTierFromHeroes(
  bg: {
    simTiers?: { mine: number; opp: number } | null;
    heroes: readonly {
      isMine?: boolean;
      isLastCombatOpponent?: boolean;
      isNextOpponent?: boolean;
      techLevel?: number;
    }[];
  },
  mine: boolean,
): number {
  if (bg.simTiers) return mine ? bg.simTiers.mine : bg.simTiers.opp;
  const hero = mine ? bgHeroMine(bg.heroes) : bgHeroOpp(bg.heroes);
  return bgTechLevelOrDefault(hero?.techLevel);
}

function bgTechLevelOrDefault(techLevel?: number): number {
  return techLevel && techLevel > 0 ? techLevel : 1;
}

export function latestHeroBoard<T extends { turn: number }>(
  boards: readonly T[] | undefined,
): T | undefined {
  if (!boards?.length) return undefined;
  return [...boards].sort((a, b) => b.turn - a.turn)[0];
}

/** 随从池单档：31 进制滚动 hash，id 间用 0x7c 分隔 */
function bgPoolTierHash(cardIds: readonly string[]): number {
  let h = 0;
  for (const id of cardIds) {
    for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) >>> 0;
    h = (h * 31 + 0x7c) >>> 0;
  }
  return h;
}

export function bgPoolSignature(
  tiers: readonly {
    tier: number;
    minions: readonly { cardId: string; remaining?: number; seen?: number }[];
  }[],
): string {
  let sig = '';
  for (const g of tiers) {
    const ids = g.minions.map((m) => m.cardId);
    const rem = g.minions.map((m) => `${m.seen ?? 0}:${m.remaining ?? ''}`).join(',');
    sig += `${g.tier}:${g.minions.length}:${bgPoolTierHash(ids).toString(36)}:${rem};`;
  }
  return sig;
}

/** 重摆：无 fail-close、非 Duo、双方有随从、且 IPC 在 */
export function bgResimAllowed(opts: {
  simUnsupportedReason?: string;
  hasDuoBoards?: boolean;
  mineLen: number;
  oppLen: number;
  apiPresent: boolean;
}): boolean {
  return (
    !opts.simUnsupportedReason &&
    !opts.hasDuoBoards &&
    opts.mineLen > 0 &&
    opts.oppLen > 0 &&
    opts.apiPresent
  );
}

/** overlay 重摆按钮：未折叠 + 双方有盘 + 可模拟（不含 apiPresent，那是实际发请求时） */
export function bgResimButtonVisible(opts: {
  collapsed: boolean;
  mineLen: number;
  oppLen: number;
  simUnsupportedReason?: string;
  hasDuoBoards?: boolean;
  showBgSim?: boolean;
}): boolean {
  return (
    !opts.collapsed &&
    opts.mineLen > 0 &&
    opts.oppLen > 0 &&
    !opts.simUnsupportedReason &&
    !opts.hasDuoBoards &&
    bgSimUiEnabled(opts.showBgSim)
  );
}

export function bgCombatAtkHp(atk?: number, health?: number): string {
  return atk != null && health != null ? `${atk}/${health}` : '';
}

export function bgCombatColHasTurn(turn?: number): boolean {
  return (turn ?? 0) > 0;
}

/** 下个/最近对手最新 boards，否则任意有盘英雄，再退 lastBoard */
export function pickOppCombatBoard<
  TCard,
  THero extends {
    name: string;
    isNextOpponent?: boolean;
    isLastCombatOpponent?: boolean;
    boards?: { turn: number; cards: TCard[] }[];
    lastBoard?: TCard[];
  },
>(heroes: readonly THero[]): { turn: number; cards: TCard[]; label: string } | null {
  const next = heroes.find((h) => h.isNextOpponent);
  const lastCombat = heroes.find((h) => h.isLastCombatOpponent);
  const withBoards = heroes
    .filter((h) => h.boards && h.boards.length > 0)
    .map((h) => ({ hero: h, latest: latestHeroBoard(h.boards)! }))
    .sort((a, b) => b.latest.turn - a.latest.turn);
  const lastLatest = latestHeroBoard(lastCombat?.boards);
  const nextLatest = latestHeroBoard(next?.boards);
  const pick =
    (lastLatest && lastCombat ? { hero: lastCombat, latest: lastLatest } : null) ??
    (nextLatest && next ? { hero: next, latest: nextLatest } : null) ??
    withBoards[0] ??
    (next?.lastBoard?.length ? { hero: next, latest: { turn: 0, cards: next.lastBoard } } : null) ??
    (() => {
      const h = heroes.find((x) => x.lastBoard && x.lastBoard.length > 0);
      return h?.lastBoard ? { hero: h, latest: { turn: 0, cards: h.lastBoard } } : null;
    })();
  if (!pick) return null;
  return { turn: pick.latest.turn, cards: pick.latest.cards, label: pick.hero.name };
}

function bgCombatCardFields(c: {
  cardId: string;
  atk?: number;
  health?: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  venomous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
  cleave?: boolean;
  megaWindfury?: boolean;
}): unknown[] {
  return [
    c.cardId,
    c.atk,
    c.health,
    c.taunt,
    c.divineShield,
    c.poisonous,
    c.venomous,
    c.windfury,
    c.reborn,
    c.cleave,
    c.megaWindfury,
  ];
}

type BgCombatCardLike = Parameters<typeof bgCombatCardFields>[0];

function bgCombatCardsSig(list: readonly BgCombatCardLike[] | undefined): unknown[][] {
  return (list ?? []).map((c) => bgCombatCardFields(c));
}

/** overlay 战斗快照指纹：我方盘 / 对手盘 / Duo 队友 / 英雄血甲等级 */
export function bgCombatSignature(opts: {
  mine?: { turn?: number; cards?: readonly BgCombatCardLike[] } | null;
  opp?: { turn?: number; label?: string; cards?: readonly BgCombatCardLike[] } | null;
  duo?: {
    myTeammate?: {
      playerId?: unknown;
      heroCardId?: unknown;
      board: { turn?: number; cards?: readonly BgCombatCardLike[] };
    } | null;
    oppTeammate?: {
      playerId?: unknown;
      heroCardId?: unknown;
      board: { turn?: number; cards?: readonly BgCombatCardLike[] };
    } | null;
  } | null;
  me?: { heroCardId?: string; health?: number; armor?: number; techLevel?: number };
  opponent?: { heroCardId?: string; health?: number; armor?: number; techLevel?: number };
  unsupported?: string;
  simContext?: unknown;
}): string {
  const cards = (list?: readonly BgCombatCardLike[]) => bgCombatCardsSig(list);
  return JSON.stringify({
    mine: [opts.mine?.turn, cards(opts.mine?.cards)],
    opp: [opts.opp?.label, opts.opp?.turn, cards(opts.opp?.cards)],
    duo: [
      opts.duo?.myTeammate?.playerId,
      opts.duo?.myTeammate?.heroCardId,
      opts.duo?.myTeammate?.board.turn,
      cards(opts.duo?.myTeammate?.board.cards),
      opts.duo?.oppTeammate?.playerId,
      opts.duo?.oppTeammate?.heroCardId,
      opts.duo?.oppTeammate?.board.turn,
      cards(opts.duo?.oppTeammate?.board.cards),
    ],
    heroes: [
      opts.me?.heroCardId,
      opts.me?.health,
      opts.me?.armor,
      opts.me?.techLevel,
      opts.opponent?.heroCardId,
      opts.opponent?.health,
      opts.opponent?.armor,
      opts.opponent?.techLevel,
    ],
    unsupported: opts.unsupported,
    simContext: opts.simContext,
  });
}

export function bgPanelShouldShow(hasBg: boolean, showBgPanel: boolean | undefined): boolean {
  return hasBg && showBgPanel !== false;
}

export function bgHeroHpText(health: number, armor: number): string {
  return armor > 0 ? `${health}+${armor}` : String(health);
}

export function bgTrinketNames(trinkets: readonly { name: string }[] | undefined): string {
  return (trinkets ?? []).map((x) => x.name).join(' · ');
}

export function bgRecentBoards<T extends { turn: number }>(boards: readonly T[], n = 3): T[] {
  return [...boards].sort((a, b) => b.turn - a.turn).slice(0, n);
}

export function trinketsUnknownShouldShow(
  showBgSim: boolean | undefined,
  simResult: { trinketsUnknown?: boolean } | null | undefined,
): boolean {
  return showBgSim !== false && !!simResult?.trinketsUnknown;
}

const SIM_UNSUPPORTED_REASONS: ReadonlySet<string> = new Set([
  'duo',
  'trinket',
  'dark-gift',
  'anomaly',
  'mega-windfury',
  // Rust 版：本构建不提供战斗模拟（docs/rust/00-架构与阶段.md §0.1）
  'unsupported',
]);

export function simUnsupportedI18nKey(reason: string | undefined): string {
  return reason && SIM_UNSUPPORTED_REASONS.has(reason)
    ? `bg.simUnsupported.${reason}`
    : 'bg.simUnsupported.unknown';
}

/** 战棋随从根 id：剥 CORE_/VAN_ 与金色 `_G`，供商店对三连。 */
function bgBaseMinionId(cardId: string): string {
  return stripSetPrefix(cardId).replace(/_G$/i, '');
}

/** 商店这张是否补齐 triplesNear（场+手已有一对）。 */
export function bgShopCompletesTriple(
  shopCardId: string,
  near: readonly { cardId: string }[] | undefined,
): boolean {
  if (!shopCardId || !near?.length) return false;
  const want = bgBaseMinionId(shopCardId);
  if (!want) return false;
  return near.some((n) => n.cardId && bgBaseMinionId(n.cardId) === want);
}

export function bgEnvRowShouldShow(opts: {
  anomaly: boolean;
  trinkets: boolean;
  races: boolean;
  triples: boolean;
  gold?: boolean;
  curve?: boolean;
  shop?: boolean;
  mmr?: boolean;
}): boolean {
  return (
    opts.anomaly ||
    opts.trinkets ||
    opts.races ||
    opts.triples ||
    !!opts.gold ||
    !!opts.curve ||
    !!opts.shop ||
    !!opts.mmr
  );
}

export function bgPoolRenderKey(opts: {
  lang: string;
  collapsed: boolean;
  raceFilter: string;
  openTiers: readonly number[];
  poolFp: string;
}): string {
  return [
    opts.lang,
    opts.collapsed ? 1 : 0,
    opts.raceFilter,
    [...opts.openTiers].sort((a, b) => a - b).join(','),
    opts.poolFp,
  ].join('|');
}

/** 全屏 overlay 战棋对局：卡组面板无意义 */
export function deckPanelHiddenForBg(hasBg: boolean, soloPanel: boolean): boolean {
  return hasBg && !soloPanel;
}

export function bgLastCombatShouldShow(mine: unknown, opp: unknown): boolean {
  return !!mine || !!opp;
}

export function bgSimUiEnabled(showBgSim: boolean | undefined): boolean {
  return showBgSim !== false;
}

export function bgPoolRaces(
  tiers: readonly { minions: readonly { races: readonly string[] }[] }[],
): string[] {
  const raceSet = new Set<string>();
  for (const t of tiers) {
    for (const m of t.minions) for (const r of m.races) raceSet.add(r);
  }
  return [...raceSet].sort((a, b) => a.localeCompare(b));
}

export function bgPoolSelectedRace(filter: string | null | undefined): string | null {
  return filter && filter !== 'ALL' ? filter : null;
}

export function bgPoolFilterMinions<T extends { races: readonly string[] }>(
  minions: readonly T[],
  selected: string | null,
): T[] {
  return selected == null ? [...minions] : minions.filter((m) => m.races.includes(selected));
}

/**
 * O-05：对手列显示的盘面——只有重摆模式内才用导入的假对手盘；退出重摆立即回到真实对手。
 */
export function bgCombatOppColumn<Card>(
  resimMode: boolean,
  resimOpp: readonly Card[] | null,
  opp: { turn: number; cards: readonly Card[] } | null,
): { turn: number; cards: readonly Card[] } | null {
  if (resimMode && resimOpp) return { turn: opp?.turn ?? 0, cards: resimOpp };
  return opp;
}
