import { CardsDb } from './cards';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { DecksLogParser } from './hs/decksLog';
import { LoadingScreenParser } from './hs/loadingScreen';
import { PowerLogParser, PowerEvent } from './hs/powerLog';
import { normalizeSecretId, SecretTrigger, secretsEliminatedBy } from './hs/secrets';
import type { AppSettings, CardVM, CreatedCardVM, DeckVM, GameVM, MatchRecord, OppVM, SecretVM } from './types';

interface DeckEntry {
  dbfId: number;
  initial: number;
  remaining: number;
}

const MAX_PENDING = 4000;

/**
 * Tracker：把三个日志解析器的事件聚合成 UI 需要的视图状态
 * （我的卡组剩余、对手已用牌、对局信息、战绩）。
 */
export class Tracker {
  power = new PowerLogParser();
  decks = new DecksLogParser();
  loading = new LoadingScreenParser();

  onChange: () => void = () => {};
  onMatch: (m: MatchRecord) => void = () => {};

  scene?: string;

  private myPlayerId = 0;
  private pending: PowerEvent[] = [];
  private entries = new Map<number, DeckEntry>(); // dbfId -> entry
  private created = new Map<string, number>(); // cardId -> count（对局中获得、洗入的牌）
  private oppPlayed = new Map<string, number>(); // cardId -> count
  private heroes = new Map<number, string>(); // playerId -> heroCardId
  private counts = { myHand: 0, myDeck: 0, oppHand: 0, oppDeck: 0 };
  private game: GameVM = { inGame: false, turn: 0, myTurn: false };
  private meta: { gameType?: string; formatType?: string; scenarioId?: number } = {};
  private myName?: string;
  private oppName?: string;

  /** 对手场上的隐藏奥秘：entityId -> 已被排除的候选（归一化 cardId） */
  private activeSecrets = new Map<number, Set<string>>();
  private secretManualExcluded = new Set<string>();

  private activeCode: string | null = null;
  private activeName = '';
  private activeSource: 'auto' | 'manual' | 'none' = 'none';
  private manualCode: string | null = null;
  private manualBaselineSeq = 0;

  private catchup = false;
  private gameStartWall = 0;
  private matchRecorded = false;

  constructor(private cardsDb: CardsDb, private getSettings: () => AppSettings) {
    this.power.onEvent = (ev) => this.onPower(ev);
    this.loading.onChange = (s) => {
      this.scene = s;
      this.onChange();
    };
  }

  feedPower(lines: string[], catchup: boolean): void {
    this.catchup = catchup;
    for (const l of lines) this.power.handleLine(l);
    this.catchup = false;
    this.onChange();
  }

  feedDecks(lines: string[]): void {
    for (const l of lines) this.decks.handleLine(l);
  }

  feedLoading(lines: string[]): void {
    for (const l of lines) this.loading.handleLine(l);
  }

  resetSession(): void {
    this.decks.reset();
    this.loading.reset();
    this.scene = undefined;
    this.game = { inGame: false, turn: 0, myTurn: false };
    this.onChange();
  }

  /** 手动导入卡组码，返回错误消息（成功返回 null） */
  importDeck(text: string): string | null {
    const code = extractDeckstring(text);
    if (!code) return 'invalid';
    this.manualCode = code;
    this.manualBaselineSeq = this.decks.lastQueued?.seq ?? 0;
    this.applyActiveDeck();
    this.onChange();
    return null;
  }

  clearManualDeck(): void {
    this.manualCode = null;
    this.applyActiveDeck();
    this.onChange();
  }

  /** 卡牌数据库加载完成后刷新名称显示 */
  refreshNames(): void {
    this.onChange();
  }

