import { simulateBattle, type SimMinion } from './bgSim';
import { simulateBattlePro } from './bgSimPro';
import type { ArchetypeDb } from './archetypes';
import { CardsDb, type CardData } from './cards';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { DecksLogParser } from './hs/decksLog';
import { LoadingScreenParser } from './hs/loadingScreen';
import { PowerLogParser, PowerEvent } from './hs/powerLog';
import { POOL_RULES, type PoolKind } from './hs/poolRules';
import { normalizeSecretId, SecretTrigger, secretsEliminatedBy } from './hs/secrets';
import { QualityStore } from './quality';
import type {
  AppSettings,
  BgBoardCardVM,
  BgHeroVM,
  BgPoolVM,
  BgVM,
  CardVM,
  CountersVM,
  CreatedCardVM,
  DeckVM,
  EffectVM,
  EffectsVM,
  GameVM,
  GraveCardVM,
  GravePoolBadgeVM,
  GravePoolsVM,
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

/** 战棋单次阵容快照（内部；含战斗属性） */
interface BgBoardSnap {
  turn: number;
  cards: BgBoardCardVM[];
}

/** 战棋随从战斗标签缓存（entityId → 实时 tag） */
interface BgMinionCombat {
  atk: number;
  /** HEALTH 最大值 */
  health: number;
  /** DAMAGE 已受伤，有效生命 = health - damage */
  damage: number;
  taunt?: boolean;
  divineShield?: boolean;
  poisonous?: boolean;
  windfury?: boolean;
  reborn?: boolean;
}

/** 战棋英雄内部状态 */
interface BgHeroEntry {
  entityId: number;
  playerId: number;
  heroCardId: string;
  health: number;
  armor: number;
  damage: number;
  techLevel?: number;
  place?: number;
  isNextOpponent?: boolean;
  lastBoard?: BgBoardCardVM[];
  /** 交手阵容历史；同 turn 覆盖；最多保留最近 6 条 */
  boards?: BgBoardSnap[];
  /** 该英雄已获得的饰品（entityId 去重） */
  trinkets?: { entityId: number; cardId: string }[];
}

/** 每英雄 boards 历史上限 */
const BG_BOARDS_MAX = 6;

const GRAVE_KIND_ORDER: Record<GraveKind, number> = { died: 0, discarded: 1, milled: 2 };
const EFFECT_KIND_ORDER: Record<EffectEntry['kind'], number> = { weapon: 0, quest: 1, location: 2 };
const QUEST_MECHANICS = new Set(['QUEST', 'QUESTLINE', 'SIDEQUEST']);

/**
 * 是否战棋异常卡。真实数据：type=BATTLEGROUND_ANOMALY，id 形如 BG27_Anomaly_000。
 * 有 type 时以卡库为准；无卡数据时用 id 启发式（排除 _e 附魔）。
 */
function isBgAnomalyCard(card: CardData | undefined, cardId: string): boolean {
  if (!cardId) return false;
  if (card?.type === 'BATTLEGROUND_ANOMALY') return true;
  if (card?.type) return false;
  return /^(?:BG\d+|BGDUO)_Anomaly_\d+$/i.test(cardId);
}

/**
 * 是否战棋饰品卡。真实数据：type=BATTLEGROUND_TRINKET，
 * id 形如 BG30_MagicItem_301 / BG30_Trinket_xxx（无 BGT_ 前缀）。
 */
function isBgTrinketCard(card: CardData | undefined, cardId: string): boolean {
  if (!cardId) return false;
  if (card?.type === 'BATTLEGROUND_TRINKET') return true;
  if (card?.type) return false;
  return /_(?:MagicItem|Trinket)_/i.test(cardId);
}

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
  /** 对手衍生/召唤进场的牌（非从手牌打出：token/复活/从牌库拉出）：cardId → 计数与创建者 */
  private oppSummoned = new Map<string, { count: number; creatorCardId?: string }>();
  /** 实体区内位置（ZONE_POSITION）：手牌标记条按实际左右顺序排列用 */
  private entityPos = new Map<number, number>();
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
  /** 备牌区（乐队经理 ETC / 千变机甲）：owner dbfId → (card dbfId → count) */
  private sideboards = new Map<number, Map<number, number>>();
  /**
   * 我方手牌中"获得"的牌，供动态受影响牌提示：entityId → { cardId, foreign }。
   * foreign=true 表示从牌库抽到但不在卡组码内（裂魂者的敌方复制，来源确定）。
   */
  private myHandGained = new Map<number, { cardId: string; foreign: boolean }>();
  /**
   * 隐藏离库挂账：实体离开牌库时身份未知（日志先移区、后在独立 SHOW 块揭示），
   * 等 reveal 事件到达再按身份扣减对应卡组条目。entityId → 来源方。
   */
  private pendingDeckExit = new Map<number, { mine: boolean }>();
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

  /** 是否酒馆战棋对局 */
  private bgMode = false;
  /** 战棋英雄：entityId → 状态 */
  private heroesBg = new Map<number, BgHeroEntry>();
  /** playerId → 英雄 entityId（PLAYER_* tag 挂在玩家实体上） */
  private bgPlayerHero = new Map<number, number>();
  /** 我方主英雄 entityId（避免重复注册） */
  private bgMyHeroEid = 0;
  /** NEXT_OPPONENT_PLAYER_ID 原始值（对手 playerId） */
  private bgNextOppPid = 0;
  /**
   * 上次交手阵容缓冲。战斗开始时清空；对手随从入 PLAY 时追加。
   * 归属：优先挂到 isNextOpponent 英雄，否则挂 controller 对应英雄，再否则全局槽。
   */
  private bgBoardBuf: BgBoardCardVM[] = [];
  private bgBoardCollecting = false;
  /** 本轮战斗快照所属回合（begin 时冻结，避免 commit 时 TURN 已前进） */
  private bgBoardSnapTurn = 0;
  private bgLastBoardGlobal: BgBoardCardVM[] = [];
  /** 无归属英雄时的交手历史（与 bgLastBoardGlobal 同步） */
  private bgBoardsGlobal: BgBoardSnap[] = [];
  /** 我方场上随从：entityId → 卡面信息（进 PLAY 加、出 PLAY 删） */
  private bgMyPlayMinions = new Map<number, { cardId: string; name: string; cost: number }>();
  /** 战棋随从战斗属性（双方；随 entityTag 更新） */
  private bgMinionCombat = new Map<number, BgMinionCombat>();
  /** 战斗开始时我方阵容快照 */
  private myCombatBoard: BgBoardSnap | null = null;
  /** 本地战斗模拟胜率（百分比）；无数据或关闭设置为 null */
  private bgSimResult: {
    win: number;
    tie: number;
    loss: number;
    engine?: 'pro' | 'basic';
  } | null = null;
  /** 最近一次模拟使用的酒馆等级 */
  private bgSimTiers: { mine: number; opp: number } | null = null;
  /** 异步 pro 模拟序号：过期结果丢弃 */
  private bgSimProSeq = 0;
  /** 本局异常 cardId（一局通常 0~1，偶发两个时保留先见到的） */
  private bgAnomalyCardId: string | null = null;
  /** 我方饰品：entityId → cardId（去重） */
  private bgMyTrinkets = new Map<number, string>();
  /**
   * 本局已见随从种族。日志无可靠「本局可用种族」GameEntity tag 可解析时，
   * 用本局出现过的随从 races 渐进推导（近似，非开局权威列表）。
   */
  private bgSeenRaces = new Set<string>();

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
  /** 对局结束后自动清空残留的延迟（结果先展示片刻）；测试可调小 */
  postGameClearMs = 10000;
  private postGameTimer: ReturnType<typeof setTimeout> | null = null;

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
    // 追赶解析结束时：已离开对局场景，或重放出的对局已结束（结算画面/停留期）→ 清残留
    if (catchup && ((this.scene && this.scene !== 'GAMEPLAY') || (!this.game.inGame && this.game.result))) {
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
    if (this.postGameTimer) {
      clearTimeout(this.postGameTimer);
      this.postGameTimer = null;
    }
    this.myPlayerId = 0;
    this.pending = [];
    this.created.clear();
    this.myPlayed.clear();
    this.oppPlayed.clear();
    this.oppPremium.clear();
    this.oppSummoned.clear();
    this.entityPos.clear();
    this.oppEntries.clear();
    this.oppDeckImported = false;
    this.oppHand.clear();
    this.mulliganCount = 0;
    this.myHandGained.clear();
    this.pendingDeckExit.clear();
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
    this.resetBg();
    this.applyActiveDeck();
  }

  private resetBg(): void {
    this.bgMode = false;
    this.heroesBg.clear();
    this.bgPlayerHero.clear();
    this.bgMyHeroEid = 0;
    this.bgNextOppPid = 0;
    this.bgBoardBuf = [];
    this.bgBoardCollecting = false;
    this.bgBoardSnapTurn = 0;
    this.bgLastBoardGlobal = [];
    this.bgBoardsGlobal = [];
    this.bgMyPlayMinions.clear();
    this.bgMinionCombat.clear();
    this.myCombatBoard = null;
    this.bgSimResult = null;
    this.bgSimTiers = null;
    this.bgAnomalyCardId = null;
    this.bgMyTrinkets.clear();
    this.bgSeenRaces.clear();
  }

  private isBattlegroundsType(gt?: string): boolean {
    return gt === 'GT_BATTLEGROUNDS' || gt === 'GT_BATTLEGROUNDS_FRIENDLY';
  }

  /** cardId 是否像战棋英雄（排除 BG22_xxx 等随从 id） */
  private looksLikeBgHero(cardId: string): boolean {
    if (!cardId) return false;
    // 明确英雄：BaconShop 英雄 / 含 _HERO_ 段 / BGDUO 英雄
    if (cardId.startsWith('TB_BaconShop_HERO') || cardId.startsWith('TB_BaconShopBob')) return true;
    if (cardId.includes('_HERO_') || /_HERO\d*$/.test(cardId)) return true;
    if (cardId.startsWith('BGDUO_HERO') || cardId.startsWith('BG_Hero')) return true;
    return false;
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
        if (this.isBattlegroundsType(ev.gameType)) this.bgMode = true;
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
        // 战棋：我方回合结束 → 进入对战阶段，开始收集对手场上随从快照
        if (this.bgMode && wasMyTurn && !nowMyTurn) this.beginBgBoardSnap();
        // 战棋：我方回合开始 → 结束收集，把缓冲提交到交手英雄 / 全局槽
        if (this.bgMode && !wasMyTurn && nowMyTurn) this.commitBgBoardSnap();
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
        // 结果展示片刻后自动清空残留（不等回主菜单的场景切换）
        if (!this.catchup) {
          if (this.postGameTimer) clearTimeout(this.postGameTimer);
          this.postGameTimer = setTimeout(() => {
            this.postGameTimer = null;
            if (!this.game.inGame && this.game.result) {
              this.resetAfterGame();
              this.onChange();
            }
          }, this.postGameClearMs);
        }
        this.onChange();
        break;
      }
      case 'fatigue':
      case 'zone':
      case 'controlChange':
      case 'creatorUpdate':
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
        // 移动前的控制者：换控+换区同块发生时与 controller 不同（如"洗进对手牌库"）
        const fromCtrl = ev.fromController ?? ev.controller;
        const fromMine = fromCtrl === this.myPlayerId;
        // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 指向 JAIL_430：即使与卡组同名也不算卡组牌
        const azCopy = this.isAzalinaCopy(ev.creatorCardId, ev.creatorDbfId);
        // 开局发牌阶段生成的牌库不计（以卡组码为准）；
        // 例外：裂魂者的敌方复制就是在开局阶段带完整身份创建的，须计入"获得的牌"
        if (ev.setupPhase && ev.to === 'DECK' && ev.from === 'CREATED' && !azCopy) return;

        /* ---- 来源方结算（按移动前控制者分边） ---- */
        if (ev.from === 'DECK' && ev.to !== 'DECK') {
          if (!ev.cardId) {
            // 身份未知（日志先移区、后揭示）：挂账，等 reveal 到达再扣
            this.pendingDeckExit.set(ev.entityId, { mine: fromMine });
          } else if (fromMine) {
            if (azCopy) this.decCreatedOnly(ev.cardId);
            else this.decRemaining(ev.cardId);
          } else {
            // 对手的牌离开其牌库：磨牌 / 抽后揭示 / 从牌库直接打出 / 被我方拉走
            this.oppDecRemaining(ev.cardId);
          }
        }
        // 隐藏挂账的实体又回到牌库：销账（净变化为零）
        if (ev.to === 'DECK') this.pendingDeckExit.delete(ev.entityId);
        if (ev.from === 'HAND' && ev.to !== 'HAND') {
          if (fromMine) {
            this.myHandGained.delete(ev.entityId);
          } else {
            if (ev.duringMulligan && ev.to === 'DECK') this.mulliganCount++;
            this.oppHand.delete(ev.entityId);
          }
        }

        /* ---- 去向方结算（按移动后控制者分边） ---- */
        if (mine) {
          if (ev.to === 'DECK' && ev.from !== 'DECK') {
            // 自己的手牌洗回恢复计数；获得的牌（复制/他人的牌/裂魂者复制）记入"获得"
            if (ev.from === 'HAND' && fromMine && !azCopy) this.incRemaining(ev.cardId);
            else this.incCreated(ev.cardId);
          }
          // 调度阶段抽牌不计；从对手牌库拉来的不算"抽牌"
          if (ev.from === 'DECK' && ev.to === 'HAND' && fromMine && !ev.duringMulligan && !ev.setupPhase) {
            this.myCardsDrawn++;
          }
          // 我方手牌"获得"跟踪：非本人牌库抽牌入手（发现/偷取/复制/从对手牌库拉取），
          // 以及从本人牌库抽到但不在卡组码内的牌；裂魂者复制在起手/调度阶段也标记
          if (ev.to === 'HAND' && ev.cardId && (azCopy || (!ev.setupPhase && !ev.duringMulligan))) {
            const ownDraw = ev.from === 'DECK' && fromMine;
            const foreign = azCopy || (ownDraw && this.dbfOf(ev.cardId) == null);
            if (!ownDraw || foreign) this.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign });
          }
          // 品质学习：我的牌带 PREMIUM 标签（金色/钻石/异画）
          if (ev.cardId && ev.premium > 0) this.learnPremium(ev.cardId, ev.premium);
          // 我方已打出：从我方手牌打出到场上/奥秘（含 beingPlayed）
          if (
            fromMine &&
            ev.from === 'HAND' &&
            (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET') &&
            ev.cardId
          ) {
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
          const played =
            !fromMine && ev.from === 'HAND' && (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET');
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
          // 衍生/召唤进场提醒：非从手牌打出的入场（token 生成、复活、从牌库拉出）
          if (
            ev.to === 'PLAY' &&
            ev.from !== 'HAND' &&
            ev.from !== 'PLAY' &&
            ev.cardId &&
            !ev.setupPhase &&
            !this.bgMode
          ) {
            const t = this.cardsDb.get(ev.cardId)?.type;
            if (t === 'MINION' || t === 'WEAPON' || t === 'LOCATION' || t === undefined) {
              const cur = this.oppSummoned.get(ev.cardId);
              if (cur) {
                cur.count++;
                if (!cur.creatorCardId && ev.creatorCardId) cur.creatorCardId = ev.creatorCardId;
              } else {
                this.oppSummoned.set(ev.cardId, {
                  count: 1,
                  ...(ev.creatorCardId ? { creatorCardId: ev.creatorCardId } : {}),
                });
              }
            }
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
          // 对手手牌逐张追踪（入手）
          if (ev.to === 'HAND') {
            const origin =
              ev.duringMulligan || ev.setupPhase ? 'start' : ev.from === 'DECK' && !fromMine ? 'drawn' : 'created';
            this.oppHand.set(ev.entityId, {
              entityId: ev.entityId,
              turn: this.game.turn,
              origin,
              ...(ev.cardId ? { cardId: ev.cardId } : {}),
              ...(ev.creatorCardId ? { creatorCardId: ev.creatorCardId } : {}),
            });
          }
        }
        // 墓地收集（双方）：阵亡 / 被弃 / 被磨
        if (ev.to === 'GRAVEYARD' && ev.cardId) this.collectGrave(mine, ev);
        // 场上持续物：武器 / 任务 / 地标（双方）
        this.trackEffectsZone(ev);
        // 酒馆战棋：英雄注册 + 对手阵容快照
        if (this.bgMode) this.trackBgZone(ev);
        // 环境信息：异常可能出现在 GameType 之前，故不依赖 bgMode 门闩
        this.trackBgEnvZone(ev);
        this.onChange();
        break;
      }
      case 'controlChange': {
        // 控制权变更（精神控制/偷手牌/换手牌/换库），zone 未变
        const toMe = ev.toController === this.myPlayerId;
        const fromMe = ev.fromController === this.myPlayerId;
        if (ev.zone === 'HAND') {
          if (toMe) {
            // 对手手牌被偷/换到我手：从对手手牌移除，计入我方"获得"
            this.oppHand.delete(ev.entityId);
            if (ev.cardId) this.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign: false });
          } else if (fromMe) {
            // 我的手牌被偷/换到对手手：反向登记
            this.myHandGained.delete(ev.entityId);
            this.oppHand.set(ev.entityId, {
              entityId: ev.entityId,
              turn: this.game.turn,
              origin: 'created',
              ...(ev.cardId ? { cardId: ev.cardId } : {}),
            });
          }
        } else if (ev.zone === 'DECK') {
          // 换库（如旧版伊露希亚）通常成对且临时：不动逐张模型，
          // 实时计数由随后的 counts 事件刷新，"未知牌"行自动吸收差额。
          // 对手牌库的牌被永久转到我方：从对手牌库推算中扣除
          if (!fromMe && toMe && ev.cardId) this.oppDecRemaining(ev.cardId);
        } else if (ev.zone === 'PLAY') {
          // 精神控制类：场上持续物（武器/地标）换边
          const eff = this.effects.get(ev.entityId);
          if (eff) eff.controller = ev.toController;
        }
        this.onChange();
        break;
      }
      case 'creatorUpdate': {
        // 创建者信息后补：对手手牌衍生牌的「由 X 生成」标记与可能池
        // （不改 origin：抽到的复制类牌来源仍是 drawn，标记独立于来源）
        const cc =
          ev.creatorCardId ??
          (ev.creatorDbfId ? this.cardsDb.getByDbf(ev.creatorDbfId)?.id : undefined);
        if (cc) {
          const rec = this.oppHand.get(ev.entityId);
          if (rec && !rec.creatorCardId) {
            rec.creatorCardId = cc;
            this.onChange();
          }
        }
        break;
      }
      case 'entityTag': {
        if (ev.tag === 'ZONE_POSITION') {
          this.entityPos.set(ev.entityId, ev.value);
          this.onChange();
          break;
        }
        if (this.bgMode) this.applyBgTag(ev);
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
        // 我方牌库内的牌被揭示（探底/裂魂者的敌方复制等）：不在卡组码内、
        // 或创建者为裂魂者（镜像内战同名也算）的记入"获得的牌"。
        // 若此前作为隐藏洗入计过 '?'，先转正（'?' 减一）避免重复计数。
        if (
          ev.controller === this.myPlayerId &&
          ev.zone === 'DECK' &&
          ev.cardId &&
          (this.isAzalinaCopy(undefined, ev.creatorDbfId) || this.dbfOf(ev.cardId) == null)
        ) {
          const unk = this.created.get('?') ?? 0;
          if (unk > 0) this.created.set('?', unk - 1);
          this.incCreated(ev.cardId);
        }
        // 对手手牌被明示（如死鱼/展示效果）；顺带补录创建者信息
        if (ev.controller !== this.myPlayerId && ev.zone === 'HAND' && ev.cardId) {
          const rec = this.oppHand.get(ev.entityId);
          if (rec) {
            rec.cardId = ev.cardId;
            if (!rec.creatorCardId) {
              const cc =
                ev.creatorCardId ??
                (ev.creatorDbfId ? this.cardsDb.getByDbf(ev.creatorDbfId)?.id : undefined);
              if (cc) rec.creatorCardId = cc;
            }
          }
        }
        // 我方手牌变形（狂欢混合怪/微调师等 CHANGE_ENTITY）：同步获得牌的最新身份
        if (ev.controller === this.myPlayerId && ev.zone === 'HAND' && ev.cardId) {
          const gained = this.myHandGained.get(ev.entityId);
          if (gained) gained.cardId = ev.cardId;
        }
        // 隐藏离库的挂账实体现在揭示了身份：补记扣减
        const px = this.pendingDeckExit.get(ev.entityId);
        if (px && ev.cardId) {
          this.pendingDeckExit.delete(ev.entityId);
          const az = this.isAzalinaCopy(undefined, ev.creatorDbfId);
          if (px.mine) {
            if (az) this.decCreatedOnly(ev.cardId);
            else this.decRemaining(ev.cardId);
            // 补记"获得"标记（抽到手的裂魂者复制 / 不在卡组码内的牌）
            if (ev.zone === 'HAND' && ev.controller === this.myPlayerId) {
              const foreign = az || this.dbfOf(ev.cardId) == null;
              if (foreign) this.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign });
            }
          } else {
            this.oppDecRemaining(ev.cardId);
          }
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

  /**
   * 我方墓地机制池：仅 kind='died' 的随从，按 filter 筛选。
   * 返回 CardData 列表（按费用/名排序；同 id 多死一次仍只出现一次）。
   */
  private mechanicPoolCards(filter: (card: CardData) => boolean): CardData[] {
    const seen = new Set<string>();
    const cards: CardData[] = [];
    for (const e of this.myGrave.values()) {
      if (e.kind !== 'died') continue;
      if (seen.has(e.cardId)) continue;
      const card = this.cardsDb.get(e.cardId);
      if (!card || card.type !== 'MINION') continue;
      if (!filter(card)) continue;
      seen.add(e.cardId);
      cards.push(card);
    }
    cards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    return cards;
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

  private poolByKind(kind: PoolKind): CardData[] {
    if (kind === 'resurrect') return this.resurrectPool();
    if (kind === 'deathrattle') return this.deathrattlePool();
    return this.murlocPool();
  }

  /** 徽章：数量按死亡次数累加；names 取费用序前几张 */
  private poolBadge(cards: CardData[], titleLimit = 5): GravePoolBadgeVM {
    let count = 0;
    for (const c of cards) {
      const e = this.myGrave.get(`${c.id}\0died`);
      count += e?.count ?? 1;
    }
    return {
      count,
      names: cards.slice(0, titleLimit).map((c) => c.name),
    };
  }

  private myPoolsVM(): GravePoolsVM | undefined {
    const resurrect = this.poolBadge(this.resurrectPool());
    const deathrattle = this.poolBadge(this.deathrattlePool());
    const murloc = this.poolBadge(this.murlocPool());
    if (resurrect.count === 0 && deathrattle.count === 0 && murloc.count === 0) return undefined;
    return { resurrect, deathrattle, murloc };
  }

  graveVM(): GraveVM | null {
    if (this.myGrave.size === 0 && this.oppGrave.size === 0) return null;
    const pools = this.myPoolsVM();
    return {
      mine: this.sideGraveVM(this.myGrave),
      opp: this.sideGraveVM(this.oppGrave),
      ...(pools ? { pools } : {}),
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

  /** 注册 / 更新战棋英雄；跳过我方主英雄重复实体 */
  private ensureBgHero(entityId: number, cardId: string, playerId: number): BgHeroEntry | null {
    if (!entityId) return null;
    const existing = this.heroesBg.get(entityId);
    if (existing) {
      if (cardId && !existing.heroCardId) existing.heroCardId = cardId;
      if (playerId && !existing.playerId) {
        existing.playerId = playerId;
        this.bgPlayerHero.set(playerId, entityId);
      }
      return existing;
    }
    // 我方已有主英雄时，同 playerId 的后续 HERO 视为重复（如切换皮肤），跳过
    if (playerId && playerId === this.myPlayerId && this.bgMyHeroEid && this.bgMyHeroEid !== entityId) {
      return null;
    }
    const entry: BgHeroEntry = {
      entityId,
      playerId,
      heroCardId: cardId,
      health: 0,
      armor: 0,
      damage: 0,
      isNextOpponent: playerId > 0 && playerId === this.bgNextOppPid,
    };
    this.heroesBg.set(entityId, entry);
    if (playerId) this.bgPlayerHero.set(playerId, entityId);
    if (playerId === this.myPlayerId && !this.bgMyHeroEid) this.bgMyHeroEid = entityId;
    return entry;
  }

  private beginBgBoardSnap(): void {
    this.bgBoardBuf = [];
    this.bgBoardCollecting = true;
    // 冻结战斗回合号：commit 时 TURN 可能已前进
    this.bgBoardSnapTurn = this.game.turn;
    // 战斗开始：同步快照我方场上随从
    this.snapshotMyCombatBoard();
  }

  /** 从战斗标签缓存组装阵容随从条目 */
  private makeBgBoardCard(
    entityId: number,
    cardId: string,
    name: string,
    cost: number,
  ): BgBoardCardVM {
    const st = this.bgMinionCombat.get(entityId);
    const maxHp = st?.health ?? 0;
    const dmg = st?.damage ?? 0;
    const card: BgBoardCardVM = {
      cardId,
      name,
      cost,
      atk: st?.atk ?? 0,
      health: Math.max(0, maxHp - dmg),
    };
    if (st?.taunt) card.taunt = true;
    if (st?.divineShield) card.divineShield = true;
    if (st?.poisonous) card.poisonous = true;
    if (st?.windfury) card.windfury = true;
    if (st?.reborn) card.reborn = true;
    return card;
  }

  /** 把当前我方 PLAY 区随从复制为 myCombatBoard */
  private snapshotMyCombatBoard(): void {
    const cards: BgBoardCardVM[] = [];
    for (const [eid, info] of this.bgMyPlayMinions) {
      cards.push(this.makeBgBoardCard(eid, info.cardId, info.name, info.cost));
    }
    this.myCombatBoard = {
      turn: this.bgBoardSnapTurn || this.game.turn,
      cards,
    };
  }

  /** 同 turn 覆盖写入；超出上限丢弃最旧 */
  private appendBoardsHistory(list: BgBoardSnap[], cards: BgBoardCardVM[]): void {
    const turn = this.bgBoardSnapTurn || this.game.turn;
    const entry: BgBoardSnap = { turn, cards: cards.map((c) => ({ ...c })) };
    const idx = list.findIndex((b) => b.turn === turn);
    if (idx >= 0) list[idx] = entry;
    else list.push(entry);
    while (list.length > BG_BOARDS_MAX) list.shift();
  }

  /** 归属成功：更新 lastBoard + boards 历史 */
  private applyBgBoardSnap(snap: BgBoardCardVM[]): void {
    if (snap.length === 0) return;
    let target = [...this.heroesBg.values()].find((h) => h.isNextOpponent);
    if (!target && this.bgNextOppPid) {
      const eid = this.bgPlayerHero.get(this.bgNextOppPid);
      if (eid) target = this.heroesBg.get(eid);
    }
    if (target) {
      target.lastBoard = snap;
      if (!target.boards) target.boards = [];
      this.appendBoardsHistory(target.boards, snap);
    } else {
      this.bgLastBoardGlobal = snap;
      this.appendBoardsHistory(this.bgBoardsGlobal, snap);
    }
    this.refreshBgSim();
  }

  private commitBgBoardSnap(): void {
    if (!this.bgBoardCollecting && this.bgBoardBuf.length === 0) return;
    this.bgBoardCollecting = false;
    if (this.bgBoardBuf.length === 0) return;
    const snap = this.bgBoardBuf.slice();
    this.bgBoardBuf = [];
    this.applyBgBoardSnap(snap);
  }

  private attachBgBoardLive(): void {
    const snap = this.bgBoardBuf.slice();
    if (snap.length === 0) return;
    this.applyBgBoardSnap(snap);
  }

  /** 我方/对手酒馆等级（缺省 1） */
  private bgTechLevelForPlayer(playerId: number): number {
    const eid = this.bgPlayerHero.get(playerId);
    const h = eid ? this.heroesBg.get(eid) : undefined;
    return h?.techLevel && h.techLevel > 0 ? h.techLevel : 1;
  }

  private latestOppBoardCards(): BgBoardCardVM[] | null {
    const next = [...this.heroesBg.values()].find((h) => h.isNextOpponent);
    if (next?.lastBoard?.length) return next.lastBoard;
    if (next?.boards?.length) {
      const latest = [...next.boards].sort((a, b) => b.turn - a.turn)[0];
      if (latest?.cards.length) return latest.cards;
    }
    for (const h of this.heroesBg.values()) {
      if (h.lastBoard?.length) return h.lastBoard;
    }
    if (this.bgLastBoardGlobal.length) return this.bgLastBoardGlobal;
    return null;
  }

  private cardToSim(c: BgBoardCardVM): SimMinion {
    const s: SimMinion = {
      cardId: c.cardId,
      atk: c.atk ?? 0,
      health: c.health ?? 0,
      cost: c.cost,
    };
    if (c.taunt) s.taunt = true;
    if (c.divineShield) s.divineShield = true;
    if (c.poisonous) s.poisonous = true;
    if (c.windfury) s.windfury = true;
    if (c.reborn) s.reborn = true;
    return s;
  }

  /**
   * 双方阵容就绪且 showBgSim 时跑本地模拟，写入百分比胜率。
   * 先同步 basic 兜底，再异步 Firestone pro 覆盖；悬浮层「重摆」走 IPC。
   */
  private refreshBgSim(): void {
    if (!this.bgMode || this.getSettings().showBgSim === false) {
      this.bgSimProSeq++;
      this.bgSimResult = null;
      this.bgSimTiers = null;
      return;
    }
    const mineCards = this.myCombatBoard?.cards;
    const oppCards = this.latestOppBoardCards();
    if (!mineCards?.length || !oppCards?.length) {
      this.bgSimProSeq++;
      this.bgSimResult = null;
      this.bgSimTiers = null;
      return;
    }
    const myTier = this.bgTechLevelForPlayer(this.myPlayerId);
    const oppPid = this.bgNextOppPid || 0;
    const oppTier = oppPid ? this.bgTechLevelForPlayer(oppPid) : 1;
    this.bgSimTiers = { mine: myTier, opp: oppTier };
    const mine = mineCards.map((c) => this.cardToSim(c));
    const opp = oppCards.map((c) => this.cardToSim(c));
    const basic = simulateBattle(mine, opp, myTier, oppTier);
    const pct = (n: number, iters: number) => Math.round((n / iters) * 100);
    this.bgSimResult = {
      win: pct(basic.win, basic.iterations),
      tie: pct(basic.tie, basic.iterations),
      loss: pct(basic.loss, basic.iterations),
      engine: 'basic',
    };

    const myHero = [...this.heroesBg.values()].find((h) => h.playerId === this.myPlayerId)?.heroCardId;
    const oppHeroEid = oppPid ? this.bgPlayerHero.get(oppPid) : undefined;
    const oppHero = oppHeroEid ? this.heroesBg.get(oppHeroEid)?.heroCardId : undefined;
    const seq = ++this.bgSimProSeq;
    void simulateBattlePro(mine, opp, { myHero, oppHero, myTier, oppTier }).then((pro) => {
      if (seq !== this.bgSimProSeq) return;
      if (!pro) return;
      this.bgSimResult = {
        win: pct(pro.win, pro.iterations),
        tie: pct(pro.tie, pro.iterations),
        loss: pct(pro.loss, pro.iterations),
        engine: 'pro',
      };
      this.onChange();
    });
  }

  /** 维护我方场上随从 Map（MINION 判定复用对手快照模式） */
  private trackBgMyPlayMinion(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.controller !== this.myPlayerId || !ev.cardId) return;
    if (this.looksLikeBgHero(ev.cardId)) return;
    const card = this.cardsDb.get(ev.cardId);
    if (card && card.type && card.type !== 'MINION') return;
    if (ev.to === 'PLAY') {
      this.bgMyPlayMinions.set(ev.entityId, {
        cardId: ev.cardId,
        name: card?.name ?? ev.cardId,
        cost: card?.cost ?? 0,
      });
    } else if (ev.from === 'PLAY') {
      this.bgMyPlayMinions.delete(ev.entityId);
      this.bgMinionCombat.delete(ev.entityId);
    }
  }

  private refreshBgNextOppFlags(): void {
    for (const h of this.heroesBg.values()) {
      h.isNextOpponent = h.playerId > 0 && h.playerId === this.bgNextOppPid;
    }
  }

  /** zone：英雄入场注册；对手随从入 PLAY → lastBoard 缓冲；我方场上随从 Map */
  private trackBgZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.to === 'PLAY' && ev.cardId && this.looksLikeBgHero(ev.cardId)) {
      this.ensureBgHero(ev.entityId, ev.cardId, ev.controller);
      return;
    }
    // 我方随从进/出 PLAY → 维护场上 Map（战斗开始时复制）
    this.trackBgMyPlayMinion(ev);
    // 对手随从首次成批出现：若尚未在收集，也开启一轮（保守：不依赖回合信号）
    if (
      ev.to === 'PLAY' &&
      ev.cardId &&
      ev.controller !== this.myPlayerId &&
      !this.looksLikeBgHero(ev.cardId)
    ) {
      const card = this.cardsDb.get(ev.cardId);
      // 无卡库时仍按随从处理（测试合成 id）；有卡库则排除非随从
      if (card && card.type && card.type !== 'MINION') return;
      if (!this.bgBoardCollecting) this.beginBgBoardSnap();
      const name = card?.name ?? ev.cardId;
      const cost = card?.cost ?? 0;
      this.bgBoardBuf.push(this.makeBgBoardCard(ev.entityId, ev.cardId, name, cost));
      // 战斗中实时刷新，便于 UI 在回合切回前也能看到
      this.attachBgBoardLive();
    } else if (ev.from === 'PLAY' && ev.controller !== this.myPlayerId) {
      this.bgMinionCombat.delete(ev.entityId);
    }
  }

  /**
   * 战棋对局环境：异常 + 饰品 + 已见种族。
   * 异常/饰品：进入 PLAY 或 SETASIDE 时按卡类型识别（可在 GameType/bgMode 之前记录）。
   * 对手饰品：若 zone 事件带 controller，挂到对应 BgHeroEntry；日志不可见则仅我方。
   * 已见种族：仅 bgMode 下渐进收集。
   */
  private trackBgEnvZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (!ev.cardId) return;
    const card = this.cardsDb.get(ev.cardId);

    if (ev.to === 'PLAY' || ev.to === 'SETASIDE') {
      if (isBgAnomalyCard(card, ev.cardId)) {
        if (!this.bgAnomalyCardId) this.bgAnomalyCardId = ev.cardId;
        return;
      }
      if (isBgTrinketCard(card, ev.cardId)) {
        this.recordBgTrinket(ev.entityId, ev.cardId, ev.controller);
        return;
      }
    }

    // 已见种族仅在战棋局收集（避免普通对局污染）
    if (!this.bgMode) return;
    if (this.looksLikeBgHero(ev.cardId)) return;
    if (card && card.type && card.type !== 'MINION') return;
    const races = card?.races;
    if (!races || races.length === 0) return;
    for (const r of races) {
      if (r && r !== 'ALL') this.bgSeenRaces.add(r);
    }
  }

  /** 记录饰品：我方进 bgMyTrinkets；对手尝试挂到英雄条目 */
  private recordBgTrinket(entityId: number, cardId: string, controller: number): void {
    if (this.myPlayerId > 0 && controller === this.myPlayerId) {
      if (!this.bgMyTrinkets.has(entityId)) this.bgMyTrinkets.set(entityId, cardId);
      // 我方也挂到英雄条目，便于与对手结构一致
      const myEid = this.bgPlayerHero.get(this.myPlayerId) ?? this.bgMyHeroEid;
      const mine = myEid ? this.heroesBg.get(myEid) : undefined;
      if (mine) this.pushHeroTrinket(mine, entityId, cardId);
      return;
    }
    // 对手：按 controller(=playerId) 找英雄；找不到则跳过
    // （悬停对手价值大，但日志未必暴露对手饰品实体）
    const heroEid = this.bgPlayerHero.get(controller);
    const hero = heroEid ? this.heroesBg.get(heroEid) : undefined;
    if (hero) this.pushHeroTrinket(hero, entityId, cardId);
  }

  private pushHeroTrinket(hero: BgHeroEntry, entityId: number, cardId: string): void {
    if (!hero.trinkets) hero.trinkets = [];
    if (hero.trinkets.some((t) => t.entityId === entityId)) return;
    hero.trinkets.push({ entityId, cardId });
  }

  /** entityTag：血/甲/伤/等级/名次/下个对手；战棋下随从战斗属性 */
  private applyBgTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    switch (ev.tag) {
      case 'HEALTH':
      case 'ARMOR':
      case 'DAMAGE': {
        // 已登记英雄 / 英雄卡 / ARMOR → 走英雄路径；其余视为随从战斗属性
        const asHero =
          ev.tag === 'ARMOR' ||
          this.heroesBg.has(ev.entityId) ||
          (!!ev.cardId && this.looksLikeBgHero(ev.cardId));
        if (asHero) {
          const h = this.ensureBgHero(ev.entityId, ev.cardId, ev.controller);
          if (!h) break;
          if (ev.tag === 'HEALTH') h.health = ev.value;
          else if (ev.tag === 'ARMOR') h.armor = ev.value;
          else h.damage = ev.value;
        } else {
          this.applyBgMinionCombatTag(ev);
        }
        break;
      }
      case 'ATK':
      case 'TAUNT':
      case 'DIVINE_SHIELD':
      case 'POISONOUS':
      case 'VENOMOUS':
      case 'WINDFURY':
      case 'REBORN':
      case 'DEATHRATTLE': {
        // DEATHRATTLE 仅接收（模拟器不使用）；其余写入战斗缓存
        if (ev.tag !== 'DEATHRATTLE') this.applyBgMinionCombatTag(ev);
        break;
      }
      case 'PLAYER_TECH_LEVEL':
      case 'PLAYER_LEADERBOARD_PLACE': {
        // 这些 tag 通常挂在 Player 实体上；用 controller(=playerId) 找英雄
        let heroEid = this.bgPlayerHero.get(ev.controller);
        let h = heroEid ? this.heroesBg.get(heroEid) : undefined;
        // 兜底：若 tag 直接打在英雄实体上
        if (!h) h = this.heroesBg.get(ev.entityId);
        if (!h && ev.controller) {
          // 英雄尚未注册时先占位（等 zone/HEALTH 补 cardId）
          h = this.ensureBgHero(ev.entityId, ev.cardId, ev.controller) ?? undefined;
        }
        if (!h) break;
        if (ev.tag === 'PLAYER_TECH_LEVEL') h.techLevel = ev.value;
        else h.place = ev.value;
        break;
      }
      case 'NEXT_OPPONENT_PLAYER_ID': {
        // 日志挂在我方玩家实体；值=对手 playerId。拿不准映射时仅记录，不强行猜
        this.bgNextOppPid = ev.value;
        this.refreshBgNextOppFlags();
        break;
      }
    }
  }

  /** 更新随从 ATK/HEALTH/DAMAGE/关键字缓存 */
  private applyBgMinionCombatTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    let st = this.bgMinionCombat.get(ev.entityId);
    if (!st) {
      st = { atk: 0, health: 0, damage: 0 };
      this.bgMinionCombat.set(ev.entityId, st);
    }
    const on = ev.value > 0;
    switch (ev.tag) {
      case 'ATK':
        st.atk = ev.value;
        break;
      case 'HEALTH':
        st.health = ev.value;
        break;
      case 'DAMAGE':
        st.damage = ev.value;
        break;
      case 'TAUNT':
        if (on) st.taunt = true;
        else delete st.taunt;
        break;
      case 'DIVINE_SHIELD':
        if (on) st.divineShield = true;
        else delete st.divineShield;
        break;
      case 'POISONOUS':
      case 'VENOMOUS':
        if (on) st.poisonous = true;
        else delete st.poisonous;
        break;
      case 'WINDFURY':
        if (on) st.windfury = true;
        else delete st.windfury;
        break;
      case 'REBORN':
        if (on) st.reborn = true;
        else delete st.reborn;
        break;
    }
  }

  bgVM(): BgVM | null {
    if (!this.bgMode) return null;
    const heroes: BgHeroVM[] = [];
    for (const h of this.heroesBg.values()) {
      if (!h.heroCardId) continue;
      // 过滤酒馆老板 Bob（常见 id）；仍保留其它 TB_BaconShop 英雄
      if (h.heroCardId === 'TB_BaconShop_HERO_PH' || h.heroCardId === 'TB_BaconShopBob') continue;
      const card = this.cardsDb.get(h.heroCardId);
      const hp = Math.max(0, h.health - h.damage);
      const vm: BgHeroVM = {
        heroCardId: h.heroCardId,
        name: card?.name ?? h.heroCardId,
        health: hp,
        armor: h.armor,
      };
      if (h.techLevel != null) vm.techLevel = h.techLevel;
      if (h.place != null) vm.place = h.place;
      if (h.isNextOpponent) vm.isNextOpponent = true;
      if (h.lastBoard && h.lastBoard.length) vm.lastBoard = h.lastBoard;
      if (h.boards && h.boards.length) {
        vm.boards = h.boards.map((b) => ({
          turn: b.turn,
          cards: b.cards.map((c) => ({ ...c })),
        }));
      }
      if (h.trinkets && h.trinkets.length) {
        vm.trinkets = h.trinkets.map((t) => ({
          cardId: t.cardId,
          name: this.cardsDb.get(t.cardId)?.name ?? t.cardId,
        }));
      }
      heroes.push(vm);
    }
    // 无人能挂 lastBoard 时，把全局槽附到第一个带 isNextOpponent 的，否则第一个对手英雄
    if (this.bgLastBoardGlobal.length > 0 && !heroes.some((x) => x.lastBoard?.length)) {
      const host =
        heroes.find((x) => x.isNextOpponent) ??
        heroes.find((x) => {
          const eid = [...this.heroesBg.values()].find((h) => h.heroCardId === x.heroCardId);
          return eid && eid.playerId !== this.myPlayerId;
        }) ??
        heroes[0];
      if (host) host.lastBoard = this.bgLastBoardGlobal;
    }
    // 全局 boards 历史同理挂到宿主英雄
    if (this.bgBoardsGlobal.length > 0 && !heroes.some((x) => x.boards?.length)) {
      const host =
        heroes.find((x) => x.isNextOpponent) ??
        heroes.find((x) => {
          const eid = [...this.heroesBg.values()].find((h) => h.heroCardId === x.heroCardId);
          return eid && eid.playerId !== this.myPlayerId;
        }) ??
        heroes[0];
      if (host) {
        host.boards = this.bgBoardsGlobal.map((b) => ({
          turn: b.turn,
          cards: b.cards.map((c) => ({ ...c })),
        }));
      }
    }
    heroes.sort((a, b) => (a.place ?? 99) - (b.place ?? 99) || a.name.localeCompare(b.name));
    const out: BgVM = { heroes };
    if (this.myCombatBoard) {
      out.myCombatBoard = {
        turn: this.myCombatBoard.turn,
        cards: this.myCombatBoard.cards.map((c) => ({ ...c })),
      };
    }
    if (this.bgSimResult) out.simResult = { ...this.bgSimResult };
    else if (this.getSettings().showBgSim === false) out.simResult = null;
    if (this.bgSimTiers) out.simTiers = { ...this.bgSimTiers };
    if (this.bgAnomalyCardId) {
      out.anomaly = {
        cardId: this.bgAnomalyCardId,
        name: this.cardsDb.get(this.bgAnomalyCardId)?.name ?? this.bgAnomalyCardId,
      };
    }
    if (this.bgMyTrinkets.size > 0) {
      out.myTrinkets = [...this.bgMyTrinkets.values()].map((id) => ({
        cardId: id,
        name: this.cardsDb.get(id)?.name ?? id,
      }));
    }
    if (this.bgSeenRaces.size > 0) {
      out.seenRaces = [...this.bgSeenRaces].sort((a, b) => a.localeCompare(b));
    }
    return out;
  }

  /** 战棋随从池（纯卡牌库）；仅战棋局非空 */
  bgPoolVM(): BgPoolVM | null {
    if (!this.bgMode) return null;
    const byTier = this.cardsDb.bgMinionsByTier();
    const tiers = [...byTier.entries()]
      .sort(([a], [b]) => a - b)
      .map(([tier, cards]) => ({
        tier,
        minions: cards.map((c) => ({
          cardId: c.id,
          name: c.name,
          races: c.races ?? [],
        })),
      }));
    return { tiers };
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
    this.decCreatedOnly(cardId);
  }

  /** 只从"获得的牌"或未知桶扣（不动卡组码条目）：用于确知非卡组牌离开牌库 */
  private decCreatedOnly(cardId: string): void {
    const cur = this.created.get(cardId) ?? 0;
    if (cur > 0) {
      this.created.set(cardId, cur - 1);
      return;
    }
    // 隐藏洗入的牌离开牌库时才揭示身份：从未知桶扣
    const unk = this.created.get('?') ?? 0;
    if (unk > 0) this.created.set('?', unk - 1);
  }

  /** 创建者是否为裂魂者阿扎莉娜（JAIL_430）：其"敌方卡牌复制"不属于卡组码 */
  private isAzalinaCopy(creatorCardId?: string, creatorDbfId?: number): boolean {
    const byDbf = creatorDbfId ? this.cardsDb.getByDbf(creatorDbfId)?.id : undefined;
    const id = byDbf ?? creatorCardId ?? '';
    return id.replace(/^CORE_/, '') === 'JAIL_430';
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
    this.sideboards.clear();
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
      // 备牌区（乐队经理 ETC 的乐队、千变机甲的模块）按 owner 分组
      for (const sb of def.sideboards) {
        const m = this.sideboards.get(sb.owner) ?? new Map<number, number>();
        m.set(sb.card, (m.get(sb.card) ?? 0) + sb.count);
        this.sideboards.set(sb.owner, m);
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
      this.entries.clear();
      this.sideboards.clear();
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
    const rec: MatchRecord = {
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

    // 战棋：从 heroesBg 取我方英雄的名次与 cardId
    if (this.bgMode) {
      const myHero = [...this.heroesBg.values()].find((h) => h.playerId === this.myPlayerId);
      if (myHero?.heroCardId) {
        rec.bgHeroCardId = myHero.heroCardId;
        rec.bgHeroName = this.cardsDb.get(myHero.heroCardId)?.name ?? myHero.heroCardId;
      }
      if (myHero?.place != null) {
        rec.bgPlace = myHero.place;
        // 战棋以前四为胜，沿用现有胜率统计口径（WON/LOST 对 8 人局语义弱）
        rec.result = myHero.place <= 4 ? 'WON' : 'LOST';
      }
    }

    return rec;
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
      // '?'（隐藏洗入）并入下方 unknownCount 统一展示
      if (count <= 0 || cardId === '?') continue;
      const card = this.cardsDb.get(cardId);
      createdCards.push({
        cardId,
        name: card?.name ?? cardId,
        cost: card?.cost ?? 0,
        count,
      });
    }
    createdCards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));

    const sideboards = [...this.sideboards.entries()].map(([ownerDbf, cardMap]) => {
      const owner = this.cardsDb.getByDbf(ownerDbf);
      const sbCards: CardVM[] = [...cardMap.entries()].map(([dbf, count]) => {
        const card = this.cardsDb.getByDbf(dbf);
        return {
          cardId: card?.id ?? '',
          dbfId: dbf,
          name: card?.name ?? `#${dbf}`,
          cost: card?.cost ?? 0,
          rarity: card?.rarity,
          initial: count,
          remaining: count,
        };
      });
      sbCards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
      return {
        ownerDbfId: ownerDbf,
        ownerCardId: owner?.id ?? '',
        ownerName: owner?.name ?? `#${ownerDbf}`,
        cards: sbCards,
      };
    });

    const sumRemaining = cards.reduce((s, c) => s + c.remaining, 0) + createdCards.reduce((s, c) => s + c.count, 0);
    return {
      name: this.activeName,
      source: this.activeSource,
      code: this.activeCode ?? undefined,
      totalRemaining: this.game.inGame || this.game.result ? this.counts.myDeck : sumRemaining,
      handSize: this.counts.myHand,
      cards,
      createdCards,
      unknownCount: this.unknownInDeckCount(),
      sideboards,
    };
  }

  /**
   * 牌库中身份未知的牌数 = 实时牌库计数 − 已知卡组牌剩余 − 已知获得牌。
   * 覆盖：裂魂者阿扎莉娜的敌方复制（开局直接生成，卡组码不含）、隐藏洗入的牌等。
   */
  private unknownInDeckCount(): number {
    if (!this.game.inGame && !this.game.result) return 0;
    let known = 0;
    for (const e of this.entries.values()) known += e.remaining;
    for (const [id, n] of this.created) if (id !== '?') known += n;
    return Math.max(0, this.counts.myDeck - known);
  }

  /**
   * 对局相关的动态关联（静态衍生数据之外）：
   * - 备牌区主人（乐队经理 ETC / 千变机甲）→ 组进去的牌
   * - 神秘访客（REV_246）→ 推断"从对手处复制"的牌：异职业获得牌 + 牌库未知复制数（近似判定）
   * - 机制池规则表（POOL_RULES）→ 复活/亡语/鱼人结算目标池
   */
  dynamicRelated(
    cardId: string,
  ): { kind: 'sideboard' | 'affected'; cards: CardData[]; unknownCount?: number } | null {
    const card = this.cardsDb.get(cardId);
    if (card) {
      let ownerDbf: number | null = card.dbfId && this.sideboards.has(card.dbfId) ? card.dbfId : null;
      if (ownerDbf == null) {
        // 变体（核心系列/金色版）按名字兜底
        for (const dbf of this.sideboards.keys()) {
          const c = this.cardsDb.getByDbf(dbf);
          if (c && c.name === card.name) {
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
        cards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
        return { kind: 'sideboard', cards };
      }
    }
    const baseId = cardId.replace(/^CORE_/, '');
    if (baseId === 'REV_246') {
      const myKlass = this.classOfPlayer(this.myPlayerId);
      // 来源确定的敌方复制（从牌库抽到且不在卡组码内），不做职业过滤（内战同职业也算）
      const certain = new Set<string>();
      // 来源模糊的获得牌（发现/偷取/牌库内揭示）：用异职业启发式
      const fuzzy = new Set<string>();
      for (const g of this.myHandGained.values()) (g.foreign ? certain : fuzzy).add(g.cardId);
      for (const [id, n] of this.created) if (id !== '?' && n > 0) fuzzy.add(id);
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
      cards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
      const unknownCount = this.unknownInDeckCount();
      if (cards.length === 0 && unknownCount === 0) return null;
      return { kind: 'affected', cards, unknownCount };
    }
    // 墓地机制池：按 POOL_RULES 表驱动（id 已去 CORE_）
    const poolKind = POOL_RULES[baseId];
    if (poolKind) {
      const cards = this.poolByKind(poolKind);
      if (cards.length === 0) return null;
      return { kind: 'affected', cards };
    }
    return null;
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
    const summoned = [...this.oppSummoned.entries()].map(([cardId, s]) => {
      const card = this.cardsDb.get(cardId);
      const creator = s.creatorCardId ? this.cardsDb.get(s.creatorCardId) : undefined;
      return {
        cardId,
        name: card?.name ?? cardId,
        cost: card?.cost ?? 0,
        count: s.count,
        creatorName: creator?.name,
      };
    });
    summoned.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
    const hand = [...this.oppHand.values()].map((rec) => {
      const vm: OppHandCardVM = { turn: rec.turn, origin: rec.origin };
      const pos = this.entityPos.get(rec.entityId);
      if (pos != null) vm.pos = pos;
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
    // 按实际手牌左右顺序（ZONE_POSITION）排列，无位置信息的按入手先后垫底
    hand.sort((a, b) => (a.pos ?? 99) - (b.pos ?? 99) || a.turn - b.turn);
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
      summoned,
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

