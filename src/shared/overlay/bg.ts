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

/**
 * 悬浮层卡组面板底栏「今日」胶囊的面（IR-H2-04，用户拍板「战棋从总胜负里拆出来」）。
 *
 * 宿主 `SessionRecapVM` 的 wins / losses / tied 已只算非战棋局：今日有非战棋局（或一局没打）写 W-L；
 * 当天只打了战棋时 W-L 走空态，改写战棋桶的场均名次 + 前四率（Duo 前二率）。桶的选法同
 * {@link bgSessionBucket}（Duo 局里有 Duo 数据看 Duo，否则单人优先）。`rate` 是 0–100 的整数百分比。
 */
export type SessionPillFace =
  | { kind: 'wl'; w: number; l: number }
  | { kind: 'solo' | 'duo'; avg: number | null; rate: number | null };

export function sessionPillFace(
  session:
    | {
        wins: number;
        losses: number;
        tied: number;
        bgGames?: number;
        bgAvgPlace?: number;
        bgTop4?: number;
        bgDuoGames?: number;
        bgDuoAvgPlace?: number;
        bgDuoTop2?: number;
      }
    | null
    | undefined,
  gameType: string | undefined,
): SessionPillFace | null {
  if (!session) return null;
  const decided = session.wins + session.losses + session.tied;
  const bucket = decided > 0 ? null : bgSessionBucket(session, gameType);
  if (!bucket) return { kind: 'wl', w: session.wins, l: session.losses };
  const duo = bucket === 'duo';
  const games = (duo ? session.bgDuoGames : session.bgGames) ?? 0;
  const top = duo ? session.bgDuoTop2 : session.bgTop4;
  const avg = duo ? session.bgDuoAvgPlace : session.bgAvgPlace;
  return {
    kind: bucket,
    avg: avg ?? null,
    rate: games > 0 && top != null ? Math.round((top / games) * 100) : null,
  };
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

/**
 * 全屏 overlay 战棋对局：构筑口径的对手面板同样无意义（IR-F-20，与 {@link deckPanelHiddenForBg} 同口径）。
 * 它与战棋面板缺省同落左侧、又比战棋面板高，不藏就从战棋面板底下露出一截墓地与「手牌 0 · 牌库 0」，
 * 还继续上报命中矩形吃游戏点击。独立对手窗在战棋局由宿主整窗收起（IR-F-02），这里不管。
 */
export function oppPanelHiddenForBg(hasBg: boolean, soloPanel: boolean): boolean {
  return hasBg && !soloPanel;
}

/**
 * 今日名次墙（`SessionRecapVM.bgPlaces`，下标 0 = 第 1 名的次数）→ 「1×2 · 3×1」，只列出现过的名次；
 * 全 0 / 缺省返回 null（C2-09：这一项 Rust 早就在产出，渲染层此前零读取）。
 */
export function bgPlacesSummary(places: readonly number[] | undefined): string | null {
  if (!places?.length) return null;
  const parts = places.flatMap((n, i) => (n > 0 ? [`${i + 1}×${n}`] : []));
  return parts.length ? parts.join(' · ') : null;
}

export function bgLastCombatShouldShow(mine: unknown, opp: unknown): boolean {
  return !!mine || !!opp;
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

/* ───────── WP-4C：饰品 / 黑暗赠礼选择统计（F1-07） ───────── */

/** 本机统计至少选过这么多次才给场均与选取率；不足时只报次数并标「样本不足」 */
export const BG_OFFER_MIN_PICKS = 3;
/** Firestone 样本少于这个数标「样本少」（数值照常显示） */
export const BG_OFFER_CLOUD_MIN_N = 100;

/** 候选的云端一栏：云统计关闭 / 没数据（含黑暗赠礼：Firestone 无公开统计）/ 有数据 */
export type BgOfferCloudView =
  | { readonly state: 'off' }
  | { readonly state: 'none' }
  | {
      readonly state: 'ok';
      /** 平均名次，两位小数 */
      readonly avg: string;
      /** 选取率百分比，整数；缺省时不显示 */
      readonly pick?: string;
      readonly n?: number;
      readonly low: boolean;
    };

/** 候选的本机一栏：没见过 / 样本不足（只报次数）/ 够样本 */
export type BgOfferMineView =
  | { readonly state: 'none' }
  | { readonly state: 'low'; readonly picked: number; readonly offered: number }
  | {
      readonly state: 'ok';
      /** 选了它的局都没名次时缺省 */
      readonly avg?: string;
      readonly pick: string;
      readonly picked: number;
      readonly offered: number;
    };

const finiteNum = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

export function bgOfferCloudView(
  c: { cloudAvgPlace?: number; cloudPickPct?: number; cloudN?: number },
  cloudOn: boolean,
): BgOfferCloudView {
  if (!cloudOn) return { state: 'off' };
  if (!finiteNum(c.cloudAvgPlace)) return { state: 'none' };
  const n = finiteNum(c.cloudN) ? c.cloudN : undefined;
  return {
    state: 'ok',
    avg: c.cloudAvgPlace.toFixed(2),
    ...(finiteNum(c.cloudPickPct) ? { pick: c.cloudPickPct.toFixed(0) } : {}),
    ...(n != null ? { n } : {}),
    low: n == null || n < BG_OFFER_CLOUD_MIN_N,
  };
}

export function bgOfferMineView(c: {
  myOffered?: number;
  myPicked?: number;
  myAvgPlace?: number;
}): BgOfferMineView {
  const offered = finiteNum(c.myOffered) ? Math.max(0, Math.round(c.myOffered)) : 0;
  const picked = finiteNum(c.myPicked) ? Math.max(0, Math.round(c.myPicked)) : 0;
  if (offered <= 0 && picked <= 0) return { state: 'none' };
  const seen = Math.max(offered, picked);
  if (picked < BG_OFFER_MIN_PICKS) return { state: 'low', picked, offered: seen };
  return {
    state: 'ok',
    ...(finiteNum(c.myAvgPlace) ? { avg: c.myAvgPlace.toFixed(2) } : {}),
    pick: ((picked / seen) * 100).toFixed(0),
    picked,
    offered: seen,
  };
}

/* ───────── WP-4C：战棋随从 / 种族置顶（F1-05） ───────── */

/** 置顶集合：随从按根 id 比（金卡 / CORE_ 前缀归一），种族按战棋部落口径比 */
export interface BgPins {
  readonly minions: readonly string[];
  readonly races: readonly string[];
}

export const BG_PINS_EMPTY: BgPins = { minions: [], races: [] };

/** 每类置顶上限：与 Rust 设置净化 `MAX_SETTING_ID_LIST` 同值 */
export const BG_PINS_MAX = 64;

/** 种族比对口径：卡库给 `MECHANICAL`、部落集合用 `MECH`（同 Rust `normalize_bg_race`） */
export function bgPinRace(race: string): string {
  const r = race.trim().toUpperCase();
  return r === 'MECHANICAL' ? 'MECH' : r;
}

const pinKey = (kind: 'minion' | 'race', id: string): string =>
  kind === 'minion' ? bgBaseMinionId(id.trim()) : bgPinRace(id);

/** 翻转一项置顶：没有就追加（超上限丢最早的），有就去掉；返回新对象，不改入参 */
export function bgPinsToggle(pins: BgPins, kind: 'minion' | 'race', id: string): BgPins {
  const key = pinKey(kind, id);
  if (!key) return pins;
  const list = kind === 'minion' ? pins.minions : pins.races;
  const has = list.some((x) => pinKey(kind, x) === key);
  const next = has
    ? list.filter((x) => pinKey(kind, x) !== key)
    : [...list, key].slice(-BG_PINS_MAX);
  return kind === 'minion'
    ? { minions: next, races: pins.races }
    : { minions: pins.minions, races: next };
}

/** 生效的置顶：打开「记住」用设置里的（跨局），否则用本局内存里的 */
export function bgPinsEffective(
  settings:
    | {
        bgPinsRemember?: boolean;
        bgPinnedMinions?: readonly string[];
        bgPinnedRaces?: readonly string[];
      }
    | null
    | undefined,
  session: BgPins,
): BgPins {
  if (!settings || settings.bgPinsRemember !== true) return session;
  return { minions: settings.bgPinnedMinions ?? [], races: settings.bgPinnedRaces ?? [] };
}

export function bgMinionPinned(cardId: string, pins: BgPins): boolean {
  const key = pinKey('minion', cardId);
  return !!key && pins.minions.some((x) => pinKey('minion', x) === key);
}

export function bgRacePinned(race: string, pins: BgPins): boolean {
  const key = bgPinRace(race);
  return !!key && pins.races.some((x) => bgPinRace(x) === key);
}

/**
 * 商店高亮判定：随从本身被置顶 → `'minion'`；它的种族被置顶（全部落随从 `ALL` 算任一种族）
 * → `'race'`；否则 `null`。种族缺省（商店 VM 不带种族、池里也查不到）时只看随从本身。
 */
export function bgShopPinMark(
  cardId: string,
  races: readonly string[] | undefined,
  pins: BgPins,
): 'minion' | 'race' | null {
  if (!cardId) return null;
  if (bgMinionPinned(cardId, pins)) return 'minion';
  if (pins.races.length === 0 || !races?.length) return null;
  const pinned = new Set(pins.races.map(bgPinRace));
  return races.some((r) => {
    const n = bgPinRace(r);
    return n === 'ALL' || pinned.has(n);
  })
    ? 'race'
    : null;
}

/** 随从池 → 根 id 到种族的索引（商店随从查种族用：商店 VM 不带种族） */
export function bgPoolRaceIndex(
  tiers: readonly { minions: readonly { cardId: string; races: readonly string[] }[] }[],
): Map<string, readonly string[]> {
  const out = new Map<string, readonly string[]>();
  for (const t of tiers) for (const m of t.minions) out.set(bgBaseMinionId(m.cardId), m.races);
  return out;
}

/** 按根 id 查 [`bgPoolRaceIndex`] 的种族（金卡 / CORE_ 前缀的商店随从也查得到） */
export function bgPoolRacesOf(
  index: ReadonlyMap<string, readonly string[]>,
  cardId: string,
): readonly string[] | undefined {
  return index.get(bgBaseMinionId(cardId));
}

/** 池里被置顶的随从（按置顶顺序；本局池里没有的跳过），给「已置顶」分组用 */
export function bgPoolPinnedMinions<T extends { cardId: string }>(
  tiers: readonly { tier: number; minions: readonly T[] }[],
  pins: BgPins,
): { tier: number; minion: T }[] {
  const byKey = new Map<string, { tier: number; minion: T }>();
  for (const t of tiers) {
    for (const m of t.minions) {
      const key = bgBaseMinionId(m.cardId);
      if (!byKey.has(key)) byKey.set(key, { tier: t.tier, minion: m });
    }
  }
  const out: { tier: number; minion: T }[] = [];
  for (const id of pins.minions) {
    const hit = byKey.get(pinKey('minion', id));
    if (hit && !out.includes(hit)) out.push(hit);
  }
  return out;
}

/** 置顶指纹：进渲染指纹，置顶一变就重建 */
export function bgPinsFp(pins: BgPins, remember: boolean): string {
  return `${remember ? 1 : 0}|${pins.minions.join(',')}|${pins.races.join(',')}`;
}