  private onPower(ev: PowerEvent): void {
    switch (ev.type) {
      case 'gameStart': {
        this.myPlayerId = 0;
        this.pending = [];
        this.created.clear();
        this.oppPlayed.clear();
        this.heroes.clear();
        this.counts = { myHand: 0, myDeck: 0, oppHand: 0, oppDeck: 0 };
        this.game = { inGame: true, turn: 0, myTurn: false };
        this.meta = {};
        this.myName = undefined;
        this.oppName = undefined;
        this.matchRecorded = false;
        this.activeSecrets.clear();
        this.secretManualExcluded.clear();
        this.gameStartWall = Date.now();
        this.applyActiveDeck();
        this.onChange();
        break;
      }
      case 'gameMeta': {
        this.meta = { gameType: ev.gameType, formatType: ev.formatType, scenarioId: ev.scenarioId };
        this.game.gameType = ev.gameType;
        this.game.formatType = ev.formatType;
        break;
      }
      case 'localPlayer': {
        this.myPlayerId = ev.playerId;
        this.myName = ev.name ?? this.myName;
        const buffered = this.pending;
        this.pending = [];
        for (const b of buffered) this.handleGameEvent(b);
        this.onChange();
        break;
      }
      case 'turn': {
        const wasMyTurn = this.game.myTurn;
        this.game.turn = ev.turn;
        this.game.myTurn = this.myPlayerId > 0 && ev.currentPlayerId === this.myPlayerId;
        if (wasMyTurn && !this.game.myTurn) this.fireSecretTrigger('END_MY_TURN');
        this.onChange();
        break;
      }
      case 'gameOver': {
        this.game.inGame = false;
        this.game.result = ev.result;
        this.myName = ev.myName ?? this.myName;
        this.oppName = ev.oppName ?? this.oppName;
        if (!this.catchup && !this.matchRecorded) {
          this.matchRecorded = true;
          this.onMatch(this.buildMatchRecord(ev.result, ev.turns));
        }
        this.onChange();
        break;
      }
      case 'zone':
      case 'counts':
      case 'reveal':
      case 'hero':
      case 'attack': {
        if (!this.myPlayerId) {
          if (this.pending.length < MAX_PENDING) this.pending.push(ev);
          return;
        }
        this.handleGameEvent(ev);
        break;
      }
    }
  }

