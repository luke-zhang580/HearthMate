/**
 * 墓地/机制池/生成池/Oracle：graveVM 与卡图弹层的 dynamicRelated 解析。
 * 纯函数在 trackerRelated / trackerViews；这里负责把会话状态接进去。
 */
import type { CardsDb, CardData, CardPoolFormat } from './cards';
import { compareCardName } from './collate';
import { genPoolNeedsKlass, genPoolOf, type GenPoolFilter } from './hs/outFinder';
import { oracleBaseId, oracleOf, type OracleKind } from './hs/oracles';
import { poolKindOf, type DrawPoolFilter, type PoolKind } from './hs/poolRules';
import { stripSetPrefix } from '../shared/cardId.js';
import type { DeckAffectKind } from './hs/deckAffect';
import {
  collectGraveGenPoolCards,
  excludeGenPoolSelf,
  fizzleHandPreview,
  genPoolCostBuckets,
  handAffectCards,
  lastPlayedTurnOf,
  mixtapeOracleCards,
  oracleCardsFromIds,
  refineDiedGenPool,
  remainingDrawPoolCards,
  resolveDeckAffectRelated,
  sortGenPool,
  tessOracleCards,
  zoneMatchesGenPool,
} from './trackerRelated';
import { graveVMFrom, mechanicPoolCards } from './trackerViews';
import type { ConstructedSession } from './gameSession';
import type { GraveVM } from './types';
import type { DeckEntry, GraveEntry, GraveKind } from './trackerModel';

/** dynamicRelated 的返回形状：卡图弹层「对局相关」区块。 */
export type DynamicRelatedVM = {
  kind: 'sideboard' | 'affected' | 'drawpool' | 'oracle' | 'genpool';
  oracleKind?: OracleKind;
  affectKind?: DeckAffectKind;
  cards: CardData[];
  unknownCount?: number;
  costBuckets?: Record<string, number>;
  poolSource?: NonNullable<GenPoolFilter['source']>;
  branches?: { label: string; cards: CardData[]; costBuckets: Record<string, number> }[];
} | null;

export interface PoolHost {
  cs: ConstructedSession;
  entries: Map<number, DeckEntry>;
  sideboards: Map<number, Map<number, number>>;
  readonly activeSource: 'auto' | 'manual' | 'none';
  cardsDb: CardsDb;
  classOfPlayer(pid: number): string | undefined;
  resolveOppPid(candidates?: number[]): number;
  constructedFormat(): CardPoolFormat;
  unknownInDeckCount(): number;
}

