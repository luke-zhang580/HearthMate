/**
 * 崩溃重连的历史结算快照（T-09 / T-13 / T-03）：
 * 字段清单只在这里声明一次（`as const satisfies`），捕获与恢复都按清单循环，
 * 新增字段漏在清单外会在 ConstructedSession 类型对照里暴露；恢复端不可能漏写。
 * 与我方卡组码无关（墓地 / 计数 / 对手牌表 / 对手手牌来源），synthesized gameStart 无条件恢复。
 */
import type { ConstructedSession, OppHandRec } from './gameSession';
import type { DeckEntry, GraveEntry } from './trackerModel';

/** 标量（number / boolean / 字面量）：直接拷贝 */
export const RECONNECT_HISTORY_SCALAR_KEYS = [
  'deathSeq',
  'myMinionsDied',
  'oppMinionsDied',
  'myCardsDrawn',
  'oppCardsDrawn',
  'myDragonsPlayed',
  'oppDragonsPlayed',
  'myClassPlayed',
  'oppClassPlayed',
  'myHeroAttacks',
  'oppHeroAttacks',
  'myDamageOnTurn',
  'oppDamageOnTurn',
  'myShuffled',
  'oppShuffled',
  'myLocationsUsed',
  'oppLocationsUsed',
  'myDiscovers',
  'myElementalStreak',
  'oppElementalStreak',
  'myDragonsSummoned',
  'oppDragonsSummoned',
  'myPiratesSummoned',
  'oppPiratesSummoned',
  'myTreants',
  'oppTreants',
  'myEarthenGolems',
  'oppEarthenGolems',
  'mySpellMana',
  'oppSpellMana',
  'myNotInDeckPlayed',
  'oppNotInDeckPlayed',
  'oppDeckImported',
  // T-13 补齐
  'mulliganCount',
  'openingCoinPlay',
] as const satisfies readonly (keyof ConstructedSession)[];

/** 值为不可变标量的 Map：浅拷贝 */
export const RECONNECT_HISTORY_MAP_KEYS = [
  'mySpellSchools',
  'oppSpellSchools',
  'oppDeckOrigin',
  // T-13 补齐
  'oppPremium',
  'myHandCreator',
] as const satisfies readonly (keyof ConstructedSession)[];

/** Set：浅拷贝 */
export const RECONNECT_HISTORY_SET_KEYS = [
  'oppDeckDebited',
  'oppDeckGenerated',
  // T-13 补齐
  'stolenHand',
  'secretManualExcluded',
] as const satisfies readonly (keyof ConstructedSession)[];

/** 值含对象 / 数组，须逐项展开拷贝的字段（各自有专用 clone） */
export const RECONNECT_HISTORY_DEEP_KEYS = [
  'myGrave',
  'oppGrave',
  'oppEntries',
  'oppHand',
  // T-13 补齐
  'oppSummoned',
  'oppHandBuffs',
  // T-01：合成快照重放整手牌时按此恢复「获得」标记，而不是一律标 gained
  'myHandGained',
  // L3/L4：牌库已知牌与卡组码无关，重连必须带走，否则对手牌库知识清零
  'myDeckKnown',
  'oppDeckKnown',
] as const satisfies readonly (keyof ConstructedSession)[];

type ScalarKey = (typeof RECONNECT_HISTORY_SCALAR_KEYS)[number];
type MapKey = (typeof RECONNECT_HISTORY_MAP_KEYS)[number];
type SetKey = (typeof RECONNECT_HISTORY_SET_KEYS)[number];
type DeepKey = (typeof RECONNECT_HISTORY_DEEP_KEYS)[number];

export type ReconnectHistoryKey = ScalarKey | MapKey | SetKey | DeepKey;
export const RECONNECT_HISTORY_KEYS: readonly ReconnectHistoryKey[] = [
  ...RECONNECT_HISTORY_SCALAR_KEYS,
  ...RECONNECT_HISTORY_MAP_KEYS,
  ...RECONNECT_HISTORY_SET_KEYS,
  ...RECONNECT_HISTORY_DEEP_KEYS,
];

export type ReconnectHistoryState = Pick<ConstructedSession, ReconnectHistoryKey>;

