import type { ArchetypeDb } from './archetypes';
import { CardsDb } from './cards';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { DecksLogParser } from './hs/decksLog';
import { LoadingScreenParser } from './hs/loadingScreen';
import { PowerLogParser, PowerEvent } from './hs/powerLog';
import { normalizeSecretId, SecretTrigger, secretsEliminatedBy } from './hs/secrets';
import { QualityStore } from './quality';
import type {
  AppSettings,
  CardVM,
  CountersVM,
  CreatedCardVM,
  DeckVM,
  EffectVM,
  EffectsVM,
  GameVM,
  GraveCardVM,
  GraveVM,
  MatchRecord,
  OppHandCardVM,
  OppVM,
  SecretVM,
} from './types';

interface DeckEntry {
  dbfId: number;
  initial: number;
  remaining: number;
  /** 品质：0 普通 / 1 金色 / 2 钻石 / 3 异画 */
  premium?: number;
}

type GraveKind = 'died' | 'discarded' | 'milled';

interface GraveEntry {
  cardId: string;
  count: number;
  kind: GraveKind;
}

/** 场上持续物内部条目（按 entityId 跟踪） */
interface EffectEntry {
  entityId: number;
  cardId: string;
  controller: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
}

const GRAVE_KIND_ORDER: Record<GraveKind, number> = { died: 0, discarded: 1, milled: 2 };
const EFFECT_KIND_ORDER: Record<EffectEntry['kind'], number> = { weapon: 0, quest: 1, location: 2 };
const QUEST_MECHANICS = new Set(['QUEST', 'QUESTLINE', 'SIDEQUEST']);

function emptyGame(inGame: boolean): GameVM {
  return { inGame, turn: 0, myTurn: false, myThinkSec: 0, oppThinkSec: 0 };
}