export class PoolOps {
  constructor(private readonly host: PoolHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get entries() {
    return this.host.entries;
  }
  private get sideboards() {
    return this.host.sideboards;
  }
  private get activeSource() {
    return this.host.activeSource;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private classOfPlayer(pid: number) {
    return this.host.classOfPlayer(pid);
  }
  private resolveOppPid(candidates?: number[]) {
    return this.host.resolveOppPid(candidates);
  }
  private constructedFormat() {
    return this.host.constructedFormat();
  }
  private unknownInDeckCount() {
    return this.host.unknownInDeckCount();
  }

  /**
   * 我方墓地机制池：仅 kind='died' 的随从，按 filter 筛选。
   * 返回 CardData 列表（按费用/名排序；同 id 多死一次仍只出现一次）。
   */
  private mechanicPoolCards(filter: (card: CardData) => boolean): CardData[] {
    return mechanicPoolCards(this.cs.myGrave, (id) => this.cardsDb.get(id), filter);
  }

  /** 复活池：我方已阵亡随从 */
  private resurrectPool(): CardData[] {
    return this.mechanicPoolCards(() => true);
  }

  /** 亡语池：我方已阵亡且带 DEATHRATTLE 的随从 */
  private deathrattlePool(): CardData[] {
    return this.mechanicPoolCards((c) => !!c.mechanics?.includes('DEATHRATTLE'));
  }

  /** 鱼人池：我方已阵亡且种族含 MURLOC 的随从 */
  private murlocPool(): CardData[] {
    return this.mechanicPoolCards((c) => !!c.races?.includes('MURLOC'));
  }

  private mechPool(): CardData[] {
    return this.mechanicPoolCards(
      (c) => !!c.races?.some((race) => race === 'MECHANICAL' || race === 'MECH'),
    );
  }

  private tauntPool(): CardData[] {
    return this.mechanicPoolCards((c) => !!c.mechanics?.includes('TAUNT'));
  }

  /** 穷尽分派：新增 PoolKind 而没接池时编译期报错，不会静默落到嘲讽池。 */
  private poolByKind(kind: PoolKind): CardData[] {
    switch (kind) {
      case 'resurrect':
        return this.resurrectPool();
      case 'deathrattle':
        return this.deathrattlePool();
      case 'murloc':
        return this.murlocPool();
      case 'mech':
        return this.mechPool();
      case 'taunt':
        return this.tauntPool();
      default:
        return assertNeverPoolKind(kind);
    }
  }

  graveVM(): GraveVM | null {
    return graveVMFrom(this.cs.myGrave, this.cs.oppGrave, (id) => this.cardsDb.get(id));
  }

  /**
   * 对局相关的动态关联（静态衍生数据之外）：
   * - 备牌区主人（乐队经理 ETC / 千变机甲）→ 组进去的牌
   * - 神秘访客（REV_246）→ 推断"从对手处复制"的牌：异职业获得牌 + 牌库未知复制数（近似判定）
   * - 机制池规则表（POOL_RULES）→ 复活/亡语/鱼人结算目标池
   * - 抽牌池（DRAW_POOL_RULES）→ 剩余牌库中仍可能抽到的确定集合
   * - 生成/发现池（GENPOOL_RULES）→ 收藏中符合规则的确定集合
   * - Oracle（ORACLE_RULES）→ 本局已观测、查询卡会结算的牌
   */
  dynamicRelated(cardId: string): DynamicRelatedVM {
    const card = this.cardsDb.get(cardId);
    if (card) {
      let ownerDbf: number | null =
        card.dbfId && this.sideboards.has(card.dbfId) ? card.dbfId : null;
      if (ownerDbf == null) {
        // 变体（核心系列复刻）按剥前缀后的基础 id 兜底；不按名字——同名异卡
        // （如复刻 / 皮肤）会被误判成备牌主人并提前 return，屏蔽其抽牌 / 生成 / Oracle 池（C-21）
        const base = stripSetPrefix(card.id);
        for (const dbf of this.sideboards.keys()) {
          const c = this.cardsDb.getByDbf(dbf);
          if (c && stripSetPrefix(c.id) === base) {
            ownerDbf = dbf;
            break;
          }
        }
      }
      if (ownerDbf != null) {
        const cards: CardData[] = [];
        for (const dbf of this.sideboards.get(ownerDbf)!.keys()) {
          const c = this.cardsDb.getByDbf(dbf);
          if (c) cards.push(c);
        }
        cards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
        return { kind: 'sideboard', cards };
      }
    }
    const baseId = stripSetPrefix(cardId);
    if (baseId === 'REV_246') {
      const myKlass = this.classOfPlayer(this.cs.myPlayerId);
      // 来源确定的敌方复制（从牌库抽到且不在卡组码内），不做职业过滤（内战同职业也算）
      const certain = new Set<string>();
      // 来源模糊的获得牌（发现/偷取/牌库内揭示）：用异职业启发式
      const fuzzy = new Set<string>();
      for (const g of this.cs.myHandGained.values()) (g.foreign ? certain : fuzzy).add(g.cardId);
      for (const [id, n] of this.cs.created) if (id !== '?' && n > 0) fuzzy.add(id);
      const cards: CardData[] = [];
      for (const id of certain) {
        const c = this.cardsDb.get(id);
        if (c) cards.push(c);
      }
      for (const id of fuzzy) {
        if (certain.has(id)) continue;
        const c = this.cardsDb.get(id);
        if (c && c.cardClass && c.cardClass !== 'NEUTRAL' && c.cardClass !== myKlass) cards.push(c);
      }
      cards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
      const unknownCount = this.unknownInDeckCount();
      if (cards.length === 0 && unknownCount === 0) return null;
      return { kind: 'affected', cards, unknownCount };
    }
    // 墓地机制池：白名单 + 名称启发式（恩佐斯/任何鳍/复活术）；
    // 有声明式生成 / 抽牌规则的 id 与非随从 / 法术不走名称兜底（poolRules 表级不变量）
    const poolKind = poolKindOf(baseId, card?.name, card?.type);
    if (poolKind) {
      const cards = this.poolByKind(poolKind);
      if (cards.length === 0) return null;
      return { kind: 'affected', cards };
    }
    const affectRelated = resolveDeckAffectRelated({
      cardId,
      hasImportedDeck: !(this.activeSource === 'none' && this.entries.size === 0),
      remainingDraw: (filter) => this.remainingDrawPool(filter),
      handCards: (filter) =>
        handAffectCards(this.cs.myHand.values(), (id) => this.cardsDb.get(id), filter),
    });
    if (affectRelated !== undefined) return affectRelated;
    const genFilter = genPoolOf(cardId);
    if (genFilter) {
      return this.genPoolRelated(cardId, genFilter);
    }
    const oracleKind = oracleOf(cardId);
    if (oracleKind === 'tess') return this.tessOracle();
    if (oracleKind === 'mixtape') return this.mixtapeOracle();
    if (oracleKind === 'held3') return this.held3Oracle(cardId);
    if (oracleKind === 'fizzle') return this.fizzleOracle();
    if (oracleKind === 'macaw') return this.macawOracle();
    return null;
  }

  private genPoolCostBuckets(cards: CardData[]): Record<string, number> {
    return genPoolCostBuckets(cards);
  }

  private excludeGenPoolSelf(cardId: string, filter: GenPoolFilter, cards: CardData[]): CardData[] {
    return excludeGenPoolSelf(cardId, filter, cards);
  }

  private sortGenPool(cards: CardData[]): CardData[] {
    return sortGenPool(cards);
  }

  /** 对局内集合：无职业限定时不按玩家职业+中立裁剪；classOnly / excludePlayerClass / poolClasses 仍要职业。 */
  private zoneMatchesGenPool(card: CardData, filter: GenPoolFilter, klass?: string): boolean {
    return zoneMatchesGenPool(card, filter, klass);
  }

  /** 对局内集合的相对过滤器：最高费 / 前 N 张不同卡。墓地的本回合与最后一只在收集时已裁。 */
  private refineDiedGenPool(cards: CardData[], filter: GenPoolFilter): CardData[] {
    return refineDiedGenPool(cards, filter);
  }

  private collectDiedGenPool(
    map: Map<string, GraveEntry>,
    filter: GenPoolFilter,
    klass?: string,
  ): CardData[] {
    return this.collectGraveGenPool(map, filter, klass, 'died');
  }

  private collectGraveGenPool(
    map: Map<string, GraveEntry>,
    filter: GenPoolFilter,
    klass: string | undefined,
    kind: GraveKind,
  ): CardData[] {
    return collectGraveGenPoolCards(map, filter, klass, kind, {
      gameTurn: this.cs.game.turn,
      myTurn: this.cs.game.myTurn,
      getCard: (id) => this.cardsDb.get(id),
    });
  }

  /** 该侧上一完整回合号。TURN 每名玩家各加 1：我方回合看 turn-2，对方回合看 turn-1。 */
  private lastPlayedTurnOf(side: 'me' | 'opp'): number | null {
    return lastPlayedTurnOf(side, this.cs.game.turn, this.cs.game.myTurn);
  }

  private timelineCards(
    side: 'me' | 'opp',
    cardId: string,
    filter: GenPoolFilter,
    klass?: string,
  ): CardData[] {
    const skipSelf = filter.excludeSelf !== false;
    const self = skipSelf ? stripSetPrefix(cardId) : '';
    const rest = {
      ...filter,
      lastPlayed: undefined,
      firstPlayed: undefined,
      playedThisTurn: undefined,
      playedLastTurn: undefined,
    };
    const turn = this.cs.game.turn;
    const lastTurn = filter.playedLastTurn ? this.lastPlayedTurnOf(side) : null;
    const ordered: CardData[] = [];
    const seen = new Map<string, CardData>();
    for (const play of this.cs.playTimeline) {
      if (play.side !== side) continue;
      if (filter.playedThisTurn && play.turn !== turn) continue;
      if (filter.playedLastTurn && (lastTurn == null || play.turn !== lastTurn)) continue;
      const c = this.cardsDb.get(play.cardId);
      if (!c || !this.zoneMatchesGenPool(c, rest, klass)) continue;
      if (self && stripSetPrefix(c.id) === self) continue;
      ordered.push(c);
      seen.set(c.id, c);
    }
    if (filter.lastPlayed) return ordered.length ? [ordered[ordered.length - 1]] : [];
    if (filter.firstPlayed) return ordered.length ? [ordered[0]] : [];
    return this.sortGenPool([...seen.values()]);
  }

  private resolveGenPoolCards(
    cardId: string,
    filter: GenPoolFilter,
    klass: string | undefined,
  ): CardData[] | null {
    if (filter.branches && filter.branches.length > 0) return null;
    if (filter.any && filter.any.length > 0) {
      const seen = new Map<string, CardData>();
      let resolved = false;
      for (const sub of filter.any) {
        const part = this.resolveGenPoolCards(
          cardId,
          {
            ...filter,
            any: undefined,
            highestCost: undefined,
            highestDistinct: undefined,
            lastDied: undefined,
            lastPlayed: undefined,
            firstPlayed: undefined,
            playedThisTurn: undefined,
            playedLastTurn: undefined,
            branches: undefined,
            ids: undefined,
            ...sub,
          },
          klass,
        );
        if (!part) continue;
        resolved = true;
        for (const c of part) seen.set(c.id, c);
      }
      // 子池全部无法解析（无卡组 / 职业未知）→ 隐藏，不显示空池（C-09）
      if (!resolved) return null;
      return this.sortGenPool(this.refineDiedGenPool([...seen.values()], filter));
    }
    if (filter.ids && filter.ids.length > 0 && (filter.source ?? 'collectible') === 'collectible') {
      const cards: CardData[] = [];
      for (const id of filter.ids) {
        const c = this.cardsDb.get(id);
        if (c) cards.push(c);
      }
      return this.sortGenPool(cards);
    }
    const source = filter.source ?? 'collectible';
    if (source === 'deck') {
      if (this.activeSource === 'none' && this.entries.size === 0) return null;
      const cards: CardData[] = [];
      for (const e of this.entries.values()) {
        if (e.remaining <= 0) continue;
        const c = this.cardsDb.getByDbf(e.dbfId);
        if (c && this.zoneMatchesGenPool(c, filter, klass)) cards.push(c);
      }
      return this.sortGenPool(this.refineDiedGenPool(cards, filter));
    }
    if (source === 'hand') {
      const seen = new Map<string, CardData>();
      for (const id of this.cs.myHand.values()) {
        const c = this.cardsDb.get(id);
        if (c && this.zoneMatchesGenPool(c, filter, klass)) seen.set(c.id, c);
      }
      return this.sortGenPool(this.refineDiedGenPool([...seen.values()], filter));
    }
    if (source === 'played') {
      if (
        filter.lastPlayed ||
        filter.firstPlayed ||
        filter.playedThisTurn ||
        filter.playedLastTurn
      ) {
        return this.timelineCards('me', cardId, filter, klass);
      }
      const seen = new Map<string, CardData>();
      for (const [id, n] of this.cs.myPlayed) {
        if (n <= 0) continue;
        const c = this.cardsDb.get(id);
        if (c && this.zoneMatchesGenPool(c, filter, klass)) seen.set(c.id, c);
      }
      return this.sortGenPool(this.refineDiedGenPool([...seen.values()], filter));
    }
    if (source === 'oppPlayed') {
      if (
        filter.lastPlayed ||
        filter.firstPlayed ||
        filter.playedThisTurn ||
        filter.playedLastTurn
      ) {
        return this.timelineCards('opp', cardId, filter, klass);
      }
      const seen = new Map<string, CardData>();
      for (const [id, n] of this.cs.oppPlayed) {
        if (n <= 0) continue;
        const c = this.cardsDb.get(id);
        if (c && this.zoneMatchesGenPool(c, filter, klass)) seen.set(c.id, c);
      }
      return this.sortGenPool(this.refineDiedGenPool([...seen.values()], filter));
    }
    if (source === 'died') {
      return this.collectDiedGenPool(this.cs.myGrave, filter, klass);
    }
    if (source === 'oppDied') {
      return this.collectDiedGenPool(this.cs.oppGrave, filter, klass);
    }
    if (source === 'discarded') {
      return this.collectGraveGenPool(this.cs.myGrave, filter, klass, 'discarded');
    }
    if (source === 'oppDeck') {
      const cards: CardData[] = [];
      for (const e of this.cs.oppEntries.values()) {
        if (e.remaining <= 0) continue;
        const c = this.cardsDb.getByDbf(e.dbfId);
        if (c && this.zoneMatchesGenPool(c, filter, klass)) cards.push(c);
      }
      return this.sortGenPool(this.refineDiedGenPool(cards, filter));
    }
    const poolKlass = source === 'oppClass' ? this.classOfPlayer(this.resolveOppPid()) : klass;
    // 对手职业未知：不猜 → 隐藏（null），与本模块「返回 null 即隐藏」语义一致（C-09）
    if (source === 'oppClass' && !poolKlass) return null;
    if (source !== 'oppClass' && genPoolNeedsKlass(filter) && !klass) return null;
    return this.cardsDb.collectiblePool(
      { ...filter, source: undefined },
      this.constructedFormat(),
      poolKlass,
    );
  }

  private genPoolRelated(
    cardId: string,
    filter: GenPoolFilter,
  ): {
    kind: 'genpool';
    cards: CardData[];
    costBuckets?: Record<string, number>;
    poolSource?: NonNullable<GenPoolFilter['source']>;
    branches?: { label: string; cards: CardData[]; costBuckets: Record<string, number> }[];
  } | null {
    const klass = this.classOfPlayer(this.cs.myPlayerId);
    if (filter.branches && filter.branches.length > 0) {
      const branches = [];
      for (const b of filter.branches) {
        const raw = this.resolveGenPoolCards(cardId, b.filter, klass);
        if (raw == null) continue;
        const cards = this.excludeGenPoolSelf(cardId, b.filter, raw);
        branches.push({ label: b.label, cards, costBuckets: this.genPoolCostBuckets(cards) });
      }
      if (branches.length === 0) return null;
      return {
        kind: 'genpool',
        cards: branches[0].cards,
        costBuckets: branches[0].costBuckets,
        branches,
      };
    }
    if (genPoolNeedsKlass(filter) && !klass && (filter.source ?? 'collectible') === 'collectible') {
      return null;
    }
    const raw = this.resolveGenPoolCards(cardId, filter, klass);
    if (raw == null) return null;
    const cards = this.excludeGenPoolSelf(cardId, filter, raw);
    return {
      kind: 'genpool',
      cards,
      costBuckets: this.genPoolCostBuckets(cards),
      ...(filter.source ? { poolSource: filter.source } : {}),
    };
  }

  /**
   * Tess：重放本局我方打出的其他职业牌。中立与自身职业排除；
   * 卡库无职业字段的只计入 unknownCount，不猜。
   */
  private tessOracle(): {
    kind: 'oracle';
    oracleKind: 'tess';
    cards: CardData[];
    unknownCount?: number;
  } | null {
    const myKlass = this.classOfPlayer(this.cs.myPlayerId);
    if (!myKlass) return null;
    return tessOracleCards(this.cs.myPlayed, myKlass, (id) => this.cardsDb.get(id));
  }

  /** Mixtape：发现本局对手打出过的牌；同 cardId 去重，未知身份只计数量。 */
  private mixtapeOracle(): {
    kind: 'oracle';
    oracleKind: 'mixtape';
    cards: CardData[];
    unknownCount?: number;
  } {
    return mixtapeOracleCards(this.cs.oppPlayed, (id) => this.cardsDb.get(id));
  }

  /** 持有期间施放的法术。Sivara / Tidepool 最多 3 张；Hedra / Mantle Shaper 不封顶。
   * 手里还有同名实体时只看手里（避免场上 beingPlayed 旧账盖住弹回/新入手的空列表）；
   * 全部离手后才回退到最长列表，供打出后悬停。 */
  private held3Oracle(cardId: string): {
    kind: 'oracle';
    oracleKind: 'held3';
    cards: CardData[];
    unknownCount?: number;
  } {
    const want = oracleBaseId(cardId);
    const inHand: string[][] = [];
    const all: string[][] = [];
    for (const [eid, rec] of this.cs.heldSpellCasts) {
      if (oracleBaseId(rec.cardId) !== want) continue;
      all.push(rec.spells);
      if (this.cs.myHand.has(eid)) inHand.push(rec.spells);
    }
    const pool = inHand.length > 0 ? inHand : all;
    let best: string[] = [];
    for (const spells of pool) {
      if (spells.length > best.length) best = spells;
    }
    return this.oracleCardsFromIds('held3', best);
  }

  /** Fizzle：未拍时预览当前手牌（只排除一张自身，保留手里的其它 Fizzle）；战吼后看冻结快照。 */
  private fizzleOracle(): {
    kind: 'oracle';
    oracleKind: 'fizzle';
    cards: CardData[];
    unknownCount?: number;
  } {
    const ids = this.cs.fizzleSnapshot ?? this.fizzleHandPreview();
    return this.oracleCardsFromIds('fizzle', ids);
  }

  /** 打出前快照口径：与 beingPlayed 离手后拍照一致，只去掉一张 Fizzle。 */
  private fizzleHandPreview(): string[] {
    return fizzleHandPreview(this.cs.myHand.values());
  }

  /** Macaw：将重复的上一个战吼随从。 */
  private macawOracle(): {
    kind: 'oracle';
    oracleKind: 'macaw';
    cards: CardData[];
    unknownCount?: number;
  } {
    const ids = this.cs.lastBattlecryCardId ? [this.cs.lastBattlecryCardId] : [];
    return this.oracleCardsFromIds('macaw', ids);
  }

  private oracleCardsFromIds<K extends OracleKind>(
    oracleKind: K,
    ids: string[],
  ): { kind: 'oracle'; oracleKind: K; cards: CardData[]; unknownCount?: number } {
    return oracleCardsFromIds(oracleKind, ids, (id) => this.cardsDb.get(id));
  }

  /** 已导入卡组中 remaining>0 且符合抽牌过滤的牌（不猜测未知离库）。 */
  private remainingDrawPool(filter: DrawPoolFilter): CardData[] {
    return remainingDrawPoolCards(
      this.entries.values(),
      (dbf) => this.cardsDb.getByDbf(dbf),
      filter,
    );
  }
}

function assertNeverPoolKind(kind: never): never {
  throw new Error(`未接池的 PoolKind: ${String(kind)}`);
}
