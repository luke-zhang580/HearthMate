/**
 * 计数器视图（CountersVM）：构筑会话计数 + 我方卡组/对手牌表的协同判定。
 * 读 Tracker 的 cs / entries / sideboards，不持有自己的对局状态。
 */
import type { CardsDb } from './cards';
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
  countInPlayWithMechanic,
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

  countersVM(): CountersVM | null {
    const myFatigue = this.cs.fatigue.get(this.cs.myPlayerId) ?? 0;
    const oppFatigue = this.cs.fatigue.get(this.resolveOppPid()) ?? 0;
    const mySpellSchools = schoolsToList(this.cs.mySpellSchools);
    const oppSpellSchools = schoolsToList(this.cs.oppSpellSchools);
    let myBoardAtk = 0;
    let oppBoardAtk = 0;
    for (const [eid, m] of this.cs.minionsInPlay) {
      const atk = this.cs.playAtk.get(eid)?.atk ?? 0;
      if (m.controller === this.cs.myPlayerId) myBoardAtk += atk;
      else oppBoardAtk += atk;
    }
    const oppPid = this.resolveOppPid();
    const myCorpses = this.cs.corpses.get(this.cs.myPlayerId) ?? 0;
    const oppCorpses = this.cs.corpses.get(oppPid) ?? 0;
    const myCorpsesSpent = this.cs.corpsesSpent.get(this.cs.myPlayerId) ?? 0;
    const oppCorpsesSpent = this.cs.corpsesSpent.get(oppPid) ?? 0;
    const myExcavate = this.cs.excavateTier.get(this.cs.myPlayerId) ?? 0;
    const oppExcavate = this.cs.excavateTier.get(oppPid) ?? 0;
    const myMaxResources = this.cs.maxResources.get(this.cs.myPlayerId) ?? 0;
    const oppMaxResources = this.cs.maxResources.get(oppPid) ?? 0;
    const myOverloadOwed = this.cs.overloadOwed.get(this.cs.myPlayerId) ?? 0;
    const oppOverloadOwed = this.cs.overloadOwed.get(oppPid) ?? 0;
    const myOverloadLocked = this.cs.overloadLocked.get(this.cs.myPlayerId) ?? 0;
    const oppOverloadLocked = this.cs.overloadLocked.get(oppPid) ?? 0;
    const myHeroPower = this.cs.heroPowerUsed.get(this.cs.myPlayerId) ?? 0;
    const oppHeroPower = this.cs.heroPowerUsed.get(oppPid) ?? 0;
    const myTribes = uniqueMinionRaces(this.cs.myPlayed.keys(), (id) =>
      this.cardsDb.getByAlias(id),
    );
    const oppTribes = uniqueMinionRaces(this.cs.oppPlayed.keys(), (id) =>
      this.cardsDb.getByAlias(id),
    );
    const myCthunAtk = this.cs.cthunAtkBuff.get(this.cs.myPlayerId) ?? 0;
    const myCthunHp = this.cs.cthunHpBuff.get(this.cs.myPlayerId) ?? 0;
    const oppCthunAtk = this.cs.cthunAtkBuff.get(oppPid) ?? 0;
    const oppCthunHp = this.cs.cthunHpBuff.get(oppPid) ?? 0;
    const myJade = this.cs.jadeGolem.get(this.cs.myPlayerId) ?? 0;
    const oppJade = this.cs.jadeGolem.get(oppPid) ?? 0;
    const myGalakrond = this.cs.invokeCount.get(this.cs.myPlayerId) ?? 0;
    const oppGalakrond = this.cs.invokeCount.get(oppPid) ?? 0;
    const myCthunPieces = cthunPiecesCount(
      this.cs.cthunEye.get(this.cs.myPlayerId) ?? 0,
      this.cs.cthunBody.get(this.cs.myPlayerId) ?? 0,
      this.cs.cthunMaw.get(this.cs.myPlayerId) ?? 0,
      this.cs.cthunHeart.get(this.cs.myPlayerId) ?? 0,
    );
    const oppCthunPieces = cthunPiecesCount(
      this.cs.cthunEye.get(oppPid) ?? 0,
      this.cs.cthunBody.get(oppPid) ?? 0,
      this.cs.cthunMaw.get(oppPid) ?? 0,
      this.cs.cthunHeart.get(oppPid) ?? 0,
    );
    const myPogo = countPlayedAgainst(this.cs.myPlayed, POGO_COUNTER_CARDS);
    const oppPogo = countPlayedAgainst(this.cs.oppPlayed, POGO_COUNTER_CARDS);
    const myWatchPost = countPlayedAgainst(this.cs.myPlayed, WATCH_POST_CARDS);
    const oppWatchPost = countPlayedAgainst(this.cs.oppPlayed, WATCH_POST_CARDS);
    const myLibram = countPlayedAgainst(this.cs.myPlayed, LIBRAM_CARDS);
    const oppLibram = countPlayedAgainst(this.cs.oppPlayed, LIBRAM_CARDS);
    const myRelic = countPlayedAgainst(this.cs.myPlayed, RELIC_CARDS);
    const oppRelic = countPlayedAgainst(this.cs.oppPlayed, RELIC_CARDS);
    const myAbyssalCurse = this.abyssalCurseInHand(true);
    const oppAbyssalCurse = this.abyssalCurseInHand(false);
    const myImbue = this.cs.imbue.get(this.cs.myPlayerId) ?? 0;
    const oppImbue = this.cs.imbue.get(oppPid) ?? 0;
    const myStarship = this.cs.starshipDiscount.get(this.cs.myPlayerId) ?? 0;
    const oppStarship = this.cs.starshipDiscount.get(oppPid) ?? 0;
    const lookup = (id: string) => this.cardsDb.getByAlias(id);
    const mySecrets = countPlayedWithMechanic(this.cs.myPlayed, 'SECRET', lookup);
    const oppSecrets = countPlayedWithMechanic(this.cs.oppPlayed, 'SECRET', lookup);
    const myHoly = countPlayedSpellSchool(this.cs.myPlayed, 'HOLY', lookup);
    const oppHoly = countPlayedSpellSchool(this.cs.oppPlayed, 'HOLY', lookup);
    const myStarshipPieces = countInPlayWithMechanic(
      this.cs.minionsInPlay.values(),
      this.cs.myPlayerId,
      'STARSHIP',
      lookup,
    );
    const oppStarshipPieces = countInPlayWithMechanic(
      this.cs.minionsInPlay.values(),
      oppPid,
      'STARSHIP',
      lookup,
    );

    // ---- 2026-09 扩充（对标 Firestone；见 specialCounters 表注释）----
    const myKlass = this.classOfPlayer(this.cs.myPlayerId);
    const oppKlass = this.classOfPlayer(oppPid);
    const mySpellsPlayed = countPlayedWithType(this.cs.myPlayed, 'SPELL', lookup);
    const oppSpellsPlayed = countPlayedWithType(this.cs.oppPlayed, 'SPELL', lookup);
    const myCombo = countPlayedWithMechanic(this.cs.myPlayed, 'COMBO', lookup);
    const oppCombo = countPlayedWithMechanic(this.cs.oppPlayed, 'COMBO', lookup);
    const myOtherClass = countPlayedOtherClass(this.cs.myPlayed, myKlass, lookup);
    const oppOtherClass = countPlayedOtherClass(this.cs.oppPlayed, oppKlass, lookup);
    const myElementalStreak = elementalStreakDisplay(
      this.cs.myElementalStreak,
      this.cs.myElementalsThisTurn,
    );
    const oppElementalStreak = elementalStreakDisplay(
      this.cs.oppElementalStreak,
      this.cs.oppElementalsThisTurn,
    );
    const myTreantsDead = countDiedAgainst(this.cs.myGrave.values(), TREANT_TOKEN_IDS);
    const oppTreantsDead = countDiedAgainst(this.cs.oppGrave.values(), TREANT_TOKEN_IDS);
    const myVolatileSkeletons = countDiedAgainst(this.cs.myGrave.values(), VOLATILE_SKELETON_IDS);
    const oppVolatileSkeletons = countDiedAgainst(this.cs.oppGrave.values(), VOLATILE_SKELETON_IDS);
    const myElwynnBoars = countDiedAgainst(this.cs.myGrave.values(), ELWYNN_BOAR_IDS);
    const oppElwynnBoars = countDiedAgainst(this.cs.oppGrave.values(), ELWYNN_BOAR_IDS);
    const myChaoticTendrils = countPlayedAgainst(this.cs.myPlayed, CHAOTIC_TENDRIL_IDS);
    const oppChaoticTendrils = countPlayedAgainst(this.cs.oppPlayed, CHAOTIC_TENDRIL_IDS);
    const ceaseless = ceaselessEvents({
      myPlayed: sumCounts(this.cs.myPlayed),
      oppPlayed: sumCounts(this.cs.oppPlayed),
      myDrawn: this.cs.myCardsDrawn,
      oppDrawn: this.cs.oppCardsDrawn,
      myDied: this.cs.myMinionsDied,
      oppDied: this.cs.oppMinionsDied,
    });
    const myDragonsInHand = countHandWithRace(this.cs.myHand.values(), 'DRAGON', lookup);
    const myOverloadGame = this.cs.overloadThisGame.get(this.cs.myPlayerId) ?? 0;
    const oppOverloadGame = this.cs.overloadThisGame.get(oppPid) ?? 0;
    const myLibramReduction = libramReductionTotal(this.cs.myPlayed, this.cs.myGrave.values());
    const oppLibramReduction = libramReductionTotal(this.cs.oppPlayed, this.cs.oppGrave.values());
    const empty =
      myFatigue === 0 &&
      oppFatigue === 0 &&
      this.cs.myMinionsDied === 0 &&
      this.cs.oppMinionsDied === 0 &&
      this.cs.myMinionsDiedThisTurn === 0 &&
      this.cs.oppMinionsDiedThisTurn === 0 &&
      this.cs.myCardsDrawnThisTurn === 0 &&
      this.cs.oppCardsDrawnThisTurn === 0 &&
      mySpellSchools.length === 0 &&
      oppSpellSchools.length === 0 &&
      this.cs.myCardsDrawn === 0 &&
      this.cs.oppCardsDrawn === 0 &&
      myBoardAtk === 0 &&
      oppBoardAtk === 0 &&
      this.cs.myCardsPlayedThisTurn === 0 &&
      this.cs.oppCardsPlayedThisTurn === 0 &&
      myCorpses === 0 &&
      oppCorpses === 0 &&
      myCorpsesSpent === 0 &&
      oppCorpsesSpent === 0 &&
      myExcavate === 0 &&
      oppExcavate === 0 &&
      this.cs.myDragonsPlayed === 0 &&
      this.cs.oppDragonsPlayed === 0 &&
      this.cs.myClassPlayed === 0 &&
      this.cs.oppClassPlayed === 0 &&
      myMaxResources === 0 &&
      oppMaxResources === 0 &&
      myOverloadOwed === 0 &&
      oppOverloadOwed === 0 &&
      myOverloadLocked === 0 &&
      oppOverloadLocked === 0 &&
      this.cs.mySpellsThisTurn === 0 &&
      this.cs.oppSpellsThisTurn === 0 &&
      this.cs.mySpellsLastTurn === 0 &&
      this.cs.oppSpellsLastTurn === 0 &&
      this.cs.myElementalsThisTurn === 0 &&
      this.cs.oppElementalsThisTurn === 0 &&
      this.cs.myElementalsLastTurn === 0 &&
      this.cs.oppElementalsLastTurn === 0 &&
      myHeroPower === 0 &&
      oppHeroPower === 0 &&
      myTribes.length === 0 &&
      oppTribes.length === 0 &&
      myCthunAtk === 0 &&
      myCthunHp === 0 &&
      oppCthunAtk === 0 &&
      oppCthunHp === 0 &&
      myJade === 0 &&
      oppJade === 0 &&
      myGalakrond === 0 &&
      oppGalakrond === 0 &&
      myCthunPieces === 0 &&
      oppCthunPieces === 0 &&
      myPogo === 0 &&
      oppPogo === 0 &&
      myWatchPost === 0 &&
      oppWatchPost === 0 &&
      myLibram === 0 &&
      oppLibram === 0 &&
      myRelic === 0 &&
      oppRelic === 0 &&
      (myAbyssalCurse ?? 0) === 0 &&
      (oppAbyssalCurse ?? 0) === 0 &&
      myImbue === 0 &&
      oppImbue === 0 &&
      myStarship === 0 &&
      oppStarship === 0 &&
      mySecrets === 0 &&
      oppSecrets === 0 &&
      myHoly === 0 &&
      oppHoly === 0 &&
      myStarshipPieces === 0 &&
      oppStarshipPieces === 0 &&
      mySpellsPlayed === 0 &&
      oppSpellsPlayed === 0 &&
      myCombo === 0 &&
      oppCombo === 0 &&
      myOtherClass === 0 &&
      oppOtherClass === 0 &&
      this.cs.myShuffled === 0 &&
      this.cs.oppShuffled === 0 &&
      this.cs.myDiscovers === 0 &&
      this.cs.myHeroAttacks === 0 &&
      this.cs.oppHeroAttacks === 0 &&
      myElementalStreak === 0 &&
      oppElementalStreak === 0 &&
      this.cs.myLocationsUsed === 0 &&
      this.cs.oppLocationsUsed === 0 &&
      this.cs.myDamageOnTurn === 0 &&
      this.cs.oppDamageOnTurn === 0 &&
      this.cs.myDragonsSummoned === 0 &&
      this.cs.oppDragonsSummoned === 0 &&
      this.cs.myPiratesSummoned === 0 &&
      this.cs.oppPiratesSummoned === 0 &&
      this.cs.myTreants === 0 &&
      this.cs.oppTreants === 0 &&
      myTreantsDead === 0 &&
      oppTreantsDead === 0 &&
      this.cs.myEarthenGolems === 0 &&
      this.cs.oppEarthenGolems === 0 &&
      myVolatileSkeletons === 0 &&
      oppVolatileSkeletons === 0 &&
      myElwynnBoars === 0 &&
      oppElwynnBoars === 0 &&
      myChaoticTendrils === 0 &&
      oppChaoticTendrils === 0 &&
      ceaseless === 0 &&
      myDragonsInHand === 0 &&
      this.cs.myNotInDeckPlayed === 0 &&
      this.cs.oppNotInDeckPlayed === 0 &&
      myOverloadGame === 0 &&
      oppOverloadGame === 0 &&
      this.cs.mySpellMana === 0 &&
      this.cs.oppSpellMana === 0 &&
      myLibramReduction === 0 &&
      oppLibramReduction === 0;
    if (!this.cs.game.inGame && empty) return null;
    return {
      myFatigue,
      oppFatigue,
      myMinionsDied: this.cs.myMinionsDied,
      oppMinionsDied: this.cs.oppMinionsDied,
      myMinionsDiedThisTurn: this.cs.myMinionsDiedThisTurn,
      oppMinionsDiedThisTurn: this.cs.oppMinionsDiedThisTurn,
      mySpellSchools,
      oppSpellSchools,
      myCardsDrawn: this.cs.myCardsDrawn,
      oppCardsDrawn: this.cs.oppCardsDrawn,
      myCardsDrawnThisTurn: this.cs.myCardsDrawnThisTurn,
      oppCardsDrawnThisTurn: this.cs.oppCardsDrawnThisTurn,
      myBoardAtk,
      oppBoardAtk,
      myCardsPlayedThisTurn: this.cs.myCardsPlayedThisTurn,
      oppCardsPlayedThisTurn: this.cs.oppCardsPlayedThisTurn,
      myCorpses,
      oppCorpses,
      myCorpsesSpent,
      oppCorpsesSpent,
      myExcavate,
      oppExcavate,
      myDragonsPlayed: this.cs.myDragonsPlayed,
      oppDragonsPlayed: this.cs.oppDragonsPlayed,
      myClassPlayed: this.cs.myClassPlayed,
      oppClassPlayed: this.cs.oppClassPlayed,
      myMaxResources,
      oppMaxResources,
      myOverloadOwed,
      oppOverloadOwed,
      myOverloadLocked,
      oppOverloadLocked,
      mySpellsThisTurn: this.cs.mySpellsThisTurn,
      oppSpellsThisTurn: this.cs.oppSpellsThisTurn,
      mySpellsLastTurn: this.cs.mySpellsLastTurn,
      oppSpellsLastTurn: this.cs.oppSpellsLastTurn,
      myElementalsThisTurn: this.cs.myElementalsThisTurn,
      oppElementalsThisTurn: this.cs.oppElementalsThisTurn,
      myElementalsLastTurn: this.cs.myElementalsLastTurn,
      oppElementalsLastTurn: this.cs.oppElementalsLastTurn,
      myHeroPower,
      oppHeroPower,
      myTribes,
      oppTribes,
      myOverloadSynergy: this.deckTouchesMechanic('OVERLOAD'),
      oppOverloadSynergy: this.oppTouchesMechanic('OVERLOAD'),
      myElementalsSynergy: this.deckTouchesRace('ELEMENTAL'),
      oppElementalsSynergy: this.oppTouchesRace('ELEMENTAL'),
      myDragonsSynergy: this.deckTouchesCounter(DRAGON_COUNTER_CARDS),
      oppDragonsSynergy: this.oppTouchesCounter(DRAGON_COUNTER_CARDS),
      myExcavateSynergy: this.deckTouchesCounter(EXCAVATE_COUNTER_CARDS),
      oppExcavateSynergy: this.oppTouchesCounter(EXCAVATE_COUNTER_CARDS),
      myCorpsesSynergy: this.deckTouchesCounter(CORPSE_COUNTER_CARDS),
      oppCorpsesSynergy: this.oppTouchesCounter(CORPSE_COUNTER_CARDS),
      mySchoolsSynergy: this.deckTouchesCounter(SCHOOL_COUNTER_CARDS),
      oppSchoolsSynergy: this.oppTouchesCounter(SCHOOL_COUNTER_CARDS),
      myCthunAtk,
      myCthunHp,
      oppCthunAtk,
      oppCthunHp,
      myJade,
      oppJade,
      myGalakrond,
      oppGalakrond,
      myCthunPieces,
      oppCthunPieces,
      myPogo,
      oppPogo,
      myWatchPost,
      oppWatchPost,
      myLibram,
      oppLibram,
      myRelic,
      oppRelic,
      myAbyssalCurse,
      oppAbyssalCurse,
      myCthunSynergy: this.deckTouchesCounter(CTHUN_COUNTER_CARDS),
      oppCthunSynergy: this.oppTouchesCounter(CTHUN_COUNTER_CARDS),
      myJadeSynergy:
        this.deckTouchesCounter(JADE_COUNTER_CARDS) || this.deckTouchesMechanic('JADE_GOLEM'),
      oppJadeSynergy:
        this.oppTouchesCounter(JADE_COUNTER_CARDS) || this.oppTouchesMechanic('JADE_GOLEM'),
      myGalakrondSynergy:
        this.deckTouchesCounter(GALAKROND_COUNTER_CARDS) || this.deckTouchesMechanic('INVOKE'),
      oppGalakrondSynergy:
        this.oppTouchesCounter(GALAKROND_COUNTER_CARDS) || this.oppTouchesMechanic('INVOKE'),
      myCthunShatteredSynergy: this.deckTouchesCounter(CTHUN_SHATTERED_COUNTER_CARDS),
      oppCthunShatteredSynergy: this.oppTouchesCounter(CTHUN_SHATTERED_COUNTER_CARDS),
      myPogoSynergy: this.deckTouchesCounter(POGO_COUNTER_CARDS),
      oppPogoSynergy: this.oppTouchesCounter(POGO_COUNTER_CARDS),
      myWatchPostSynergy: this.deckTouchesCounter(WATCH_POST_COUNTER_CARDS),
      oppWatchPostSynergy: this.oppTouchesCounter(WATCH_POST_COUNTER_CARDS),
      myLibramSynergy:
        this.deckTouchesCounter(LIBRAM_COUNTER_CARDS) || this.deckTouchesMechanic('LIBRAM'),
      oppLibramSynergy:
        this.oppTouchesCounter(LIBRAM_COUNTER_CARDS) || this.oppTouchesMechanic('LIBRAM'),
      myRelicSynergy: this.deckTouchesCounter(RELIC_COUNTER_CARDS),
      oppRelicSynergy: this.oppTouchesCounter(RELIC_COUNTER_CARDS),
      myAbyssalSynergy: this.deckTouchesCounter(ABYSSAL_COUNTER_CARDS),
      oppAbyssalSynergy: this.oppTouchesCounter(ABYSSAL_COUNTER_CARDS),
      myImbue,
      oppImbue,
      myStarship,
      oppStarship,
      mySecrets,
      oppSecrets,
      myHoly,
      oppHoly,
      myStarshipPieces,
      oppStarshipPieces,
      myImbueSynergy: this.deckTouchesMechanic('IMBUE'),
      oppImbueSynergy: this.oppTouchesMechanic('IMBUE'),
      myStarshipSynergy: this.deckTouchesMechanic('STARSHIP'),
      oppStarshipSynergy: this.oppTouchesMechanic('STARSHIP'),
      mySecretsSynergy: this.deckTouchesMechanic('SECRET'),
      oppSecretsSynergy: this.oppTouchesMechanic('SECRET'),
      myHolySynergy: this.deckTouchesSpellSchool('HOLY'),
      oppHolySynergy: this.oppTouchesSpellSchool('HOLY'),
      mySpellsPlayed: mySpellsPlayed,
      oppSpellsPlayed: oppSpellsPlayed,
      mySpellsPlayedSynergy: this.deckTouchesCounter(SPELLS_PLAYED_COUNTER_CARDS),
      oppSpellsPlayedSynergy: this.oppTouchesCounter(SPELLS_PLAYED_COUNTER_CARDS),
      myCombo: myCombo,
      oppCombo: oppCombo,
      myComboSynergy: this.deckTouchesCounter(COMBO_COUNTER_CARDS),
      oppComboSynergy: this.oppTouchesCounter(COMBO_COUNTER_CARDS),
      myOtherClass: myOtherClass,
      oppOtherClass: oppOtherClass,
      myOtherClassSynergy: this.deckTouchesCounter(OTHER_CLASS_COUNTER_CARDS),
      oppOtherClassSynergy: this.oppTouchesCounter(OTHER_CLASS_COUNTER_CARDS),
      myShuffled: this.cs.myShuffled,
      oppShuffled: this.cs.oppShuffled,
      myShuffledSynergy: this.deckTouchesCounter(SHUFFLED_COUNTER_CARDS),
      oppShuffledSynergy: this.oppTouchesCounter(SHUFFLED_COUNTER_CARDS),
      myHeroAttacks: this.cs.myHeroAttacks,
      oppHeroAttacks: this.cs.oppHeroAttacks,
      myHeroAttacksSynergy: this.deckTouchesCounter(HERO_ATTACK_COUNTER_CARDS),
      oppHeroAttacksSynergy: this.oppTouchesCounter(HERO_ATTACK_COUNTER_CARDS),
      myElementalStreak: myElementalStreak,
      oppElementalStreak: oppElementalStreak,
      myElementalStreakSynergy: this.deckTouchesCounter(ELEMENTAL_STREAK_COUNTER_CARDS),
      oppElementalStreakSynergy: this.oppTouchesCounter(ELEMENTAL_STREAK_COUNTER_CARDS),
      myLocationsUsed: this.cs.myLocationsUsed,
      oppLocationsUsed: this.cs.oppLocationsUsed,
      myLocationsUsedSynergy: this.deckTouchesCounter(LOCATIONS_USED_COUNTER_CARDS),
      oppLocationsUsedSynergy: this.oppTouchesCounter(LOCATIONS_USED_COUNTER_CARDS),
      myDamageOnTurn: this.cs.myDamageOnTurn,
      oppDamageOnTurn: this.cs.oppDamageOnTurn,
      myDamageOnTurnSynergy: this.deckTouchesCounter(DAMAGE_ON_TURN_COUNTER_CARDS),
      oppDamageOnTurnSynergy: this.oppTouchesCounter(DAMAGE_ON_TURN_COUNTER_CARDS),
      myDragonsSummoned: this.cs.myDragonsSummoned,
      oppDragonsSummoned: this.cs.oppDragonsSummoned,
      myDragonsSummonedSynergy: this.deckTouchesCounter(DRAGONS_SUMMONED_COUNTER_CARDS),
      oppDragonsSummonedSynergy: this.oppTouchesCounter(DRAGONS_SUMMONED_COUNTER_CARDS),
      myPiratesSummoned: this.cs.myPiratesSummoned,
      oppPiratesSummoned: this.cs.oppPiratesSummoned,
      myPiratesSummonedSynergy: this.deckTouchesCounter(PIRATES_SUMMONED_COUNTER_CARDS),
      oppPiratesSummonedSynergy: this.oppTouchesCounter(PIRATES_SUMMONED_COUNTER_CARDS),
      myTreants: this.cs.myTreants,
      oppTreants: this.cs.oppTreants,
      myTreantsSynergy: this.deckTouchesCounter(TREANT_COUNTER_CARDS),
      oppTreantsSynergy: this.oppTouchesCounter(TREANT_COUNTER_CARDS),
      myTreantsDead: myTreantsDead,
      oppTreantsDead: oppTreantsDead,
      myTreantsDeadSynergy: this.deckTouchesCounter(TREANT_DEAD_COUNTER_CARDS),
      oppTreantsDeadSynergy: this.oppTouchesCounter(TREANT_DEAD_COUNTER_CARDS),
      myEarthenGolems: this.cs.myEarthenGolems,
      oppEarthenGolems: this.cs.oppEarthenGolems,
      myEarthenGolemsSynergy: this.deckTouchesCounter(EARTHEN_GOLEM_COUNTER_CARDS),
      oppEarthenGolemsSynergy: this.oppTouchesCounter(EARTHEN_GOLEM_COUNTER_CARDS),
      myVolatileSkeletons: myVolatileSkeletons,
      oppVolatileSkeletons: oppVolatileSkeletons,
      myVolatileSkeletonsSynergy: this.deckTouchesCounter(VOLATILE_SKELETON_COUNTER_CARDS),
      oppVolatileSkeletonsSynergy: this.oppTouchesCounter(VOLATILE_SKELETON_COUNTER_CARDS),
      myElwynnBoars: myElwynnBoars,
      oppElwynnBoars: oppElwynnBoars,
      myElwynnBoarsSynergy: this.deckTouchesCounter(ELWYNN_BOAR_IDS),
      oppElwynnBoarsSynergy: this.oppTouchesCounter(ELWYNN_BOAR_IDS),
      myChaoticTendrils: myChaoticTendrils,
      oppChaoticTendrils: oppChaoticTendrils,
      myChaoticTendrilsSynergy: this.deckTouchesCounter(CHAOTIC_TENDRIL_COUNTER_CARDS),
      oppChaoticTendrilsSynergy: this.oppTouchesCounter(CHAOTIC_TENDRIL_COUNTER_CARDS),
      myNotInDeck: this.cs.myNotInDeckPlayed,
      oppNotInDeck: this.cs.oppNotInDeckPlayed,
      myNotInDeckSynergy: this.deckTouchesCounter(NOT_IN_DECK_COUNTER_CARDS),
      oppNotInDeckSynergy: this.oppTouchesCounter(NOT_IN_DECK_COUNTER_CARDS),
      myOverloadGame: myOverloadGame,
      oppOverloadGame: oppOverloadGame,
      myOverloadGameSynergy: this.deckTouchesCounter(OVERLOAD_GAME_COUNTER_CARDS),
      oppOverloadGameSynergy: this.oppTouchesCounter(OVERLOAD_GAME_COUNTER_CARDS),
      mySpellMana: this.cs.mySpellMana,
      oppSpellMana: this.cs.oppSpellMana,
      mySpellManaSynergy: this.deckTouchesCounter(SPELL_MANA_COUNTER_CARDS),
      oppSpellManaSynergy: this.oppTouchesCounter(SPELL_MANA_COUNTER_CARDS),
      myLibramReduction: myLibramReduction,
      oppLibramReduction: oppLibramReduction,
      myLibramReductionSynergy: this.deckTouchesCounter(LIBRAM_REDUCTION_COUNTER_CARDS),
      oppLibramReductionSynergy: this.oppTouchesCounter(LIBRAM_REDUCTION_COUNTER_CARDS),
      myDiscovers: this.cs.myDiscovers,
      myDiscoversSynergy: this.deckTouchesCounter(DISCOVER_COUNTER_CARDS),
      myDragonsInHand,
      myDragonsInHandSynergy: this.deckTouchesCounter(DRAGONS_IN_HAND_COUNTER_CARDS),
      ceaseless,
      ceaselessSynergy:
        this.deckTouchesCounter(CEASELESS_COUNTER_CARDS) ||
        this.oppTouchesCounter(CEASELESS_COUNTER_CARDS),
    };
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

  private deckTouchesCounter(table: ReadonlySet<string>): boolean {
    const ids: string[] = [];
    const push = (dbf: number): void => {
      const id = this.cardsDb.getByDbf(dbf)?.id;
      if (id) ids.push(id);
    };
    for (const e of this.entries.values()) push(e.dbfId);
    for (const cardMap of this.sideboards.values()) {
      for (const dbf of cardMap.keys()) push(dbf);
    }
    return idsTouchCounter(ids, table);
  }

  private oppTouchesCounter(table: ReadonlySet<string>): boolean {
    if (idsTouchCounter(this.cs.oppPlayed.keys(), table)) return true;
    if (!this.cs.oppDeckImported) return false;
    const ids: string[] = [];
    for (const e of this.cs.oppEntries.values()) {
      const id = this.cardsDb.getByDbf(e.dbfId)?.id;
      if (id) ids.push(id);
    }
    return idsTouchCounter(ids, table);
  }

  private eachDeckCard(
    fn: (card: {
      mechanics?: string[];
      races?: string[];
      type?: string;
      spellSchool?: string;
    }) => boolean,
  ): boolean {
    const visit = (dbf: number): boolean => {
      const card = this.cardsDb.getByDbf(dbf);
      return !!card && fn(card);
    };
    for (const e of this.entries.values()) {
      if (visit(e.dbfId)) return true;
    }
    for (const cardMap of this.sideboards.values()) {
      for (const dbf of cardMap.keys()) {
        if (visit(dbf)) return true;
      }
    }
    return false;
  }

  private deckTouchesMechanic(mechanic: string): boolean {
    return this.eachDeckCard((c) => cardHasMechanic(c, mechanic));
  }

  private deckTouchesRace(race: string): boolean {
    const want = race.toUpperCase();
    return this.eachDeckCard((c) => !!c.races?.some((r) => r.toUpperCase() === want));
  }

  private deckTouchesSpellSchool(school: string): boolean {
    const want = school.toUpperCase();
    return this.eachDeckCard(
      (c) =>
        (c.type ?? '').toUpperCase() === 'SPELL' && (c.spellSchool ?? '').toUpperCase() === want,
    );
  }

  private oppTouchesMechanic(mechanic: string): boolean {
    for (const id of this.cs.oppPlayed.keys()) {
      if (cardHasMechanic(this.cardsDb.get(id), mechanic)) return true;
    }
    if (!this.cs.oppDeckImported) return false;
    for (const e of this.cs.oppEntries.values()) {
      if (cardHasMechanic(this.cardsDb.getByDbf(e.dbfId), mechanic)) return true;
    }
    return false;
  }

  private oppTouchesSpellSchool(school: string): boolean {
    const want = school.toUpperCase();
    const hit = (card: { type?: string; spellSchool?: string } | undefined): boolean =>
      (card?.type ?? '').toUpperCase() === 'SPELL' &&
      (card?.spellSchool ?? '').toUpperCase() === want;
    for (const id of this.cs.oppPlayed.keys()) {
      if (hit(this.cardsDb.get(id))) return true;
    }
    if (!this.cs.oppDeckImported) return false;
    for (const e of this.cs.oppEntries.values()) {
      if (hit(this.cardsDb.getByDbf(e.dbfId))) return true;
    }
    return false;
  }

  private oppTouchesRace(race: string): boolean {
    const want = race.toUpperCase();
    const has = (card: { races?: string[] } | undefined): boolean =>
      !!card?.races?.some((r) => r.toUpperCase() === want);
    for (const id of this.cs.oppPlayed.keys()) {
      if (has(this.cardsDb.get(id))) return true;
    }
    if (!this.cs.oppDeckImported) return false;
    for (const e of this.cs.oppEntries.values()) {
      if (has(this.cardsDb.getByDbf(e.dbfId))) return true;
    }
    return false;
  }
}
