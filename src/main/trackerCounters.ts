/**
 * 计数器视图（CountersVM）：构筑会话计数 + 我方卡组/对手牌表的协同判定。
 * 读 Tracker 的 cs / entries / sideboards，不持有自己的对局状态。
 *
 * 协同判定（deckTouches* / oppTouches*）按「卡组版本」记忆化（C-05）：
 * 我方看 entries + 备牌的 dbf 集合，对手看已打出 id 集合 + 导入牌表；
 * 签名不变就复用上一帧的 86 个布尔，不再每次广播重遍历整副牌。
 */
import type { CardData, CardsDb } from './cards';
import {
  ABYSSAL_COUNTER_CARDS,
  ABYSSAL_CURSE_TOKENS,
  CORPSE_COUNTER_CARDS,
  CTHUN_COUNTER_CARDS,
  CTHUN_SHATTERED_COUNTER_CARDS,
  DRAGON_COUNTER_CARDS,
  EXCAVATE_COUNTER_CARDS,
  GALAKROND_COUNTER_CARDS,
  JADE_COUNTER_CARDS,
  LIBRAM_CARDS,
  LIBRAM_COUNTER_CARDS,
  POGO_COUNTER_CARDS,
  RELIC_CARDS,
  RELIC_COUNTER_CARDS,
  SCHOOL_COUNTER_CARDS,
  WATCH_POST_CARDS,
  WATCH_POST_COUNTER_CARDS,
  cardHasMechanic,
  countPlayedAgainst,
  countPlayedSpellSchool,
  countPlayedWithMechanic,
  cthunPiecesCount,
  idsTouchCounter,
  countPlayedWithType,
  countPlayedOtherClass,
  countDiedAgainst,
  countHandWithRace,
  libramReductionTotal,
  elementalStreakDisplay,
  ceaselessEvents,
  sumCounts,
  SPELLS_PLAYED_COUNTER_CARDS,
  COMBO_COUNTER_CARDS,
  OTHER_CLASS_COUNTER_CARDS,
  SHUFFLED_COUNTER_CARDS,
  DISCOVER_COUNTER_CARDS,
  HERO_ATTACK_COUNTER_CARDS,
  ELEMENTAL_STREAK_COUNTER_CARDS,
  LOCATIONS_USED_COUNTER_CARDS,
  DAMAGE_ON_TURN_COUNTER_CARDS,
  DRAGONS_SUMMONED_COUNTER_CARDS,
  PIRATES_SUMMONED_COUNTER_CARDS,
  TREANT_COUNTER_CARDS,
  TREANT_DEAD_COUNTER_CARDS,
  TREANT_TOKEN_IDS,
  EARTHEN_GOLEM_COUNTER_CARDS,
  VOLATILE_SKELETON_IDS,
  VOLATILE_SKELETON_COUNTER_CARDS,
  ELWYNN_BOAR_IDS,
  CHAOTIC_TENDRIL_IDS,
  CHAOTIC_TENDRIL_COUNTER_CARDS,
  CEASELESS_COUNTER_CARDS,
  DRAGONS_IN_HAND_COUNTER_CARDS,
  NOT_IN_DECK_COUNTER_CARDS,
  OVERLOAD_GAME_COUNTER_CARDS,
  SPELL_MANA_COUNTER_CARDS,
  LIBRAM_REDUCTION_COUNTER_CARDS,
  uniqueMinionRaces,
} from './hs/specialCounters';
import type { ConstructedSession } from './gameSession';
import type { CountersVM } from './types';
import { schoolsToList, type DeckEntry } from './trackerModel';

