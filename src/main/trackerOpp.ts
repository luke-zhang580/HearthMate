/**
 * 对手侧：对手卡组导入/清除、OppVM（已打出/召唤/手牌来源/原型推断/持有概率）。
 * 对手手牌与牌库的事件维护在 trackerCs；这里只读会话状态组装视图。
 */
import type { ArchetypeDb } from './archetypes';
import type { CardsDb, CardData } from './cards';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { compareCardName } from './collate';
import { holdChanceForCard } from './hs/holdChance';
import type { ConstructedSession } from './gameSession';
import type {
  AppSettings,
  CardVM,
  OppHandCardVM,
  OppSummonedVM,
  OppVM,
  PossibleCardVM,
} from './types';
import {
  clipPossibleCards,
  mechanicMarkers,
  mechanicMarkersFromPool,
  possiblePoolWorthShowing,
} from './cardMarkers';
import { handBuffVMs } from './hs/handPools';

export interface OppHost {
  cs: ConstructedSession;
  oppDbfByCardId: Map<string, number | null>;
  cardsDb: CardsDb;
  readonly archetypes?: ArchetypeDb;
  getSettings(): AppSettings;
  resolveOppPid(candidates?: number[]): number;
  oppDbfOf(cardId: string): number | null;
  oppDecRemaining(cardId: string): void;
  onChange(): void;
}

