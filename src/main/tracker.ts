import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { BgOps, type BgHost } from './trackerBg';
import { CsOps, type CsHost } from './trackerCs';
import { CountersOps, type CountersHost } from './trackerCounters';
import { DeckOps, type DeckHost } from './trackerDeck';
import { MatchOps, type MatchHost } from './trackerMatch';
import { OppOps, type OppHost } from './trackerOpp';
import { PoolOps, type PoolHost, type DynamicRelatedVM } from './trackerPools';
import { SecretOps, type SecretHost } from './trackerSecrets';
import type { ArchetypeDb } from './archetypes';
import { CardsDb, type CardPoolFormat } from './cards';
import { DecksLogParser } from './hs/decksLog';
import { LoadingScreenParser } from './hs/loadingScreen';
import { PowerLogParser, PowerEvent } from './hs/powerLog';
import { compareCardName } from './collate';
import { titanAbilitiesUsed } from './hs/specialCounters';
import { boardVMFrom } from './trackerViews';
import { SecretTrigger, SecretTriggerCtx } from './hs/secrets';
import { QualityStore } from './quality';
import {
  emptyBgSession,
  emptyConstructedSession,
  type BgSession,
  type ConstructedSession,
  type OppHandRec,
} from './gameSession';
import { constructedHeroVitals, remainingMana } from '../shared/overlay.js';
import type {
  AppSettings,
  BgBoardCardVM,
  BgPoolVM,
  BgVM,
  CountersVM,
  DiscoverVM,
  DeckVM,
  EffectVM,
  EffectsVM,
  GameChangersVM,
  GameVM,
  GraveVM,
  BoardVM,
  MatchRecord,
  MatchTimelinePlay,
  OppVM,
  SecretVM,
} from './types';
import { cardIdLookupKeys } from './firestonePack';
import { gameChangersFrom } from './gameChangers';
import {
  EFFECT_KIND_ORDER,
  MAX_PENDING,
  emptyGame,
  isUnrecordedGameType,
  unsupportedGameMode,
  isBattlegroundsType,
  type DeckEntry,
  type GraveEntry,
} from './trackerModel';

export {
  MAX_PENDING,
  bgTagEffectiveHealth,
  emptyGame,
  isBattlegroundsType,
  isBgAnomalyCard,
  isBgTrinketCard,
  isUnrecordedGameType,
  powerCatchupFinal,
  schoolsToList,
  shouldPersistMatch,
} from './trackerModel';
export { constructedHeroVitalField } from './trackerCs';

/**
 * Tracker：把三个日志解析器的事件聚合成 UI 需要的视图状态
 * （我的卡组剩余、对手已用牌、对局信息、战绩）。
 */