function schoolsToList(m: Map<string, number>): { school: string; count: number }[] {
  return [...m.entries()]
    .map(([school, count]) => ({ school, count }))
    .sort((a, b) => a.school.localeCompare(b.school));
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
  private myPlayed = new Map<string, number>(); // cardId -> count（我方已打出）
  private oppPlayed = new Map<string, number>(); // cardId -> count
  private oppPremium = new Map<string, number>(); // cardId -> 对手用牌的最高品质
  /** 手动导入的对手卡组（预组/已知套路推算） */
  private oppEntries = new Map<number, DeckEntry>();
  private oppDeckImported = false;
  /** 对手手牌逐张：entityId → 入手回合/来源/已知 cardId/创建者 */
  private oppHand = new Map<
    number,
    {
      entityId: number;
      turn: number;
      origin: 'start' | 'drawn' | 'created';
      cardId?: string;
      creatorCardId?: string;
    }
  >();
  private mulliganCount = 0;
  private heroes = new Map<number, string>(); // playerId -> heroCardId
  private counts = { myHand: 0, myDeck: 0, oppHand: 0, oppDeck: 0 };
  private game: GameVM = emptyGame(false);
  private meta: { gameType?: string; formatType?: string; scenarioId?: number } = {};
  private myName?: string;
  private oppName?: string;

  /** 对手场上的隐藏奥秘：entityId -> 已被排除的候选（归一化 cardId） */
  private activeSecrets = new Map<number, Set<string>>();
  private secretManualExcluded = new Set<string>();

  /** 双方墓地：key = cardId\\0kind，同卡同 kind 累加 */
  private myGrave = new Map<string, GraveEntry>();
  private oppGrave = new Map<string, GraveEntry>();

  private fatigue = new Map<number, number>();
  private myMinionsDied = 0;
  private oppMinionsDied = 0;
  private mySpellSchools = new Map<string, number>();
  private oppSpellSchools = new Map<string, number>();
  private myCardsDrawn = 0;
  private myThinkMs = 0;
  private oppThinkMs = 0;
  /** 当前回合墙钟起点；0 表示尚未开始计时 */
  private turnStartWall = 0;

  /** 双方场上持续物：武器 / 任务 / 地标 */
  private effects = new Map<number, EffectEntry>();
  /** 任务进度标签缓存（FULL_ENTITY 内 tag 可能先于 zone 事件到达） */
  private questTagCache = new Map<number, { progress?: number; total?: number }>();

  private activeCode: string | null = null;
  private activeName = '';
  private activeSource: 'auto' | 'manual' | 'none' = 'none';
  private manualCode: string | null = null;
  private manualBaselineSeq = 0;
  /** 品质档案的键：优先卡组槽位 id（编辑后不变），其次卡组码 */
  private activeQualityKey = '';

  private catchup = false;
  private gameStartWall = 0;
  private matchRecorded = false;

  constructor(
    private cardsDb: CardsDb,
    private getSettings: () => AppSettings,
    private quality: QualityStore = new QualityStore(),
    private archetypes?: ArchetypeDb,
  ) {
    this.power.onEvent = (ev) => this.onPower(ev);
    this.loading.onChange = (s) => {
      const prev = this.scene;
      this.scene = s;
      // 对局结束离开战斗场景：清空上一局的残留状态
      if (prev === 'GAMEPLAY' && s !== 'GAMEPLAY') this.resetAfterGame();
      this.onChange();
    };
    // 排队 / 在收藏界面保存卡组时，立即同步当前卡组（对局中不切换）
    const syncDeck = () => {
      if (this.game.inGame) return;
      this.applyActiveDeck();
      this.onChange();
    };
    this.decks.onQueued = syncDeck;
    this.decks.onEdited = syncDeck;
  }

  feedPower(lines: string[], catchup: boolean): void {
    this.catchup = catchup;
    for (const l of lines) this.power.handleLine(l);
    this.catchup = false;
    // 追赶解析结束时若已不在对局场景，清掉重放出来的上一局状态
    if (catchup && this.scene && this.scene !== 'GAMEPLAY') {
      this.resetAfterGame();
    }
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
    this.game = emptyGame(false);
    this.onChange();
  }

  /** 自动检测候选：排队卡组与收藏编辑保存的卡组中较新者 */
  private autoCandidate() {
    if (!this.getSettings().autoDetectDeck) return undefined;
    const q = this.decks.lastQueued;
    const e = this.decks.lastEdited;
    if (q && e) return e.seq > q.seq ? e : q;
    return q ?? e;
  }

  /** 手动导入卡组码，返回错误消息（成功返回 null） */
  importDeck(text: string): string | null {
    const code = extractDeckstring(text);
    if (!code) return 'invalid';
    this.manualCode = code;
    this.manualBaselineSeq = this.autoCandidate()?.seq ?? 0;
    this.applyActiveDeck();
    this.onChange();
    return null;
  }

  clearManualDeck(): void {
    this.manualCode = null;
    this.applyActiveDeck();
    this.onChange();
  }

  /** 导入对手卡组码；失败返回 'invalid'，成功 null */
  importOpponentDeck(text: string): string | null {
    const code = extractDeckstring(text);
    if (!code) return 'invalid';
    try {
      const def = decodeDeckstring(code);
      this.oppEntries.clear();
      for (const [dbf, count] of def.cards) {
        const cur = this.oppEntries.get(dbf);
        if (cur) cur.initial += count, (cur.remaining += count);
        else this.oppEntries.set(dbf, { dbfId: dbf, initial: count, remaining: count });
      }
      this.oppDeckImported = true;
      // 对局中导入：把已打出的牌立即结算进 remaining
      for (const [cardId, n] of this.oppPlayed) {
        for (let i = 0; i < n; i++) this.oppDecRemaining(cardId);
      }
      this.onChange();
      return null;
    } catch {
      return 'invalid';
    }
  }

  clearOpponentDeck(): void {
    this.oppEntries.clear();
    this.oppDeckImported = false;
    this.onChange();
  }

  /** 卡牌数据库加载完成后刷新名称显示 */
  refreshNames(): void {
    this.onChange();
  }

  /**
   * 清空一局对局的全部状态（残留计数、对手信息、奥秘、墓地、计数器…），
   * 当前卡组保留并恢复满编。用于：新对局开始前、对局结束离开战斗场景后。
   */
  private resetAfterGame(): void {
    this.myPlayerId = 0;
    this.pending = [];
    this.created.clear();
    this.myPlayed.clear();
    this.oppPlayed.clear();
    this.oppPremium.clear();
    this.oppEntries.clear();
    this.oppDeckImported = false;
    this.oppHand.clear();
    this.mulliganCount = 0;
    this.heroes.clear();
    this.counts = { myHand: 0, myDeck: 0, oppHand: 0, oppDeck: 0 };
    this.game = emptyGame(false);
    this.meta = {};
    this.oppName = undefined;
    this.activeSecrets.clear();
    this.secretManualExcluded.clear();
    this.myGrave.clear();
    this.oppGrave.clear();
    this.fatigue.clear();
    this.myMinionsDied = 0;
    this.oppMinionsDied = 0;
    this.mySpellSchools.clear();
    this.oppSpellSchools.clear();
    this.myCardsDrawn = 0;
    this.myThinkMs = 0;
    this.oppThinkMs = 0;
    this.turnStartWall = 0;
    this.effects.clear();
    this.questTagCache.clear();
    this.applyActiveDeck();
  }

  private onPower(ev: PowerEvent): void {
    switch (ev.type) {
      case 'gameStart': {
        this.resetAfterGame();
        this.game = emptyGame(true);
        this.myName = undefined;
        this.matchRecorded = false;
        this.gameStartWall = Date.now();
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
        const nowMyTurn = this.myPlayerId > 0 && ev.currentPlayerId === this.myPlayerId;
        // 仅在 currentPlayer 已知时计时，避免 TURN 与 CURRENT_PLAYER 双发把时间记错边
        if (!this.catchup && ev.currentPlayerId > 0) {
          if (this.turnStartWall > 0 && wasMyTurn !== nowMyTurn) {
            const dt = Date.now() - this.turnStartWall;
            if (wasMyTurn) this.myThinkMs += dt;
            else this.oppThinkMs += dt;
          }
          this.turnStartWall = Date.now();
          this.game.turnStartedAt = this.turnStartWall;
        }
        this.game.myTurn = nowMyTurn;
        if (wasMyTurn && !this.game.myTurn) this.fireSecretTrigger('END_MY_TURN');
        this.onChange();
        break;
      }
      case 'gameOver': {
        if (!this.catchup && this.turnStartWall > 0) {
          const dt = Date.now() - this.turnStartWall;
          if (this.game.myTurn) this.myThinkMs += dt;
          else this.oppThinkMs += dt;
          this.turnStartWall = 0;
        }
        this.game.inGame = false;
        this.game.result = ev.result;
        this.game.turnStartedAt = undefined;
        this.myName = ev.myName ?? this.myName;
        this.oppName = ev.oppName ?? this.oppName;
        if (!this.catchup && !this.matchRecorded) {
          this.matchRecorded = true;
          this.onMatch(this.buildMatchRecord(ev.result, ev.turns));
        }
        this.onChange();
        break;
      }
      case 'fatigue':
      case 'zone':
      case 'counts':
      case 'reveal':
      case 'hero':
      case 'attack':
      case 'entityTag': {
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
          // 调度阶段抽牌不计
          if (ev.from === 'DECK' && ev.to === 'HAND' && !ev.duringMulligan && !ev.setupPhase) {
            this.myCardsDrawn++;
          }
          // 品质学习：我的牌带 PREMIUM 标签（金色/钻石/异画）
          if (ev.cardId && ev.premium > 0) this.learnPremium(ev.cardId, ev.premium);
          // 我方已打出：与对手判定一致（手牌→场上/奥秘，含 beingPlayed）
          if (ev.from === 'HAND' && (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET') && ev.cardId) {
            this.myPlayed.set(ev.cardId, (this.myPlayed.get(ev.cardId) ?? 0) + 1);
            const card = this.cardsDb.get(ev.cardId);
            const type = card?.type;
            // 奥秘排除：我打出随从/法术而奥秘未触发
            if (type === 'MINION') this.fireSecretTrigger('MINION_PLAYED');
            else if (type === 'SPELL') this.fireSecretTrigger('SPELL_PLAYED');
            if (type === 'SPELL' && card?.spellSchool) {
              this.mySpellSchools.set(card.spellSchool, (this.mySpellSchools.get(card.spellSchool) ?? 0) + 1);
            }
          }
          if (ev.from === 'PLAY' && ev.to === 'GRAVEYARD' && this.cardsDb.get(ev.cardId)?.type === 'MINION') {
            this.myMinionsDied++;
          }
        } else {
          const played = ev.from === 'HAND' && (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET');
          if (played && ev.cardId) {
            this.oppPlayed.set(ev.cardId, (this.oppPlayed.get(ev.cardId) ?? 0) + 1);
            if (ev.premium > 0) {
              this.oppPremium.set(ev.cardId, Math.max(this.oppPremium.get(ev.cardId) ?? 0, ev.premium));
            }
            this.oppDecRemaining(ev.cardId);
            const card = this.cardsDb.get(ev.cardId);
            if (card?.type === 'SPELL' && card.spellSchool) {
              this.oppSpellSchools.set(card.spellSchool, (this.oppSpellSchools.get(card.spellSchool) ?? 0) + 1);
            }
          }
          // 磨牌 / 抽后揭示 / 从牌库直接打出：离开牌库且已知 cardId
          if (ev.from === 'DECK' && ev.to !== 'DECK' && ev.cardId) {
            this.oppDecRemaining(ev.cardId);
          }
          // 奥秘检测：对手场上出现隐藏的奥秘实体
          if (ev.to === 'SECRET' && !ev.cardId) {
            this.activeSecrets.set(ev.entityId, new Set());
          } else if (ev.from === 'SECRET' && ev.to !== 'SECRET') {
            this.activeSecrets.delete(ev.entityId);
          }
          if (ev.from === 'PLAY' && ev.to === 'GRAVEYARD' && this.cardsDb.get(ev.cardId)?.type === 'MINION') {
            this.oppMinionsDied++;
            this.fireSecretTrigger('OPP_MINION_DIED');
          }
          // 对手手牌逐张追踪
          if (ev.to === 'HAND') {
            const origin =
              ev.duringMulligan || ev.setupPhase ? 'start' : ev.from === 'DECK' ? 'drawn' : 'created';
            this.oppHand.set(ev.entityId, {
              entityId: ev.entityId,
              turn: this.game.turn,
              origin,
              ...(ev.cardId ? { cardId: ev.cardId } : {}),
              ...(ev.creatorCardId ? { creatorCardId: ev.creatorCardId } : {}),
            });
          } else if (ev.from === 'HAND') {
            if (ev.duringMulligan && ev.to === 'DECK') this.mulliganCount++;
            this.oppHand.delete(ev.entityId);
          }
        }
        // 墓地收集（双方）：阵亡 / 被弃 / 被磨
        if (ev.to === 'GRAVEYARD' && ev.cardId) this.collectGrave(mine, ev);
        // 场上持续物：武器 / 任务 / 地标（双方）
        this.trackEffectsZone(ev);
        this.onChange();
        break;
      }
      case 'entityTag': {
        this.applyEffectTag(ev);
        this.onChange();
        break;
      }
      case 'fatigue': {
        this.fatigue.set(ev.playerId, ev.value);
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
      case 'reveal': {
        // 奥秘被揭示（触发/破坏）：从跟踪中移除
        this.activeSecrets.delete(ev.entityId);
        // 对手手牌被明示（如死鱼/展示效果）
        if (ev.controller !== this.myPlayerId && ev.zone === 'HAND' && ev.cardId) {
          const rec = this.oppHand.get(ev.entityId);
          if (rec) rec.cardId = ev.cardId;
        }
        // 品质学习：我的牌被揭示时携带 PREMIUM
        if (ev.controller === this.myPlayerId && ev.cardId && ev.premium > 0) {
          this.learnPremium(ev.cardId, ev.premium);
        }
        this.onChange();
        break;
      }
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
    // 仅 FT_STANDARD 用标准池；FT_WILD/竞技场/未知先用狂野全集（竞技场卡池特殊，暂不单独建模）
    const format = this.game.formatType === 'FT_STANDARD' ? 'standard' : 'wild';
    const pool = klass ? this.cardsDb.secretsOfClass(klass, format) : [];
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

  private collectGrave(
    mine: boolean,
    ev: Extract<PowerEvent, { type: 'zone' }>,
  ): void {
    let kind: GraveKind | null = null;
    if (ev.from === 'PLAY' && this.cardsDb.get(ev.cardId)?.type === 'MINION') {
      kind = 'died';
    } else if (ev.from === 'HAND' && !ev.beingPlayed) {
      kind = 'discarded';
    } else if (ev.from === 'DECK') {
      kind = 'milled';
    }
    if (!kind) return;
    const map = mine ? this.myGrave : this.oppGrave;
    const key = `${ev.cardId}\0${kind}`;
    const cur = map.get(key);
    if (cur) cur.count++;
    else map.set(key, { cardId: ev.cardId, count: 1, kind });
  }

  private sideGraveVM(map: Map<string, GraveEntry>): GraveCardVM[] {
    const list: GraveCardVM[] = [];
    for (const e of map.values()) {
      const card = this.cardsDb.get(e.cardId);
      list.push({
        cardId: e.cardId,
        name: card?.name ?? e.cardId,
        cost: card?.cost ?? 0,
        count: e.count,
        kind: e.kind,
      });
    }
    list.sort(
      (a, b) =>
        GRAVE_KIND_ORDER[a.kind] - GRAVE_KIND_ORDER[b.kind] ||
        a.cost - b.cost ||
        a.name.localeCompare(b.name),
    );
    return list;
  }

  graveVM(): GraveVM | null {
    if (this.myGrave.size === 0 && this.oppGrave.size === 0) return null;
    return {
      mine: this.sideGraveVM(this.myGrave),
      opp: this.sideGraveVM(this.oppGrave),
    };
  }

  countersVM(): CountersVM | null {
    const myFatigue = this.fatigue.get(this.myPlayerId) ?? 0;
    const oppFatigue = this.fatigue.get(this.oppId()) ?? 0;
    const mySpellSchools = schoolsToList(this.mySpellSchools);
    const oppSpellSchools = schoolsToList(this.oppSpellSchools);
    const empty =
      myFatigue === 0 &&
      oppFatigue === 0 &&
      this.myMinionsDied === 0 &&
      this.oppMinionsDied === 0 &&
      mySpellSchools.length === 0 &&
      oppSpellSchools.length === 0 &&
      this.myCardsDrawn === 0;
    if (!this.game.inGame && empty) return null;
    return {
      myFatigue,
      oppFatigue,
      myMinionsDied: this.myMinionsDied,
      oppMinionsDied: this.oppMinionsDied,
      mySpellSchools,
      oppSpellSchools,
      myCardsDrawn: this.myCardsDrawn,
    };
  }

  /** 根据 zone 事件维护武器 / 任务 / 地标 */
  private trackEffectsZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    // 离场：武器 / 地标离开 PLAY
    if (ev.from === 'PLAY' && ev.to !== 'PLAY') {
      const cur = this.effects.get(ev.entityId);
      if (cur && (cur.kind === 'weapon' || cur.kind === 'location')) {
        this.effects.delete(ev.entityId);
      }
    }
    // 离场：任务离开 SECRET（与隐藏奥秘共存：奥秘 cardId 为空，任务有 cardId）
    if (ev.from === 'SECRET' && ev.to !== 'SECRET') {
      const cur = this.effects.get(ev.entityId);
      if (cur?.kind === 'quest') {
        this.effects.delete(ev.entityId);
        this.questTagCache.delete(ev.entityId);
      }
    }

    if (!ev.cardId) return;
    const card = this.cardsDb.get(ev.cardId);

    // 入场：武器 / 地标进入 PLAY
    if (ev.to === 'PLAY') {
      if (card?.type === 'WEAPON') {
        this.effects.set(ev.entityId, {
          entityId: ev.entityId,
          cardId: ev.cardId,
          controller: ev.controller,
          kind: 'weapon',
        });
      } else if (card?.type === 'LOCATION') {
        this.effects.set(ev.entityId, {
          entityId: ev.entityId,
          cardId: ev.cardId,
          controller: ev.controller,
          kind: 'location',
        });
      }
    }

    // 入场：任务进入 SECRET（mechanics 含 QUEST / QUESTLINE / SIDEQUEST）
    if (ev.to === 'SECRET' && card?.mechanics?.some((m) => QUEST_MECHANICS.has(m))) {
      const cached = this.questTagCache.get(ev.entityId);
      this.effects.set(ev.entityId, {
        entityId: ev.entityId,
        cardId: ev.cardId,
        controller: ev.controller,
        kind: 'quest',
        progress: cached?.progress,
        total: cached?.total,
      });
    }
  }

  /** 应用 QUEST_PROGRESS / QUEST_PROGRESS_TOTAL */
  private applyEffectTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    const cached = this.questTagCache.get(ev.entityId) ?? {};
    if (ev.tag === 'QUEST_PROGRESS') cached.progress = ev.value;
    else if (ev.tag === 'QUEST_PROGRESS_TOTAL') cached.total = ev.value;
    else return;
    this.questTagCache.set(ev.entityId, cached);

    const entry = this.effects.get(ev.entityId);
    if (entry?.kind === 'quest') {
      if (cached.progress != null) entry.progress = cached.progress;
      if (cached.total != null) entry.total = cached.total;
      if (ev.cardId) entry.cardId = ev.cardId;
    }
  }

  effectsVM(): EffectsVM | null {
    if (this.effects.size === 0) return null;
    const mine: EffectVM[] = [];
    const opp: EffectVM[] = [];
    for (const e of this.effects.values()) {
      const card = this.cardsDb.get(e.cardId);
      const vm: EffectVM = {
        cardId: e.cardId,
        name: card?.name ?? e.cardId,
        cost: card?.cost ?? 0,
        kind: e.kind,
      };
      if (e.kind === 'quest') {
        vm.progress = e.progress ?? 0;
        vm.total = e.total ?? 0;
      }
      if (e.controller === this.myPlayerId) mine.push(vm);
      else opp.push(vm);
    }
    const sortFn = (a: EffectVM, b: EffectVM) =>
      EFFECT_KIND_ORDER[a.kind] - EFFECT_KIND_ORDER[b.kind] || a.cost - b.cost || a.name.localeCompare(b.name);
    mine.sort(sortFn);
    opp.sort(sortFn);
    if (mine.length === 0 && opp.length === 0) return null;
    return { mine, opp };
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

  /** 对手卡组条目查找：优先 dbfId，变体按名字兜底 */
  private oppDbfOf(cardId: string): number | null {
    if (!cardId || !this.oppDeckImported) return null;
    const card = this.cardsDb.get(cardId);
    if (card?.dbfId && this.oppEntries.has(card.dbfId)) return card.dbfId;
    if (card) {
      for (const [dbf] of this.oppEntries) {
        const c = this.cardsDb.getByDbf(dbf);
        if (c && c.name === card.name) return dbf;
      }
    }
    return null;
  }

  private oppDecRemaining(cardId: string): void {
    const dbf = this.oppDbfOf(cardId);
    if (dbf == null) return;
    const e = this.oppEntries.get(dbf)!;
    if (e.remaining > 0) e.remaining--;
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

  /** 学习我方卡牌品质并持久化（金色/钻石/异画） */
  private learnPremium(cardId: string, premium: number): void {
    const dbf = this.dbfOf(cardId);
    if (dbf == null) return;
    const entry = this.entries.get(dbf)!;
    if ((entry.premium ?? 0) < premium) entry.premium = premium;
    this.quality.set(this.activeQualityKey, dbf, premium);
  }

  private applyActiveDeck(): void {
    const auto = this.autoCandidate();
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
    if (!code) {
      this.activeQualityKey = '';
      return;
    }
    this.activeQualityKey =
      source === 'auto' && auto?.deckId ? `id:${auto.deckId}` : `code:${code}`;
    try {
      const def = decodeDeckstring(code);
      for (const [dbf, count] of def.cards) {
        const cur = this.entries.get(dbf);
        if (cur) cur.initial += count, (cur.remaining += count);
        else this.entries.set(dbf, { dbfId: dbf, initial: count, remaining: count });
      }
      // 套用已学习到的品质档案（金色/钻石/异画）
      const stored = this.quality.get(this.activeQualityKey);
      if (stored) {
        for (const [dbfStr, premium] of Object.entries(stored)) {
          const e = this.entries.get(Number(dbfStr));
          if (e) e.premium = premium;
        }
      }
    } catch {
      this.activeCode = null;
      this.activeSource = 'none';
      this.activeQualityKey = '';
    }
  }

  /** 把已打牌 Map 转成战绩条目（name 在记录时刻从卡库补齐） */
  private playedList(map: Map<string, number>): { cardId: string; name: string; count: number }[] {
    const list = [...map.entries()].map(([cardId, count]) => {
      const card = this.cardsDb.get(cardId);
      return {
        cardId,
        name: card?.name ?? cardId,
        count,
      };
    });
    // count 降序，同 count 按费用再按名
    list.sort((a, b) => {
      if (b.count !== a.count) return b.count - a.count;
      const ca = this.cardsDb.get(a.cardId)?.cost ?? 0;
      const cb = this.cardsDb.get(b.cardId)?.cost ?? 0;
      return ca - cb || a.name.localeCompare(b.name);
    });
    return list;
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
      myPlayed: this.playedList(this.myPlayed),
      oppPlayed: this.playedList(this.oppPlayed),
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
        premium: e.premium,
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
      return {
        cardId,
        name: card?.name ?? cardId,
        cost: card?.cost ?? 0,
        count,
        premium: this.oppPremium.get(cardId),
      };
    });
    played.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    const hand = [...this.oppHand.values()].map((rec) => {
      const vm: OppHandCardVM = { turn: rec.turn, origin: rec.origin };
      if (rec.cardId) {
        vm.cardId = rec.cardId;
        const card = this.cardsDb.get(rec.cardId);
        if (card) {
          vm.name = card.name;
          vm.cost = card.cost;
        }
      }
      if (rec.creatorCardId) {
        vm.creatorCardId = rec.creatorCardId;
        vm.creatorName = this.cardsDb.get(rec.creatorCardId)?.name;
      }
      return vm;
    });
    const deck: CardVM[] = [];
    if (this.oppDeckImported) {
      for (const e of this.oppEntries.values()) {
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
      deck.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    }
    const heroCard = this.heroes.get(this.oppId());
    const klass = heroCard ? this.cardsDb.classOf(heroCard) : undefined;
    const lang = this.getSettings().lang.toLowerCase().startsWith('zh') ? 'zh' : 'en';
    const archetype =
      this.archetypes?.match(klass, [...this.oppPlayed.keys()], lang) ?? undefined;
    return {
      klass,
      name: this.oppName,
      handSize: this.counts.oppHand,
      deckCount: this.counts.oppDeck,
      played,
      hand,
      mulliganCount: this.mulliganCount,
      deck,
      deckImported: this.oppDeckImported,
      ...(archetype ? { archetype } : {}),
    };
  }

  gameVM(): GameVM {
    return {
      ...this.game,
      myClass: this.classOfPlayer(this.myPlayerId),
      turnStartedAt: this.game.inGame && this.turnStartWall > 0 ? this.turnStartWall : undefined,
      myThinkSec: Math.floor(this.myThinkMs / 1000),
      oppThinkSec: Math.floor(this.oppThinkMs / 1000),
    };
  }
}