/** 我方卡组（entries + 备牌）触及的协同标志；键名即 CountersVM 字段 */
type MySynergyFlags = Pick<
  CountersVM,
  | 'myOverloadSynergy'
  | 'myElementalsSynergy'
  | 'myDragonsSynergy'
  | 'myExcavateSynergy'
  | 'myCorpsesSynergy'
  | 'mySchoolsSynergy'
  | 'myCthunSynergy'
  | 'myJadeSynergy'
  | 'myGalakrondSynergy'
  | 'myCthunShatteredSynergy'
  | 'myPogoSynergy'
  | 'myWatchPostSynergy'
  | 'myLibramSynergy'
  | 'myRelicSynergy'
  | 'myAbyssalSynergy'
  | 'myImbueSynergy'
  | 'myStarshipSynergy'
  | 'mySecretsSynergy'
  | 'myHolySynergy'
  | 'mySpellsPlayedSynergy'
  | 'myComboSynergy'
  | 'myOtherClassSynergy'
  | 'myShuffledSynergy'
  | 'myHeroAttacksSynergy'
  | 'myElementalStreakSynergy'
  | 'myLocationsUsedSynergy'
  | 'myDamageOnTurnSynergy'
  | 'myDragonsSummonedSynergy'
  | 'myPiratesSummonedSynergy'
  | 'myTreantsSynergy'
  | 'myTreantsDeadSynergy'
  | 'myEarthenGolemsSynergy'
  | 'myVolatileSkeletonsSynergy'
  | 'myElwynnBoarsSynergy'
  | 'myChaoticTendrilsSynergy'
  | 'myNotInDeckSynergy'
  | 'myOverloadGameSynergy'
  | 'mySpellManaSynergy'
  | 'myLibramReductionSynergy'
  | 'myDiscoversSynergy'
  | 'myDragonsInHandSynergy'
> & { myCeaselessSynergy: boolean };

/** 对手（已打出 + 导入牌表）触及的协同标志 */
type OppSynergyFlags = Pick<
  CountersVM,
  | 'oppOverloadSynergy'
  | 'oppElementalsSynergy'
  | 'oppDragonsSynergy'
  | 'oppExcavateSynergy'
  | 'oppCorpsesSynergy'
  | 'oppSchoolsSynergy'
  | 'oppCthunSynergy'
  | 'oppJadeSynergy'
  | 'oppGalakrondSynergy'
  | 'oppCthunShatteredSynergy'
  | 'oppPogoSynergy'
  | 'oppWatchPostSynergy'
  | 'oppLibramSynergy'
  | 'oppRelicSynergy'
  | 'oppAbyssalSynergy'
  | 'oppImbueSynergy'
  | 'oppStarshipSynergy'
  | 'oppSecretsSynergy'
  | 'oppHolySynergy'
  | 'oppSpellsPlayedSynergy'
  | 'oppComboSynergy'
  | 'oppOtherClassSynergy'
  | 'oppShuffledSynergy'
  | 'oppHeroAttacksSynergy'
  | 'oppElementalStreakSynergy'
  | 'oppLocationsUsedSynergy'
  | 'oppDamageOnTurnSynergy'
  | 'oppDragonsSummonedSynergy'
  | 'oppPiratesSummonedSynergy'
  | 'oppTreantsSynergy'
  | 'oppTreantsDeadSynergy'
  | 'oppEarthenGolemsSynergy'
  | 'oppVolatileSkeletonsSynergy'
  | 'oppElwynnBoarsSynergy'
  | 'oppChaoticTendrilsSynergy'
  | 'oppNotInDeckSynergy'
  | 'oppOverloadGameSynergy'
  | 'oppSpellManaSynergy'
  | 'oppLibramReductionSynergy'
> & { oppCeaselessSynergy: boolean };

/** 已解析的卡（协同扫描只看这几个字段） */
type SynergyCard = {
  id: string;
  mechanics?: string[];
  races?: string[];
  type?: string;
  spellSchool?: string;
};

/**
 * 回合切换时我方 / 对手的「本回合 → 上一回合」归档（C-03）：
 * 元素连击推进、法术 / 元素本回合数归档为上一回合、本回合出牌 / 抽牌 / 阵亡清零。
 * 正常翻边与额外回合（TURN 前进但仍是我）都必须走这一份，否则额外回合期间
 * 女王护卫（上一回合法术数）虚高、元素连击少加 1（C-25）。
 */
export function rollTurnCounters(cs: ConstructedSession, side: 'me' | 'opp'): void {
  if (side === 'me') {
    // 元素连击：刚结束的回合打过元素则连续回合 +1，否则归零（艾泽里特巨人 / 燃灯元素口径）
    cs.myElementalStreak = cs.myElementalsThisTurn > 0 ? cs.myElementalStreak + 1 : 0;
    cs.mySpellsLastTurn = cs.mySpellsThisTurn;
    cs.myElementalsLastTurn = cs.myElementalsThisTurn;
    cs.mySpellsThisTurn = 0;
    cs.myElementalsThisTurn = 0;
    cs.myCardsPlayedThisTurn = 0;
    cs.myCardsDrawnThisTurn = 0;
    cs.myMinionsDiedThisTurn = 0;
  } else {
    cs.oppElementalStreak = cs.oppElementalsThisTurn > 0 ? cs.oppElementalStreak + 1 : 0;
    cs.oppSpellsLastTurn = cs.oppSpellsThisTurn;
    cs.oppElementalsLastTurn = cs.oppElementalsThisTurn;
    cs.oppSpellsThisTurn = 0;
    cs.oppElementalsThisTurn = 0;
    cs.oppCardsPlayedThisTurn = 0;
    cs.oppCardsDrawnThisTurn = 0;
    cs.oppMinionsDiedThisTurn = 0;
  }
}