/* 编译期形状对照：把字段放错分组（例如把 Map 写进 SCALAR）会在这里报错。 */
type IsScalar<T> = [T] extends [number | boolean | string | undefined] ? true : false;
type IsMap<T> = T extends ReadonlyMap<unknown, unknown> ? true : false;
type IsSet<T> = T extends ReadonlySet<unknown> ? true : false;
const _scalarShape: IsScalar<ConstructedSession[ScalarKey]> = true;
const _mapShape: IsMap<ConstructedSession[MapKey]> = true;
const _setShape: IsSet<ConstructedSession[SetKey]> = true;
void _scalarShape;
void _mapShape;
void _setShape;

/** 重连快照的会话 / 时间印记（T-03）：只在同一会话回绑或崩溃后短时间内可消费。 */
export interface ReconnectStamp {
  logSessionKey: string;
  wall: number;
}

/** 崩溃→重启→重连整个流程通常 1–3 分钟；超过此窗口的快照视为陈旧。 */
export const RECONNECT_SNAPSHOT_TTL_MS = 15 * 60 * 1000;

export function reconnectSnapshotUsable(
  stamp: ReconnectStamp | null,
  now: number,
  ttlMs = RECONNECT_SNAPSHOT_TTL_MS,
): boolean {
  if (!stamp) return false;
  return now - stamp.wall <= ttlMs;
}

export function cloneGraveMap(map: ReadonlyMap<string, GraveEntry>): Map<string, GraveEntry> {
  return new Map(
    [...map].map(([key, entry]) => [
      key,
      {
        cardId: entry.cardId,
        count: entry.count,
        kind: entry.kind,
        ...(entry.diedTurns ? { diedTurns: [...entry.diedTurns] } : {}),
        ...(entry.lastSeq !== undefined ? { lastSeq: entry.lastSeq } : {}),
      },
    ]),
  );
}

export function cloneOppEntries(map: ReadonlyMap<number, DeckEntry>): Map<number, DeckEntry> {
  return new Map([...map].map(([dbf, entry]) => [dbf, { ...entry }]));
}

export function cloneOppHand(map: ReadonlyMap<number, OppHandRec>): Map<number, OppHandRec> {
  return new Map([...map].map(([entityId, rec]) => [entityId, { ...rec }]));
}

function cloneObjectMap<K, V extends object>(map: ReadonlyMap<K, V>): Map<K, V> {
  return new Map([...map].map(([k, v]) => [k, { ...v }]));
}

function cloneNestedMap<K, IK, IV>(map: ReadonlyMap<K, ReadonlyMap<IK, IV>>): Map<K, Map<IK, IV>> {
  return new Map([...map].map(([k, inner]) => [k, new Map(inner)]));
}

function assign<T, K extends keyof T>(target: T, key: K, value: T[K]): void {
  target[key] = value;
}

function cloneMapField<K extends MapKey>(v: ConstructedSession[K]): ConstructedSession[K] {
  return new Map(v as ReadonlyMap<unknown, unknown>) as ConstructedSession[K];
}

function cloneSetField<K extends SetKey>(v: ConstructedSession[K]): ConstructedSession[K] {
  return new Set(v as ReadonlySet<unknown>) as ConstructedSession[K];
}

function cloneDeep(cs: ReconnectHistoryState): Pick<ConstructedSession, DeepKey> {
  return {
    myGrave: cloneGraveMap(cs.myGrave),
    oppGrave: cloneGraveMap(cs.oppGrave),
    oppEntries: cloneOppEntries(cs.oppEntries),
    oppHand: cloneOppHand(cs.oppHand),
    oppSummoned: cloneObjectMap(cs.oppSummoned),
    oppHandBuffs: cloneNestedMap(cs.oppHandBuffs),
    myHandGained: cloneObjectMap(cs.myHandGained),
    myDeckKnown: cloneObjectMap(cs.myDeckKnown),
    oppDeckKnown: cloneObjectMap(cs.oppDeckKnown),
  };
}