export class OppOps {
  constructor(private readonly host: OppHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get oppDbfByCardId() {
    return this.host.oppDbfByCardId;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private get archetypes() {
    return this.host.archetypes;
  }
  private getSettings() {
    return this.host.getSettings();
  }
  private resolveOppPid(candidates?: number[]) {
    return this.host.resolveOppPid(candidates);
  }
  private oppDbfOf(cardId: string) {
    return this.host.oppDbfOf(cardId);
  }
  private oppDecRemaining(cardId: string) {
    this.host.oppDecRemaining(cardId);
  }
  private onChange() {
    this.host.onChange();
  }

  /** 导入对手卡组码；失败返回 'invalid'，成功 null */
  importOpponentDeck(text: string): string | null {
    const code = extractDeckstring(text);
    if (!code) return 'invalid';
    try {
      const def = decodeDeckstring(code);
      this.cs.oppEntries.clear();
      this.oppDbfByCardId.clear();
      for (const [dbf, count] of def.cards) {
        const cur = this.cs.oppEntries.get(dbf);
        if (cur) ((cur.initial += count), (cur.remaining += count));
        else this.cs.oppEntries.set(dbf, { dbfId: dbf, initial: count, remaining: count });
      }
      this.cs.oppDeckImported = true;
      // 对局中导入：把本局已观测的对手牌库消耗立即结算进 remaining：
      // - 已打出（oppPlayed）
      // - 被磨掉（oppGrave milled：DECK→GRAVEYARD）
      // - 抽后已揭示且仍在手（oppHand origin='drawn' 且已知 cardId）
      // 隐藏离库挂账（pendingDeckExit）身份未知无法按卡扣，待 reveal/打出时走正常扣减
      const debitedOrigins = [...this.cs.oppDeckDebited]
        .filter((eid) => !this.cs.oppDeckGenerated.has(eid))
        .map((eid) => this.cs.oppDeckOrigin.get(eid))
        .filter((id): id is string => !!id);
      if (this.cs.oppDeckDebited.size > 0) {
        for (const cardId of debitedOrigins) this.oppDecRemaining(cardId);
      } else {
        // 兼容从未看到实体级 DECK 事件的旧/不完整追赶日志。
        for (const [cardId, n] of this.cs.oppPlayed) {
          for (let i = 0; i < n; i++) this.oppDecRemaining(cardId);
        }
        for (const g of this.cs.oppGrave.values()) {
          if (g.kind !== 'milled') continue;
          for (let i = 0; i < g.count; i++) this.oppDecRemaining(g.cardId);
        }
        for (const rec of this.cs.oppHand.values()) {
          if (rec.origin === 'drawn' && rec.cardId) this.oppDecRemaining(rec.cardId);
        }
      }
      this.onChange();
      return null;
    } catch {
      return 'invalid';
    }
  }

  clearOpponentDeck(): void {
    this.cs.oppEntries.clear();
    this.oppDbfByCardId.clear();
    this.cs.oppDeckImported = false;
    this.onChange();
  }

  oppVM(): OppVM {
    const played = [...this.cs.oppPlayed.entries()].map(([cardId, count]) => {
      const card = this.cardsDb.get(cardId);
      return {
        cardId,
        name: card?.name ?? cardId,
        cost: card?.cost ?? 0,
        count,
        premium: this.cs.oppPremium.get(cardId),
      };
    });
    played.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
    const summoned = [...this.cs.oppSummoned.entries()].map(([cardId, s]) => {
      const card = this.cardsDb.getByAlias(cardId);
      const creator = s.creatorCardId ? this.cardsDb.getByAlias(s.creatorCardId) : undefined;
      const vm: OppSummonedVM = {
        cardId,
        name: card?.name ?? cardId,
        cost: card?.cost ?? 0,
        count: s.count,
        creatorName: creator?.name,
      };
      if (s.creatorCardId) vm.creatorCardId = s.creatorCardId;
      const pool = this.possibleFromCreator(s.creatorCardId, cardId);
      if (pool) vm.possibleCards = pool;
      if (
        this.cardsDb.isDarkGift(cardId) ||
        this.cardsDb.poolLooksLikeDarkGifts(pool?.map((c) => c.cardId) ?? [])
      ) {
        vm.gift = true;
      }
      const marks = card
        ? mechanicMarkers(card.mechanics)
        : mechanicMarkersFromPool(
            (pool ?? []).map((p) => this.cardsDb.getByAlias(p.cardId)?.mechanics),
          );
      if (marks.length) vm.markers = marks;
      return vm;
    });
    summoned.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
    const hand = [...this.cs.oppHand.values()].map((rec) => {
      const vm: OppHandCardVM = { turn: rec.turn, origin: rec.origin };
      const pos = this.cs.entityPos.get(rec.entityId);
      if (pos != null) vm.pos = pos;
      if (rec.cardId) {
        vm.cardId = rec.cardId;
        const card = this.cardsDb.getByAlias(rec.cardId);
        if (card) {
          vm.name = card.name;
          vm.cost = card.cost;
        }
      }
      if (rec.creatorCardId) {
        vm.creatorCardId = rec.creatorCardId;
        vm.creatorName = this.cardsDb.getByAlias(rec.creatorCardId)?.name;
      }
      const pool = this.possibleFromCreator(rec.creatorCardId, rec.cardId);
      if (pool) vm.possibleCards = pool;
      if (
        this.cardsDb.isDarkGift(rec.cardId) ||
        this.cardsDb.poolLooksLikeDarkGifts(pool?.map((c) => c.cardId) ?? [])
      ) {
        vm.gift = true;
      }
      const knownCard = rec.cardId ? this.cardsDb.getByAlias(rec.cardId) : undefined;
      const marks = knownCard
        ? mechanicMarkers(knownCard.mechanics)
        : mechanicMarkersFromPool(
            (pool ?? []).map((p) => this.cardsDb.getByAlias(p.cardId)?.mechanics),
          );
      if (marks.length) vm.markers = marks;
      const buffs = handBuffVMs(this.cs.oppHandBuffs.get(rec.entityId), (id) =>
        this.cardsDb.nameOf(id),
      );
      if (buffs.length) vm.buffs = buffs;
      const poolIds = [...(rec.cardId ? [rec.cardId] : []), ...(pool?.map((c) => c.cardId) ?? [])];
      const poolKey = this.cardsDb.specialPoolKey(poolIds);
      if (poolKey) vm.poolKey = poolKey;
      const taggedTurns = this.cs.turnsInHand.get(rec.entityId);
      const inferred =
        this.cs.game.turn > 0 && rec.turn > 0 ? Math.max(0, this.cs.game.turn - rec.turn) : 0;
      const turns = taggedTurns ?? inferred;
      if (turns > 0) vm.turnsInHand = turns;
      if (this.cs.forgedEntities.has(rec.entityId)) vm.forged = true;
      if (this.cs.stolenHand.has(rec.entityId)) vm.stolen = true;
      return vm;
    });
    // 按实际手牌左右顺序（ZONE_POSITION）排列，无位置信息的按入手先后垫底
    hand.sort((a, b) => (a.pos ?? 99) - (b.pos ?? 99) || a.turn - b.turn);
    const deck: CardVM[] = [];
    if (this.cs.oppDeckImported) {
      for (const e of this.cs.oppEntries.values()) {
        const card = this.cardsDb.getByDbf(e.dbfId);
        deck.push({
          cardId: card?.id ?? '',
          dbfId: e.dbfId,
          name: card?.name ?? `#${e.dbfId}`,
          cost: card?.cost ?? 0,
          rarity: card?.rarity,
          initial: e.initial,
          remaining: e.remaining,
        });
      }
      deck.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
    }
    const heroCard = this.cs.heroes.get(this.resolveOppPid());
    const klass = heroCard ? this.cardsDb.classOf(heroCard) : undefined;
    const lang = this.getSettings().lang.toLowerCase().startsWith('zh') ? 'zh' : 'en';
    const archHit = this.archetypes?.match(klass, [...this.cs.oppPlayed.keys()], lang) ?? undefined;
    const archetype = archHit
      ? {
          name: archHit.name,
          matchedCount: archHit.matchedCount,
          ...(archHit.confidence != null ? { confidence: archHit.confidence } : {}),
          ...(archHit.ambiguous ? { ambiguous: true } : {}),
        }
      : undefined;
    const guess =
      !this.cs.oppDeckImported && archHit?.core?.length
        ? archHit.core.map((c) => {
            const card = this.cardsDb.getByAlias(c.cardId);
            return {
              cardId: card?.id ?? c.cardId,
              name: card?.name ?? c.cardId,
              cost: card?.cost ?? 0,
              seen: c.seen,
            };
          })
        : undefined;
    const importedRemaining = deck.reduce((sum, card) => sum + card.remaining, 0);
    const deckModelReliable =
      this.cs.oppDeckImported &&
      !this.cs.oppDeckModelTainted &&
      importedRemaining === this.cs.counts.oppDeck &&
      ![...this.cs.pendingDeckExit.values()].some((pending) => !pending.mine);
    const unknownFromDeck = [...this.cs.oppHand.values()].filter(
      (rec) => !rec.cardId && rec.origin !== 'created' && !rec.creatorCardId,
    ).length;
    const holdModelReliable =
      this.cs.oppDeckImported &&
      !this.cs.oppDeckModelTainted &&
      importedRemaining === this.cs.counts.oppDeck + unknownFromDeck;
    if (holdModelReliable) {
      const knownDbfs = new Set<number>();
      for (const rec of this.cs.oppHand.values()) {
        if (!rec.cardId || rec.origin === 'created' || rec.creatorCardId) continue;
        const dbf = this.oppDbfOf(rec.cardId);
        if (dbf != null) knownDbfs.add(dbf);
      }
      for (const c of deck) {
        const hold = holdChanceForCard({
          remaining: c.remaining,
          pool: importedRemaining,
          unknownHand: unknownFromDeck,
          knownInHand: c.dbfId != null && knownDbfs.has(c.dbfId),
        });
        if (hold != null) c.holdChance = hold;
      }
    }
    return {
      klass,
      name: this.cs.oppName,
      handSize: this.cs.counts.oppHand,
      deckCount: this.cs.counts.oppDeck,
      played,
      summoned,
      hand,
      mulliganCount: this.cs.mulliganCount,
      deck,
      deckImported: this.cs.oppDeckImported,
      deckModelReliable,
      holdModelReliable,
      holdUnknownHand: holdModelReliable ? unknownFromDeck : 0,
      holdPool: holdModelReliable ? importedRemaining : 0,
      ...(archetype ? { archetype } : {}),
      ...(guess?.length ? { guess } : {}),
    };
  }

  private possibleFromCreator(
    creatorCardId: string | undefined,
    knownCardId?: string,
  ): PossibleCardVM[] | undefined {
    const tokens: CardData[] = [];
    if (creatorCardId) {
      tokens.push(...this.cardsDb.relatedGroupsOf(creatorCardId).tokens);
    }
    if (!tokens.length && knownCardId) {
      tokens.push(...this.cardsDb.relatedGroupsOf(knownCardId).tokens);
      if (!tokens.length) {
        for (const parent of this.cardsDb.relatedGroupsOf(knownCardId).parents) {
          tokens.push(...this.cardsDb.relatedGroupsOf(parent.id).tokens);
        }
      }
    }
    if (!tokens.length) return undefined;
    const pool = clipPossibleCards(tokens);
    return possiblePoolWorthShowing(pool, knownCardId) ? pool : undefined;
  }
}