  private handleGameEvent(ev: PowerEvent): void {
    switch (ev.type) {
      case 'zone': {
        const mine = ev.controller === this.myPlayerId;
        // 开局发牌阶段生成的牌库不计（以卡组码为准）
        if (ev.setupPhase && ev.to === 'DECK' && ev.from === 'CREATED') return;
        if (mine) {
          if (ev.from === 'DECK' && ev.to !== 'DECK') {
            this.decRemaining(ev.cardId);
          } else if (ev.to === 'DECK' && ev.from === 'HAND') {
            this.incRemaining(ev.cardId);
          } else if (ev.to === 'DECK' && ev.from !== 'DECK') {
            this.incCreated(ev.cardId);
          }
          // 奥秘排除：我打出随从/法术而奥秘未触发
          if (ev.from === 'HAND' && (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET') && ev.cardId) {
            const type = this.cardsDb.get(ev.cardId)?.type;
            if (type === 'MINION') this.fireSecretTrigger('MINION_PLAYED');
            else if (type === 'SPELL') this.fireSecretTrigger('SPELL_PLAYED');
          }
        } else {
          const played = ev.from === 'HAND' && (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET');
          if (played && ev.cardId) {
            this.oppPlayed.set(ev.cardId, (this.oppPlayed.get(ev.cardId) ?? 0) + 1);
          }
          // 奥秘检测：对手场上出现隐藏的奥秘实体
          if (ev.to === 'SECRET' && !ev.cardId) {
            this.activeSecrets.set(ev.entityId, new Set());
          } else if (ev.from === 'SECRET' && ev.to !== 'SECRET') {
            this.activeSecrets.delete(ev.entityId);
          }
          if (ev.from === 'PLAY' && ev.to === 'GRAVEYARD' && this.cardsDb.get(ev.cardId)?.type === 'MINION') {
            this.fireSecretTrigger('OPP_MINION_DIED');
          }
        }
        this.onChange();
        break;
      }
      case 'attack': {
        if (ev.attackerController === this.myPlayerId && ev.targetController !== this.myPlayerId) {
          this.fireSecretTrigger('ATTACK_ANY');
          if (!ev.attackerIsHero) this.fireSecretTrigger('ATTACK_BY_MINION');
          if (ev.targetIsHero) {
            this.fireSecretTrigger('ATTACK_HERO');
            if (!ev.attackerIsHero) this.fireSecretTrigger('ATTACK_HERO_BY_MINION');
          } else {
            this.fireSecretTrigger('ATTACK_MINION');
          }
        }
        break;
      }
      case 'counts': {
        const my = this.myPlayerId;
        const oppId = Object.keys(ev.hand)
          .map(Number)
          .find((p) => p !== my);
        this.counts = {
          myHand: ev.hand[my] ?? 0,
          myDeck: ev.deck[my] ?? 0,
          oppHand: oppId ? ev.hand[oppId] ?? 0 : 0,
          oppDeck: oppId ? ev.deck[oppId] ?? 0 : 0,
        };
        this.onChange();
        break;
      }
      case 'hero': {
        this.heroes.set(ev.playerId, ev.heroCardId);
        this.onChange();
        break;
      }
      case 'reveal':
        // 奥秘被揭示（触发/破坏）：从跟踪中移除
        this.activeSecrets.delete(ev.entityId);
        this.onChange();
        break;
      default:
        break;
    }
  }

  private fireSecretTrigger(trigger: SecretTrigger): void {
    if (this.activeSecrets.size === 0) return;
    const eliminated = secretsEliminatedBy(trigger);
    if (eliminated.length === 0) return;
    for (const set of this.activeSecrets.values()) {
      for (const id of eliminated) set.add(id);
    }
    this.onChange();
  }

  /** 手动排除/恢复某个奥秘候选 */
  toggleSecret(cardId: string): void {
    const nid = normalizeSecretId(cardId);
    if (this.secretManualExcluded.has(nid)) this.secretManualExcluded.delete(nid);
    else this.secretManualExcluded.add(nid);
    this.onChange();
  }

  secretVM(): SecretVM | null {
    if (this.activeSecrets.size === 0) return null;
    const klass = this.classOfPlayer(this.oppId());
    const pool = klass ? this.cardsDb.secretsOfClass(klass) : [];
    const sets = [...this.activeSecrets.values()];
    const candidates = pool.map((c) => {
      const nid = normalizeSecretId(c.id);
      const eliminatedEverywhere = sets.every((s) => s.has(nid));
      return {
        cardId: c.id,
        name: c.name,
        cost: c.cost,
        possible: !this.secretManualExcluded.has(nid) && !eliminatedEverywhere,
      };
    });
    return { count: this.activeSecrets.size, candidates };
  }

  private dbfOf(cardId: string): number | null {
    if (!cardId) return null;
    const card = this.cardsDb.get(cardId);
    if (card?.dbfId && this.entries.has(card.dbfId)) return card.dbfId;
    // 变体卡（如核心系列/签名版）兜底：按名字匹配
    if (card) {
      for (const [dbf] of this.entries) {
        const c = this.cardsDb.getByDbf(dbf);
        if (c && c.name === card.name) return dbf;
      }
    }
    return null;
  }

  private decRemaining(cardId: string): void {
    const dbf = this.dbfOf(cardId);
    if (dbf != null) {
      const e = this.entries.get(dbf)!;
      if (e.remaining > 0) {
        e.remaining--;
        return;
      }
    }
    const cur = this.created.get(cardId) ?? 0;
    if (cur > 0) this.created.set(cardId, cur - 1);
  }

  private incRemaining(cardId: string): void {
    const dbf = this.dbfOf(cardId);
    if (dbf != null) {
      this.entries.get(dbf)!.remaining++;
      return;
    }
    this.incCreated(cardId);
  }

  private incCreated(cardId: string): void {
    const key = cardId || '?';
    this.created.set(key, (this.created.get(key) ?? 0) + 1);
  }

  private applyActiveDeck(): void {
    const auto = this.getSettings().autoDetectDeck ? this.decks.lastQueued : undefined;
    let code: string | null = null;
    let name = '';
    let source: 'auto' | 'manual' | 'none' = 'none';
    if (this.manualCode && (!auto || auto.seq <= this.manualBaselineSeq)) {
      code = this.manualCode;
      source = 'manual';
    } else if (auto) {
      code = auto.code;
      name = auto.name;
      source = 'auto';
    }
    this.activeCode = code;
    this.activeName = name;
    this.activeSource = source;
    this.entries.clear();
    if (!code) return;
    try {
      const def = decodeDeckstring(code);
      for (const [dbf, count] of def.cards) {
        const cur = this.entries.get(dbf);
        if (cur) cur.initial += count, (cur.remaining += count);
        else this.entries.set(dbf, { dbfId: dbf, initial: count, remaining: count });
      }
    } catch {
      this.activeCode = null;
      this.activeSource = 'none';
    }
  }

  private buildMatchRecord(result: string, turns: number): MatchRecord {
    return {
      ts: Date.now(),
      gameType: this.meta.gameType,
      formatType: this.meta.formatType,
      scenarioId: this.meta.scenarioId,
      myClass: this.classOfPlayer(this.myPlayerId),
      oppClass: this.classOfPlayer(this.oppId()),
      myName: this.myName,
      oppName: this.oppName,
      result,
      turns,
      deckName: this.activeName || undefined,
      deckCode: this.activeCode ?? undefined,
      durationSec: this.gameStartWall ? Math.round((Date.now() - this.gameStartWall) / 1000) : 0,
    };
  }

  private oppId(): number {
    return this.myPlayerId === 1 ? 2 : 1;
  }

  private classOfPlayer(pid: number): string | undefined {
    const hero = this.heroes.get(pid);
    return hero ? this.cardsDb.classOf(hero) : undefined;
  }

  deckVM(): DeckVM | null {
    if (this.activeSource === 'none' && this.entries.size === 0) return null;
    const cards: CardVM[] = [];
    for (const e of this.entries.values()) {
      const card = this.cardsDb.getByDbf(e.dbfId);
      cards.push({
        cardId: card?.id ?? '',
        dbfId: e.dbfId,
        name: card?.name ?? `#${e.dbfId}`,
        cost: card?.cost ?? 0,
        rarity: card?.rarity,
        initial: e.initial,
        remaining: e.remaining,
      });
    }
    cards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));

    const createdCards: CreatedCardVM[] = [];
    for (const [cardId, count] of this.created) {
      if (count <= 0) continue;
      const card = cardId === '?' ? undefined : this.cardsDb.get(cardId);
      createdCards.push({
        cardId: cardId === '?' ? '' : cardId,
        name: card?.name ?? (cardId === '?' ? '?' : cardId),
        cost: card?.cost ?? 0,
        count,
      });
    }
    createdCards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));

    const sumRemaining = cards.reduce((s, c) => s + c.remaining, 0) + createdCards.reduce((s, c) => s + c.count, 0);
    return {
      name: this.activeName,
      source: this.activeSource,
      code: this.activeCode ?? undefined,
      totalRemaining: this.game.inGame || this.game.result ? this.counts.myDeck : sumRemaining,
      handSize: this.counts.myHand,
      cards,
      createdCards,
    };
  }

  oppVM(): OppVM {
    const played = [...this.oppPlayed.entries()].map(([cardId, count]) => {
      const card = this.cardsDb.get(cardId);
      return { cardId, name: card?.name ?? cardId, cost: card?.cost ?? 0, count };
    });
    played.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    const heroCard = this.heroes.get(this.oppId());
    return {
      klass: heroCard ? this.cardsDb.classOf(heroCard) : undefined,
      name: this.oppName,
      handSize: this.counts.oppHand,
      deckCount: this.counts.oppDeck,
      played,
    };
  }

  gameVM(): GameVM {
    return { ...this.game, myClass: this.classOfPlayer(this.myPlayerId) };
  }
}