/** 从当前会话拷贝一份历史快照（全部深拷贝，不与现会话共引用）。 */
export function captureReconnectHistory(cs: ConstructedSession): ReconnectHistoryState {
  const out = {} as ReconnectHistoryState;
  for (const key of RECONNECT_HISTORY_SCALAR_KEYS) assign(out, key, cs[key]);
  for (const key of RECONNECT_HISTORY_MAP_KEYS) assign(out, key, cloneMapField(cs[key]));
  for (const key of RECONNECT_HISTORY_SET_KEYS) assign(out, key, cloneSetField(cs[key]));
  Object.assign(out, cloneDeep(cs));
  return out;
}

/**
 * 把快照恢复进新会话。oppHand / myHandGained 不整表还原（断线期间离手的牌不会再有
 * from:'HAND' 事件，整表还原会留幽灵条目）：改放到 reconnect*Replay，由合成重放逐张命中时恢复。
 */
export function restoreReconnectHistory(cs: ConstructedSession, h: ReconnectHistoryState): void {
  for (const key of RECONNECT_HISTORY_SCALAR_KEYS) assign(cs, key, h[key]);
  for (const key of RECONNECT_HISTORY_MAP_KEYS) assign(cs, key, cloneMapField(h[key]));
  for (const key of RECONNECT_HISTORY_SET_KEYS) assign(cs, key, cloneSetField(h[key]));
  const deep = cloneDeep(h);
  cs.myGrave = deep.myGrave;
  cs.oppGrave = deep.oppGrave;
  cs.oppEntries = deep.oppEntries;
  // oppEntries 变更须清 dbf 缓存，否则旧负缓存会毒化扣减（T-08 单写端约定）。
  cs.oppDbfByCardId.clear();
  cs.oppSummoned = deep.oppSummoned;
  cs.oppHandBuffs = deep.oppHandBuffs;
  cs.reconnectOppHandReplay = deep.oppHand;
  cs.reconnectMyHandGainedReplay = deep.myHandGained;
  // 牌库已知牌整表还原：断线期间离库的牌会在快照重放里按 from:'DECK' 自行删除
  cs.myDeckKnown = deep.myDeckKnown;
  cs.oppDeckKnown = deep.oppDeckKnown;
}

/* ==================== 合一的重连快照（审阅 §1.3-3） ==================== */

/**
 * Oracle 组：只依赖对局本身，与我方卡组码无关，合成局无条件恢复。
 * （Tess / Mixtape / held3 / Fizzle / Macaw 的已观测集合与打出序列。）
 */
export const RECONNECT_ORACLE_KEYS = [
  'myPlayed',
  'oppPlayed',
  'playTimeline',
  'heldSpellCasts',
  'fizzleSnapshot',
  'lastBattlecryCardId',
] as const satisfies readonly (keyof ConstructedSession)[];

/**
 * 卡组组：只有合成局的 activeCode 与断线前相同才回填——换了卡组的那局，
 * 逐卡剩余与「获得的牌」都不再对得上。
 */
export const RECONNECT_DECK_KEYS = [
  'created',
  'myDeckOrigin',
  'myDeckDebited',
  'myDeckGenerated',
  'pendingDeckExit',
] as const satisfies readonly (keyof ConstructedSession)[];

export type ReconnectOracleKey = (typeof RECONNECT_ORACLE_KEYS)[number];
export type ReconnectDeckKey = (typeof RECONNECT_DECK_KEYS)[number];

/**
 * 一份重连快照 = 一次深拷贝 + 三张白名单（history / oracle / deck），
 * 取代原先并列的 reconnectHistoryState / reconnectOracleState / reconnectDeckState。
 * 分组只决定**恢复策略**，捕获时一次拷完。
 */
export interface ReconnectSnapshot {
  stamp: ReconnectStamp;
  /** 断线前对手牌库模型已被变形污染：合成局必须继承，否则扣减会凭空恢复可信 */
  oppDeckModelTainted: boolean;
  history: ReconnectHistoryState;
  oracle: Pick<ConstructedSession, ReconnectOracleKey>;
  /** 断线时仍在手的 held oracle 实体：合成重放逐张命中时才恢复持有期 */
  heldInHand: Set<number>;
  /** 我方卡组快照；无 activeCode 时为 null（竞技场 / 乱斗等） */
  deck: {
    code: string;
    /** dbfId → 剩余张数 */
    entries: Map<number, number>;
    myDeckCount: number;
    state: Pick<ConstructedSession, ReconnectDeckKey>;
  } | null;
}