/** 重连快照：GraveEntry 含 diedTurns 数组，必须展开拷贝以免与现会话共引用。 */
function cloneGraveMap(map: Map<string, GraveEntry>): Map<string, GraveEntry> {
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

function cloneOppEntries(map: Map<number, DeckEntry>): Map<number, DeckEntry> {
  return new Map([...map].map(([dbf, entry]) => [dbf, { ...entry }]));
}

function cloneOppHand(map: Map<number, OppHandRec>): Map<number, OppHandRec> {
  return new Map([...map].map(([entityId, rec]) => [entityId, { ...rec }]));
}

export class Tracker
  implements BgHost, CsHost, CountersHost, DeckHost, PoolHost, OppHost, SecretHost, MatchHost
{
  power = new PowerLogParser();
  decks = new DecksLogParser();
  loading = new LoadingScreenParser();

  onChange: () => void = () => {};
  onMatch: (m: MatchRecord, context: { catchup: boolean }) => void = () => {};

  scene?: string;

  /**
   * 构筑对局会话。resetAfterGame 整份换成 emptyConstructedSession()。
   * 卡组 entries / 品质 / 解析器不在这里。
   */
  cs = emptyConstructedSession();
  /**
   * 战棋会话。resetBg 整份换成 emptyBgSession()。
   * bgSimProSeq / 防抖计时器不在这里（令牌跨局单调递增）。
   */
  bg = emptyBgSession();

  entries = new Map<number, DeckEntry>(); // dbfId -> entry
  /** 日志会话重建期间暂存同一局的对手牌库变形污染。 */
  private reconnectOppDeckModelTainted = false;
  /** 备牌区（乐队经理 ETC / 千变机甲）：owner dbfId → (card dbfId → count) */
  sideboards = new Map<number, Map<number, number>>();
  /** 炉石崩溃换日志时，等待 synthesized gameStart 恢复的已知剩余快照。 */
  private reconnectDeckState: {
    code: string;
    entries: Map<number, number>;
    myDeckCount: number;
    created: Map<string, number>;
    myDeckOrigin: Map<number, string>;
    myDeckDebited: Set<number>;
    myDeckGenerated: Set<number>;
    pendingDeckExit: Map<number, { mine: boolean }>;
  } | null = null;
  /** Oracle 只依赖对局本身，不应被 activeCode 或卡组码变化门控。 */
  private reconnectOracleState: {
    myPlayed: Map<string, number>;
    oppPlayed: Map<string, number>;
    playTimeline: MatchTimelinePlay[];
    heldSpellCasts: Map<number, { cardId: string; spells: string[] }>;
    heldInHand: Set<number>;
    fizzleSnapshot: string[] | null;
    lastBattlecryCardId: string | null;
  } | null = null;
  /**
   * 历史结算状态：墓地/计数/对手导入牌表/对手手牌来源。
   * 与我方卡组码无关，synthesized gameStart 无条件恢复。
   */
  private reconnectHistoryState: {
    myGrave: Map<string, GraveEntry>;
    oppGrave: Map<string, GraveEntry>;
    deathSeq: number;
    myMinionsDied: number;
    oppMinionsDied: number;
    mySpellSchools: Map<string, number>;
    oppSpellSchools: Map<string, number>;
    myCardsDrawn: number;
    oppCardsDrawn: number;
    myDragonsPlayed: number;
    oppDragonsPlayed: number;
    myClassPlayed: number;
    oppClassPlayed: number;
    myHeroAttacks: number;
    oppHeroAttacks: number;
    myDamageOnTurn: number;
    oppDamageOnTurn: number;
    myShuffled: number;
    oppShuffled: number;
    myLocationsUsed: number;
    oppLocationsUsed: number;
    myDiscovers: number;
    myElementalStreak: number;
    oppElementalStreak: number;
    myDragonsSummoned: number;
    oppDragonsSummoned: number;
    myPiratesSummoned: number;
    oppPiratesSummoned: number;
    myTreants: number;
    oppTreants: number;
    myEarthenGolems: number;
    oppEarthenGolems: number;
    mySpellMana: number;
    oppSpellMana: number;
    myNotInDeckPlayed: number;
    oppNotInDeckPlayed: number;
    oppEntries: Map<number, DeckEntry>;
    oppDeckImported: boolean;
    oppDeckOrigin: Map<number, string>;
    oppDeckDebited: Set<number>;
    oppDeckGenerated: Set<number>;
    oppHand: Map<number, OppHandRec>;
  } | null = null;
  logSessionKey = '';
  logSessionAnchorTs = 0;
  private gameStartLogTs?: number;

  /** cardId → 当前卡组 dbf；entries 变更时清空 */
  dbfByCardId = new Map<string, number | null>();
  /** cardId → 对手导入卡组 dbf；oppEntries 变更时清空 */
  oppDbfByCardId = new Map<string, number | null>();

  /** 异步 pro 模拟序号：过期结果丢弃 */
  bgSimProSeq = 0;
  /** 战斗中逐随从入场的实时模拟防抖计时器（commit 时立即结算并取消） */
  bgSimDebounce: ReturnType<typeof setTimeout> | null = null;
  /** 实时模拟防抖窗口（毫秒）；测试可调小 */
  bgSimDebounceMs = 150;

  activeCode: string | null = null;
  activeName = '';
  activeSource: 'auto' | 'manual' | 'none' = 'none';
  manualCode: string | null = null;
  manualBaselineSeq = 0;
  /** 品质档案的键：优先卡组槽位 id（编辑后不变），其次卡组码 */
  activeQualityKey = '';

  catchup = false;
  readonly bgOps = new BgOps(this);
  private readonly csOps = new CsOps(this);
  // 职责子模块：对局状态全部仍在 Tracker 上（宿主接口见各文件），子模块只读写、不持有。
  private readonly countersOps = new CountersOps(this);
  private readonly deckOps = new DeckOps(this);
  private readonly poolOps = new PoolOps(this);
  private readonly oppOps = new OppOps(this);
  private readonly secretOps = new SecretOps(this);
  private readonly matchOps = new MatchOps(this);
  gameStartWall = 0;
  private matchRecorded = false;
  /** WAL/磁盘瞬时失败时保留完整战绩，后台重试而不是把该局永久标成已处理。 */
  pendingMatchWrites: {
    record: MatchRecord;
    context: { catchup: boolean };
  }[] = [];
  matchRetryTimer: ReturnType<typeof setTimeout> | null = null;
  matchRetryAttempt = 0;
  matchRetryMs = 1000;
  /**
   * 已被对局消费掉的排队/编辑卡组 seq（gameOver 时打点）。
   * 乱斗守卫用：GT_TAVERNBRAWL 开局若没有比它更新的卡组事件，视为"乱斗未知卡组"。
   * 有意不随 resetSession 清零——decks 解析器的 lastQueued/seq 同样跨会话保留。
   */
  usedQueueSeq = 0;
  /** 对局结束后自动清空残留的延迟（结果先展示片刻）；测试可调小 */
  postGameClearMs = 10000;
  private postGameTimer: ReturnType<typeof setTimeout> | null = null;
  /** Firestone 竞技场 discover/latest 池；非竞技场对局不用 */
  private arenaDiscoverIds: Set<string> | null = null;

  constructor(
    readonly cardsDb: CardsDb,
    readonly getSettings: () => AppSettings,
    readonly quality: QualityStore = new QualityStore(),
    readonly archetypes?: ArchetypeDb,
  ) {
    this.power.onEvent = (ev) => this.onPower(ev);
    this.loading.onChange = (s) => {
      const prev = this.scene;
      this.scene = s;
      // 对局结束离开战斗场景：清空上一局的残留状态
      if (prev === 'GAMEPLAY' && s !== 'GAMEPLAY') this.clearAfterGame();
      this.onChange();
    };
    // 排队 / 在收藏界面保存卡组时，立即同步当前卡组（对局中不切换）
    const syncDeck = () => {
      if (this.cs.game.inGame) return;
      this.applyActiveDeck();
      this.onChange();
    };
    this.decks.onQueued = syncDeck;
    this.decks.onEdited = syncDeck;
  }

  feedPower(lines: string[], catchup: boolean, catchupFinal = true): void {
    this.catchup = catchup;
    for (const l of lines) this.power.handleLine(l);
    this.catchup = false;
    // 追赶解析结束时：已离开对局场景，或重放出的对局已结束（结算画面/停留期）→ 清残留
    if (catchup && catchupFinal) {
      this.finishPowerCatchup();
      return;
    }
    this.onChange();
  }

  /** LogWatcher 分块回放完整结束后才允许清理；中间块不得重置 parser/sourceKey。 */
  finishPowerCatchup(): void {
    if (
      (this.scene && this.scene !== 'GAMEPLAY') ||
      (!this.cs.game.inGame && this.cs.game.result)
    ) {
      this.clearAfterGame();
    }
    this.onChange();
  }

  feedDecks(lines: string[]): void {
    for (const l of lines) this.decks.handleLine(l);
  }

  feedLoading(lines: string[]): void {
    for (const l of lines) this.loading.handleLine(l);
  }

  resetSession(logSessionKey = ''): void {
    if (this.cs.game.inGame) {
      this.reconnectOppDeckModelTainted = this.cs.oppDeckModelTainted;
      this.reconnectOracleState = {
        myPlayed: new Map(this.cs.myPlayed),
        oppPlayed: new Map(this.cs.oppPlayed),
        playTimeline: this.cs.playTimeline.map((play) => ({ ...play })),
        heldSpellCasts: new Map(
          [...this.cs.heldSpellCasts].map(([entityId, value]) => [
            entityId,
            { cardId: value.cardId, spells: [...value.spells] },
          ]),
        ),
        heldInHand: new Set(
          [...this.cs.heldSpellCasts.keys()].filter((entityId) => this.cs.myHand.has(entityId)),
        ),
        fizzleSnapshot: this.cs.fizzleSnapshot ? [...this.cs.fizzleSnapshot] : null,
        lastBattlecryCardId: this.cs.lastBattlecryCardId,
      };
      this.reconnectDeckState = this.activeCode
        ? {
            code: this.activeCode,
            entries: new Map([...this.entries].map(([dbf, e]) => [dbf, e.remaining])),
            myDeckCount: this.cs.counts.myDeck,
            created: new Map(this.cs.created),
            myDeckOrigin: new Map(this.cs.myDeckOrigin),
            myDeckDebited: new Set(this.cs.myDeckDebited),
            myDeckGenerated: new Set(this.cs.myDeckGenerated),
            pendingDeckExit: new Map(
              [...this.cs.pendingDeckExit].map(([entityId, value]) => [entityId, { ...value }]),
            ),
          }
        : null;
      // 历史结算与卡组码无关：inGame 崩溃重连必须带走，否则合成局永久归零。
      this.reconnectHistoryState = {
        myGrave: cloneGraveMap(this.cs.myGrave),
        oppGrave: cloneGraveMap(this.cs.oppGrave),
        deathSeq: this.cs.deathSeq,
        myMinionsDied: this.cs.myMinionsDied,
        oppMinionsDied: this.cs.oppMinionsDied,
        mySpellSchools: new Map(this.cs.mySpellSchools),
        oppSpellSchools: new Map(this.cs.oppSpellSchools),
        myCardsDrawn: this.cs.myCardsDrawn,
        oppCardsDrawn: this.cs.oppCardsDrawn,
        myDragonsPlayed: this.cs.myDragonsPlayed,
        oppDragonsPlayed: this.cs.oppDragonsPlayed,
        myClassPlayed: this.cs.myClassPlayed,
        oppClassPlayed: this.cs.oppClassPlayed,
        myHeroAttacks: this.cs.myHeroAttacks,
        oppHeroAttacks: this.cs.oppHeroAttacks,
        myDamageOnTurn: this.cs.myDamageOnTurn,
        oppDamageOnTurn: this.cs.oppDamageOnTurn,
        myShuffled: this.cs.myShuffled,
        oppShuffled: this.cs.oppShuffled,
        myLocationsUsed: this.cs.myLocationsUsed,
        oppLocationsUsed: this.cs.oppLocationsUsed,
        myDiscovers: this.cs.myDiscovers,
        myElementalStreak: this.cs.myElementalStreak,
        oppElementalStreak: this.cs.oppElementalStreak,
        myDragonsSummoned: this.cs.myDragonsSummoned,
        oppDragonsSummoned: this.cs.oppDragonsSummoned,
        myPiratesSummoned: this.cs.myPiratesSummoned,
        oppPiratesSummoned: this.cs.oppPiratesSummoned,
        myTreants: this.cs.myTreants,
        oppTreants: this.cs.oppTreants,
        myEarthenGolems: this.cs.myEarthenGolems,
        oppEarthenGolems: this.cs.oppEarthenGolems,
        mySpellMana: this.cs.mySpellMana,
        oppSpellMana: this.cs.oppSpellMana,
        myNotInDeckPlayed: this.cs.myNotInDeckPlayed,
        oppNotInDeckPlayed: this.cs.oppNotInDeckPlayed,
        oppEntries: cloneOppEntries(this.cs.oppEntries),
        oppDeckImported: this.cs.oppDeckImported,
        oppDeckOrigin: new Map(this.cs.oppDeckOrigin),
        oppDeckDebited: new Set(this.cs.oppDeckDebited),
        oppDeckGenerated: new Set(this.cs.oppDeckGenerated),
        oppHand: cloneOppHand(this.cs.oppHand),
      };
    } else if (
      !this.reconnectOracleState &&
      !this.reconnectDeckState &&
      !this.reconnectHistoryState
    ) {
      // 无待消费快照时清旧标记；已有快照则保留，重复 watcher reset 不得抹掉同局污染。
      this.reconnectOppDeckModelTainted = false;
    }
    this.logSessionKey = logSessionKey;
    try {
      this.logSessionAnchorTs = fs.statSync(path.join(logSessionKey, 'Power.log')).mtimeMs;
    } catch {
      this.logSessionAnchorTs = 0;
    }
    this.decks.reset();
    this.loading.reset();
    this.scene = undefined;
    // 日志会话重建（炉石重启 / 换目录）：必须清掉上一会话的对局集合与解析器实体表；
    // 观战标记属于客户端会话级状态，也一并清除（新进程从非观战开始）
    this.clearAfterGame();
    this.power.resetSpectating();
    this.onChange();
  }

  /**
   * 日志会话解除（炉石目录消失等）：清空当前对局 VM。
   * 走 resetSession('')，reconnectHistoryState 语义与换会话重置相同。
   */
  detachSession(): void {
    this.resetSession('');
  }

  private autoCandidate() {
    return this.deckOps.autoCandidate();
  }

  /** 手动导入卡组码，返回错误消息（成功返回 null） */
  importDeck(text: string): string | null {
    return this.deckOps.importDeck(text);
  }

  clearManualDeck(): void {
    this.deckOps.clearManualDeck();
  }

  /** 导入对手卡组码；失败返回 'invalid'，成功 null */
  importOpponentDeck(text: string): string | null {
    return this.oppOps.importOpponentDeck(text);
  }

  clearOpponentDeck(): void {
    this.oppOps.clearOpponentDeck();
  }

  /** 卡牌数据库加载完成后刷新名称显示 */
  refreshNames(): void {
    // 卡库异步加载/换语言重载会改变 getByAlias 的可见性：
    // 就绪前 dbfOf/oppDbfOf 可能把 null 负缓存进记忆化表，就绪后不清会整局毒化逐张扣减。
    this.dbfByCardId.clear();
    this.oppDbfByCardId.clear();
    this.onChange();
  }

  /**
   * 进程退出前释放挂起的定时器（postGame 清场 / 战棋模拟防抖），可重入。
   * 只取消回调、不触碰对局状态——正常运行路径不调用，仅 main 关停时接线。
   */
  dispose(): void {
    if (this.postGameTimer) {
      clearTimeout(this.postGameTimer);
      this.postGameTimer = null;
    }
    if (this.bgSimDebounce) {
      clearTimeout(this.bgSimDebounce);
      this.bgSimDebounce = null;
    }
    this.flushPendingMatchWrites(false);
    this.quality.dispose();
  }

  flushPersistence(): void {
    this.flushPendingMatchWrites(false);
    this.quality.flush();
  }

  private deliverMatch(record: MatchRecord, context: { catchup: boolean }): boolean {
    return this.matchOps.deliverMatch(record, context);
  }

  private queueMatchWrite(record: MatchRecord, context: { catchup: boolean }): void {
    this.matchOps.queueMatchWrite(record, context);
  }

  private flushPendingMatchWrites(reschedule: boolean): void {
    this.matchOps.flushPendingMatchWrites(reschedule);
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
    this.cs = emptyConstructedSession();
    this.oppDbfByCardId.clear();
    this.resetBg();
    this.applyActiveDeck();
  }

  /**
   * 对局结束后的完整回收：tracker 集合 + Power.log 实体表。
   * 不可从 gameStart 调用（CREATE_GAME 已 resetGame 并置 running=true）。
   */
  private clearAfterGame(): void {
    this.resetAfterGame();
    this.power.reset();
  }

  private resetBg(): void {
    if (this.bgSimDebounce) {
      clearTimeout(this.bgSimDebounce);
      this.bgSimDebounce = null;
    }
    this.bg = emptyBgSession();
    // 单调失效令牌永不归零，避免旧局 seq=1 与新局 seq=1 的 ABA 覆盖。
    this.bgSimProSeq++;
  }

  /** cardId 是否像战棋英雄（排除 BG22_xxx 等随从 id 与英雄伙伴 Buddy） */

  private enqueuePending(ev: PowerEvent): void {
    this.cs.pending.push(ev);
    if (this.cs.pending.length - this.cs.pendingHead <= MAX_PENDING) return;
    this.cs.pendingHead++;
    // 已丢事件：本局视图可能不完整，置位供 GameVM 警示（P3-25）
    this.cs.pendingOverflowed = true;
    if (!this.cs.pendingDropWarned) {
      this.cs.pendingDropWarned = true;
      console.warn(
        `[tracker] pending buffer full (${MAX_PENDING}), dropping oldest until local player resolves`,
      );
    }
    if (this.cs.pendingHead >= MAX_PENDING) {
      this.cs.pending = this.cs.pending.slice(this.cs.pendingHead);
      this.cs.pendingHead = 0;
    }
  }

  private onPower(ev: PowerEvent): void {
    switch (ev.type) {
      case 'gameStart': {
        // 崩溃重连合成局：会话已重建（queuedStale），但对局仍是上次排队的卡组 →
        // 一次性放行 stale lastQueued，让 resetAfterGame → applyActiveDeck 能回绑
        if (ev.synthesized) this.decks.allowStaleBind();
        const reconnect = ev.synthesized ? this.reconnectDeckState : null;
        const reconnectOracle = ev.synthesized ? this.reconnectOracleState : null;
        const reconnectHistory = ev.synthesized ? this.reconnectHistoryState : null;
        const reconnectOppDeckModelTainted = !!ev.synthesized && this.reconnectOppDeckModelTainted;
        this.resetAfterGame();
        this.cs.oppDeckModelTainted = reconnectOppDeckModelTainted;
        this.reconnectOppDeckModelTainted = false;
        this.cs.game = emptyGame(true);
        const stableSessionKey = this.logSessionKey
          ? path.basename(path.normalize(this.logSessionKey)).toLowerCase()
          : '';
        this.cs.matchSourceKey =
          stableSessionKey && ev.logTime
            ? createHash('sha256')
                .update(`${stableSessionKey}\0${ev.logTime}`, 'utf8')
                .digest('hex')
            : undefined;
        this.gameStartLogTs = this.logTimestamp(ev.logTime);
        if (reconnect && this.activeCode === reconnect.code) {
          for (const [dbf, remaining] of reconnect.entries) {
            const entry = this.entries.get(dbf);
            if (entry) entry.remaining = Math.max(0, Math.min(entry.initial, remaining));
          }
          this.cs.counts.myDeck = Math.max(0, reconnect.myDeckCount);
          this.cs.created = new Map(reconnect.created);
          this.cs.myDeckOrigin = new Map(reconnect.myDeckOrigin);
          this.cs.myDeckDebited = new Set(reconnect.myDeckDebited);
          this.cs.myDeckGenerated = new Set(reconnect.myDeckGenerated);
          this.cs.pendingDeckExit = new Map(
            [...reconnect.pendingDeckExit].map(([entityId, value]) => [entityId, { ...value }]),
          );
        }
        if (reconnectOracle) {
          this.cs.myPlayed = new Map(reconnectOracle.myPlayed);
          this.cs.oppPlayed = new Map(reconnectOracle.oppPlayed);
          this.cs.playTimeline = reconnectOracle.playTimeline.map((play) => ({ ...play }));
          this.cs.heldSpellCasts = new Map(
            [...reconnectOracle.heldSpellCasts].map(([entityId, value]) => [
              entityId,
              { cardId: value.cardId, spells: [...value.spells] },
            ]),
          );
          this.cs.reconnectHeldReplay = new Set(reconnectOracle.heldInHand);
          this.cs.fizzleSnapshot = reconnectOracle.fizzleSnapshot
            ? [...reconnectOracle.fizzleSnapshot]
            : null;
          this.cs.lastBattlecryCardId = reconnectOracle.lastBattlecryCardId;
        }
        // 历史结算不看 activeCode：墓地/计数/对手牌表与我方卡组码无关。
        if (reconnectHistory) {
          this.cs.myGrave = cloneGraveMap(reconnectHistory.myGrave);
          this.cs.oppGrave = cloneGraveMap(reconnectHistory.oppGrave);
          this.cs.deathSeq = reconnectHistory.deathSeq;
          this.cs.myMinionsDied = reconnectHistory.myMinionsDied;
          this.cs.oppMinionsDied = reconnectHistory.oppMinionsDied;
          this.cs.mySpellSchools = new Map(reconnectHistory.mySpellSchools);
          this.cs.oppSpellSchools = new Map(reconnectHistory.oppSpellSchools);
          this.cs.myCardsDrawn = reconnectHistory.myCardsDrawn;
          this.cs.oppCardsDrawn = reconnectHistory.oppCardsDrawn;
          this.cs.myDragonsPlayed = reconnectHistory.myDragonsPlayed;
          this.cs.oppDragonsPlayed = reconnectHistory.oppDragonsPlayed;
          this.cs.myClassPlayed = reconnectHistory.myClassPlayed;
          this.cs.oppClassPlayed = reconnectHistory.oppClassPlayed;
          this.cs.myHeroAttacks = reconnectHistory.myHeroAttacks;
          this.cs.oppHeroAttacks = reconnectHistory.oppHeroAttacks;
          this.cs.myDamageOnTurn = reconnectHistory.myDamageOnTurn;
          this.cs.oppDamageOnTurn = reconnectHistory.oppDamageOnTurn;
          this.cs.myShuffled = reconnectHistory.myShuffled;
          this.cs.oppShuffled = reconnectHistory.oppShuffled;
          this.cs.myLocationsUsed = reconnectHistory.myLocationsUsed;
          this.cs.oppLocationsUsed = reconnectHistory.oppLocationsUsed;
          this.cs.myDiscovers = reconnectHistory.myDiscovers;
          this.cs.myElementalStreak = reconnectHistory.myElementalStreak;
          this.cs.oppElementalStreak = reconnectHistory.oppElementalStreak;
          this.cs.myDragonsSummoned = reconnectHistory.myDragonsSummoned;
          this.cs.oppDragonsSummoned = reconnectHistory.oppDragonsSummoned;
          this.cs.myPiratesSummoned = reconnectHistory.myPiratesSummoned;
          this.cs.oppPiratesSummoned = reconnectHistory.oppPiratesSummoned;
          this.cs.myTreants = reconnectHistory.myTreants;
          this.cs.oppTreants = reconnectHistory.oppTreants;
          this.cs.myEarthenGolems = reconnectHistory.myEarthenGolems;
          this.cs.oppEarthenGolems = reconnectHistory.oppEarthenGolems;
          this.cs.mySpellMana = reconnectHistory.mySpellMana;
          this.cs.oppSpellMana = reconnectHistory.oppSpellMana;
          this.cs.myNotInDeckPlayed = reconnectHistory.myNotInDeckPlayed;
          this.cs.oppNotInDeckPlayed = reconnectHistory.oppNotInDeckPlayed;
          this.cs.oppEntries = cloneOppEntries(reconnectHistory.oppEntries);
          this.cs.oppDeckImported = reconnectHistory.oppDeckImported;
          this.cs.oppDeckOrigin = new Map(reconnectHistory.oppDeckOrigin);
          this.cs.oppDeckDebited = new Set(reconnectHistory.oppDeckDebited);
          this.cs.oppDeckGenerated = new Set(reconnectHistory.oppDeckGenerated);
          // 不整表还原 oppHand：断线期间对手打出的牌不会再有 from:'HAND' 离手事件，
          // 整表还原会留幽灵手牌。成员关系交给合成重放重建（每张仍在手的牌都会走
          // to:'HAND'），这里只备好来源快照供命中时原样恢复。
          this.cs.reconnectOppHandReplay = cloneOppHand(reconnectHistory.oppHand);
          // oppEntries 变更须清 dbf 缓存，否则旧负缓存会毒化扣减。
          this.oppDbfByCardId.clear();
        }
        this.reconnectDeckState = null;
        this.reconnectOracleState = null;
        this.reconnectHistoryState = null;
        this.cs.myName = undefined;
        this.matchRecorded = false;
        this.gameStartWall = Date.now();
        break;
      }
      case 'gameMeta': {
        this.cs.meta = {
          buildNumber: ev.buildNumber,
          gameType: ev.gameType,
          formatType: ev.formatType,
          scenarioId: ev.scenarioId,
        };
        this.cs.game.gameType = ev.gameType;
        this.cs.game.formatType = ev.formatType;
        const unsupported = unsupportedGameMode(ev.gameType);
        if (unsupported) this.cs.game.unsupportedMode = unsupported;
        if (isBattlegroundsType(ev.gameType)) this.bg.bgMode = true;
        this.bg.bgDarkGiftSeason =
          isBattlegroundsType(ev.gameType) &&
          (ev.buildNumber ?? 0) >= 248348 &&
          (ev.buildNumber ?? 0) < 250000;
        if (this.bg.bgDarkGiftSeason) this.bgOps.failCloseBgDarkGift();
        // 乱斗常为随机/预设卡组：本局没有新的排队事件时不得沿用上一局的 lastQueued
        if (ev.gameType === 'GT_TAVERNBRAWL') this.dropStaleBrawlDeck();
        break;
      }
      case 'playerName': {
        if (ev.name) this.cs.playerNames.set(ev.playerId, ev.name);
        break;
      }
      case 'playerTeam': {
        // 战棋 Duo 队伍归属；与 localPlayer 解析无关，立即入表（不进 pending 缓冲）
        const previous = this.bg.bgTeamByPid.get(ev.playerId);
        this.bg.bgTeamByPid.set(ev.playerId, ev.teamId);
        // TEAM_ID 可能晚于首攻冻结盘；冻结盘仍按 playerId 保留，补齐关系后立即重建四盘输入。
        if (
          previous !== ev.teamId &&
          this.bg.bgBoardFrozen &&
          this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO')
        ) {
          this.bgOps.completeFrozenDuoTeamBoards();
          this.bgOps.refreshBgSim();
        }
        break;
      }
      case 'localPlayer': {
        this.cs.myPlayerId = ev.playerId;
        this.cs.myName = ev.name ?? this.cs.myName;
        const buffered = this.cs.pending;
        const head = this.cs.pendingHead;
        this.cs.pending = [];
        this.cs.pendingHead = 0;
        // turn 也可能早于 localPlayer；必须重新走完整分派，不能只走 zone/reveal 处理器。
        for (let i = head; i < buffered.length; i++) this.onPower(buffered[i]!);
        break;
      }
      case 'turn': {
        if (!this.cs.myPlayerId) {
          this.enqueuePending(ev);
          return;
        }
        const wasMyTurn = this.cs.game.myTurn;
        const prevTurn = this.cs.game.turn;
        const turnAdvanced = prevTurn > 0 && ev.turn !== prevTurn;
        this.cs.game.turn = ev.turn;
        const nowMyTurn = this.cs.myPlayerId > 0 && ev.currentPlayerId === this.cs.myPlayerId;
        const flipped = wasMyTurn !== nowMyTurn;
        // 额外回合确认：TURN 前进且上一拍 TURN 时已经是我，随后 MAIN_START_TRIGGERS 仍是我。
        // 只清出牌计数 + 动作边界；不发 END_MY_TURN。
        // 真实顺序 CURRENT_PLAYER → TURN：myTurn 在 TURN 前进前已是 true，
        // 必须用 currentPlayerAtTurn（上一拍 TURN 快照）而不能用 wasMyTurn。
        if (this.cs.extraTurnCandidate && nowMyTurn && !turnAdvanced) {
          this.beginSecretAction();
          this.cs.myCardsPlayedThisTurn = 0;
          this.cs.myCardsDrawnThisTurn = 0;
          this.cs.myMinionsDiedThisTurn = 0;
          this.cs.extraTurnCandidate = false;
        }
        // 真实回合翻转才是动作边界（TURN 与 CURRENT_PLAYER 双发时第二个事件不得
        // 提前提交 END_MY_TURN 的缓冲——争强好胜的触发揭示在 TURN 变更之后才到）
        if (flipped) this.beginSecretAction();
        // 思考计时：翻边切墙钟；开局尚未翻边（对手先手 false→false）也要启动。
        // MAIN_START_TRIGGERS / 同值 TURN 再发时 turnStartWall 已非 0，不得重置。
        if (!this.catchup && ev.currentPlayerId > 0 && (flipped || this.cs.turnStartWall === 0)) {
          if (this.cs.turnStartWall > 0) {
            const dt = Date.now() - this.cs.turnStartWall;
            if (wasMyTurn) this.cs.myThinkMs += dt;
            else this.cs.oppThinkMs += dt;
          }
          this.cs.turnStartWall = Date.now();
          this.cs.game.turnStartedAt = this.cs.turnStartWall;
        }
        this.cs.game.myTurn = nowMyTurn;
        if (wasMyTurn && !this.cs.game.myTurn) {
          this.fireSecretTrigger('END_MY_TURN');
          this.cs.extraTurnCandidate = false;
        }
        // 回合切换清零"本回合出牌数"（END_MY_TURN 采样之后）
        if (flipped) {
          if (wasMyTurn) {
            // 元素连击：刚结束的回合打过元素则连续回合 +1，否则归零（艾泽里特巨人 / 燃灯元素口径）
            this.cs.myElementalStreak =
              this.cs.myElementalsThisTurn > 0 ? this.cs.myElementalStreak + 1 : 0;
            this.cs.mySpellsLastTurn = this.cs.mySpellsThisTurn;
            this.cs.myElementalsLastTurn = this.cs.myElementalsThisTurn;
            this.cs.mySpellsThisTurn = 0;
            this.cs.myElementalsThisTurn = 0;
          } else {
            this.cs.oppElementalStreak =
              this.cs.oppElementalsThisTurn > 0 ? this.cs.oppElementalStreak + 1 : 0;
            this.cs.oppSpellsLastTurn = this.cs.oppSpellsThisTurn;
            this.cs.oppElementalsLastTurn = this.cs.oppElementalsThisTurn;
            this.cs.oppSpellsThisTurn = 0;
            this.cs.oppElementalsThisTurn = 0;
          }
          this.cs.myCardsPlayedThisTurn = 0;
          this.cs.oppCardsPlayedThisTurn = 0;
          this.cs.myCardsDrawnThisTurn = 0;
          this.cs.oppCardsDrawnThisTurn = 0;
          this.cs.myMinionsDiedThisTurn = 0;
          this.cs.oppMinionsDiedThisTurn = 0;
        }
        const prevCp = this.cs.currentPlayerAtTurn;
        if (turnAdvanced && nowMyTurn && prevCp === this.cs.myPlayerId) {
          this.cs.extraTurnCandidate = true;
        }
        if (ev.turn !== prevTurn) this.cs.currentPlayerAtTurn = ev.currentPlayerId;
        else if (this.cs.currentPlayerAtTurn === 0 && ev.currentPlayerId > 0) {
          // 开局 TURN 先于 CURRENT_PLAYER：补记，否则随后的额外回合 TURN 看不到「已经是我」
          this.cs.currentPlayerAtTurn = ev.currentPlayerId;
        }
        // 战棋：我方回合结束 → 进入对战阶段，开始收集对手场上随从快照
        if (this.bg.bgMode && wasMyTurn && !nowMyTurn) this.bgOps.beginBgBoardSnap();
        // 战棋：我方回合开始 → 结束收集，把缓冲提交到交手英雄 / 全局槽；解冻三连提示
        if (this.bg.bgMode && !wasMyTurn && nowMyTurn) {
          this.bg.bgTriplesFrozen = false;
          this.bgOps.commitBgBoardSnap();
          this.bgOps.refreshBgTriplesNear();
        }
        if (this.bg.bgMode) this.bgOps.noteBgHpCurve();
        break;
      }
      case 'gameOver': {
        if (!this.catchup && this.cs.turnStartWall > 0) {
          const dt = Date.now() - this.cs.turnStartWall;
          if (this.cs.game.myTurn) this.cs.myThinkMs += dt;
          else this.cs.oppThinkMs += dt;
          this.cs.turnStartWall = 0;
        }
        this.cs.game.inGame = false;
        this.cs.game.result = ev.result;
        this.cs.game.turnStartedAt = undefined;
        this.cs.myCardsPlayedThisTurn = 0;
        this.cs.oppCardsPlayedThisTurn = 0;
        this.cs.myName = ev.myName ?? this.cs.myName;
        this.cs.oppName = ev.oppName ?? this.cs.oppName;
        // 战棋模拟防抖挂账：局已结束，排队中的回调不得再跑
        if (this.bgSimDebounce) {
          clearTimeout(this.bgSimDebounce);
          this.bgSimDebounce = null;
        }
        // 排队卡组消费打点（乱斗守卫用）：本局用过的 lastQueued/lastEdited 不再算"新"
        const consumed = this.autoCandidate();
        if (consumed) this.usedQueueSeq = Math.max(this.usedQueueSeq, consumed.seq);
        // 战绩纯度门禁：localPlayer 不可信（观战/弱启发/重连合成/未解析）不记；
        // AI 练习与教程局不记（UNRECORDED_GAME_TYPES）。记牌 UI 照常展示结果。
        const recordable = ev.localResolved && !isUnrecordedGameType(this.cs.meta.gameType);
        if ((!this.catchup || !!this.cs.matchSourceKey) && !this.matchRecorded && recordable) {
          // 实时与 catchup 均使用日志结束时间，保证同一 sourceKey 重放时 ts/duration 一致。
          let endTs = this.logTimestamp(ev.logTime);
          if (endTs != null && this.gameStartLogTs != null && endTs < this.gameStartLogTs) {
            endTs += 24 * 60 * 60 * 1000;
          }
          const durationSec =
            endTs != null &&
            this.gameStartLogTs != null &&
            endTs >= this.gameStartLogTs &&
            endTs - this.gameStartLogTs <= 12 * 60 * 60 * 1000
              ? Math.round((endTs - this.gameStartLogTs) / 1000)
              : undefined;
          const record = this.buildMatchRecord(ev.result, ev.turns, endTs, durationSec);
          const context = { catchup: this.catchup };
          if (!this.deliverMatch(record, context)) this.queueMatchWrite(record, context);
          // 已成功写入或进入受控重试队列；重复 gameOver 不得重复排队。
          this.matchRecorded = true;
        }
        // 结果展示片刻后自动清空残留（不等回主菜单的场景切换）
        if (!this.catchup) {
          if (this.postGameTimer) clearTimeout(this.postGameTimer);
          this.postGameTimer = setTimeout(() => {
            this.postGameTimer = null;
            if (!this.cs.game.inGame && this.cs.game.result) {
              this.clearAfterGame();
              this.onChange();
            }
          }, this.postGameClearMs);
        }
        break;
      }
      case 'fatigue':
      case 'playerTag':
      case 'discover':
      case 'discoverEnd':
      case 'zone':
      case 'controlChange':
      case 'creatorUpdate':
      case 'counts':
      case 'reveal':
      case 'hero':
      case 'attack':
      case 'damage':
      case 'entityTag': {
        if (!this.cs.myPlayerId) {
          // 环形缓冲：满则丢最旧；localPlayer 到达后按原顺序重放（含 turn）。
          this.enqueuePending(ev);
          return;
        }
        this.handleGameEvent(ev);
        break;
      }
    }
  }
  private handleGameEvent(ev: PowerEvent): void {
    this.csOps.handleGameEvent(ev);
  }

  private beginSecretAction(): void {
    this.csOps.beginSecretAction();
  }
  private fireSecretTrigger(
    trigger: SecretTrigger,
    extra?: Partial<SecretTriggerCtx>,
    opts?: { requireInPlayEntityId?: number },
  ): void {
    this.csOps.fireSecretTrigger(trigger, extra, opts);
  }

  /** 手动排除/恢复某个奥秘候选 */
  toggleSecret(cardId: string): void {
    this.secretOps.toggleSecret(cardId);
  }

  secretVM(): SecretVM | null {
    return this.secretOps.secretVM();
  }

  constructedFormat(): CardPoolFormat {
    return this.csOps.constructedFormat();
  }

  graveVM(): GraveVM | null {
    return this.poolOps.graveVM();
  }

  /** 场上随从入场序（亡语触发顺序近似）；无随从时 null。
   * 战棋不提供：战斗随从/商店/Duo 队友会灌入 minionsInPlay，且战棋亡语按站位结算，
   * 全局入场序在战棋下既误导又造成面板高频重建。 */
  boardVM(): BoardVM | null {
    return boardVMFrom(
      this.bg.bgMode,
      this.cs.minionsInPlay,
      this.cs.myPlayerId,
      (id) => this.cardsDb.get(id),
      (eid) => {
        const atk = this.cs.playAtk.get(eid)?.atk;
        const hp = this.cs.playHp.get(eid);
        const titanUsed = titanAbilitiesUsed(
          this.cs.titanUsed1.get(eid) ?? 0,
          this.cs.titanUsed2.get(eid) ?? 0,
          this.cs.titanUsed3.get(eid) ?? 0,
        );
        return {
          ...(atk != null ? { atk } : {}),
          ...(hp ? { health: hp.health, damage: hp.damage } : {}),
          ...(this.cs.playTaunt.has(eid) ? { taunt: true } : {}),
          ...(this.cs.playDivineShield.has(eid) ? { divineShield: true } : {}),
          ...(this.cs.playPoisonous.has(eid) ? { poisonous: true } : {}),
          ...(this.cs.playReborn.has(eid) ? { reborn: true } : {}),
          ...(this.cs.playWindfury.has(eid) ? { windfury: true } : {}),
          ...(this.cs.playStealth.has(eid) ? { stealth: true } : {}),
          ...(this.cs.playFrozen.has(eid) ? { frozen: true } : {}),
          ...(this.cs.playDormant.has(eid) ? { dormant: true } : {}),
          ...(this.cs.playLifesteal.has(eid) ? { lifesteal: true } : {}),
          ...(this.cs.playSilenced.has(eid) ? { silenced: true } : {}),
          ...(this.cs.playImmune.has(eid) ? { immune: true } : {}),
          ...(this.cs.playCantAttack.has(eid) ? { cantAttack: true } : {}),
          ...(titanUsed ? { titanUsed } : {}),
        };
      },
    );
  }

  countersVM(): CountersVM | null {
    return this.countersOps.countersVM();
  }

  bgVM(): BgVM | null {
    return this.bgOps.bgVM();
  }

  bgPoolVM(): BgPoolVM | null {
    return this.bgOps.bgPoolVM();
  }

  private snapshotMyCombatBoard(): void {
    this.bgOps.snapshotMyCombatBoard();
  }

  private commitBgBoardSnap(): void {
    this.bgOps.commitBgBoardSnap();
  }

  private beginBgBoardSnap(): void {
    this.bgOps.beginBgBoardSnap();
  }

  private latestOppBoardCards(): BgBoardCardVM[] | null {
    return this.bgOps.latestOppBoardCards();
  }

  effectsVM(): EffectsVM | null {
    if (this.cs.effects.size === 0) return null;
    const mine: EffectVM[] = [];
    const opp: EffectVM[] = [];
    for (const e of this.cs.effects.values()) {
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
      if (e.kind === 'weapon') {
        if (e.durability != null) vm.durability = e.durability;
        if (e.damage != null) vm.damage = e.damage;
        const atk = this.cs.weaponAtk.get(e.entityId) ?? e.atk;
        if (atk != null) vm.atk = atk;
      }
      if (e.kind === 'location' && e.cooldown != null) vm.cooldown = e.cooldown;
      if (e.kind === 'location') {
        const uses = this.cs.scriptDataNum1.get(e.entityId) ?? 0;
        if (uses > 0) vm.uses = uses;
      }
      if (e.controller === this.cs.myPlayerId) mine.push(vm);
      else opp.push(vm);
    }
    const sortFn = (a: EffectVM, b: EffectVM) =>
      EFFECT_KIND_ORDER[a.kind] - EFFECT_KIND_ORDER[b.kind] ||
      a.cost - b.cost ||
      compareCardName(a.name, b.name);
    mine.sort(sortFn);
    opp.sort(sortFn);
    if (mine.length === 0 && opp.length === 0) return null;
    return { mine, opp };
  }

  gameChangersVM(): GameChangersVM | null {
    return gameChangersFrom({
      effects: this.effectsVM(),
      board: this.boardVM(),
      playedMine: this.playedList(this.cs.myPlayed),
      playedOpp: this.playedList(this.cs.oppPlayed),
      lookup: (id) => this.cardsDb.get(id),
    });
  }
  dbfOf(cardId: string): number | null {
    return this.csOps.dbfOf(cardId);
  }
  oppDbfOf(cardId: string): number | null {
    return this.csOps.oppDbfOf(cardId);
  }
  oppDecRemaining(cardId: string): void {
    this.csOps.oppDecRemaining(cardId);
  }
  private decRemaining(cardId: string): void {
    this.csOps.decRemaining(cardId);
  }

  private applyActiveDeck(): void {
    this.deckOps.applyActiveDeck();
  }

  private dropStaleBrawlDeck(): void {
    this.deckOps.dropStaleBrawlDeck();
  }

  private playedList(map: Map<string, number>): { cardId: string; name: string; count: number }[] {
    return this.matchOps.playedList(map);
  }

  private logTimestamp(logTime?: string): number | undefined {
    return this.matchOps.logTimestamp(logTime);
  }

  private buildMatchRecord(
    result: string,
    turns: number,
    recordedAt?: number,
    durationOverrideSec?: number,
  ): MatchRecord {
    return this.matchOps.buildMatchRecord(result, turns, recordedAt, durationOverrideSec);
  }

  /**
   * 统一的对手 playerId 解析（counts / countersVM / secretVM / oppVM / 战绩共用）。
   * 战棋：优先当前交手对手（NEXT_OPPONENT_PLAYER_ID）；缺失时任一"非我且非同队"，
   *       Duo 下绝不落到队友。
   * 构筑：候选（或日志见过的英雄/疲劳玩家）中的非我 playerId。
   * 无法确定返回 0——调用方须对 0 安全处理（Map.get(0) 均为 undefined，天然安全），
   * 不再硬编码 1↔2 兜底（那会把错误玩家当对手）。
   */
  resolveOppPid(candidates?: number[]): number {
    const notMe = (pid: number) => pid > 0 && pid !== this.cs.myPlayerId;
    if (this.bg.bgMode) {
      if (this.bg.bgNextOppPid > 0 && (!candidates || candidates.includes(this.bg.bgNextOppPid))) {
        return this.bg.bgNextOppPid;
      }
      const pool = candidates ?? [...this.bg.heroesBg.values()].map((h) => h.playerId);
      for (const pid of pool) {
        if (notMe(pid) && !this.bgOps.isBgTeammate(pid)) return pid;
      }
      return 0;
    }
    if (candidates) {
      for (const pid of candidates) if (notMe(pid)) return pid;
      return 0;
    }
    // 构筑无候选：日志见过的玩家中唯一"非我" playerId（双人局 id 未必是 1/2）
    const seen = new Set<number>();
    const absorb = (keys: Iterable<number>) => {
      for (const pid of keys) if (notMe(pid)) seen.add(pid);
    };
    absorb(this.cs.heroes.keys());
    absorb(this.cs.fatigue.keys());
    absorb(this.cs.corpses.keys());
    absorb(this.cs.corpsesSpent.keys());
    absorb(this.cs.excavateTier.keys());
    absorb(this.cs.maxResources.keys());
    return seen.size === 1 ? [...seen][0] : 0;
  }

  classOfPlayer(pid: number): string | undefined {
    const hero = this.cs.heroes.get(pid);
    return hero ? this.cardsDb.classOf(hero) : undefined;
  }

  deckVM(): DeckVM | null {
    return this.deckOps.deckVM();
  }

  /** 牌库中身份未知的牌数（PoolHost 也用） */
  unknownInDeckCount(): number {
    return this.deckOps.unknownInDeckCount();
  }

  /** 对局相关的动态关联（卡图弹层）；形状与规则见 trackerPools */
  dynamicRelated(cardId: string): DynamicRelatedVM {
    return this.poolOps.dynamicRelated(cardId);
  }

  oppVM(): OppVM {
    return this.oppOps.oppVM();
  }

  setArenaDiscoverIds(ids: Iterable<string> | null | undefined): void {
    if (!ids) {
      this.arenaDiscoverIds = null;
      return;
    }
    const next = new Set<string>();
    for (const id of ids) {
      if (!id) continue;
      for (const key of cardIdLookupKeys(id)) next.add(key);
    }
    this.arenaDiscoverIds = next.size ? next : null;
  }

  private arenaDiscoverHas(cardId: string): boolean {
    const ids = this.arenaDiscoverIds;
    if (!ids) return false;
    return cardIdLookupKeys(cardId).some((key) => ids.has(key));
  }

  /** 本地玩家名（主播模式遮罩等外部消费；未解析时为 undefined） */
  get localPlayerName(): string | undefined {
    return this.cs.myName;
  }

  gameVM(): GameVM {
    this.noteOpeningCoinPlay();
    return {
      ...this.cs.game,
      myClass: this.classOfPlayer(this.cs.myPlayerId),
      turnStartedAt:
        this.cs.game.inGame && this.cs.turnStartWall > 0 ? this.cs.turnStartWall : undefined,
      myThinkSec: Math.floor(this.cs.myThinkMs / 1000),
      oppThinkSec: Math.floor(this.cs.oppThinkMs / 1000),
      ...(this.cs.openingCoinPlay ? { coinPlay: this.cs.openingCoinPlay } : {}),
      // pending 溢出（P3-25）：本局回放不完整，渲染层应显示警示
      ...(this.cs.pendingOverflowed ? { pendingOverflow: true } : {}),
      ...(this.cs.game.unsupportedMode ? { unsupportedMode: this.cs.game.unsupportedMode } : {}),
      ...(this.cs.game.inGame
        ? (() => {
            const logStart = this.gameStartLogTs;
            const wallStart = this.gameStartWall > 0 ? this.gameStartWall : undefined;
            // 日志时刻可用且不在未来：冷启动追赶用 CREATE_GAME 行时间，避免从解析墙钟起算。
            const start = logStart != null && logStart <= Date.now() + 5000 ? logStart : wallStart;
            return start != null ? { matchStartedAt: start } : {};
          })()
        : {}),
      ...(!this.bg.bgMode
        ? (() => {
            const mine = constructedHeroVitals(this.cs.heroVitals.get(this.cs.myPlayerId));
            const opp = constructedHeroVitals(this.cs.heroVitals.get(this.resolveOppPid()));
            const myPid = this.cs.myPlayerId;
            const oppPid = this.resolveOppPid();
            const myMana = remainingMana(this.cs.mana.get(myPid), this.cs.manaUsed.get(myPid));
            const oppMana = remainingMana(this.cs.mana.get(oppPid), this.cs.manaUsed.get(oppPid));
            const myAtk = this.cs.heroAtk.get(myPid);
            const oppAtk = this.cs.heroAtk.get(oppPid);
            const mySp = this.cs.spellPower.get(myPid);
            const oppSp = this.cs.spellPower.get(oppPid);
            return {
              ...(mine ? { myHeroHp: mine.hp, myHeroArmor: mine.armor } : {}),
              ...(opp ? { oppHeroHp: opp.hp, oppHeroArmor: opp.armor } : {}),
              ...(myMana != null ? { myMana, myManaMax: this.cs.mana.get(myPid) } : {}),
              ...(oppMana != null ? { oppMana, oppManaMax: this.cs.mana.get(oppPid) } : {}),
              ...(myAtk != null && myAtk > 0 ? { myHeroAtk: myAtk } : {}),
              ...(oppAtk != null && oppAtk > 0 ? { oppHeroAtk: oppAtk } : {}),
              ...(mySp != null && mySp > 0 ? { mySpellPower: mySp } : {}),
              ...(oppSp != null && oppSp > 0 ? { oppSpellPower: oppSp } : {}),
            };
          })()
        : {}),
    };
  }

  discoverVM(): DiscoverVM | null {
    const d = this.cs.discover;
    if (!d || d.cards.length === 0) return null;
    const mine = !d.playerId || d.playerId === this.cs.myPlayerId;
    if (!mine) return null;
    const source = d.sourceCardId ? this.cardsDb.getByAlias(d.sourceCardId) : undefined;
    return {
      ...(d.sourceCardId
        ? { sourceCardId: d.sourceCardId, sourceName: source?.name ?? d.sourceCardId }
        : {}),
      cards: d.cards.map((c) => {
        const card = this.cardsDb.getByAlias(c.cardId);
        const inArenaPool =
          this.arenaDiscoverIds &&
          (this.cs.game.gameType === 'GT_ARENA' || this.cs.game.gameType === 'GT_UNDERGROUND_ARENA')
            ? this.arenaDiscoverHas(c.cardId)
            : undefined;
        return {
          cardId: c.cardId,
          name: card?.name ?? c.cardId,
          cost: card?.cost ?? 0,
          ...(inArenaPool ? { inArenaPool: true } : {}),
        };
      }),
    };
  }

  /**
   * 先后手只在调度窗口判定：见到幸运币即后手；恰好 3 张已知且无硬币为先手。
   * 手牌不全不猜；一旦判定为后手不再改回先手。战棋不记。
   */
  noteOpeningCoinPlay(): void {
    if (this.bg.bgMode || !this.cs.game.inGame || this.cs.game.turn > 1) return;
    if (this.cs.myHand.size === 0) return;
    let hasCoin = false;
    let known = 0;
    for (const cardId of this.cs.myHand.values()) {
      if (!cardId) continue;
      known++;
      if (cardId.replace(/^(CORE_|VAN_)/i, '') === 'GAME_005') hasCoin = true;
    }
    if (hasCoin) {
      this.cs.openingCoinPlay = 'coin';
      return;
    }
    if (this.cs.openingCoinPlay) return;
    if (known === 3) this.cs.openingCoinPlay = 'play';
  }

  /** 测试用：额外回合候选是否挂起（不进视图模型） */
  debugExtraTurnCandidate(): boolean {
    return this.cs.extraTurnCandidate;
  }

  /** 测试用：当前构筑/战棋会话块（reset 后换新对象） */
  debugSessions(): { cs: ConstructedSession; bg: BgSession } {
    return { cs: this.cs, bg: this.bg };
  }

  /** 测试用：跨局内存回归，暴露内部集合尺寸（不进视图模型） */
  debugCollectionSizes(): {
    entities: number;
    playStack: number;
    players: number;
    pending: number;
    pendingDeckExit: number;
    oppHand: number;
    entityPos: number;
    created: number;
    myGrave: number;
    oppGrave: number;
    effects: number;
    questTagCache: number;
    activeSecrets: number;
    myHandGained: number;
    heroesBg: number;
    bgMinionCombat: number;
    bgMyPlayMinions: number;
    oppSummoned: number;
  } {
    const ps = this.power.debugStats();
    return {
      entities: ps.entities,
      playStack: ps.playStack,
      players: ps.players,
      pending: this.cs.pending.length - this.cs.pendingHead,
      pendingDeckExit: this.cs.pendingDeckExit.size,
      oppHand: this.cs.oppHand.size,
      entityPos: this.cs.entityPos.size,
      created: this.cs.created.size,
      myGrave: this.cs.myGrave.size,
      oppGrave: this.cs.oppGrave.size,
      effects: this.cs.effects.size,
      questTagCache: this.cs.questTagCache.size,
      activeSecrets: this.cs.activeSecrets.size,
      myHandGained: this.cs.myHandGained.size,
      heroesBg: this.bg.heroesBg.size,
      bgMinionCombat: this.bg.bgMinionCombat.size,
      bgMyPlayMinions: this.bg.bgMyPlayMinions.size,
      oppSummoned: this.cs.oppSummoned.size,
    };
  }
}