export interface CountersHost {
  cs: ConstructedSession;
  entries: Map<number, DeckEntry>;
  sideboards: Map<number, Map<number, number>>;
  cardsDb: CardsDb;
  classOfPlayer(pid: number): string | undefined;
  resolveOppPid(candidates?: number[]): number;
}

export class CountersOps {
  constructor(private readonly host: CountersHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get entries() {
    return this.host.entries;
  }
  private get sideboards() {
    return this.host.sideboards;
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

  /** 卡牌查找统一口径（C-13）：精确 id → 剥 CORE_/VAN_ / 复刻前缀，数值计数与协同点亮同用 */
  private lookup(id: string): CardData | undefined {
    return this.cardsDb.getByAlias(id);
  }

  /**
   * 「谁是对手」单一判定（C-11）：不是我的 controller 且（对手 pid 已解析则必须相等）。
   * 场攻 / 星舰零件都用它，不再一处 else 兜底、一处严格相等。
   */
  private isOppController(controller: number, oppPid: number): boolean {
    if (controller === this.cs.myPlayerId) return false;
    return oppPid <= 0 || controller === oppPid;
  }

  /**
   * 记忆化槽：sig 是 dbf / id 集合签名；probe 是签名里第一张卡的对象引用——
   * 卡库重载（换语言 / 刷新）会换出新对象，签名不变也要重算。
   */
  private mySynergyMemo: { sig: string; probe: CardData | null; flags: MySynergyFlags } | null =
    null;
  private oppSynergyMemo: { sig: string; probe: CardData | null; flags: OppSynergyFlags } | null =
    null;

  countersVM(): CountersVM | null {
    const oppPid = this.resolveOppPid();
    const values = this.counterValues(oppPid);
    if (!this.cs.game.inGame && this.allZero(values)) return null;
    const mine = this.mySynergies();
    const opp = this.oppSynergies();
    const { myCeaselessSynergy, ...myFlags } = mine;
    const { oppCeaselessSynergy, ...oppFlags } = opp;
    return {
      ...values,
      ...myFlags,
      ...oppFlags,
      ceaselessSynergy: myCeaselessSynergy || oppCeaselessSynergy,
    };
  }

  /** 数值 / 列表类计数（每帧算，都是 O(状态大小) 的轻量累加） */
  private counterValues(
    oppPid: number,
  ): Omit<CountersVM, keyof MySynergyFlags | keyof OppSynergyFlags> {
    const cs = this.cs;
    const me = cs.myPlayerId;
    const myOf = (m: Map<number, number>): number => m.get(me) ?? 0;
    const oppOf = (m: Map<number, number>): number => m.get(oppPid) ?? 0;
    let myBoardAtk = 0;
    let oppBoardAtk = 0;
    for (const [eid, m] of cs.minionsInPlay) {
      const atk = cs.playAtk.get(eid)?.atk ?? 0;
      if (m.controller === me) myBoardAtk += atk;
      else if (this.isOppController(m.controller, oppPid)) oppBoardAtk += atk;
    }
    const lookup = (id: string) => this.lookup(id);
    const myAbyssalCurse = this.abyssalCurseInHand(true);
    const oppAbyssalCurse = this.abyssalCurseInHand(false);
    return {
      myFatigue: myOf(cs.fatigue),
      oppFatigue: oppOf(cs.fatigue),
      myMinionsDied: cs.myMinionsDied,
      oppMinionsDied: cs.oppMinionsDied,
      myMinionsDiedThisTurn: cs.myMinionsDiedThisTurn,
      oppMinionsDiedThisTurn: cs.oppMinionsDiedThisTurn,
      mySpellSchools: schoolsToList(cs.mySpellSchools),
      oppSpellSchools: schoolsToList(cs.oppSpellSchools),
      myCardsDrawn: cs.myCardsDrawn,
      oppCardsDrawn: cs.oppCardsDrawn,
      myCardsDrawnThisTurn: cs.myCardsDrawnThisTurn,
      oppCardsDrawnThisTurn: cs.oppCardsDrawnThisTurn,
      myBoardAtk,
      oppBoardAtk,
      myCardsPlayedThisTurn: cs.myCardsPlayedThisTurn,
      oppCardsPlayedThisTurn: cs.oppCardsPlayedThisTurn,
      myCorpses: myOf(cs.corpses),
      oppCorpses: oppOf(cs.corpses),
      myCorpsesSpent: myOf(cs.corpsesSpent),
      oppCorpsesSpent: oppOf(cs.corpsesSpent),
      myExcavate: myOf(cs.excavateTier),
      oppExcavate: oppOf(cs.excavateTier),
      myDragonsPlayed: cs.myDragonsPlayed,
      oppDragonsPlayed: cs.oppDragonsPlayed,
      myClassPlayed: cs.myClassPlayed,
      oppClassPlayed: cs.oppClassPlayed,
      myMaxResources: myOf(cs.maxResources),
      oppMaxResources: oppOf(cs.maxResources),
      myOverloadOwed: myOf(cs.overloadOwed),
      oppOverloadOwed: oppOf(cs.overloadOwed),
      myOverloadLocked: myOf(cs.overloadLocked),
      oppOverloadLocked: oppOf(cs.overloadLocked),
      mySpellsThisTurn: cs.mySpellsThisTurn,
      oppSpellsThisTurn: cs.oppSpellsThisTurn,
      mySpellsLastTurn: cs.mySpellsLastTurn,
      oppSpellsLastTurn: cs.oppSpellsLastTurn,
      myElementalsThisTurn: cs.myElementalsThisTurn,
      oppElementalsThisTurn: cs.oppElementalsThisTurn,
      myElementalsLastTurn: cs.myElementalsLastTurn,
      oppElementalsLastTurn: cs.oppElementalsLastTurn,
      myHeroPower: myOf(cs.heroPowerUsed),
      oppHeroPower: oppOf(cs.heroPowerUsed),
      myTribes: uniqueMinionRaces(cs.myPlayed.keys(), lookup),
      oppTribes: uniqueMinionRaces(cs.oppPlayed.keys(), lookup),
      myCthunAtk: myOf(cs.cthunAtkBuff),
      myCthunHp: myOf(cs.cthunHpBuff),
      oppCthunAtk: oppOf(cs.cthunAtkBuff),
      oppCthunHp: oppOf(cs.cthunHpBuff),
      myJade: myOf(cs.jadeGolem),
      oppJade: oppOf(cs.jadeGolem),
      myGalakrond: myOf(cs.invokeCount),
      oppGalakrond: oppOf(cs.invokeCount),
      myCthunPieces: cthunPiecesCount(
        myOf(cs.cthunEye),
        myOf(cs.cthunBody),
        myOf(cs.cthunMaw),
        myOf(cs.cthunHeart),
      ),
      oppCthunPieces: cthunPiecesCount(
        oppOf(cs.cthunEye),
        oppOf(cs.cthunBody),
        oppOf(cs.cthunMaw),
        oppOf(cs.cthunHeart),
      ),
      myPogo: countPlayedAgainst(cs.myPlayed, POGO_COUNTER_CARDS),
      oppPogo: countPlayedAgainst(cs.oppPlayed, POGO_COUNTER_CARDS),
      // 岗哨「打出」口径：卡戈尔卡文是「召唤」，但构筑中没有任何牌能召唤岗哨，
      // 打出 = 召唤，差值恒 0（C-14）；若日后出现召唤岗哨的牌需改为进场计数。
      myWatchPost: countPlayedAgainst(cs.myPlayed, WATCH_POST_CARDS),
      oppWatchPost: countPlayedAgainst(cs.oppPlayed, WATCH_POST_CARDS),
      myLibram: countPlayedAgainst(cs.myPlayed, LIBRAM_CARDS),
      oppLibram: countPlayedAgainst(cs.oppPlayed, LIBRAM_CARDS),
      myRelic: countPlayedAgainst(cs.myPlayed, RELIC_CARDS),
      oppRelic: countPlayedAgainst(cs.oppPlayed, RELIC_CARDS),
      myAbyssalCurse,
      oppAbyssalCurse,
      myImbue: myOf(cs.imbue),
      oppImbue: oppOf(cs.imbue),
      myStarship: myOf(cs.starshipDiscount),
      oppStarship: oppOf(cs.starshipDiscount),
      mySecrets: countPlayedWithMechanic(cs.myPlayed, 'SECRET', lookup),
      oppSecrets: countPlayedWithMechanic(cs.oppPlayed, 'SECRET', lookup),
      myHoly: countPlayedSpellSchool(cs.myPlayed, 'HOLY', lookup),
      oppHoly: countPlayedSpellSchool(cs.oppPlayed, 'HOLY', lookup),
      myStarshipPieces: this.starshipPieces((c) => c === me, lookup),
      oppStarshipPieces: this.starshipPieces((c) => this.isOppController(c, oppPid), lookup),
      // ---- 2026-09 扩充（对标 Firestone；见 specialCounters 表注释）----
      mySpellsPlayed: countPlayedWithType(cs.myPlayed, 'SPELL', lookup),
      oppSpellsPlayed: countPlayedWithType(cs.oppPlayed, 'SPELL', lookup),
      myCombo: countPlayedWithMechanic(cs.myPlayed, 'COMBO', lookup),
      oppCombo: countPlayedWithMechanic(cs.oppPlayed, 'COMBO', lookup),
      myOtherClass: countPlayedOtherClass(cs.myPlayed, this.classOfPlayer(me), lookup),
      oppOtherClass: countPlayedOtherClass(cs.oppPlayed, this.classOfPlayer(oppPid), lookup),
      myShuffled: cs.myShuffled,
      oppShuffled: cs.oppShuffled,
      myHeroAttacks: cs.myHeroAttacks,
      oppHeroAttacks: cs.oppHeroAttacks,
      // 元素连击 / 女王护卫：额外回合也走 rollTurnCounters 归档，不会虚高（C-03 / C-25）
      myElementalStreak: elementalStreakDisplay(cs.myElementalStreak, cs.myElementalsThisTurn),
      oppElementalStreak: elementalStreakDisplay(cs.oppElementalStreak, cs.oppElementalsThisTurn),
      myLocationsUsed: cs.myLocationsUsed,
      oppLocationsUsed: cs.oppLocationsUsed,
      myDamageOnTurn: cs.myDamageOnTurn,
      oppDamageOnTurn: cs.oppDamageOnTurn,
      myDragonsSummoned: cs.myDragonsSummoned,
      oppDragonsSummoned: cs.oppDragonsSummoned,
      myPiratesSummoned: cs.myPiratesSummoned,
      oppPiratesSummoned: cs.oppPiratesSummoned,
      myTreants: cs.myTreants,
      oppTreants: cs.oppTreants,
      myTreantsDead: countDiedAgainst(cs.myGrave.values(), TREANT_TOKEN_IDS),
      oppTreantsDead: countDiedAgainst(cs.oppGrave.values(), TREANT_TOKEN_IDS),
      myEarthenGolems: cs.myEarthenGolems,
      oppEarthenGolems: cs.oppEarthenGolems,
      myVolatileSkeletons: countDiedAgainst(cs.myGrave.values(), VOLATILE_SKELETON_IDS),
      oppVolatileSkeletons: countDiedAgainst(cs.oppGrave.values(), VOLATILE_SKELETON_IDS),
      myElwynnBoars: countDiedAgainst(cs.myGrave.values(), ELWYNN_BOAR_IDS),
      oppElwynnBoars: countDiedAgainst(cs.oppGrave.values(), ELWYNN_BOAR_IDS),
      myChaoticTendrils: countPlayedAgainst(cs.myPlayed, CHAOTIC_TENDRIL_IDS),
      oppChaoticTendrils: countPlayedAgainst(cs.oppPlayed, CHAOTIC_TENDRIL_IDS),
      myNotInDeck: cs.myNotInDeckPlayed,
      oppNotInDeck: cs.oppNotInDeckPlayed,
      myOverloadGame: myOf(cs.overloadThisGame),
      oppOverloadGame: oppOf(cs.overloadThisGame),
      mySpellMana: cs.mySpellMana,
      oppSpellMana: cs.oppSpellMana,
      myLibramReduction: libramReductionTotal(cs.myPlayed, cs.myGrave.values()),
      oppLibramReduction: libramReductionTotal(cs.oppPlayed, cs.oppGrave.values()),
      myDiscovers: cs.myDiscovers,
      myDragonsInHand: countHandWithRace(cs.myHand.values(), 'DRAGON', lookup),
      ceaseless: ceaselessEvents({
        myPlayed: sumCounts(cs.myPlayed),
        oppPlayed: sumCounts(cs.oppPlayed),
        myDrawn: cs.myCardsDrawn,
        oppDrawn: cs.oppCardsDrawn,
        myDied: cs.myMinionsDied,
        oppDied: cs.oppMinionsDied,
      }),
    };
  }

  /** 局外且全部计数为空（0 / 空列表 / 未知）→ 不下发计数器面板 */
  private allZero(values: Record<string, unknown>): boolean {
    for (const v of Object.values(values)) {
      if (v == null) continue;
      if (Array.isArray(v) ? v.length > 0 : v !== 0) return false;
    }
    return true;
  }

  private starshipPieces(
    isSide: (controller: number) => boolean,
    lookup: (id: string) => { mechanics?: readonly string[] } | undefined,
  ): number {
    let n = 0;
    for (const m of this.cs.minionsInPlay.values()) {
      if (!isSide(m.controller)) continue;
      if (cardHasMechanic(lookup(m.cardId), 'STARSHIP')) n++;
    }
    return n;
  }

  /**
   * 该侧手牌深渊诅咒回合开始伤害合计。
   * 缺 TAG_SCRIPT_DATA_NUM_1 时整侧降级为 undefined（不默认 1，避免合计失真）。
   */
  private abyssalCurseInHand(mine: boolean): number | undefined {
    let total = 0;
    let any = false;
    let missing = false;
    const add = (eid: number, cardId: string | undefined): void => {
      if (!cardId || !idsTouchCounter([cardId], ABYSSAL_CURSE_TOKENS)) return;
      any = true;
      const n = this.cs.scriptDataNum1.get(eid);
      if (n == null) missing = true;
      else total += n;
    };
    if (mine) {
      for (const [eid, cardId] of this.cs.myHand) add(eid, cardId);
    } else {
      for (const [eid, h] of this.cs.oppHand) add(eid, h.cardId);
    }
    if (!any) return 0;
    if (missing) return undefined;
    return total;
  }

  /** 我方卡组版本签名：entries + 备牌的 dbf 集合 */
  private myDeckSig(): string {
    const parts: number[] = [];
    for (const dbf of this.entries.keys()) parts.push(dbf);
    for (const cardMap of this.sideboards.values()) {
      for (const dbf of cardMap.keys()) parts.push(dbf);
    }
    return parts.join(',');
  }

  /** 对手牌表版本签名：已打出 id 集合 + 导入牌表 dbf 集合 */
  private oppDeckSig(): string {
    const cs = this.cs;
    const played = [...cs.oppPlayed.keys()].join(',');
    const deck = cs.oppDeckImported ? [...cs.oppEntries.keys()].join(',') : '';
    return `${played}|${deck}`;
  }

  /** 卡组卡对象列表：每张 dbf 查一次（记忆化命中时也只做这一遍 O(n) 查表，不再做 86 次扫描） */
  private myDeckCards(): CardData[] {
    const out: CardData[] = [];
    const push = (dbf: number): void => {
      const c = this.cardsDb.getByDbf(dbf);
      if (c) out.push(c);
    };
    for (const e of this.entries.values()) push(e.dbfId);
    for (const cardMap of this.sideboards.values()) {
      for (const dbf of cardMap.keys()) push(dbf);
    }
    return out;
  }

  /** 对手已知卡：已打出（卡库缺卡时仍保留 id 供白名单比对）+ 导入牌表 */
  private oppKnownCards(): { card: SynergyCard; resolved: boolean }[] {
    const out: { card: SynergyCard; resolved: boolean }[] = [];
    for (const id of this.cs.oppPlayed.keys()) {
      const c = this.lookup(id);
      out.push(c ? { card: c, resolved: true } : { card: { id }, resolved: false });
    }
    if (this.cs.oppDeckImported) {
      for (const e of this.cs.oppEntries.values()) {
        const c = this.cardsDb.getByDbf(e.dbfId);
        if (c) out.push({ card: c, resolved: true });
      }
    }
    return out;
  }

  private mySynergies(): MySynergyFlags {
    const sig = this.myDeckSig();
    const cards = this.myDeckCards();
    const probe = cards[0] ?? null;
    const memo = this.mySynergyMemo;
    if (memo && memo.sig === sig && memo.probe === probe) return memo.flags;
    const ids = cards.map((c) => c.id);
    const touches = (table: ReadonlySet<string>): boolean => idsTouchCounter(ids, table);
    const mech = (m: string): boolean => cards.some((c) => cardHasMechanic(c, m));
    const race = (r: string): boolean => cards.some((c) => hasRace(c, r));
    const school = (sc: string): boolean => cards.some((c) => isSpellOfSchool(c, sc));
    const flags: MySynergyFlags = {
      myOverloadSynergy: mech('OVERLOAD'),
      myElementalsSynergy: race('ELEMENTAL'),
      myDragonsSynergy: touches(DRAGON_COUNTER_CARDS),
      myExcavateSynergy: touches(EXCAVATE_COUNTER_CARDS),
      myCorpsesSynergy: touches(CORPSE_COUNTER_CARDS),
      mySchoolsSynergy: touches(SCHOOL_COUNTER_CARDS),
      myCthunSynergy: touches(CTHUN_COUNTER_CARDS),
      myJadeSynergy: touches(JADE_COUNTER_CARDS) || mech('JADE_GOLEM'),
      myGalakrondSynergy: touches(GALAKROND_COUNTER_CARDS) || mech('INVOKE'),
      myCthunShatteredSynergy: touches(CTHUN_SHATTERED_COUNTER_CARDS),
      myPogoSynergy: touches(POGO_COUNTER_CARDS),
      myWatchPostSynergy: touches(WATCH_POST_COUNTER_CARDS),
      myLibramSynergy: touches(LIBRAM_COUNTER_CARDS) || mech('LIBRAM'),
      myRelicSynergy: touches(RELIC_COUNTER_CARDS),
      myAbyssalSynergy: touches(ABYSSAL_COUNTER_CARDS),
      myImbueSynergy: mech('IMBUE'),
      myStarshipSynergy: mech('STARSHIP'),
      mySecretsSynergy: mech('SECRET'),
      myHolySynergy: school('HOLY'),
      mySpellsPlayedSynergy: touches(SPELLS_PLAYED_COUNTER_CARDS),
      myComboSynergy: touches(COMBO_COUNTER_CARDS),
      myOtherClassSynergy: touches(OTHER_CLASS_COUNTER_CARDS),
      myShuffledSynergy: touches(SHUFFLED_COUNTER_CARDS),
      myHeroAttacksSynergy: touches(HERO_ATTACK_COUNTER_CARDS),
      myElementalStreakSynergy: touches(ELEMENTAL_STREAK_COUNTER_CARDS),
      myLocationsUsedSynergy: touches(LOCATIONS_USED_COUNTER_CARDS),
      myDamageOnTurnSynergy: touches(DAMAGE_ON_TURN_COUNTER_CARDS),
      myDragonsSummonedSynergy: touches(DRAGONS_SUMMONED_COUNTER_CARDS),
      myPiratesSummonedSynergy: touches(PIRATES_SUMMONED_COUNTER_CARDS),
      myTreantsSynergy: touches(TREANT_COUNTER_CARDS),
      myTreantsDeadSynergy: touches(TREANT_DEAD_COUNTER_CARDS),
      myEarthenGolemsSynergy: touches(EARTHEN_GOLEM_COUNTER_CARDS),
      myVolatileSkeletonsSynergy: touches(VOLATILE_SKELETON_COUNTER_CARDS),
      myElwynnBoarsSynergy: touches(ELWYNN_BOAR_IDS),
      myChaoticTendrilsSynergy: touches(CHAOTIC_TENDRIL_COUNTER_CARDS),
      myNotInDeckSynergy: touches(NOT_IN_DECK_COUNTER_CARDS),
      myOverloadGameSynergy: touches(OVERLOAD_GAME_COUNTER_CARDS),
      mySpellManaSynergy: touches(SPELL_MANA_COUNTER_CARDS),
      myLibramReductionSynergy: touches(LIBRAM_REDUCTION_COUNTER_CARDS),
      myDiscoversSynergy: touches(DISCOVER_COUNTER_CARDS),
      myDragonsInHandSynergy: touches(DRAGONS_IN_HAND_COUNTER_CARDS),
      myCeaselessSynergy: touches(CEASELESS_COUNTER_CARDS),
    };
    this.mySynergyMemo = { sig, probe, flags };
    return flags;
  }

  private oppSynergies(): OppSynergyFlags {
    const sig = this.oppDeckSig();
    const known = this.oppKnownCards();
    const probe = (known.find((c) => c.resolved)?.card as CardData | undefined) ?? null;
    const memo = this.oppSynergyMemo;
    if (memo && memo.sig === sig && memo.probe === probe) return memo.flags;
    const cards = known.map((c) => c.card);
    const ids = cards.map((c) => c.id);
    const touches = (table: ReadonlySet<string>): boolean => idsTouchCounter(ids, table);
    const mech = (m: string): boolean => cards.some((c) => cardHasMechanic(c, m));
    const race = (r: string): boolean => cards.some((c) => hasRace(c, r));
    const school = (sc: string): boolean => cards.some((c) => isSpellOfSchool(c, sc));
    const flags: OppSynergyFlags = {
      oppOverloadSynergy: mech('OVERLOAD'),
      oppElementalsSynergy: race('ELEMENTAL'),
      oppDragonsSynergy: touches(DRAGON_COUNTER_CARDS),
      oppExcavateSynergy: touches(EXCAVATE_COUNTER_CARDS),
      oppCorpsesSynergy: touches(CORPSE_COUNTER_CARDS),
      oppSchoolsSynergy: touches(SCHOOL_COUNTER_CARDS),
      oppCthunSynergy: touches(CTHUN_COUNTER_CARDS),
      oppJadeSynergy: touches(JADE_COUNTER_CARDS) || mech('JADE_GOLEM'),
      oppGalakrondSynergy: touches(GALAKROND_COUNTER_CARDS) || mech('INVOKE'),
      oppCthunShatteredSynergy: touches(CTHUN_SHATTERED_COUNTER_CARDS),
      oppPogoSynergy: touches(POGO_COUNTER_CARDS),
      oppWatchPostSynergy: touches(WATCH_POST_COUNTER_CARDS),
      oppLibramSynergy: touches(LIBRAM_COUNTER_CARDS) || mech('LIBRAM'),
      oppRelicSynergy: touches(RELIC_COUNTER_CARDS),
      oppAbyssalSynergy: touches(ABYSSAL_COUNTER_CARDS),
      oppImbueSynergy: mech('IMBUE'),
      oppStarshipSynergy: mech('STARSHIP'),
      oppSecretsSynergy: mech('SECRET'),
      oppHolySynergy: school('HOLY'),
      oppSpellsPlayedSynergy: touches(SPELLS_PLAYED_COUNTER_CARDS),
      oppComboSynergy: touches(COMBO_COUNTER_CARDS),
      oppOtherClassSynergy: touches(OTHER_CLASS_COUNTER_CARDS),
      oppShuffledSynergy: touches(SHUFFLED_COUNTER_CARDS),
      oppHeroAttacksSynergy: touches(HERO_ATTACK_COUNTER_CARDS),
      oppElementalStreakSynergy: touches(ELEMENTAL_STREAK_COUNTER_CARDS),
      oppLocationsUsedSynergy: touches(LOCATIONS_USED_COUNTER_CARDS),
      oppDamageOnTurnSynergy: touches(DAMAGE_ON_TURN_COUNTER_CARDS),
      oppDragonsSummonedSynergy: touches(DRAGONS_SUMMONED_COUNTER_CARDS),
      oppPiratesSummonedSynergy: touches(PIRATES_SUMMONED_COUNTER_CARDS),
      oppTreantsSynergy: touches(TREANT_COUNTER_CARDS),
      oppTreantsDeadSynergy: touches(TREANT_DEAD_COUNTER_CARDS),
      oppEarthenGolemsSynergy: touches(EARTHEN_GOLEM_COUNTER_CARDS),
      oppVolatileSkeletonsSynergy: touches(VOLATILE_SKELETON_COUNTER_CARDS),
      oppElwynnBoarsSynergy: touches(ELWYNN_BOAR_IDS),
      oppChaoticTendrilsSynergy: touches(CHAOTIC_TENDRIL_COUNTER_CARDS),
      oppNotInDeckSynergy: touches(NOT_IN_DECK_COUNTER_CARDS),
      oppOverloadGameSynergy: touches(OVERLOAD_GAME_COUNTER_CARDS),
      oppSpellManaSynergy: touches(SPELL_MANA_COUNTER_CARDS),
      oppLibramReductionSynergy: touches(LIBRAM_REDUCTION_COUNTER_CARDS),
      oppCeaselessSynergy: touches(CEASELESS_COUNTER_CARDS),
    };
    this.oppSynergyMemo = { sig, probe, flags };
    return flags;
  }
}

function hasRace(card: { races?: string[] }, race: string): boolean {
  const want = race.toUpperCase();
  return !!card.races?.some((r) => r.toUpperCase() === want);
}

function isSpellOfSchool(card: { type?: string; spellSchool?: string }, school: string): boolean {
  return (
    (card.type ?? '').toUpperCase() === 'SPELL' &&
    (card.spellSchool ?? '').toUpperCase() === school.toUpperCase()
  );
}
