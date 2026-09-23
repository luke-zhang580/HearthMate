/**
 * 酒馆战棋视图口径：英雄 / 战斗 / 随从池 / 模拟闸门的纯函数。
 * 注意归属：本文件只放「怎么显示」；卡池推断在 Rust `hm-core::bg`，战斗模拟按裁决 R1 不移植。
 */
import { stripSetPrefix } from '../cardId.js';
import { gameRound } from './panel.js';

/** 战棋玩家感知的酒馆轮数；与 gameRound 同口径，保留旧名给战棋调用点 */
export function bgRound(turn: number): number {
  return gameRound(turn);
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

/**
 * 今日会话该看哪个战棋桶（IR-B-06）：B3-11 起 `SessionRecapVM.bg*` 只算单人局、Duo 另进 `bgDuo*`。
 * 当前对局是 Duo 且今天有 Duo 局 → Duo；否则有单人局看单人，只有 Duo 局看 Duo；两桶都空 → `null`。
 * 主窗状态页三格同一套判定（4B `ui/sessionStrip.ts`）；Duo 判定与 hm-core `is_battlegrounds_duo` 相同
 * （gameType 含 `BATTLEGROUNDS_DUO`，含好友 Duo）。
 */
export function bgSessionBucket(
  session: { bgGames?: number; bgDuoGames?: number } | null | undefined,
  gameType: string | undefined,
): 'solo' | 'duo' | null {
  if (!session) return null;
  const solo = session.bgGames ?? 0;
  const duo = session.bgDuoGames ?? 0;
  if (duo > 0 && !!gameType && gameType.includes('BATTLEGROUNDS_DUO')) return 'duo';
  if (solo > 0) return 'solo';
  return duo > 0 ? 'duo' : null;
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
