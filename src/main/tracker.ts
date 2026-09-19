import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  MAX_MATCH_WRITE_ATTEMPTS,
  MAX_PENDING_MATCH_WRITES,
  type FailedMatchWrite,
  type PendingMatchSpill,
  type PendingMatchWrite,
} from './pendingMatches';
import {
  captureReconnectHistory,
  reconnectSnapshotUsable,
  restoreReconnectHistory,
  RECONNECT_SNAPSHOT_TTL_MS,
  type ReconnectHistoryState,
  type ReconnectStamp,
} from './trackerReconnect';
import { BgOps, type BgHost } from './trackerBg';
import { CsOps, type CsHost } from './trackerCs';
import { CountersOps, rollTurnCounters, type CountersHost } from './trackerCounters';
import { DeckOps, type DeckHost } from './trackerDeck';
import { MatchOps, type MatchHost } from './trackerMatch';
import { OppOps, type OppHost } from './trackerOpp';
import { PoolOps, type PoolHost, type DynamicRelatedVM } from './trackerPools';
import { SecretOps, type SecretHost } from './trackerSecrets';
import type { ArchetypeDb } from './archetypes';
import { CardsDb, type CardPoolFormat } from './cards';
import { DecksLogParser } from './hs/decksLog';
import { LoadingScreenParser } from './hs/loadingScreen';
import { LogDayCursor } from './hs/logTime';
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
} from './gameSession';
import { isTheCoin } from '../shared/cardId.js';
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
  GameVM,
  GraveVM,
  BoardVM,
  MatchRecord,
  MatchTimelinePlay,
  OppVM,
  SecretVM,
} from './types';
import { cardIdLookupKeys } from './firestonePack';
import {
  DeckIndex,
  EFFECT_KIND_ORDER,
  MAX_PENDING,
  emptyGame,
  isUnrecordedGameType,
  unsupportedGameMode,
  isBattlegroundsType,
  type DeckEntry,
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

/** L-23 弱启发：每积累多少个缓冲事件试一次 / 至少几张带身份的手牌才敢下结论 */
const LOCAL_GUESS_EVERY = 64;
const LOCAL_GUESS_MIN_HAND = 2;

/** 备份 / 退出冲刷：spill 与 quality 必须各自报告是否落盘。 */
export interface PersistenceFlushResult {
  ok: boolean;
  spillError?: string;
  qualityOk: boolean;
}

/**
 * Tracker：把三个日志解析器的事件聚合成 UI 需要的视图状态
 * （我的卡组剩余、对手已用牌、对局信息、战绩）。
 */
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

  /** 我方卡组条目 + cardId→dbf 缓存的单写端（T-08）：成员只经 DeckIndex 变更 */
  readonly deck = new DeckIndex();
  /** 只读遍历视图（PoolHost / CountersHost 仍按 Map 形状读；不得在此 set / clear） */
  get entries(): Map<number, DeckEntry> {
    return this.deck.entries;
  }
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
   * 历史结算状态：墓地/计数/对手导入牌表/对手手牌来源（字段清单见 trackerReconnect）。
   * 与我方卡组码无关，synthesized gameStart 无条件恢复。
   */
  private reconnectHistoryState: ReconnectHistoryState | null = null;
  /** 三份重连快照的会话 / 时间印记（T-03）：过期或对局已结束即作废，不得被别的局吞入 */
  private reconnectStamp: ReconnectStamp | null = null;
  /** 重连快照有效期；测试可调小 */
  reconnectSnapshotTtlMs = RECONNECT_SNAPSHOT_TTL_MS;
  logSessionKey = '';
  /**
   * catchup 行的日期锚（Power.log mtime）。不在 resetSession 里同步 stat（T-22），
   * 而是每批 catchup 行到达时刷新：拖到跨日后才成功的追赶也拿到当天的 mtime（L-29）。
   */
  logSessionAnchorTs = 0;
  /** 追赶期跨日推进的日期游标（L7）：与 Arena.log 同口径，随日志会话重置 */
  readonly logDayCursor = new LogDayCursor();
  private gameStartLogTs?: number;
  /** 本局由合成 gameStart（崩溃重连）开始：乱斗守卫不得再解绑刚放行的卡组（L-28） */
  private synthesizedBind = false;

  /** 异步 pro 模拟序号：过期结果丢弃 */
  bgSimProSeq = 0;
  /** 战斗中逐随从入场的实时模拟防抖计时器（commit 时立即结算并取消） */
  bgSimDebounce: ReturnType<typeof setTimeout> | null = null;
  /** 实时模拟防抖窗口（毫秒）；测试可调小 */
  bgSimDebounceMs = 150;

  activeCode: string | null = null;
  activeName = '';
  activeSource: 'auto' | 'manual' | 'none' = 'none';
  /** activeCode 解码一次得到的英雄 dbf（T-07） */
  activeHeroDbf: number | undefined = undefined;
  manualCode: string | null = null;
  manualBaselineSeq = 0;
  /** 品质档案的键：优先卡组槽位 id（编辑后不变），其次卡组码 */
  activeQualityKey = '';

  catchup = false;
  /**
   * 分块追赶在途（首批追赶行 → finishPowerCatchup）。`catchup` 只在喂行的同步窗口内为真，
   * L1 之后追赶跨多个事件循环轮次，防抖 / 定时器类昂贵路径必须看这个标志才准。
   */
  catchupActive = false;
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
  /** WAL/磁盘瞬时失败时保留完整战绩，后台重试而不是把该局永久标成已处理（策略见 pendingMatches）。 */
  pendingMatchWrites: PendingMatchWrite[] = [];
  /** 已判永久失败（记录非法 / 重试耗尽 / 队列溢出）的战绩：不再重试，只透出计数并随 spill 落盘 */
  failedMatchWrites: FailedMatchWrite[] = [];
  matchRetryTimer: ReturnType<typeof setTimeout> | null = null;
  matchRetryAttempt = 0;
  matchRetryMs = 1000;
  maxPendingMatchWrites = MAX_PENDING_MATCH_WRITES;
  maxMatchWriteAttempts = MAX_MATCH_WRITE_ATTEMPTS;
  /** 退出前 spill / 启动重投的文件；main 接线，测试可注入 */
  matchSpill: PendingMatchSpill | null = null;
  matchSpillError: string | undefined = undefined;
  /**
   * 已被对局消费掉的排队/编辑卡组 seq（gameOver 时打点）。
   * 乱斗守卫用：GT_TAVERNBRAWL 开局若没有比它更新的卡组事件，视为"乱斗未知卡组"。
   * 有意不随 resetSession 清零——decks 解析器的 lastQueued/seq 同样跨会话保留。
   */
  usedQueueSeq = 0;
  /** 对局结束后自动清空残留的延迟（结果先展示片刻）；测试可调小 */
  postGameClearMs = 10000;
  private postGameTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * 日志根目录瞬时不可读（网络盘 / 杀毒）时的解绑宽限（L-22）：宽限内同会话回绑则不清场；
   * 0 = 立即解绑。测试可调。
   */
  detachGraceMs = 3000;
  private detachTimer: ReturnType<typeof setTimeout> | null = null;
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
      // 对局结束离开战斗场景：清空上一局的残留状态。
      // 但对局尚未结束就离场 = 断线 / 重连界面（L11）：先把模型存成重连快照，
      // 清场时也不得把快照丢掉，否则随后的合成局从零开始。
      if (prev === 'GAMEPLAY' && s !== 'GAMEPLAY') {
        if (this.cs.game.inGame) {
          this.captureReconnectState();
          this.clearAfterGame('session');
        } else {
          this.clearAfterGame('gameEnded');
        }
      }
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
    if (catchup) {
      this.refreshLogAnchor();
      this.catchupActive = true;
    }
    this.catchup = catchup;
    for (const l of lines) this.power.handleLine(l);
    this.catchup = false;
    // 追赶解析结束时：已离开对局场景，或重放出的对局已结束（结算画面/停留期）→ 清残留
    if (catchup && catchupFinal) {
      this.finishPowerCatchup();
      return;
    }
    // 分块追赶的中间批不广播：一次冷启动追赶会被切成上百个 64 KiB 块，
    // 每块一帧状态会把启动变成状态帧风暴（UI 抖动）。收口时统一广播一次。
    if (catchup) return;
    this.onChange();
  }

  /**
   * 追赶期观战守卫（L-16）：LogWatcher 的 spectate-guard 事件直达 parser 的显式写入口，
   * 不再合成伪日志行经 power-lines。begin=true 期间重放出的对局不记战绩，
   * 追赶收尾（含抛错路径）无条件以 false 配对。
   */
  setSpectateGuard(begin: boolean): void {
    this.power.setSpectating(begin);
  }

  /** LogWatcher 分块回放完整结束后才允许清理；中间块不得重置 parser/sourceKey。 */
  finishPowerCatchup(): void {
    this.catchupActive = false;
    if (
      (this.scene && this.scene !== 'GAMEPLAY') ||
      (!this.cs.game.inGame && this.cs.game.result)
    ) {
      this.clearAfterGame('gameEnded');
    }
    this.onChange();
  }

  feedDecks(lines: string[]): void {
    for (const l of lines) this.decks.handleLine(l);
  }

  feedLoading(lines: string[]): void {
    for (const l of lines) this.loading.handleLine(l);
  }

  /**
   * 把当前对局状态存成重连快照（崩溃换日志 / 断线切场景共用，T-03 / L11）。
   * 对局已结束时什么都不做——快照只描述"被打断的那一局"。
   */
  private captureReconnectState(): void {
    if (!this.cs.game.inGame) return;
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
          entries: new Map([...this.deck.entries].map(([dbf, e]) => [dbf, e.remaining])),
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
    this.reconnectHistoryState = captureReconnectHistory(this.cs);
    // 印记（T-03）：记下被打断的会话与时刻，合成局只在有效期内消费
    this.reconnectStamp = { logSessionKey: this.logSessionKey, wall: Date.now() };
  }

  resetSession(logSessionKey = ''): void {
    this.cancelDetach();
    if (this.cs.game.inGame) {
      this.captureReconnectState();
    } else if (
      !this.reconnectOracleState &&
      !this.reconnectDeckState &&
      !this.reconnectHistoryState
    ) {
      // 无待消费快照时清旧标记；已有快照则保留，重复 watcher reset 不得抹掉同局污染。
      this.reconnectOppDeckModelTainted = false;
    }
    this.logSessionKey = logSessionKey;
    // 会话切换会作废在途追赶（LogWatcher 侧取消生成器）：标志不得留在 true
    this.catchupActive = false;
    this.logDayCursor.reset(0);
    // 日期锚延迟到首批 catchup 行到达时再 stat（T-22 / L-29）
    this.logSessionAnchorTs = 0;
    this.decks.reset();
    this.loading.reset();
    this.scene = undefined;
    // 日志会话重建（炉石重启 / 换目录）：必须清掉上一会话的对局集合与解析器实体表；
    // 观战标记属于客户端会话级状态，也一并清除（新进程从非观战开始）
    this.clearAfterGame('session');
    this.power.resetSpectating();
    this.onChange();
  }

  /** catchup 行的日期锚：读取时的 Power.log mtime（每批刷新，跨日拖延的追赶也正确） */
  private refreshLogAnchor(): void {
    if (!this.logSessionKey) {
      this.logSessionAnchorTs = 0;
      return;
    }
    try {
      this.logSessionAnchorTs = fs.statSync(path.join(this.logSessionKey, 'Power.log')).mtimeMs;
    } catch {
      this.logSessionAnchorTs = 0;
    }
  }

  /**
   * 日志会话解除（炉石目录消失等）：清空当前对局 VM。
   * 走 resetSession('')，reconnectHistoryState 语义与换会话重置相同。
   * 带宽限（L-22）：日志根瞬时不可读时先不清场，宽限内 resetSession 回绑则取消。
   */
  detachSession(): void {
    if (this.detachTimer) return;
    if (this.detachGraceMs <= 0) {
      this.resetSession('');
      return;
    }
    this.detachTimer = setTimeout(() => {
      this.detachTimer = null;
      this.resetSession('');
    }, this.detachGraceMs);
    this.detachTimer.unref?.();
  }

  private cancelDetach(): void {
    if (!this.detachTimer) return;
    clearTimeout(this.detachTimer);
    this.detachTimer = null;
  }

  /** 测试用：是否处于解绑宽限期 */
  debugDetachPending(): boolean {
    return this.detachTimer !== null;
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
    this.deck.invalidateLookup();
    this.cs.oppDbfByCardId.clear();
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
    this.cancelDetach();
    // 落库仍失败的战绩 spill 到磁盘（T-02），下次启动 replayPendingMatchSpill 重投
    this.matchOps.spillPendingMatchWrites();
    this.quality.dispose();
  }

  flushPersistence(): PersistenceFlushResult {
    const spillError = this.matchOps.spillPendingMatchWrites();
    const qualityOk = this.quality.flush();
    return {
      ok: !spillError && qualityOk,
      ...(spillError ? { spillError } : {}),
      qualityOk,
    };
  }

  /**
   * 手动清除战绩成功后丢弃内存里的挂起 / 永久失败队列并停掉重试定时器（X-04），
   * 否则重投与退出 spill 会把「已清除」的记录写回。磁盘文件由 MatchStore.clearAll 负责。
   */
  discardPendingMatchWrites(): void {
    this.matchOps.discardPendingMatchWrites();
  }

  /** 启动时重投上次退出 spill 的战绩（main 在 onMatch 接线完成后调用） */
  replayPendingMatchSpill(): void {
    this.matchOps.replayPendingMatchSpill();
  }

  /** 状态页：重试中 / 永久失败 / spill 读写错误；全空缺省 */
  pendingMatchWritesVM(): { retrying: number; failed: number; spillError?: string } | undefined {
    return this.matchOps.pendingMatchWritesVM();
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
    this.resetBg();
    this.applyActiveDeck();
  }

  /**
   * 对局结束后的完整回收：tracker 集合 + Power.log 实体表。
   * 不可从 gameStart 调用（CREATE_GAME 已 resetGame 并置 running=true）。
   * reason='gameEnded'（结算清场 / 离开对局场景）：一并作废重连快照（T-03）——
   * 对局已确认结束，快照再被随后的合成局吞入就是串局；'session' 只换会话，快照保留待消费。
   */
  private clearAfterGame(reason: 'session' | 'gameEnded'): void {
    this.synthesizedBind = false;
    this.resetAfterGame();
    this.power.reset();
    if (reason === 'gameEnded') this.dropReconnectSnapshots();
  }

  /** 测试用：本局是否由合成 gameStart 开始（L-28 守卫状态） */
  debugSynthesizedBind(): boolean {
    return this.synthesizedBind;
  }

  private dropReconnectSnapshots(): void {
    this.reconnectDeckState = null;
    this.reconnectOracleState = null;
    this.reconnectHistoryState = null;
    this.reconnectStamp = null;
    this.reconnectOppDeckModelTainted = false;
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
    const buffered = this.cs.pending.length - this.cs.pendingHead;
    // localPlayer 迟迟不解析（合成重连局 turn>1，解析器弱启发失效；catchup 起点晚于
    // DebugPrintGame 块）时，每积累一批就试一次 tracker 侧弱启发（L-23），
    // 否则整局事件会在环形缓冲里被静默丢弃。
    if (buffered % LOCAL_GUESS_EVERY === 0 && this.tryGuessLocalPlayer()) return;
    if (buffered <= MAX_PENDING) return;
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

  /**
   * 只有客户端自己的手牌在日志里带身份：缓冲里 to:'HAND' / zone:'HAND' 且 cardId 非空的
   * 事件若只集中在一个 controller，该 controller 就是本地玩家。观战 / 双方都有揭示时不猜。
   * 返回是否已解析（解析后按原顺序重放缓冲）。
   */
  private tryGuessLocalPlayer(): boolean {
    if (this.cs.myPlayerId) return false;
    const tally = new Map<number, number>();
    for (let i = this.cs.pendingHead; i < this.cs.pending.length; i++) {
      const ev = this.cs.pending[i]!;
      let controller = 0;
      if (ev.type === 'zone' && ev.to === 'HAND' && ev.cardId) controller = ev.controller;
      else if (ev.type === 'reveal' && ev.zone === 'HAND' && ev.cardId) controller = ev.controller;
      if (controller > 0) tally.set(controller, (tally.get(controller) ?? 0) + 1);
    }
    if (tally.size !== 1) return false;
    const [pid, count] = [...tally][0]!;
    if (count < LOCAL_GUESS_MIN_HAND) return false;
    console.warn(
      `[tracker] localPlayer unresolved; heuristic picks player ${pid} from hand reveals`,
    );
    this.cs.localHeuristic = true;
    this.onLocalPlayer({ type: 'localPlayer', playerId: pid, name: this.cs.playerNames.get(pid) });
    return true;
  }

  /**
   * 解析器事件入口：每个事件类型一个命名方法（T-10），方法体与原 switch 分支逐字相同；
   * 需要 localPlayer 的事件在解析前进环形缓冲。
   */
  private onPower(ev: PowerEvent): void {
    switch (ev.type) {
      case 'gameStart':
        this.onGameStart(ev);
        break;
      case 'gameMeta':
        this.onGameMeta(ev);
        break;
      case 'playerName':
        if (ev.name) this.cs.playerNames.set(ev.playerId, ev.name);
        break;
      case 'playerTeam':
        this.onPlayerTeam(ev);
        break;
      case 'localPlayer':
        this.onLocalPlayer(ev);
        break;
      case 'turn':
        this.onTurn(ev);
        break;
      case 'mulligan':
        this.cs.game.duringMulligan = ev.active;
        break;
      case 'gameOver':
        this.onGameOver(ev);
        break;
      case 'fatigue':
      case 'playerTag':
      case 'discover':
      case 'discoverEnd':
      case 'zone':
      case 'controlChange':
      case 'creatorUpdate':
      case 'counts':
      case 'reveal':
      case 'joust':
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

  private onGameStart(ev: Extract<PowerEvent, { type: 'gameStart' }>): void {
    // 客户端内断线重连（L2）：同一局重打 CREATE_GAME + 全量实体快照。这不是新对局，
    // 模型必须原样保留——解析器已把 synthesizedSnapshotActive 打开，随后整副牌库 /
    // 整手牌的 CREATED→DECK/HAND 会按「快照对齐」处理，而不是对局中「获得」。
    // sourceKey 保留首次 CREATE_GAME 的取值，重连不得让同一局换一个战绩身份。
    if (ev.reconnect && this.cs.game.inGame) {
      this.cs.game.duringMulligan = false;
      this.synthesizedBind = false;
      this.matchRecorded = false;
      return;
    }
    // 崩溃重连合成局：会话已重建（queuedStale），但对局仍是上次排队的卡组 →
    // 一次性放行 stale lastQueued，让 resetAfterGame → applyActiveDeck 能回绑
    this.synthesizedBind = !!ev.synthesized;
    if (ev.synthesized) this.decks.allowStaleBind();
    // 快照只在印记有效期内被合成局消费（T-03）：过期的属于别的局，直接作废
    const snapshotUsable =
      !!ev.synthesized &&
      reconnectSnapshotUsable(this.reconnectStamp, Date.now(), this.reconnectSnapshotTtlMs);
    if (ev.synthesized && !snapshotUsable && this.reconnectStamp) {
      console.warn('[tracker] reconnect snapshot expired; starting synthesized game clean');
    }
    const reconnect = snapshotUsable ? this.reconnectDeckState : null;
    const reconnectOracle = snapshotUsable ? this.reconnectOracleState : null;
    const reconnectHistory = snapshotUsable ? this.reconnectHistoryState : null;
    const reconnectOppDeckModelTainted = snapshotUsable && this.reconnectOppDeckModelTainted;
    this.resetAfterGame();
    this.cs.oppDeckModelTainted = reconnectOppDeckModelTainted;
    this.reconnectOppDeckModelTainted = false;
    this.cs.game = emptyGame(true);
    const stableSessionKey = this.logSessionKey
      ? path.basename(path.normalize(this.logSessionKey)).toLowerCase()
      : '';
    this.cs.matchSourceKey =
      stableSessionKey && ev.logTime
        ? createHash('sha256').update(`${stableSessionKey}\0${ev.logTime}`, 'utf8').digest('hex')
        : undefined;
    this.gameStartLogTs = this.logTimestamp(ev.logTime);
    if (reconnect && this.activeCode === reconnect.code) {
      for (const [dbf, remaining] of reconnect.entries) {
        const entry = this.deck.get(dbf);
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
    // 字段按 trackerReconnect 的清单循环恢复（T-09）；oppHand / myHandGained 只备好
    // 来源快照供合成重放逐张命中时恢复（整表还原会留幽灵条目）。
    if (reconnectHistory) restoreReconnectHistory(this.cs, reconnectHistory);
    // 真实 CREATE_GAME 与已消费 / 已过期的快照都在这里作废：快照只能被紧接的合成局消费一次
    this.dropReconnectSnapshots();
    this.cs.myName = undefined;
    this.matchRecorded = false;
    this.gameStartWall = Date.now();
  }

  private onGameMeta(ev: Extract<PowerEvent, { type: 'gameMeta' }>): void {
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
    // 乱斗常为随机/预设卡组：本局没有新的排队事件时不得沿用上一局的 lastQueued。
    // 合成重连局例外（L-28）：allowStaleBind 刚刚特意放行了同一局的 lastQueued，
    // 这里再按 seq 判"陈旧"就会把重连回来的乱斗卡组第二次解绑，两个守卫意图相反。
    if (ev.gameType === 'GT_TAVERNBRAWL' && !this.synthesizedBind) this.dropStaleBrawlDeck();
  }

  private onPlayerTeam(ev: Extract<PowerEvent, { type: 'playerTeam' }>): void {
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
  }

  private onLocalPlayer(ev: Extract<PowerEvent, { type: 'localPlayer' }>): void {
    if (this.cs.myPlayerId && this.cs.localHeuristic) {
      // 解析器随后给出的权威结论（L-23）：与弱启发一致只补名字；不一致无法重建，只告警透出
      if (ev.playerId !== this.cs.myPlayerId) {
        console.warn(
          `[tracker] localPlayer heuristic picked ${this.cs.myPlayerId} but parser says ${ev.playerId}; view untrusted`,
        );
        this.cs.localHeuristicConflict = true;
      }
      this.cs.myName = ev.name ?? this.cs.myName;
      return;
    }
    this.cs.myPlayerId = ev.playerId;
    this.cs.myName = ev.name ?? this.cs.myName;
    const buffered = this.cs.pending;
    const head = this.cs.pendingHead;
    this.cs.pending = [];
    this.cs.pendingHead = 0;
    // turn 也可能早于 localPlayer；必须重新走完整分派，不能只走 zone/reveal 处理器。
    for (let i = head; i < buffered.length; i++) this.onPower(buffered[i]!);
  }

  private onTurn(ev: Extract<PowerEvent, { type: 'turn' }>): void {
    if (!this.cs.myPlayerId) {
      // 回合推进是弱启发的自然检查点（L-23）：先猜一次，猜中则缓冲已重放、本事件直接处理
      if (!this.tryGuessLocalPlayer()) {
        this.enqueuePending(ev);
        return;
      }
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
      // 与正常翻边同一份归档：元素连击 / 上一回合法术数也要推进（C-03）
      rollTurnCounters(this.cs, 'me');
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
      // game.turnStartedAt 由 gameVM 从 turnStartWall 派生（T-20），这里不再写死值
    }
    this.cs.game.myTurn = nowMyTurn;
    if (wasMyTurn && !this.cs.game.myTurn) {
      this.fireSecretTrigger('END_MY_TURN');
      this.cs.extraTurnCandidate = false;
    }
    // 回合切换清零"本回合出牌数"（END_MY_TURN 采样之后）
    if (flipped) {
      rollTurnCounters(this.cs, wasMyTurn ? 'me' : 'opp');
      // 对侧的「本回合」计数在翻边时也清零（原行为，双方同步归零）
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
  }

  private onGameOver(ev: Extract<PowerEvent, { type: 'gameOver' }>): void {
    if (!this.catchup && this.cs.turnStartWall > 0) {
      const dt = Date.now() - this.cs.turnStartWall;
      if (this.cs.game.myTurn) this.cs.myThinkMs += dt;
      else this.cs.oppThinkMs += dt;
      this.cs.turnStartWall = 0;
    }
    this.cs.game.inGame = false;
    this.cs.game.result = ev.result;
    this.cs.myCardsPlayedThisTurn = 0;
    this.cs.oppCardsPlayedThisTurn = 0;
    this.cs.myName = ev.myName ?? this.cs.myName;
    // 战棋 gameOver.oppName 只是大厅里 PlayerID 最大的玩家（L-21）：不当作对手名
    if (!this.bg.bgMode) this.cs.oppName = ev.oppName ?? this.cs.oppName;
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
      // ok / permanent（已进 failed）都不排队；只有瞬时失败进受控重试队列
      if (this.matchOps.deliverMatch(record, context) === 'retry') {
        this.matchOps.queueMatchWrite(record, context);
      }
      // 已成功写入或进入受控重试队列；重复 gameOver 不得重复排队。
      this.matchRecorded = true;
    }
    // 结果展示片刻后自动清空残留（不等回主菜单的场景切换）
    if (!this.catchup) {
      if (this.postGameTimer) clearTimeout(this.postGameTimer);
      this.postGameTimer = setTimeout(() => {
        this.postGameTimer = null;
        if (!this.cs.game.inGame && this.cs.game.result) {
          this.clearAfterGame('gameEnded');
          this.onChange();
        }
      }, this.postGameClearMs);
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

  /*
   * 战棋快照的四个委托：生产路径全部走 bgOps，但 battlegrounds.test 直接驱动它们。
   * E-09 只删真正零消费者的私有委托（decRemaining）；这四个改为公开的测试入口，
   * 既消除 TS6133 又不必把 bgOps 整个暴露出去。
   */
  snapshotMyCombatBoard(): void {
    this.bgOps.snapshotMyCombatBoard();
  }

  beginBgBoardSnap(): void {
    this.bgOps.beginBgBoardSnap();
  }

  commitBgBoardSnap(): void {
    this.bgOps.commitBgBoardSnap();
  }

  latestOppBoardCards(): BgBoardCardVM[] | null {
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

  dbfOf(cardId: string): number | null {
    return this.csOps.dbfOf(cardId);
  }
  oppDbfOf(cardId: string): number | null {
    return this.csOps.oppDbfOf(cardId);
  }
  oppDecRemaining(cardId: string): void {
    this.csOps.oppDecRemaining(cardId);
  }

  private applyActiveDeck(): void {
    this.deckOps.applyActiveDeck();
  }

  private dropStaleBrawlDeck(): void {
    this.deckOps.dropStaleBrawlDeck();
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

  /** 纯读视图（T-19）：不再在这里写 openingCoinPlay，先后手判定由事件路径触发 */
  gameVM(): GameVM {
    const oppPid = this.bg.bgMode ? 0 : this.resolveOppPid();
    // localPlayer 未解析且事件仍在缓冲（L-23）；弱启发与解析器冲突时同样告警
    const localUnresolved =
      this.cs.game.inGame &&
      ((this.cs.myPlayerId === 0 && this.cs.pending.length - this.cs.pendingHead > 0) ||
        this.cs.localHeuristicConflict);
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
      ...(localUnresolved ? { localUnresolved: true } : {}),
      // 打出序列超长被截断（L9）：依赖「最早打出」的生成池条件不再可全信
      ...(this.cs.playTimelineTruncated ? { playTimelineTruncated: true as const } : {}),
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
            const opp = constructedHeroVitals(this.cs.heroVitals.get(oppPid));
            const myPid = this.cs.myPlayerId;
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
      if (isTheCoin(cardId)) hasCoin = true;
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
    playHp: number;
    playAtk: number;
    myDeckOrigin: number;
    pendingMatchWrites: number;
    playTimeline: number;
    stolenHand: number;
    myHandCreator: number;
    recentDiscovers: number;
    deckLookup: number;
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
      playHp: this.cs.playHp.size,
      playAtk: this.cs.playAtk.size,
      myDeckOrigin: this.cs.myDeckOrigin.size,
      pendingMatchWrites: this.pendingMatchWrites.length,
      playTimeline: this.cs.playTimeline.length,
      stolenHand: this.cs.stolenHand.size,
      myHandCreator: this.cs.myHandCreator.size,
      recentDiscovers: this.cs.recentDiscovers.size,
      deckLookup: this.deck.debugLookupSize(),
    };
  }
}