function cloneOracle(cs: ConstructedSession): Pick<ConstructedSession, ReconnectOracleKey> {
  return {
    myPlayed: new Map(cs.myPlayed),
    oppPlayed: new Map(cs.oppPlayed),
    playTimeline: cs.playTimeline.map((play) => ({ ...play })),
    heldSpellCasts: new Map(
      [...cs.heldSpellCasts].map(([entityId, value]) => [
        entityId,
        { cardId: value.cardId, spells: [...value.spells] },
      ]),
    ),
    fizzleSnapshot: cs.fizzleSnapshot ? [...cs.fizzleSnapshot] : null,
    lastBattlecryCardId: cs.lastBattlecryCardId,
  };
}

function cloneDeckState(cs: ConstructedSession): Pick<ConstructedSession, ReconnectDeckKey> {
  return {
    created: new Map(cs.created),
    myDeckOrigin: new Map(cs.myDeckOrigin),
    myDeckDebited: new Set(cs.myDeckDebited),
    myDeckGenerated: new Set(cs.myDeckGenerated),
    pendingDeckExit: cloneObjectMap(cs.pendingDeckExit),
  };
}

/** 从当前会话拍一份完整重连快照（全部深拷贝，不与现会话共引用）。 */
export function captureReconnectSnapshot(
  cs: ConstructedSession,
  ctx: {
    logSessionKey: string;
    wall: number;
    activeCode: string | null;
    /** dbfId → 剩余张数（DeckIndex 的只读快照） */
    deckRemaining: ReadonlyMap<number, number>;
  },
): ReconnectSnapshot {
  return {
    stamp: { logSessionKey: ctx.logSessionKey, wall: ctx.wall },
    oppDeckModelTainted: cs.oppDeckModelTainted,
    history: captureReconnectHistory(cs),
    oracle: cloneOracle(cs),
    heldInHand: new Set(
      [...cs.heldSpellCasts.keys()].filter((entityId) => cs.myHand.has(entityId)),
    ),
    deck: ctx.activeCode
      ? {
          code: ctx.activeCode,
          entries: new Map(ctx.deckRemaining),
          myDeckCount: cs.counts.myDeck,
          state: cloneDeckState(cs),
        }
      : null,
  };
}

/**
 * 把快照恢复进新会话（合成 gameStart 专用）。
 * - oracle / history 无条件恢复；
 * - deck 仅当 activeCode 与快照一致时恢复，逐卡剩余经 applyDeckRemaining 回填；
 * - oppHand / myHandGained 仍不整表还原（见 restoreReconnectHistory 的说明）。
 */
export function restoreReconnectSnapshot(
  cs: ConstructedSession,
  snapshot: ReconnectSnapshot,
  ctx: {
    activeCode: string | null;
    applyDeckRemaining(entries: ReadonlyMap<number, number>, myDeckCount: number): void;
  },
): void {
  cs.oppDeckModelTainted = snapshot.oppDeckModelTainted;
  if (snapshot.deck && ctx.activeCode === snapshot.deck.code) {
    ctx.applyDeckRemaining(snapshot.deck.entries, snapshot.deck.myDeckCount);
    const deck = cloneDeckState(snapshot.deck.state as ConstructedSession);
    cs.created = deck.created;
    cs.myDeckOrigin = deck.myDeckOrigin;
    cs.myDeckDebited = deck.myDeckDebited;
    cs.myDeckGenerated = deck.myDeckGenerated;
    cs.pendingDeckExit = deck.pendingDeckExit;
  }
  const oracle = cloneOracle(snapshot.oracle as ConstructedSession);
  cs.myPlayed = oracle.myPlayed;
  cs.oppPlayed = oracle.oppPlayed;
  cs.playTimeline = oracle.playTimeline;
  cs.heldSpellCasts = oracle.heldSpellCasts;
  cs.fizzleSnapshot = oracle.fizzleSnapshot;
  cs.lastBattlecryCardId = oracle.lastBattlecryCardId;
  cs.reconnectHeldReplay = new Set(snapshot.heldInHand);
  restoreReconnectHistory(cs, snapshot.history);
}
