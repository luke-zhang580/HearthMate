import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  FULL_BASIC_ITERS,
  getBgDamageCap,
  simulateBattle,
  summarizeSimResult,
  type SimMinion,
} from './bgSim';
import { isBgSimProSupportedAnomaly, simulateBattlePro } from './bgSimPro';
import type { ArchetypeDb } from './archetypes';
import { CardsDb, type CardData, type CardPoolFormat } from './cards';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import { DecksLogParser } from './hs/decksLog';
import { LoadingScreenParser } from './hs/loadingScreen';
import { PowerLogParser, PowerEvent } from './hs/powerLog';
import { genPoolNeedsKlass, genPoolOf, type GenPoolFilter } from './hs/outFinder';
import { oracleBaseId, oracleOf, heldOracleCap, type OracleKind } from './hs/oracles';
import { holdChanceForCard } from './hs/holdChance';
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
  cardIsElemental,
  bgPoolBaseId,
  bgPoolRemaining,
  BG_POOL_DEFAULT_COPIES,
  countInPlayWithMechanic,
  countPlayedAgainst,
  countPlayedSpellSchool,
  countPlayedWithMechanic,
  cthunPiecesCount,
  idsTouchCounter,
  PLAYER_COUNTER_TAGS,
  titanAbilitiesUsed,
  uniqueMinionRaces,
} from './hs/specialCounters';
import { poolKindOf, stripSetPrefix, type DrawPoolFilter, type PoolKind } from './hs/poolRules';
import { type DeckAffectKind } from './hs/deckAffect';
import {
  collectGraveGenPoolCards,
  diedAfterMyLastTurn,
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
import {
  boardVMFrom,
  graveVMFrom,
  mechanicPoolCards,
  poolBadgeOf,
  sideGraveVM,
} from './trackerViews';
import {
  normalizeSecretId,
  SecretTrigger,
  SecretTriggerCtx,
  secretIdsFromRelatedCards,
  secretsEliminatedBy,
  secretSourceEliminations,
} from './hs/secrets';
import { QualityStore } from './quality';
import {
  emptyBgSession,
  emptyConstructedSession,
  type BgSession,
  type ConstructedSession,
} from './gameSession';
import { constructedHeroVitals, remainingMana } from './overlayCounters';
import type {
  AppSettings,
  BgBoardCardVM,
  BgHeroVM,
  BgPoolVM,
  BgSimResultVM,
  BgVM,
  CardVM,
  CountersVM,
  CreatedCardVM,
  DiscoverVM,
  DeckVM,
  EffectVM,
  EffectsVM,
  GameChangersVM,
  GameVM,
  GraveCardVM,
  GravePoolBadgeVM,
  GraveVM,
  BoardVM,
  MatchRecord,
  MatchTimelinePlay,
  OppHandCardVM,
  OppSummonedVM,
  OppVM,
  PossibleCardVM,
  SecretVM,
} from './types';
import {
  clipPossibleCards,
  mechanicMarkers,
  mechanicMarkersFromPool,
  possiblePoolWorthShowing,
} from './cardMarkers';
import { cardIdLookupKeys } from './firestonePack';
import {
  adoptHandBuffs,
  applyHandAttach,
  clearHandBuffs,
  detachEnchant,
  handBuffVMs,
} from './hs/handPools';
import { snapshotBgHp } from './arenaSeason';
import { applyBaconSubsetTag } from './bgTribes';
import { snapshotBgBoardExport } from './bgBoardIo';
import { gameChangersFrom } from './gameChangers';
import {
  BG_BOARDS_MAX,
  EFFECT_KIND_ORDER,
  MAX_PENDING,
  NON_BOARD_OCCUPANCY_TYPES,
  QUEST_MECHANICS,
  bgTagEffectiveHealth,
  emptyGame,
  isBgAnomalyCard,
  isBgTrinketCard,
  isUnrecordedGameType,
  unsupportedGameMode,
  schoolsToList,
  isBattlegroundsType,
  type BgBoardSnap,
  type BgHeroEntry,
  type BgMinionCombat,
  type DeckEntry,
  type EffectEntry,
  type GraveEntry,
  type GraveKind,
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

/** 构筑英雄生命标签白名单：其它 tag 不得写入护甲。 */
export function constructedHeroVitalField(
  tag: string,
): 'health' | 'damage' | 'armor' | undefined {
  if (tag === 'HEALTH') return 'health';
  if (tag === 'DAMAGE') return 'damage';
  if (tag === 'ARMOR') return 'armor';
  return undefined;
}

/**
 * Tracker：把三个日志解析器的事件聚合成 UI 需要的视图状态
 * （我的卡组剩余、对手已用牌、对局信息、战绩）。
 */
export class Tracker {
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
  private cs = emptyConstructedSession();
  /**
   * 战棋会话。resetBg 整份换成 emptyBgSession()。
   * bgSimProSeq / 防抖计时器不在这里（令牌跨局单调递增）。
   */
  private bg = emptyBgSession();

  private entries = new Map<number, DeckEntry>(); // dbfId -> entry
  /** 日志会话重建期间暂存同一局的对手牌库变形污染。 */
  private reconnectOppDeckModelTainted = false;
  /** 备牌区（乐队经理 ETC / 千变机甲）：owner dbfId → (card dbfId → count) */
  private sideboards = new Map<number, Map<number, number>>();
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
  private logSessionKey = '';
  private logSessionAnchorTs = 0;
  private gameStartLogTs?: number;

  /** cardId → 当前卡组 dbf；entries 变更时清空 */
  private dbfByCardId = new Map<string, number | null>();
  /** cardId → 对手导入卡组 dbf；oppEntries 变更时清空 */
  private oppDbfByCardId = new Map<string, number | null>();

  /** 异步 pro 模拟序号：过期结果丢弃 */
  private bgSimProSeq = 0;
  /** 战斗中逐随从入场的实时模拟防抖计时器（commit 时立即结算并取消） */
  private bgSimDebounce: ReturnType<typeof setTimeout> | null = null;
  /** 实时模拟防抖窗口（毫秒）；测试可调小 */
  bgSimDebounceMs = 150;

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
  /** WAL/磁盘瞬时失败时保留完整战绩，后台重试而不是把该局永久标成已处理。 */
  private pendingMatchWrites: {
    record: MatchRecord;
    context: { catchup: boolean };
  }[] = [];
  private matchRetryTimer: ReturnType<typeof setTimeout> | null = null;
  private matchRetryAttempt = 0;
  matchRetryMs = 1000;
  /**
   * 已被对局消费掉的排队/编辑卡组 seq（gameOver 时打点）。
   * 乱斗守卫用：GT_TAVERNBRAWL 开局若没有比它更新的卡组事件，视为"乱斗未知卡组"。
   * 有意不随 resetSession 清零——decks 解析器的 lastQueued/seq 同样跨会话保留。
   */
  private usedQueueSeq = 0;
  /** 对局结束后自动清空残留的延迟（结果先展示片刻）；测试可调小 */
  postGameClearMs = 10000;
  private postGameTimer: ReturnType<typeof setTimeout> | null = null;
  /** Firestone 竞技场 discover/latest 池；非竞技场对局不用 */
  private arenaDiscoverIds: Set<string> | null = null;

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
    if ((this.scene && this.scene !== 'GAMEPLAY') || (!this.cs.game.inGame && this.cs.game.result)) {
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
    } else if (!this.reconnectOracleState && !this.reconnectDeckState) {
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

  /** 自动检测候选：排队卡组与收藏编辑保存的卡组中较新者 */
  private autoCandidate() {
    if (!this.getSettings().autoDetectDeck) return undefined;
    const q = this.decks.bindableQueued;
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

  /** 卡牌数据库加载完成后刷新名称显示 */
  refreshNames(): void {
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
    try {
      this.onMatch(record, context);
      return true;
    } catch (err) {
      console.warn('[tracker] persist match', err);
      return false;
    }
  }

  private queueMatchWrite(record: MatchRecord, context: { catchup: boolean }): void {
    const duplicate = this.pendingMatchWrites.some(
      (item) => JSON.stringify(item.record) === JSON.stringify(record),
    );
    if (!duplicate) this.pendingMatchWrites.push({ record, context });
    this.scheduleMatchRetry();
  }

  private scheduleMatchRetry(): void {
    if (this.matchRetryTimer || this.pendingMatchWrites.length === 0) return;
    this.matchRetryTimer = setTimeout(
      () => {
        this.matchRetryTimer = null;
        this.flushPendingMatchWrites(true);
      },
      Math.max(1, this.matchRetryMs * 2 ** Math.min(this.matchRetryAttempt, 5)),
    );
    this.matchRetryTimer.unref?.();
  }

  private flushPendingMatchWrites(reschedule: boolean): void {
    if (this.matchRetryTimer) {
      clearTimeout(this.matchRetryTimer);
      this.matchRetryTimer = null;
    }
    if (!this.pendingMatchWrites.length) return;
    const pending = this.pendingMatchWrites;
    this.pendingMatchWrites = [];
    for (const item of pending) {
      if (!this.deliverMatch(item.record, item.context)) this.pendingMatchWrites.push(item);
    }
    if (this.pendingMatchWrites.length) this.matchRetryAttempt++;
    else this.matchRetryAttempt = 0;
    if (reschedule) this.scheduleMatchRetry();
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

  /**
   * 场+手「差一张三连」：非金色 MINION、同 cardId 恰好 2 只。
   * 不含商店（SETASIDE 混杂）；整场战斗冻结，避免 PLAY 克隆/阵亡搅乱。
   */
  private refreshBgTriplesNear(): void {
    if (this.bg.bgBoardCollecting || this.bg.bgTriplesFrozen) return;
    const counts = new Map<string, { n: number; name: string }>();
    const add = (entityId: number, cardId: string, knownMinion: boolean) => {
      if (!cardId || this.bg.bgPremiumEntities.has(entityId) || /_G$/i.test(cardId)) return;
      const card = this.cardsDb.get(cardId);
      // 已确认 MINION（日志或卡库）优先于 id 启发，避免 BG22_HERO_305t 一类随从被误杀。
      if (card?.type !== 'MINION' && !knownMinion && this.looksLikeBgHero(cardId)) return;
      // 场上 Map 只收 parser 已确认的 MINION；手牌没有 cardType 缓存，必须由卡库确认，
      // 卡库未就绪时宁可不提示，也不能把重复酒馆法术误报成三连。
      if (!knownMinion && card?.type !== 'MINION') return;
      const cur = counts.get(cardId) ?? { n: 0, name: card?.name ?? cardId };
      cur.n++;
      counts.set(cardId, cur);
    };
    const seen = new Set<number>();
    for (const [eid, m] of this.bg.bgMyPlayMinions) {
      seen.add(eid);
      add(eid, m.cardId, true);
    }
    for (const [eid, cardId] of this.cs.myHand) {
      if (seen.has(eid)) continue;
      add(eid, cardId, this.bg.bgHandTypes.get(eid) === 'MINION');
    }
    this.bg.bgTriplesNear = [...counts.entries()]
      .filter(([, v]) => v.n === 2)
      .map(([cardId, v]) => ({ cardId, name: v.name }))
      .sort((a, b) => a.name.localeCompare(b.name, 'zh'));
  }

  /** cardId 是否像战棋英雄（排除 BG22_xxx 等随从 id 与英雄伙伴 Buddy） */
  private looksLikeBgHero(cardId: string): boolean {
    if (!cardId) return false;
    // 英雄伙伴（Buddy）id 形如 TB_BaconShop_HERO_<n>_Buddy(_G)，是随从不是英雄
    if (/_Buddy(?:_G)?$/i.test(cardId)) return false;
    // 明确英雄：BaconShop 英雄 / 含 _HERO_ 段 / BGDUO 英雄
    if (cardId.startsWith('TB_BaconShop_HERO') || cardId.startsWith('TB_BaconShopBob')) return true;
    if (cardId.includes('_HERO_') || /_HERO\d*$/.test(cardId)) return true;
    if (cardId.startsWith('BGDUO_HERO') || cardId.startsWith('BG_Hero')) return true;
    return false;
  }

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
        this.reconnectDeckState = null;
        this.reconnectOracleState = null;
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
        if (this.bg.bgDarkGiftSeason) this.failCloseBgDarkGift();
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
          this.completeFrozenDuoTeamBoards();
          this.refreshBgSim();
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
            this.cs.mySpellsLastTurn = this.cs.mySpellsThisTurn;
            this.cs.myElementalsLastTurn = this.cs.myElementalsThisTurn;
            this.cs.mySpellsThisTurn = 0;
            this.cs.myElementalsThisTurn = 0;
          } else {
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
        if (this.bg.bgMode && wasMyTurn && !nowMyTurn) this.beginBgBoardSnap();
        // 战棋：我方回合开始 → 结束收集，把缓冲提交到交手英雄 / 全局槽；解冻三连提示
        if (this.bg.bgMode && !wasMyTurn && nowMyTurn) {
          this.bg.bgTriplesFrozen = false;
          this.commitBgBoardSnap();
          this.refreshBgTriplesNear();
        }
        if (this.bg.bgMode) this.noteBgHpCurve();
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
    switch (ev.type) {
      case 'zone': {
        const mine = ev.controller === this.cs.myPlayerId;
        // 移动前的控制者：换控+换区同块发生时与 controller 不同（如"洗进对手牌库"）
        const fromCtrl = ev.fromController ?? ev.controller;
        const fromMine = fromCtrl === this.cs.myPlayerId;
        const pendingOppDeckExit = this.cs.pendingDeckExit.get(ev.entityId)?.mine === false;
        if (
          ev.identityChanged &&
          !fromMine &&
          !this.cs.oppDeckGenerated.has(ev.entityId) &&
          (ev.from === 'DECK' || pendingOppDeckExit)
        ) {
          this.cs.oppDeckModelTainted = true;
          // 同块 zone 会先于 reveal 消费挂账；先把变形后身份标为 derived，禁止误扣。
          this.cs.oppDeckGenerated.add(ev.entityId);
        }
        // 一次性 Held3 保护只对“权威快照仍在我方 HAND”有效；换到对方手牌也必须失效。
        if (ev.to !== 'HAND' || ev.controller !== this.cs.myPlayerId) {
          this.cs.reconnectHeldReplay.delete(ev.entityId);
        }
        if (ev.premium > 0) this.bg.bgPremiumEntities.add(ev.entityId);
        else this.bg.bgPremiumEntities.delete(ev.entityId);
        if (this.bg.bgMode && ev.controller === this.cs.myPlayerId && ev.to === 'HAND') {
          if (ev.cardType && ev.cardType !== 'INVALID') {
            this.bg.bgHandTypes.set(ev.entityId, ev.cardType);
          }
        } else if (ev.from === 'HAND') {
          this.bg.bgHandTypes.delete(ev.entityId);
        }
        // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 指向 JAIL_430：即使与卡组同名也不算卡组牌
        const azCopy = this.isAzalinaCopy(ev.creatorCardId, ev.creatorDbfId);
        // 开局发牌阶段生成的牌库不计（以卡组码为准）；
        // 例外：裂魂者的敌方复制就是在开局阶段带完整身份创建的，须计入"获得的牌"
        if (ev.setupPhase && ev.to === 'DECK' && ev.from === 'CREATED' && !azCopy) return;

        this.applyDeckZone(ev, fromMine, azCopy);
        this.applyHandZone(ev, fromMine);
        if (ev.cardType === 'ENCHANTMENT' && ev.to === 'GRAVEYARD') {
          detachEnchant(this.handEnchantState(), ev.entityId);
        }
        // FULL_ENTITY 可能先发 ZONE_POSITION 再发 zone；离手/进场则丢掉站位
        if (ev.to !== 'HAND') this.cs.entityPos.delete(ev.entityId);
        if (mine) this.applyMyDestZone(ev, fromMine, azCopy);
        else this.applyOppDestZone(ev, fromMine);
        this.applySecretsZone(ev);
        // 墓地收集（双方）：阵亡 / 被弃 / 被磨
        if (ev.to === 'GRAVEYARD' && ev.cardId) this.collectGrave(mine, ev);
        // 场上持续物：武器 / 任务 / 地标（双方）
        this.trackEffectsZone(ev);
        // 酒馆战棋：英雄注册 + 对手阵容快照
        if (this.bg.bgMode) this.trackBgZone(ev);
        // 环境信息：异常可能出现在 GameType 之前，故不依赖 bgMode 门闩
        this.trackBgEnvZone(ev);
        // 场上随从登记最后更新：奥秘触发（上面各分支内）看到的是"移动前"的场面
        this.trackMinionsInPlay(ev);
        if (ev.from === 'HAND') {
          this.cs.myHandEnterTurn.delete(ev.entityId);
          this.cs.entityCost.delete(ev.entityId);
        }
        break;
      }
      case 'controlChange': {
        // 控制权变更（精神控制/偷手牌/换手牌/换库），zone 未变
        const toMe = ev.toController === this.cs.myPlayerId;
        const fromMe = ev.fromController === this.cs.myPlayerId;
        if (ev.zone === 'HAND') {
          if (toMe) {
            // 对手手牌被偷/换到我手：从对手手牌移除，计入我方"获得"
            this.cs.oppHand.delete(ev.entityId);
            if (ev.cardId)
              this.cs.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign: false });
            this.cs.myHand.set(ev.entityId, ev.cardId);
            this.cs.myHandEnterTurn.set(ev.entityId, { turn: this.cs.game.turn, fromMulligan: false });
            // 明确由另一玩家回控已证明不是 synthesized 的原我方 HAND 重放。
            if (ev.fromController > 0 && ev.fromController !== this.cs.myPlayerId) {
              this.cs.reconnectHeldReplay.delete(ev.entityId);
            }
            // 从对方控制回到我方是新持有期；只有仍有效的 synthesized HAND 保护可幂等保留。
            this.touchHeldOracle(ev.entityId, ev.cardId, true);
          } else if (fromMe) {
            // 我的手牌被偷/换到对手手：反向登记
            this.cs.myHandGained.delete(ev.entityId);
            this.cs.myHand.delete(ev.entityId);
            this.cs.myHandEnterTurn.delete(ev.entityId);
            this.cs.reconnectHeldReplay.delete(ev.entityId);
            this.cs.heldSpellCasts.delete(ev.entityId);
            this.cs.oppHand.set(ev.entityId, {
              entityId: ev.entityId,
              turn: this.cs.game.turn,
              origin: 'created',
              ...(ev.cardId ? { cardId: ev.cardId } : {}),
            });
            this.cs.stolenHand.add(ev.entityId);
          }
        } else if (ev.zone === 'DECK') {
          // 换库（如旧版伊露希亚）通常成对且临时：不动逐张模型，
          // 实时计数由随后的 counts 事件刷新，"未知牌"行自动吸收差额。
          // 对手牌库的牌被永久转到我方：从对手牌库推算中扣除
          if (!fromMe && toMe && ev.cardId) this.oppDecRemaining(ev.cardId);
        } else if (ev.zone === 'PLAY') {
          // 精神控制类：场上持续物（武器/地标）换边；随从计数跟随新控制者
          const eff = this.cs.effects.get(ev.entityId);
          if (eff) eff.controller = ev.toController;
          const minion = this.cs.minionsInPlay.get(ev.entityId);
          if (minion) minion.controller = ev.toController;
          if (this.cs.unknownTypeInPlay.has(ev.entityId)) {
            this.cs.unknownTypeInPlay.set(ev.entityId, ev.toController);
          }
          const atk = this.cs.playAtk.get(ev.entityId);
          if (atk) atk.controller = ev.toController;
          if (this.bg.bgMode) {
            const isDuo = !!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO');
            const mineBeforeMove = this.bg.bgMyPlayMinions.get(ev.entityId);
            if (this.bg.bgBoardCollecting && isDuo) {
              let moved: BgBoardCardVM | undefined;
              for (const board of this.bg.bgDuoBoardBuf.values()) {
                const card = board.get(ev.entityId);
                if (card) moved = card;
                board.delete(ev.entityId);
              }
              if (!moved && fromMe) {
                const mine = this.bg.bgMyPlayMinions.get(ev.entityId);
                if (mine) {
                  moved = this.makeBgBoardCard(ev.entityId, mine.cardId, mine.name, mine.cost);
                }
              }
              if (moved && ev.toController > 0) {
                let board = this.bg.bgDuoBoardBuf.get(ev.toController);
                if (!board) {
                  board = new Map();
                  this.bg.bgDuoBoardBuf.set(ev.toController, board);
                }
                board.set(ev.entityId, moved);
                this.bg.bgDuoObservedPids.add(ev.toController);
              }
            }
            if (toMe) {
              const card = this.cardsDb.get(ev.cardId);
              if (minion || card?.type === 'MINION') {
                this.bg.bgMyPlayMinions.set(ev.entityId, {
                  cardId: ev.cardId,
                  name: card?.name ?? ev.cardId,
                  cost: card?.cost ?? 0,
                });
              }
              this.bg.bgBoardBuf.delete(ev.entityId);
              if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) this.attachBgBoardLive();
            } else if (fromMe) {
              this.bg.bgMyPlayMinions.delete(ev.entityId);
              if (
                !isDuo &&
                this.bg.bgBoardCollecting &&
                !this.bg.bgBoardFrozen &&
                mineBeforeMove &&
                ev.toController > 0
              ) {
                this.bg.bgBoardOwnerPid ||= ev.toController;
                this.bg.bgBoardBuf.set(
                  ev.entityId,
                  this.makeBgBoardCard(
                    ev.entityId,
                    mineBeforeMove.cardId,
                    mineBeforeMove.name,
                    mineBeforeMove.cost,
                  ),
                );
                this.attachBgBoardLive();
              }
            }
            if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
              this.snapshotMyCombatBoard();
            }
            this.refreshBgTriplesNear();
          }
        } else if (ev.zone === 'SECRET' && toMe) {
          // 奥秘被偷到我方（卡赞姆导师类）：不再是对手的活跃奥秘，清掉幽灵条目
          this.cs.activeSecrets.delete(ev.entityId);
          this.cs.secretCreators.delete(ev.entityId);
        }
        break;
      }
      case 'creatorUpdate': {
        // 创建者信息后补：对手手牌衍生牌的「由 X 生成」标记与可能池
        // （不改 origin：抽到的复制类牌来源仍是 drawn，标记独立于来源）
        const cc =
          ev.creatorCardId ??
          (ev.creatorDbfId ? this.cardsDb.getByDbf(ev.creatorDbfId)?.id : undefined);
        if (cc) {
          const rec = this.cs.oppHand.get(ev.entityId);
          if (rec && !rec.creatorCardId) {
            rec.creatorCardId = cc;
          }
          if (this.cs.activeSecrets.has(ev.entityId) && !this.cs.secretCreators.has(ev.entityId)) {
            this.cs.secretCreators.set(ev.entityId, cc);
          }
        }
        break;
      }
      case 'entityTag': {
        if (ev.tag.startsWith('BACON_SUBSET_')) {
          applyBaconSubsetTag(this.bg.bgAvailableRaces, ev.tag, ev.value);
          break;
        }
        if (ev.tag === 'ZONE_POSITION') {
          if (this.bg.bgMode) {
            if (ev.value > 0) this.bg.bgPlayPos.set(ev.entityId, ev.value);
            else this.bg.bgPlayPos.delete(ev.entityId);
            if (this.bg.bgBoardCollecting && this.bg.bgBoardBuf.has(ev.entityId)) {
              this.attachBgBoardLive();
            }
          }
          // 场上随从的站位不入表（会每回合重排）；手牌或尚未落区的实体先记下，
          // 若随后 zone 不是 HAND 会在 zone 分支删掉。
          if (!this.cs.minionsInPlay.has(ev.entityId)) {
            this.cs.entityPos.set(ev.entityId, ev.value);
          }
          break;
        }
        if (ev.tag === 'PREMIUM') {
          if (ev.value > 0) this.bg.bgPremiumEntities.add(ev.entityId);
          else this.bg.bgPremiumEntities.delete(ev.entityId);
          break;
        }
        if (ev.tag === 'ATK') {
          if (ev.cardType === 'HERO') {
            if (ev.controller) this.cs.heroAtk.set(ev.controller, Math.max(0, ev.value));
          } else if (ev.cardType === 'WEAPON' || this.cs.effects.get(ev.entityId)?.kind === 'weapon') {
            this.cs.weaponAtk.set(ev.entityId, ev.value);
          } else if (ev.cardType === 'MINION' || this.cs.minionsInPlay.has(ev.entityId)) {
            this.cs.playAtk.set(ev.entityId, { controller: ev.controller, atk: ev.value });
          }
        }
        if (ev.tag === 'COST') {
          if (ev.value >= 0) this.cs.entityCost.set(ev.entityId, ev.value);
          else this.cs.entityCost.delete(ev.entityId);
        }
        if (!this.bg.bgMode) this.applyConstructedBoardTag(ev);
        if (ev.tag === 'FORGED') {
          if (ev.value > 0) this.cs.forgedEntities.add(ev.entityId);
          else this.cs.forgedEntities.delete(ev.entityId);
        }
        if (ev.tag === 'NUM_TURNS_IN_HAND') {
          if (ev.value > 0) this.cs.turnsInHand.set(ev.entityId, ev.value);
          else this.cs.turnsInHand.delete(ev.entityId);
        }
        if (ev.tag === 'TAG_SCRIPT_DATA_NUM_1') {
          if (ev.value > 0) this.cs.scriptDataNum1.set(ev.entityId, ev.value);
          else this.cs.scriptDataNum1.delete(ev.entityId);
        }
        if (ev.tag === 'TITAN_ABILITY_USED_1') this.cs.titanUsed1.set(ev.entityId, ev.value);
        if (ev.tag === 'TITAN_ABILITY_USED_2') this.cs.titanUsed2.set(ev.entityId, ev.value);
        if (ev.tag === 'TITAN_ABILITY_USED_3') this.cs.titanUsed3.set(ev.entityId, ev.value);
        if (ev.tag === 'ATTACHED') {
          applyHandAttach(this.handEnchantState(), {
            enchId: ev.entityId,
            parentId: ev.value,
            cardId: ev.cardId,
            parentInOppHand: this.cs.oppHand.has(ev.value),
          });
        }
        if (this.bg.bgMode) this.applyBgTag(ev);
        else if (ev.cardType === 'HERO' && constructedHeroVitalField(ev.tag)) {
          this.applyConstructedHeroTag(ev);
        }
        this.applyEffectTag(ev);
        break;
      }
      case 'fatigue': {
        this.cs.fatigue.set(ev.playerId, ev.value);
        break;
      }
      case 'playerTag': {
        const field = PLAYER_COUNTER_TAGS[ev.tag];
        if (field === 'corpses') this.cs.corpses.set(ev.playerId, ev.value);
        else if (field === 'corpsesSpent') this.cs.corpsesSpent.set(ev.playerId, ev.value);
        else if (field === 'excavate') this.cs.excavateTier.set(ev.playerId, ev.value);
        else if (field === 'maxResources') this.cs.maxResources.set(ev.playerId, ev.value);
        else if (field === 'overloadOwed') this.cs.overloadOwed.set(ev.playerId, ev.value);
        else if (field === 'overloadLocked') this.cs.overloadLocked.set(ev.playerId, ev.value);
        else if (field === 'heroPower') this.cs.heroPowerUsed.set(ev.playerId, ev.value);
        else if (field === 'jade') this.cs.jadeGolem.set(ev.playerId, ev.value);
        else if (field === 'invoke') this.cs.invokeCount.set(ev.playerId, ev.value);
        else if (field === 'cthunAtk') this.cs.cthunAtkBuff.set(ev.playerId, ev.value);
        else if (field === 'cthunHp') this.cs.cthunHpBuff.set(ev.playerId, ev.value);
        else if (field === 'cthunEye') this.cs.cthunEye.set(ev.playerId, ev.value);
        else if (field === 'cthunBody') this.cs.cthunBody.set(ev.playerId, ev.value);
        else if (field === 'cthunMaw') this.cs.cthunMaw.set(ev.playerId, ev.value);
        else if (field === 'cthunHeart') this.cs.cthunHeart.set(ev.playerId, ev.value);
        else if (field === 'imbue') this.cs.imbue.set(ev.playerId, ev.value);
        else if (field === 'starship') this.cs.starshipDiscount.set(ev.playerId, ev.value);
        if (ev.tag === 'RESOURCES' && !this.bg.bgMode) this.cs.mana.set(ev.playerId, ev.value);
        if (ev.tag === 'RESOURCES_USED' && !this.bg.bgMode) this.cs.manaUsed.set(ev.playerId, ev.value);
        if (ev.tag === 'CURRENT_SPELLPOWER' && !this.bg.bgMode)
          this.cs.spellPower.set(ev.playerId, ev.value);
        if (this.bg.bgMode) {
          if (ev.tag === 'RESOURCES') this.bg.bgGold.set(ev.playerId, ev.value);
          else if (ev.tag === 'BACON_NUM_GOLD_NEXT_TURN' || ev.tag === 'BACON_GOLD_NEXT_TURN') {
            this.bg.bgGoldNext.set(ev.playerId, ev.value);
          } else if (ev.tag === 'BACON_BLOODGEMBUFFATKVALUE' || ev.tag === 'BLOOD_GEM_ATK') {
            this.bg.bgBloodGemAtk.set(ev.playerId, ev.value);
          } else if (ev.tag === 'BACON_BLOODGEMBUFFHEALTHVALUE' || ev.tag === 'BLOOD_GEM_HEALTH') {
            this.bg.bgBloodGemHealth.set(ev.playerId, ev.value);
          }
        }
        break;
      }
      case 'discover': {
        this.cs.discover = {
          choiceId: ev.choiceId,
          playerId: ev.playerId,
          sourceCardId: ev.sourceCardId,
          cards: ev.cards.map((c) => ({ ...c })),
        };
        break;
      }
      case 'discoverEnd': {
        this.cs.discover = null;
        break;
      }
      case 'attack': {
        if (this.bg.bgMode && this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
          // 开战触发可能在 beginBgBoardSnap 后、首攻前改属性；双方都在同一冻结点重采样。
          this.snapshotMyCombatBoard();
          this.commitBgBoardSnap();
          this.bg.bgBoardFrozen = true;
        }
        if (ev.attackerController === this.cs.myPlayerId && ev.targetController !== this.cs.myPlayerId) {
          this.beginSecretAction();
          // 奥秘在其控制者（对手）回合不触发：Hysteria 式对手回合强迫我方随从攻击
          // 不得产生排除（提交上一动作的 beginSecretAction 无害，保留在闸门外）
          if (this.cs.game.myTurn) {
            const extra = {
              attackerIsHero: ev.attackerIsHero,
              ...(ev.targetHasDivineShield !== undefined
                ? { targetHasDivineShield: ev.targetHasDivineShield }
                : {}),
            };
            this.fireSecretTrigger('ATTACK_ANY', extra);
            if (!ev.attackerIsHero) this.fireSecretTrigger('ATTACK_BY_MINION', extra);
            if (ev.targetIsHero) {
              this.fireSecretTrigger('ATTACK_HERO', extra);
              if (!ev.attackerIsHero) this.fireSecretTrigger('ATTACK_HERO_BY_MINION', extra);
            } else {
              this.fireSecretTrigger('ATTACK_MINION', extra);
            }
          }
        }
        break;
      }
      case 'damage': {
        // 伤害是动作的结果而非新动作（同随从死亡口径），不作为落账边界。
        // 清算（CS3_016）：我方随从单次造成 ≥3 伤害而未触发 → 可排除；阈值判定在
        // 规则表（minionDamageDealt），这里只做归因/回合闸门并挂攻击者存活门——
        // 奥秘在其控制者（对手）回合不触发，Hysteria 式对手回合强迫攻击不排除；
        // 攻击者须在落账边界仍在场（阵亡则清算可能因无摧毁目标而未触发，HDT 同口径）
        if (
          this.cs.game.myTurn &&
          ev.attackerEntityId !== undefined &&
          ev.attackerController === this.cs.myPlayerId &&
          ev.attackerIsMinion === true
        ) {
          this.fireSecretTrigger(
            'MINION_DEALT_DAMAGE',
            { minionDamageDealt: ev.amount },
            { requireInPlayEntityId: ev.attackerEntityId },
          );
        }
        break;
      }
      case 'counts': {
        const my = this.cs.myPlayerId;
        const pids = [...new Set([...Object.keys(ev.hand), ...Object.keys(ev.deck)])]
          .map(Number)
          .filter((p) => p > 0 && p !== my);
        // "对手"侧计数：统一走 resolveOppPid（战棋优先交手对手并排除 Duo 队友；
        // 构筑取非我 playerId）。0 = 未知对手，计数置 0
        const oppId = this.resolveOppPid(pids);
        // clamp ≥0（P3-26 防御）：解析器按实体计数不应为负，异形日志也不得把
        // 负数带进概率分母/剩余展示
        this.cs.counts = {
          myHand: Math.max(0, ev.hand[my] ?? 0),
          myDeck: Math.max(0, ev.deck[my] ?? 0),
          oppHand: Math.max(0, oppId ? (ev.hand[oppId] ?? 0) : 0),
          oppDeck: Math.max(0, oppId ? (ev.deck[oppId] ?? 0) : 0),
        };
        // 乱斗异形变体（P3-26）：超大手牌（>10）/牌库（>60，如 80 张起手）说明
        // 本模式计数超出常规模型 → 粘性置位，本局降级隐藏下一抽概率列。
        // 仅限 GT_TAVERNBRAWL，构筑正规模式不误伤（正常上限内永不触发）。
        if (
          this.cs.meta.gameType === 'GT_TAVERNBRAWL' &&
          (this.cs.counts.myHand > 10 || this.cs.counts.myDeck > 60)
        ) {
          this.cs.brawlCountsAbnormal = true;
        }
        break;
      }
      case 'hero': {
        this.cs.heroes.set(ev.playerId, ev.heroCardId);
        break;
      }
      case 'reveal': {
        this.noteBgDarkGift(ev.cardId);
        const pendingOppDeckExit = this.cs.pendingDeckExit.get(ev.entityId)?.mine === false;
        if (
          ev.identityChanged &&
          ev.controller > 0 &&
          ev.controller !== this.cs.myPlayerId &&
          !this.cs.oppDeckGenerated.has(ev.entityId) &&
          (ev.zone === 'DECK' || pendingOppDeckExit)
        ) {
          this.cs.oppDeckModelTainted = true;
          // 变形后的当前身份不再代表导入卡组中的原始牌；后续离库/补揭示不得据此扣 remaining。
          this.cs.oppDeckGenerated.add(ev.entityId);
        }
        if (ev.premium > 0) this.bg.bgPremiumEntities.add(ev.entityId);
        else this.bg.bgPremiumEntities.delete(ev.entityId);
        // 奥秘被揭示（触发/破坏）：从跟踪中移除。
        // 兜底：若揭示到达时已离开 SECRET 区（zone 事件未带 TRIGGER 上下文的形态），
        // 未落账的排除保守作废（宁可漏排除）
        if (ev.zone !== 'SECRET' && this.cs.activeSecrets.has(ev.entityId)) {
          this.cs.pendingSecretElims = [];
        }
        this.cs.activeSecrets.delete(ev.entityId);
        this.cs.secretCreators.delete(ev.entityId);
        if (ev.zone === 'PLAY' && ev.cardId) {
          const card = this.cardsDb.get(ev.cardId);
          const existingMinion = this.cs.minionsInPlay.get(ev.entityId);
          if (card?.type === 'MINION') {
            this.cs.minionsInPlay.set(ev.entityId, {
              controller: ev.controller,
              cardId: ev.cardId,
              seq: existingMinion?.seq ?? ++this.cs.playSeq,
            });
            this.cs.unknownTypeInPlay.delete(ev.entityId);
            this.cs.effects.delete(ev.entityId);
          } else if (card?.type) {
            this.cs.minionsInPlay.delete(ev.entityId);
            this.clearConstructedBoardCombat(ev.entityId);
            this.cs.unknownTypeInPlay.delete(ev.entityId);
            if (card.type === 'WEAPON' || card.type === 'LOCATION') {
              this.cs.effects.set(ev.entityId, {
                entityId: ev.entityId,
                cardId: ev.cardId,
                controller: ev.controller,
                kind: card.type === 'WEAPON' ? 'weapon' : 'location',
              });
            } else {
              this.cs.effects.delete(ev.entityId);
            }
          } else {
            if (existingMinion) existingMinion.cardId = ev.cardId;
            const effect = this.cs.effects.get(ev.entityId);
            if (effect) effect.cardId = ev.cardId;
          }
        } else if (ev.zone === 'SECRET' && ev.cardId) {
          const card = this.cardsDb.get(ev.cardId);
          const existing = this.cs.effects.get(ev.entityId);
          if (existing) existing.cardId = ev.cardId;
          else if (card?.mechanics?.some((m) => QUEST_MECHANICS.has(m))) {
            const cached = this.cs.questTagCache.get(ev.entityId);
            this.cs.effects.set(ev.entityId, {
              entityId: ev.entityId,
              cardId: ev.cardId,
              controller: ev.controller,
              kind: 'quest',
              progress: cached?.progress,
              total: cached?.total,
            });
          }
        }
        if (this.bg.bgMode && ev.zone === 'PLAY' && ev.cardId) {
          const card = this.cardsDb.get(ev.cardId);
          const hero =
            card?.type === 'HERO' || this.looksLikeBgHero(ev.cardId)
              ? this.ensureBgHero(ev.entityId, ev.cardId, ev.controller)
              : this.bg.heroesBg.get(ev.entityId);
          if (hero) hero.heroCardId = ev.cardId;
          const mine = this.bg.bgMyPlayMinions.get(ev.entityId);
          if (mine) {
            mine.cardId = ev.cardId;
            mine.name = card?.name ?? ev.cardId;
            mine.cost = card?.cost ?? 0;
          }
          if (this.bg.bgBoardBuf.has(ev.entityId)) {
            this.bg.bgBoardBuf.set(
              ev.entityId,
              this.makeBgBoardCard(
                ev.entityId,
                ev.cardId,
                card?.name ?? ev.cardId,
                card?.cost ?? 0,
              ),
            );
            if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) this.attachBgBoardLive();
          }
          if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
            for (const board of this.bg.bgDuoBoardBuf.values()) {
              if (!board.has(ev.entityId)) continue;
              board.set(
                ev.entityId,
                this.makeBgBoardCard(
                  ev.entityId,
                  ev.cardId,
                  card?.name ?? ev.cardId,
                  card?.cost ?? 0,
                ),
              );
            }
          }
          this.refreshBgTriplesNear();
        }
        // 我方牌库内的牌被揭示（探底/裂魂者的敌方复制等）：不在卡组码内、
        // 或创建者为裂魂者（镜像内战同名也算）的记入"获得的牌"。
        // 若此前作为隐藏洗入计过 '?'，先转正（'?' 减一）避免重复计数。
        if (
          ev.controller === this.cs.myPlayerId &&
          ev.zone === 'DECK' &&
          ev.cardId &&
          (this.isAzalinaCopy(undefined, ev.creatorDbfId) || this.dbfOf(ev.cardId) == null)
        ) {
          const unk = this.cs.created.get('?') ?? 0;
          if (unk > 0) this.cs.created.set('?', unk - 1);
          this.incCreated(ev.cardId);
        }
        // 对手手牌被明示（如死鱼/展示效果）；顺带补录创建者信息
        if (ev.controller !== this.cs.myPlayerId && ev.zone === 'HAND' && ev.cardId) {
          const rec = this.cs.oppHand.get(ev.entityId);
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
        if (ev.controller === this.cs.myPlayerId && ev.zone === 'HAND' && ev.cardId) {
          const gained = this.cs.myHandGained.get(ev.entityId);
          if (gained) gained.cardId = ev.cardId;
          // SHOW_ENTITY 后补 cardId（日志先移入手、后揭示）
          if (this.cs.myHand.has(ev.entityId)) {
            const prev = this.cs.myHand.get(ev.entityId);
            this.cs.myHand.set(ev.entityId, ev.cardId);
            this.touchHeldOracle(ev.entityId, ev.cardId);
            // 隐藏入手（非本人牌库抽——那种走 pendingDeckExit 分支补记）的牌延迟揭示：
            // 补登记"获得"，之后洗回牌库才会记入获得而不是误 incRemaining 推高卡组条目
            if (
              !gained &&
              !prev &&
              !this.cs.pendingDeckExit.has(ev.entityId) &&
              !this.cs.myDeckOrigin.has(ev.entityId)
            ) {
              this.cs.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign: false });
            }
          }
        }
        // 隐藏离库的挂账实体现在揭示了身份：补记扣减
        const px = this.cs.pendingDeckExit.get(ev.entityId);
        if (px && ev.cardId) {
          this.cs.pendingDeckExit.delete(ev.entityId);
          const az = this.isAzalinaCopy(undefined, ev.creatorDbfId);
          if (px.mine) {
            this.cs.myDeckOrigin.set(ev.entityId, ev.cardId);
            if (az) this.cs.myDeckGenerated.add(ev.entityId);
            if (this.cs.myDeckGenerated.has(ev.entityId)) this.decCreatedOnly(ev.cardId);
            else this.decRemaining(ev.cardId);
            this.cs.myDeckDebited.add(ev.entityId);
            // 补记"获得"标记（抽到手的裂魂者复制 / 不在卡组码内的牌）
            if (ev.zone === 'HAND' && ev.controller === this.cs.myPlayerId) {
              const foreign = az || this.dbfOf(ev.cardId) == null;
              if (foreign) this.cs.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign });
            }
          } else {
            this.cs.oppDeckOrigin.set(ev.entityId, ev.cardId);
            if (!this.cs.oppDeckGenerated.has(ev.entityId)) this.oppDecRemaining(ev.cardId);
            this.cs.oppDeckDebited.add(ev.entityId);
          }
        }
        // 品质学习：我的牌被揭示时携带 PREMIUM
        if (ev.controller === this.cs.myPlayerId && ev.cardId && ev.premium > 0) {
          this.learnPremium(ev.cardId, ev.premium);
        }
        break;
      }
      default:
        break;
    }
  }

  /* ---------------- zone 事件的行为保持拆分（对手双扣/洗回时序修复见各方法） ---------------- */

  /** 牌库侧结算：离库扣减 / 隐藏离库挂账 / 回库销账（按移动前控制者分边） */
  private applyDeckZone(
    ev: Extract<PowerEvent, { type: 'zone' }>,
    fromMine: boolean,
    azCopy: boolean,
  ): void {
    if (ev.from === 'DECK' && ev.to !== 'DECK') {
      const origins = fromMine ? this.cs.myDeckOrigin : this.cs.oppDeckOrigin;
      const debited = fromMine ? this.cs.myDeckDebited : this.cs.oppDeckDebited;
      const generated = fromMine ? this.cs.myDeckGenerated : this.cs.oppDeckGenerated;
      if (!origins.has(ev.entityId)) origins.set(ev.entityId, ev.cardId || '');
      if (azCopy) generated.add(ev.entityId);
      if (!ev.cardId) {
        // 身份未知（日志先移区、后揭示）：挂账，等 reveal / 打出揭示时再扣
        this.cs.pendingDeckExit.set(ev.entityId, { mine: fromMine });
      } else if (!debited.has(ev.entityId) && fromMine) {
        if (generated.has(ev.entityId)) this.decCreatedOnly(ev.cardId);
        else this.decRemaining(ev.cardId);
        debited.add(ev.entityId);
      } else if (!debited.has(ev.entityId)) {
        // 对手的牌离开其牌库且身份已知：磨牌 / 抽后揭示 / 从牌库直接打出 / 被我方拉走。
        // 此处扣减后该实体不再挂账，后续打出时不会二次扣（见 applyOppDestZone）
        if (!generated.has(ev.entityId)) this.oppDecRemaining(ev.cardId);
        debited.add(ev.entityId);
      }
    }
    if (ev.to === 'DECK') {
      // 隐藏挂账的实体又回到牌库：销账（净变化为零）。
      const pendingReturn = this.cs.pendingDeckExit.get(ev.entityId);
      this.cs.pendingDeckExit.delete(ev.entityId);
      const origins = ev.controller === this.cs.myPlayerId ? this.cs.myDeckOrigin : this.cs.oppDeckOrigin;
      const debited = ev.controller === this.cs.myPlayerId ? this.cs.myDeckDebited : this.cs.oppDeckDebited;
      const generated =
        ev.controller === this.cs.myPlayerId ? this.cs.myDeckGenerated : this.cs.oppDeckGenerated;
      const returningToSameDeck = pendingReturn?.mine === (ev.controller === this.cs.myPlayerId);
      if (ev.from === 'CREATED' && returningToSameDeck) {
        // 重连权威快照会把“隐藏离库后已回库”的同实体重放成 CREATED→DECK。
        // 挂账证明本周期净变化为零；只补身份，不得凭 CREATED 误记为生成牌。
        if (ev.cardId) origins.set(ev.entityId, ev.cardId);
        debited.delete(ev.entityId);
        return;
      }
      if (
        ev.from === 'CREATED' &&
        !ev.setupPhase &&
        !ev.duringMulligan &&
        !origins.has(ev.entityId)
      ) {
        // synthesized 初始快照可能先声明 STEP=MAIN_ACTION、再枚举整副牌库；
        // 这类 FULL_ENTITY 不是本局刚生成。仅有 creator 证据时按生成牌处理。
        if (!ev.synthesizedSnapshot || ev.creatorCardId || ev.creatorDbfId) {
          generated.add(ev.entityId);
        }
      }
      if (azCopy) generated.add(ev.entityId);
      const originCardId = origins.get(ev.entityId);
      // 重连 FULL_ENTITY 会把已对齐的库内实体再次表现为 CREATED→DECK；
      // 同身份且本周期未离库时是快照幂等，不得重复记作生成牌。
      if (
        ev.from === 'CREATED' &&
        !!ev.cardId &&
        originCardId === ev.cardId &&
        !debited.has(ev.entityId)
      ) {
        return;
      }
      // 只有同一张原始牌回库才恢复卡组条目；变形后回库按获得牌处理。
      if (
        originCardId &&
        originCardId === ev.cardId &&
        !generated.has(ev.entityId) &&
        debited.delete(ev.entityId)
      ) {
        if (ev.controller === this.cs.myPlayerId) this.incRemaining(originCardId);
        else this.oppIncRemaining(originCardId);
      } else if (ev.cardId) {
        if (ev.controller === this.cs.myPlayerId) this.incCreated(ev.cardId);
        origins.set(ev.entityId, ev.cardId);
        generated.add(ev.entityId);
        debited.delete(ev.entityId);
      }
    }
  }

  private handEnchantState(): {
    enchParent: Map<number, number>;
    enchCards: Map<number, string>;
    buffs: Map<number, Map<number, string>>;
  } {
    return { enchParent: this.cs.enchParent, enchCards: this.cs.enchCards, buffs: this.cs.oppHandBuffs };
  }

  /** 手牌侧清理：离手时移除登记（双方） */
  private applyHandZone(ev: Extract<PowerEvent, { type: 'zone' }>, fromMine: boolean): void {
    if (ev.from !== 'HAND' || ev.to === 'HAND') return;
    if (fromMine) {
      this.cs.myHandGained.delete(ev.entityId);
      this.cs.myHand.delete(ev.entityId);
      if (!ev.beingPlayed) this.cs.heldSpellCasts.delete(ev.entityId);
    } else {
      if (ev.duringMulligan && ev.to === 'DECK') this.cs.mulliganCount++;
      this.cs.oppHand.delete(ev.entityId);
      clearHandBuffs({ buffs: this.cs.oppHandBuffs }, ev.entityId);
    }
  }

  /** 去向方为我时的结算（洗回/抽牌/手牌登记/已打出/亡随从） */
  private applyMyDestZone(
    ev: Extract<PowerEvent, { type: 'zone' }>,
    fromMine: boolean,
    azCopy: boolean,
  ): void {
    const pendingExit = this.cs.pendingDeckExit.get(ev.entityId);
    if (pendingExit?.mine && ev.cardId) {
      this.cs.pendingDeckExit.delete(ev.entityId);
      this.cs.myDeckOrigin.set(ev.entityId, ev.cardId);
      if (!this.cs.myDeckDebited.has(ev.entityId)) {
        if (azCopy) this.cs.myDeckGenerated.add(ev.entityId);
        if (this.cs.myDeckGenerated.has(ev.entityId)) this.decCreatedOnly(ev.cardId);
        else this.decRemaining(ev.cardId);
        this.cs.myDeckDebited.add(ev.entityId);
      }
    }
    // 调度阶段抽牌不计；从对手牌库拉来的不算"抽牌"
    if (
      ev.from === 'DECK' &&
      ev.to === 'HAND' &&
      fromMine &&
      !ev.duringMulligan &&
      !ev.setupPhase
    ) {
      this.cs.myCardsDrawn++;
      this.cs.myCardsDrawnThisTurn++;
      this.beginSecretAction();
      this.fireSecretTrigger('CARD_DRAWN');
    }
    // 我方手牌实体登记（含调度起手 / 幸运币 CREATED→HAND；cardId 可空，等 SHOW 后补）
    if (ev.to === 'HAND') {
      this.cs.myHand.set(ev.entityId, ev.cardId);
      this.cs.myHandEnterTurn.set(ev.entityId, {
        turn: this.cs.game.turn,
        fromMulligan: !!(ev.duringMulligan || ev.setupPhase),
      });
      // 从非 HAND 区入手 = 新持有期（打出后闪现回手须清空上一期法术）；SHOW_ENTITY 不走这里
      this.touchHeldOracle(ev.entityId, ev.cardId, ev.from !== 'HAND');
    }
    // 我方手牌"获得"跟踪：非本人牌库抽牌入手（发现/偷取/复制/从对手牌库拉取），
    // 以及从本人牌库抽到但不在卡组码内的牌；裂魂者复制在起手/调度阶段也标记
    if (ev.to === 'HAND' && ev.cardId && (azCopy || (!ev.setupPhase && !ev.duringMulligan))) {
      const ownDraw = ev.from === 'DECK' && fromMine;
      const foreign = azCopy || (ownDraw && this.dbfOf(ev.cardId) == null);
      const originalDeckEntity = this.cs.myDeckOrigin.has(ev.entityId);
      if ((!ownDraw && !originalDeckEntity) || foreign) {
        this.cs.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign });
      }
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
      this.cs.myPlayed.set(ev.cardId, (this.cs.myPlayed.get(ev.cardId) ?? 0) + 1);
      this.noteMatchPlay('me', ev.cardId);
      const card = this.cardsDb.getByAlias(ev.cardId);
      const type = card?.type;
      // 奥秘触发只认真实打出（PLAY 块内）：强制入场（肮脏的鼠类）/替施（斯帕克乔伊类）
      // 官方不触发打出/施法类奥秘；统计口径（myPlayed）保持宽判定不变
      if (ev.beingPlayed) {
        this.cs.myCardsPlayedThisTurn++;
        this.noteDragonPlayed(ev.cardId, true);
        this.noteSpellOrElemental(card, true);
        this.noteClassPlayed(ev.cardId, true);
        this.beginSecretAction();
        const entered = this.cs.myHandEnterTurn.get(ev.entityId);
        const playedEnteredHandThisTurn =
          entered && !entered.fromMulligan ? entered.turn === this.cs.game.turn : undefined;
        this.fireSecretTrigger('CARD_PLAYED', {
          ...(playedEnteredHandThisTurn !== undefined ? { playedEnteredHandThisTurn } : {}),
        });
        // 休眠入场不触发点名系奥秘（狙击/爆炸符文等）
        if (type === 'MINION' && !ev.dormant) this.fireSecretTrigger('MINION_PLAYED');
        else if (type === 'SPELL') this.fireSecretTrigger('SPELL_PLAYED');
        this.noteOraclePlay(ev.cardId, type ?? ev.cardType, card?.mechanics);
      }
      if (type === 'SPELL' && card?.spellSchool) {
        this.cs.mySpellSchools.set(
          card.spellSchool,
          (this.cs.mySpellSchools.get(card.spellSchool) ?? 0) + 1,
        );
      }
    }
    if (
      ev.from === 'PLAY' &&
      ev.to === 'GRAVEYARD' &&
      this.cardsDb.getByAlias(ev.cardId)?.type === 'MINION'
    ) {
      this.cs.myMinionsDied++;
      this.cs.myMinionsDiedThisTurn++;
    }
  }

  /** 去向方为对手时的结算（已用牌/召唤提醒/奥秘区/亡随从/手牌逐张） */
  private applyOppDestZone(ev: Extract<PowerEvent, { type: 'zone' }>, fromMine: boolean): void {
    if (
      ev.from === 'DECK' &&
      ev.to === 'HAND' &&
      !fromMine &&
      !ev.duringMulligan &&
      !ev.setupPhase
    ) {
      this.cs.oppCardsDrawn++;
      this.cs.oppCardsDrawnThisTurn++;
    }
    const played =
      !fromMine && ev.from === 'HAND' && (ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET');
    if (played && ev.cardId) {
      this.cs.oppPlayed.set(ev.cardId, (this.cs.oppPlayed.get(ev.cardId) ?? 0) + 1);
      this.noteMatchPlay('opp', ev.cardId);
      if (ev.premium > 0) {
        this.cs.oppPremium.set(ev.cardId, Math.max(this.cs.oppPremium.get(ev.cardId) ?? 0, ev.premium));
      }
      // 对手牌库扣减"二选一"：只有"暗抽离库挂账、打出此刻才揭示身份"的在这里结算并销账；
      // 离库时已按身份扣过、或 reveal 已结算挂账、或根本不来自牌库（衍生/复制）的一律不扣
      if (this.cs.pendingDeckExit.delete(ev.entityId)) {
        this.cs.oppDeckOrigin.set(ev.entityId, ev.cardId);
        if (!this.cs.oppDeckGenerated.has(ev.entityId)) this.oppDecRemaining(ev.cardId);
        this.cs.oppDeckDebited.add(ev.entityId);
      }
      const card = this.cardsDb.getByAlias(ev.cardId);
      if (ev.beingPlayed) {
        this.cs.oppCardsPlayedThisTurn++;
        this.noteDragonPlayed(ev.cardId, false);
        this.noteSpellOrElemental(card, false);
        this.noteClassPlayed(ev.cardId, false);
      }
      if (card?.type === 'SPELL' && card.spellSchool) {
        this.cs.oppSpellSchools.set(
          card.spellSchool,
          (this.cs.oppSpellSchools.get(card.spellSchool) ?? 0) + 1,
        );
      }
    }
    // 衍生/召唤进场提醒：非从手牌打出的入场（token 生成、复活、从牌库拉出）
    if (
      ev.to === 'PLAY' &&
      ev.from !== 'HAND' &&
      ev.from !== 'PLAY' &&
      ev.cardId &&
      !ev.setupPhase &&
      !this.bg.bgMode
    ) {
      const t = this.cardsDb.getByAlias(ev.cardId)?.type;
      if (t === 'MINION' || t === 'WEAPON' || t === 'LOCATION' || t === undefined) {
        const cur = this.cs.oppSummoned.get(ev.cardId);
        if (cur) {
          cur.count++;
          if (!cur.creatorCardId && ev.creatorCardId) cur.creatorCardId = ev.creatorCardId;
        } else {
          this.cs.oppSummoned.set(ev.cardId, {
            count: 1,
            ...(ev.creatorCardId ? { creatorCardId: ev.creatorCardId } : {}),
          });
        }
      }
    }
    if (
      ev.from === 'PLAY' &&
      ev.to === 'GRAVEYARD' &&
      this.cardsDb.getByAlias(ev.cardId)?.type === 'MINION'
    ) {
      this.cs.oppMinionsDied++;
      this.cs.oppMinionsDiedThisTurn++;
      // 注意：随从死亡是动作的结果而非新动作，不作为落账边界——
      // 「打出随从→战吼杀敌→镜像实体才揭示」时，本动作的排除仍须整体作废。
      // 奥秘在其控制者（对手）回合不触发：对手回合的死亡（主动交换/他们的 AOE）不排除。
      // 亡语判定：实体 DEATHRATTLE tag（含动态赋予）优先，卡库 mechanics 兜底；均未知则不下结论
      if (this.cs.game.myTurn) {
        const died = this.cardsDb.getByAlias(ev.cardId);
        const dbDr = died ? !!died.mechanics?.includes('DEATHRATTLE') : undefined;
        const dbReborn = died ? !!died.mechanics?.includes('REBORN') : undefined;
        const dbOccupies = died ? !!(dbDr || dbReborn) : undefined;
        // 复生与亡语同样会占回腾出的格，救赎/轮回不得排除
        const dr = ev.deathrattle || ev.reborn ? true : dbOccupies;
        this.fireSecretTrigger('OPP_MINION_DIED', {
          ...(dr !== undefined ? { diedHasDeathrattle: dr } : {}),
        });
      }
    }
    // 对手手牌逐张追踪（入手）
    if (ev.to === 'HAND') {
      // CREATED→HAND（幸运币等）即使在调度阶段也标 generated；
      // 换入的牌是 DECK→HAND 且 duringMulligan，仍标 start
      const origin: 'start' | 'drawn' | 'created' =
        ev.from === 'CREATED'
          ? 'created'
          : ev.duringMulligan || ev.setupPhase
            ? 'start'
            : ev.from === 'DECK' && !fromMine
              ? 'drawn'
              : 'created';
      this.cs.oppHand.set(ev.entityId, {
        entityId: ev.entityId,
        turn: this.cs.game.turn,
        origin,
        ...(ev.cardId ? { cardId: ev.cardId } : {}),
        ...(ev.creatorCardId ? { creatorCardId: ev.creatorCardId } : {}),
      });
      adoptHandBuffs(this.handEnchantState(), ev.entityId);
    }
  }

  /** 奥秘区跟踪：对手盖下隐藏奥秘 / 奥秘离区 */
  private applySecretsZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.to === 'SECRET' && ev.cardId && ev.controller === this.cs.myPlayerId) {
      this.cs.mySecretCards.set(ev.entityId, ev.cardId);
    } else if (ev.to === 'SECRET' && !ev.cardId) {
      this.cs.activeSecrets.set(ev.entityId, new Set());
      const creator =
        ev.creatorCardId ??
        (ev.creatorDbfId ? this.cardsDb.getByDbf(ev.creatorDbfId)?.id : undefined);
      if (creator) this.cs.secretCreators.set(ev.entityId, creator);
    } else if (ev.from === 'SECRET' && ev.to !== 'SECRET') {
      // 触发揭示（TRIGGER 块内离区）：本动作可能已被该奥秘改写/终止，
      // 缓冲中的排除对其余在场奥秘全部作废（被摧毁的离区不作废）
      if (ev.secretTriggered) this.cs.pendingSecretElims = [];
      this.cs.activeSecrets.delete(ev.entityId);
      this.cs.secretCreators.delete(ev.entityId);
      this.cs.mySecretCards.delete(ev.entityId);
    }
  }

  /** 维护场上随从登记（奥秘条件 + 入场序）；MINION 进随从表，已知非占格类型不进未知项 */
  private trackMinionsInPlay(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.to === 'PLAY') {
      const card = ev.cardId ? this.cardsDb.get(ev.cardId) : undefined;
      const type =
        card?.type || (ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined);
      if (type === 'MINION') {
        const prev = this.cs.minionsInPlay.get(ev.entityId);
        this.cs.minionsInPlay.set(ev.entityId, {
          controller: ev.controller,
          cardId: ev.cardId,
          seq: prev?.seq ?? ++this.cs.playSeq,
        });
        this.cs.unknownTypeInPlay.delete(ev.entityId);
      } else if (type && NON_BOARD_OCCUPANCY_TYPES.has(type)) {
        // 武器/英雄/法术/地标等：地标占格由 effects 计，其余不占随从格
        this.cs.unknownTypeInPlay.delete(ev.entityId);
      } else {
        // 卡库未知 / CARDTYPE 未揭示：可能占格。计入占格口径的未知项，
        // 防止 ownerBoardOccupancy 低估导致召唤类奥秘在满场时被误排除
        this.cs.unknownTypeInPlay.set(ev.entityId, ev.controller);
      }
    } else if (ev.from === 'PLAY') {
      this.cs.minionsInPlay.delete(ev.entityId);
      this.cs.unknownTypeInPlay.delete(ev.entityId);
      this.clearConstructedBoardCombat(ev.entityId);
      this.cs.weaponAtk.delete(ev.entityId);
    }
  }

  /** 触发时刻的奥秘条件上下文（对手=奥秘所有者；我方=动作方） */
  private secretCtx(): SecretTriggerCtx {
    let owner = 0;
    let actor = 0;
    for (const m of this.cs.minionsInPlay.values()) {
      if (m.controller === this.cs.myPlayerId) actor++;
      else owner++;
    }
    // 占格口径：随从+地标+未知类型实体（召唤类满场判定；地标也占 7 上限格位；
    // 未知实体宁可高估占格——高估→漏排除安全，低估→满场误判有空位→误排除）
    let ownerOccupancy = owner;
    for (const e of this.cs.effects.values()) {
      if (e.kind === 'location' && e.controller !== this.cs.myPlayerId) ownerOccupancy++;
    }
    let ownerUnknown = 0;
    for (const c of this.cs.unknownTypeInPlay.values()) {
      if (c !== this.cs.myPlayerId) {
        ownerOccupancy++;
        ownerUnknown++;
      }
    }
    return {
      ownerMinionsInPlay: owner,
      ownerBoardOccupancy: ownerOccupancy,
      actorMinionsInPlay: actor,
      ownerHandSize: this.cs.counts.oppHand,
      actorCardsPlayedThisTurn: this.cs.myCardsPlayedThisTurn,
      actorCardsDrawnThisTurn: this.cs.myCardsDrawnThisTurn,
      isActorTurn: this.cs.game.myTurn,
      ownerHasUnknownInPlay: ownerUnknown > 0,
    };
  }

  /**
   * 新动作边界：把上一动作缓冲的排除落账（若期间无奥秘触发揭示）。
   * 一次动作若触发了某个奥秘，先触发的奥秘可能改写/终止动作，
   * 其余在场奥秘不再套用本动作的排除（HDT 同语义，方向安全）。
   */
  private beginSecretAction(): void {
    if (this.cs.pendingSecretElims.length === 0) return;
    for (const p of this.cs.pendingSecretElims) {
      // 存活门：清算要摧毁造成伤害的随从，该随从落账时已离场（阵亡/弹回/变形）
      // 则清算可能因无目标而根本没触发——整条放弃（宁可漏排除）
      if (
        p.requireInPlayEntityId !== undefined &&
        !this.cs.minionsInPlay.has(p.requireInPlayEntityId)
      ) {
        continue;
      }
      for (const eid of p.targets) {
        const set = this.cs.activeSecrets.get(eid);
        if (!set) continue;
        for (const id of p.ids) set.add(id);
      }
    }
    this.cs.pendingSecretElims = [];
  }

  private fireSecretTrigger(
    trigger: SecretTrigger,
    extra?: Partial<SecretTriggerCtx>,
    opts?: { requireInPlayEntityId?: number },
  ): void {
    if (this.cs.activeSecrets.size === 0) return;
    const ctx = extra ? { ...this.secretCtx(), ...extra } : this.secretCtx();
    const eliminated = secretsEliminatedBy(trigger, ctx);
    if (eliminated.length === 0) return;
    // 单奥秘：即使本动作触发了它，它也会随揭示整体移除，立即落账无害。
    // 多奥秘：延迟到下一动作边界落账，期间出现触发揭示则整体作废。
    // 带存活门的排除（清算）不走立即通道：存活与否要等本动作死亡结算完才可知
    if (opts?.requireInPlayEntityId === undefined && this.cs.activeSecrets.size <= 1) {
      for (const set of this.cs.activeSecrets.values()) {
        for (const id of eliminated) set.add(id);
      }
      return;
    }
    this.cs.pendingSecretElims.push({
      ids: eliminated,
      targets: [...this.cs.activeSecrets.keys()],
      ...(opts?.requireInPlayEntityId !== undefined
        ? { requireInPlayEntityId: opts.requireInPlayEntityId }
        : {}),
    });
  }

  /** 手动排除/恢复某个奥秘候选 */
  toggleSecret(cardId: string): void {
    const nid = normalizeSecretId(cardId);
    if (this.cs.secretManualExcluded.has(nid)) this.cs.secretManualExcluded.delete(nid);
    else this.cs.secretManualExcluded.add(nid);
    this.onChange();
  }

  secretVM(): SecretVM | null {
    if (this.cs.activeSecrets.size === 0) return null;
    const klass = this.classOfPlayer(this.resolveOppPid());
    const format = this.constructedFormat();
    const pool = klass ? this.cardsDb.secretsOfClass(klass, format) : [];
    const poolIds = pool.map((c) => c.id);
    const sets = [...this.cs.activeSecrets.entries()].map(([eid, elim]) => {
      const creator = this.cs.secretCreators.get(eid);
      if (!creator) return elim;
      const allowed = secretIdsFromRelatedCards(this.cardsDb.relatedGroupsOf(creator).tokens);
      const extra = secretSourceEliminations(poolIds, allowed);
      if (!extra.length) return elim;
      const merged = new Set(elim);
      for (const id of extra) merged.add(id);
      return merged;
    });
    const candidates = pool.map((c) => {
      const nid = normalizeSecretId(c.id);
      const eliminatedEverywhere = sets.every((s) => s.has(nid));
      return {
        cardId: c.id,
        name: c.name,
        cost: c.cost,
        possible: !this.cs.secretManualExcluded.has(nid) && !eliminatedEverywhere,
      };
    });
    return { count: this.cs.activeSecrets.size, candidates };
  }

  /**
   * Arena 的 Discover 池按官方规则包含 Wild；隐藏奥秘来源不明时也取该保守并集。
   * 七系列白名单只属于 draft 牌池，不能复用于生成候选。
   */
  private constructedFormat(): CardPoolFormat {
    const gt = this.cs.meta.gameType ?? '';
    if (gt === 'GT_ARENA' || gt === 'GT_UNDERGROUND_ARENA') return 'wild';
    if (gt === 'GT_TAVERNBRAWL') return 'wild';
    return this.cs.game.formatType === 'FT_STANDARD' ? 'standard' : 'wild';
  }

  private collectGrave(mine: boolean, ev: Extract<PowerEvent, { type: 'zone' }>): void {
    let kind: GraveKind | null = null;
    if (ev.from === 'PLAY' && this.cardsDb.get(ev.cardId)?.type === 'MINION') {
      kind = 'died';
    } else if (ev.from === 'HAND' && !ev.beingPlayed) {
      kind = 'discarded';
    } else if (ev.from === 'DECK') {
      kind = 'milled';
    }
    if (!kind) return;
    const map = mine ? this.cs.myGrave : this.cs.oppGrave;
    const key = `${ev.cardId}\0${kind}`;
    const cur = map.get(key);
    if (cur) {
      cur.count++;
      if (kind === 'died') {
        (cur.diedTurns ??= []).push(this.cs.game.turn);
        cur.lastSeq = ++this.cs.deathSeq;
      }
    } else {
      map.set(key, {
        cardId: ev.cardId,
        count: 1,
        kind,
        ...(kind === 'died' ? { diedTurns: [this.cs.game.turn], lastSeq: ++this.cs.deathSeq } : {}),
      });
    }
  }

  private sideGraveVM(map: Map<string, GraveEntry>): GraveCardVM[] {
    return sideGraveVM(map, (id) => this.cardsDb.get(id));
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

  private poolByKind(kind: PoolKind): CardData[] {
    if (kind === 'resurrect') return this.resurrectPool();
    if (kind === 'deathrattle') return this.deathrattlePool();
    if (kind === 'murloc') return this.murlocPool();
    if (kind === 'mech') return this.mechPool();
    return this.tauntPool();
  }

  /** 徽章：数量按死亡次数累加；names 取费用序前几张；cards 供墓地专用列表 */
  private poolBadge(cards: CardData[], titleLimit = 5): GravePoolBadgeVM {
    return poolBadgeOf(cards, this.cs.myGrave, titleLimit);
  }

  graveVM(): GraveVM | null {
    return graveVMFrom(this.cs.myGrave, this.cs.oppGrave, (id) => this.cardsDb.get(id));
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
    const myTribes = uniqueMinionRaces(this.cs.myPlayed.keys(), (id) => this.cardsDb.getByAlias(id));
    const oppTribes = uniqueMinionRaces(this.cs.oppPlayed.keys(), (id) => this.cardsDb.getByAlias(id));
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
      oppStarshipPieces === 0;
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

  private noteDragonPlayed(cardId: string, mine: boolean): void {
    if (!this.cardsDb.getByAlias(cardId)?.races?.includes('DRAGON')) return;
    if (mine) this.cs.myDragonsPlayed++;
    else this.cs.oppDragonsPlayed++;
  }

  /** 本职业非中立牌打出次数（Lightray 等） */
  private noteClassPlayed(cardId: string, mine: boolean): void {
    const card = this.cardsDb.getByAlias(cardId);
    const pid = mine ? this.cs.myPlayerId : this.resolveOppPid();
    const klass = this.classOfPlayer(pid);
    if (!card || !klass) return;
    const want = klass.toUpperCase();
    const classes = new Set(
      [card.cardClass, ...(card.classes ?? [])]
        .map((c) => (c ?? '').toUpperCase())
        .filter((c) => c && c !== 'NEUTRAL'),
    );
    if (!classes.has(want)) return;
    if (mine) this.cs.myClassPlayed++;
    else this.cs.oppClassPlayed++;
  }

  private noteSpellOrElemental(
    card: { type?: string; races?: string[] } | undefined,
    mine: boolean,
  ): void {
    if (!card) return;
    if (card.type === 'SPELL') {
      if (mine) this.cs.mySpellsThisTurn++;
      else this.cs.oppSpellsThisTurn++;
    }
    if (cardIsElemental(card)) {
      if (mine) this.cs.myElementalsThisTurn++;
      else this.cs.oppElementalsThisTurn++;
    }
  }

  /** 根据 zone 事件维护武器 / 任务 / 地标 */
  private trackEffectsZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    // 离场：武器 / 地标离开 PLAY
    if (ev.from === 'PLAY' && ev.to !== 'PLAY') {
      const cur = this.cs.effects.get(ev.entityId);
      if (cur && (cur.kind === 'weapon' || cur.kind === 'location')) {
        this.cs.effects.delete(ev.entityId);
      }
    }
    // 离场：任务离开 SECRET（与隐藏奥秘共存：奥秘 cardId 为空，任务有 cardId）
    if (ev.from === 'SECRET' && ev.to !== 'SECRET') {
      const cur = this.cs.effects.get(ev.entityId);
      if (cur?.kind === 'quest') {
        this.cs.effects.delete(ev.entityId);
        this.cs.questTagCache.delete(ev.entityId);
      }
    }

    if (!ev.cardId) return;
    const card = this.cardsDb.get(ev.cardId);

    // 入场：武器 / 地标进入 PLAY
    if (ev.to === 'PLAY') {
      if (card?.type === 'WEAPON') {
        this.cs.effects.set(ev.entityId, {
          entityId: ev.entityId,
          cardId: ev.cardId,
          controller: ev.controller,
          kind: 'weapon',
        });
      } else if (card?.type === 'LOCATION') {
        this.cs.effects.set(ev.entityId, {
          entityId: ev.entityId,
          cardId: ev.cardId,
          controller: ev.controller,
          kind: 'location',
        });
      }
    }

    // 入场：任务进入 SECRET（mechanics 含 QUEST / QUESTLINE / SIDEQUEST）
    if (ev.to === 'SECRET' && card?.mechanics?.some((m) => QUEST_MECHANICS.has(m))) {
      const cached = this.cs.questTagCache.get(ev.entityId);
      this.cs.effects.set(ev.entityId, {
        entityId: ev.entityId,
        cardId: ev.cardId,
        controller: ev.controller,
        kind: 'quest',
        progress: cached?.progress,
        total: cached?.total,
      });
    }
  }

  /** 应用 QUEST_PROGRESS / QUEST_PROGRESS_TOTAL / 武器耐久 / 地标冷却 */
  private applyEffectTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    if (ev.tag === 'QUEST_PROGRESS' || ev.tag === 'QUEST_PROGRESS_TOTAL') {
      const cached = this.cs.questTagCache.get(ev.entityId) ?? {};
      if (ev.tag === 'QUEST_PROGRESS') cached.progress = ev.value;
      else cached.total = ev.value;
      this.cs.questTagCache.set(ev.entityId, cached);
      const entry = this.cs.effects.get(ev.entityId);
      if (entry?.kind === 'quest') {
        if (cached.progress != null) entry.progress = cached.progress;
        if (cached.total != null) entry.total = cached.total;
        if (ev.cardId) entry.cardId = ev.cardId;
      }
      return;
    }
    const entry = this.cs.effects.get(ev.entityId);
    if (!entry) return;
    if (ev.tag === 'DURABILITY' && entry.kind === 'weapon') entry.durability = ev.value;
    else if (ev.tag === 'DAMAGE' && entry.kind === 'weapon') entry.damage = ev.value;
    else if (ev.tag === 'ATK' && entry.kind === 'weapon') entry.atk = ev.value;
    else if (ev.tag === 'LOCATION_ACTION_COOLDOWN' && entry.kind === 'location') {
      entry.cooldown = ev.value;
    }
  }

  /** 注册 / 更新战棋英雄；跳过我方主英雄重复实体 */
  private ensureBgHero(entityId: number, cardId: string, playerId: number): BgHeroEntry | null {
    if (!entityId) return null;
    const mappedEntityId = playerId ? this.bg.bgPlayerHero.get(playerId) : undefined;
    const mapped = mappedEntityId ? this.bg.heroesBg.get(mappedEntityId) : undefined;
    // PLAYER_TECH_LEVEL 等标签可能先在 Player 实体上创建无 cardId 占位。
    // 真 HERO 到达时迁移同一对象，保留饰品/等级/历史，且修正 playerId→hero 映射。
    if (cardId && mapped && mappedEntityId !== entityId && !mapped.heroCardId) {
      const target = this.bg.heroesBg.get(entityId);
      if (target && target !== mapped) {
        // 真英雄可能先以空 CardID 建立自己的占位；合并而非放弃 Player 占位迁移。
        if (target.healthKnown) {
          mapped.health = target.health;
          mapped.healthKnown = true;
        }
        if (target.armor !== 0) mapped.armor = target.armor;
        if (target.damage !== 0) mapped.damage = target.damage;
        mapped.techLevel = target.techLevel ?? mapped.techLevel;
        mapped.place = target.place ?? mapped.place;
        mapped.isNextOpponent = target.isNextOpponent || mapped.isNextOpponent;
        mapped.lastBoard = target.lastBoard ?? mapped.lastBoard;
        if (target.boards?.length) {
          const boards = new Map((mapped.boards ?? []).map((board) => [board.turn, board]));
          for (const board of target.boards) boards.set(board.turn, board);
          mapped.boards = [...boards.values()]
            .sort((a, b) => a.turn - b.turn)
            .slice(-BG_BOARDS_MAX);
        }
        for (const trinket of target.trinkets ?? []) {
          this.pushHeroTrinket(mapped, trinket.entityId, trinket.cardId);
        }
        if (target.tierUps?.length) {
          const tierUps = new Map(
            (mapped.tierUps ?? []).map((item) => [`${item.tier}:${item.turn}`, item]),
          );
          for (const item of target.tierUps) tierUps.set(`${item.tier}:${item.turn}`, item);
          mapped.tierUps = [...tierUps.values()].sort((a, b) => a.turn - b.turn);
        }
        this.bg.heroesBg.delete(entityId);
      }
      this.bg.heroesBg.delete(mappedEntityId!);
      mapped.entityId = entityId;
      mapped.heroCardId = cardId;
      mapped.playerId = playerId;
      mapped.isNextOpponent = playerId > 0 && playerId === this.bg.bgNextOppPid;
      this.bg.heroesBg.set(entityId, mapped);
      this.bg.bgPlayerHero.set(playerId, entityId);
      if (this.bg.bgMyHeroEid === mappedEntityId || playerId === this.cs.myPlayerId) {
        this.bg.bgMyHeroEid = entityId;
      }
      this.attachPendingBgTrinkets(mapped, playerId);
      return mapped;
    }
    const existing = this.bg.heroesBg.get(entityId);
    if (existing) {
      if (cardId && !existing.heroCardId) existing.heroCardId = cardId;
      if (playerId && !existing.playerId) {
        existing.playerId = playerId;
        this.bg.bgPlayerHero.set(playerId, entityId);
        this.attachPendingBgTrinkets(existing, playerId);
      }
      return existing;
    }
    // 我方已有真实主英雄时，同 playerId 的后续 HERO 视为重复（如切换皮肤）。
    // bgMyHeroEid 若仍指向无 cardId 的 Player 占位，匿名真英雄必须先建自己的实体以接住生命/护甲。
    const currentMyHero = this.bg.bgMyHeroEid ? this.bg.heroesBg.get(this.bg.bgMyHeroEid) : undefined;
    if (
      playerId &&
      playerId === this.cs.myPlayerId &&
      this.bg.bgMyHeroEid &&
      this.bg.bgMyHeroEid !== entityId &&
      !!currentMyHero?.heroCardId
    ) {
      return null;
    }
    const entry: BgHeroEntry = {
      entityId,
      playerId,
      heroCardId: cardId,
      health: 0,
      armor: 0,
      damage: 0,
      isNextOpponent: playerId > 0 && playerId === this.bg.bgNextOppPid,
    };
    this.bg.heroesBg.set(entityId, entry);
    if (playerId) {
      // 匿名真英雄实体到达时先保留已有 Player 占位映射；身份揭示后再原子迁移。
      if (!mappedEntityId || mappedEntityId === entityId || cardId) {
        this.bg.bgPlayerHero.set(playerId, entityId);
        this.attachPendingBgTrinkets(entry, playerId);
      }
    }
    if (playerId === this.cs.myPlayerId && !this.bg.bgMyHeroEid) this.bg.bgMyHeroEid = entityId;
    return entry;
  }

  private beginBgBoardSnap(): void {
    // 开战前冻结「差一张」快照：战斗克隆/阵亡会搅乱 PLAY 计数
    this.bg.bgTriplesFrozen = false;
    this.refreshBgTriplesNear();
    this.bg.bgTriplesFrozen = true;
    this.bg.bgBoardBuf.clear();
    this.bg.bgDuoBoardBuf.clear();
    this.bg.bgDuoObservedPids.clear();
    this.bg.bgDuoCombatBoards.clear();
    if (this.cs.myPlayerId > 0) this.bg.bgDuoObservedPids.add(this.cs.myPlayerId);
    this.bg.bgBoardCollecting = true;
    this.bg.bgBoardFrozen = false;
    this.bg.bgBoardOwnerPid = this.bg.bgNextOppPid;
    // 冻结战斗回合号：commit 时 TURN 可能已前进
    this.bg.bgBoardSnapTurn = this.cs.game.turn;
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
    const st = this.bg.bgMinionCombat.get(entityId);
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
    if (st?.venomous) card.venomous = true;
    if (st?.windfury) card.windfury = true;
    if (st?.reborn) card.reborn = true;
    if (st?.cleave) card.cleave = true;
    if (st?.megaWindfury) card.megaWindfury = true;
    // 酒馆等级来自卡库（模拟器用于估算英雄伤害；缺数据时留空）
    const techLevel = this.cardsDb.get(cardId)?.techLevel;
    if (techLevel != null) card.techLevel = techLevel;
    return card;
  }

  /** 把当前我方 PLAY 区随从复制为 myCombatBoard */
  private snapshotMyCombatBoard(): void {
    const cards: BgBoardCardVM[] = [];
    const entries = [...this.bg.bgMyPlayMinions].sort(
      ([a], [b]) => (this.bg.bgPlayPos.get(a) ?? 99) - (this.bg.bgPlayPos.get(b) ?? 99) || a - b,
    );
    for (const [eid, info] of entries) {
      cards.push(this.makeBgBoardCard(eid, info.cardId, info.name, info.cost));
    }
    this.bg.myCombatBoard = {
      turn: this.bg.bgBoardSnapTurn || this.cs.game.turn,
      cards,
    };
  }

  /** 同 turn 覆盖写入；超出上限丢弃最旧 */
  private appendBoardsHistory(list: BgBoardSnap[], cards: BgBoardCardVM[]): void {
    const turn = this.bg.bgBoardSnapTurn || this.cs.game.turn;
    const entry: BgBoardSnap = { turn, cards: cards.map((c) => ({ ...c })) };
    const idx = list.findIndex((b) => b.turn === turn);
    if (idx >= 0) list[idx] = entry;
    else list.push(entry);
    while (list.length > BG_BOARDS_MAX) list.shift();
  }

  /**
   * 归属成功：更新 lastBoard + boards 历史。
   * simNow=false 时阵容实时更新、模拟走防抖（战斗中逐随从入场不必每只都跑一轮 basic+pro）。
   */
  private applyBgBoardSnap(snap: BgBoardCardVM[], simNow = true): void {
    let target: BgHeroEntry | undefined;
    if (this.bg.bgBoardOwnerPid) {
      const eid = this.bg.bgPlayerHero.get(this.bg.bgBoardOwnerPid);
      if (eid) target = this.bg.heroesBg.get(eid);
    }
    if (!target) target = [...this.bg.heroesBg.values()].find((h) => h.isNextOpponent);
    if (target) {
      this.bg.bgLastCombatOppPid = target.playerId;
      this.bg.bgLastBoardGlobalKnown = false;
      target.lastBoard = snap;
      if (!target.boards) target.boards = [];
      this.appendBoardsHistory(target.boards, snap);
    } else {
      this.bg.bgLastCombatOppPid = 0;
      this.bg.bgLastBoardGlobal = snap;
      this.bg.bgLastBoardGlobalKnown = true;
      this.appendBoardsHistory(this.bg.bgBoardsGlobal, snap);
    }
    if (simNow) {
      if (this.bgSimDebounce) {
        clearTimeout(this.bgSimDebounce);
        this.bgSimDebounce = null;
      }
      this.refreshBgSim();
    } else {
      this.scheduleBgSimRefresh();
    }
  }

  /** 战斗中实时模拟的防抖调度：静默 bgSimDebounceMs 后跑一次 */
  private scheduleBgSimRefresh(): void {
    if (this.bgSimDebounce) clearTimeout(this.bgSimDebounce);
    this.bgSimDebounce = setTimeout(() => {
      this.bgSimDebounce = null;
      // 局已结束/已离开战棋：不再刷新（gameOver 也会清计时器，此为双保险）
      if (!this.bg.bgMode || !this.cs.game.inGame) return;
      this.refreshBgSim();
      // 定时器回调在 feedPower 批之外，需要自行通知
      this.onChange();
    }, this.bgSimDebounceMs);
  }

  private commitBgBoardSnap(): void {
    if (!this.bg.bgBoardCollecting && this.bg.bgBoardBuf.size === 0) return;
    this.bg.bgBoardCollecting = false;
    this.commitBgDuoBoards();
    const snap = this.bgBoardBufCards();
    this.bg.bgBoardBuf.clear();
    this.bg.bgDuoBoardBuf.clear();
    // 战斗收束：立即结算一次（并取消排队中的防抖模拟）
    this.applyBgBoardSnap(snap, true);
  }

  private attachBgBoardLive(): void {
    const snap = this.bgBoardBufCards();
    // 战斗中逐随从入场：只同步 UI 阵容，模拟防抖
    this.applyBgBoardSnap(snap, false);
  }

  private bgBoardBufCards(): BgBoardCardVM[] {
    return [...this.bg.bgBoardBuf.entries()]
      .sort(([a], [b]) => (this.bg.bgPlayPos.get(a) ?? 99) - (this.bg.bgPlayPos.get(b) ?? 99) || a - b)
      .map(([, card]) => ({ ...card }));
  }

  private bgDuoBoardCards(playerId: number): BgBoardCardVM[] {
    const board = this.bg.bgDuoBoardBuf.get(playerId);
    if (!board) return [];
    return [...board.entries()]
      .sort(([a], [b]) => (this.bg.bgPlayPos.get(a) ?? 99) - (this.bg.bgPlayPos.get(b) ?? 99) || a - b)
      .map(([, card]) => ({ ...card }));
  }

  private commitBgDuoBoards(): void {
    if (!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO')) return;
    this.bg.bgDuoCombatBoards.clear();
    if (this.bg.myCombatBoard) {
      this.bg.bgDuoCombatBoards.set(this.cs.myPlayerId, {
        turn: this.bg.myCombatBoard.turn,
        cards: this.bg.myCombatBoard.cards.map((card) => ({ ...card })),
      });
    }
    const oppPid = this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
    const knownPlayers = new Set(this.bg.bgDuoObservedPids);
    for (const playerId of [
      this.cs.myPlayerId,
      this.bgTeammateOf(this.cs.myPlayerId),
      oppPid,
      this.bgTeammateOf(oppPid),
    ]) {
      if (playerId > 0) knownPlayers.add(playerId);
    }
    for (const playerId of knownPlayers) {
      if (playerId === this.cs.myPlayerId) continue;
      this.bg.bgDuoCombatBoards.set(playerId, {
        turn: this.bg.bgBoardSnapTurn || this.cs.game.turn,
        cards: this.bgDuoBoardCards(playerId),
      });
    }
  }

  /** 我方/对手酒馆等级（缺省 1；与 overlayCounters.bgTechLevelOrDefault 同口径） */
  private bgTechLevelForPlayer(playerId: number): number {
    const eid = this.bg.bgPlayerHero.get(playerId);
    const h = eid ? this.bg.heroesBg.get(eid) : undefined;
    return h?.techLevel && h.techLevel > 0 ? h.techLevel : 1;
  }

  /** 当前有效生命（剩余生命 + 护甲）；日志尚无可靠生命时返回 undefined。 */
  private bgEffectiveHealthForPlayer(playerId: number): number | undefined {
    const eid = this.bg.bgPlayerHero.get(playerId);
    const h = eid ? this.bg.heroesBg.get(eid) : undefined;
    if (!h) return undefined;
    return bgTagEffectiveHealth(h.health, h.damage, h.armor, h.healthKnown);
  }

  /** 仅完整识别标准八人大厅时才认为伤害上限上下文可靠。 */
  private bgDamageCapContext(): { currentTurn: number; numberOfPlayersAlive: number } | undefined {
    const candidates = [...this.bg.heroesBg.values()].filter(
      (h) =>
        h.playerId > 0 &&
        !!h.heroCardId &&
        h.heroCardId !== 'TB_BaconShop_HERO_PH' &&
        h.heroCardId !== 'TB_BaconShopBob',
    );
    const byPlayer = new Map<number, BgHeroEntry>();
    for (const hero of candidates) {
      const prior = byPlayer.get(hero.playerId);
      if (!prior || (!prior.healthKnown && hero.healthKnown)) byPlayer.set(hero.playerId, hero);
    }
    const heroes = [...byPlayer.values()];
    if (heroes.length !== 8 || heroes.some((hero) => !hero.healthKnown)) return undefined;
    const numberOfPlayersAlive = heroes.filter(
      (h) => h.health > 0 && h.health - h.damage + h.armor > 0,
    ).length;
    if (numberOfPlayersAlive <= 0) return undefined;
    return {
      currentTurn: Math.max(1, Math.ceil((this.bg.bgBoardSnapTurn || this.cs.game.turn || 1) / 2)),
      numberOfPlayersAlive,
    };
  }

  private latestOppBoardCards(): BgBoardCardVM[] | null {
    const lockedPid = this.bg.bgBoardOwnerPid || this.bg.bgLastCombatOppPid;
    const lockedEid = lockedPid ? this.bg.bgPlayerHero.get(lockedPid) : undefined;
    const locked = lockedEid ? this.bg.heroesBg.get(lockedEid) : undefined;
    if (lockedPid) {
      if (locked?.lastBoard) return locked.lastBoard;
      const latest = locked?.boards?.length
        ? [...locked.boards].sort((a, b) => b.turn - a.turn)[0]
        : undefined;
      return latest?.cards ?? null;
    }
    const next = [...this.bg.heroesBg.values()].find((h) => h.isNextOpponent);
    if (next?.lastBoard) return next.lastBoard;
    if (next?.boards?.length) {
      const latest = [...next.boards].sort((a, b) => b.turn - a.turn)[0];
      if (latest) return latest.cards;
    }
    if (this.bg.bgLastBoardGlobalKnown) return this.bg.bgLastBoardGlobal;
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
    if (c.venomous) s.venomous = true;
    if (c.windfury) s.windfury = true;
    if (c.reborn) s.reborn = true;
    if (c.techLevel != null) s.techLevel = c.techLevel;
    if (c.cleave) s.cleave = true;
    if (c.megaWindfury) s.megaWindfury = true;
    return s;
  }

  private bgHeroForPlayer(playerId: number): string | undefined {
    const entityId = this.bg.bgPlayerHero.get(playerId);
    return entityId ? this.bg.heroesBg.get(entityId)?.heroCardId : undefined;
  }

  private bgDuoBoardForPlayer(playerId: number): BgBoardCardVM[] | null {
    const snap = this.bg.bgDuoCombatBoards.get(playerId);
    if (snap) return snap.cards;
    const entityId = this.bg.bgPlayerHero.get(playerId);
    const hero = entityId ? this.bg.heroesBg.get(entityId) : undefined;
    if (hero?.healthKnown && hero.health - hero.damage + hero.armor <= 0) return [];
    return null;
  }

  private bgDuoTeams(oppPid: number): {
    myMatePid: number;
    oppMatePid: number;
    myMate: BgBoardCardVM[];
    oppMate: BgBoardCardVM[];
  } | null {
    if (!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO')) return null;
    const myMatePid = this.bgTeammateOf(this.cs.myPlayerId);
    const oppMatePid = this.bgTeammateOf(oppPid);
    if (!myMatePid || !oppMatePid) return null;
    const myMate = this.bgDuoBoardForPlayer(myMatePid);
    const oppMate = this.bgDuoBoardForPlayer(oppMatePid);
    if (!myMate || !oppMate) return null;
    return { myMatePid, oppMatePid, myMate, oppMate };
  }

  /** TEAM_ID 晚到时，按正常 freeze 规则为已知且存活的空队友补建显式空盘。 */
  private completeFrozenDuoTeamBoards(): void {
    if (!this.bg.bgBoardFrozen) return;
    const oppPid = this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
    const players = [
      this.cs.myPlayerId,
      this.bgTeammateOf(this.cs.myPlayerId),
      oppPid,
      this.bgTeammateOf(oppPid),
    ];
    for (const playerId of players) {
      if (!playerId || this.bg.bgDuoCombatBoards.has(playerId)) continue;
      const heroEntityId = this.bg.bgPlayerHero.get(playerId);
      const hero = heroEntityId ? this.bg.heroesBg.get(heroEntityId) : undefined;
      if (hero?.healthKnown && hero.health - hero.damage + hero.armor <= 0) continue;
      this.bg.bgDuoCombatBoards.set(playerId, {
        turn: this.bg.bgBoardSnapTurn || this.cs.game.turn,
        cards: this.bgDuoBoardCards(playerId),
      });
    }
  }

  private bgCombatHasKnownTrinket(oppPid: number, isDuo: boolean): boolean {
    if (this.bg.bgMyTrinkets.size > 0) return true;
    const players = [
      this.cs.myPlayerId,
      oppPid,
      ...(isDuo ? [this.bgTeammateOf(this.cs.myPlayerId), this.bgTeammateOf(oppPid)] : []),
    ];
    return players.some((playerId) => {
      if (playerId > 0 && (this.bg.bgPendingTrinkets.get(playerId)?.size ?? 0) > 0) return true;
      const entityId = playerId > 0 ? this.bg.bgPlayerHero.get(playerId) : undefined;
      return !!entityId && !!this.bg.heroesBg.get(entityId)?.trinkets?.length;
    });
  }

  /**
   * 双方阵容就绪且 showBgSim 时跑本地模拟，写入百分比胜率。
   * 先同步 basic 兜底，再异步 Firestone pro 覆盖；悬浮层「重摆」走 IPC。
   */
  private refreshBgSim(): void {
    const isDuo = !!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO');
    this.bg.bgDuoDataReady = false;
    this.bg.bgSimUnsupportedReason = undefined;
    if (!this.bg.bgMode || this.getSettings().showBgSim === false) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      return;
    }
    const mineCards = this.bg.myCombatBoard?.cards;
    const oppPid = this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
    const oppCards = isDuo ? this.bgDuoBoardForPlayer(oppPid) : this.latestOppBoardCards();
    const duoTeams = isDuo ? this.bgDuoTeams(oppPid) : null;
    if (this.bg.bgDarkGiftSeen || this.bg.bgDarkGiftSeason) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      this.bg.bgSimUnsupportedReason = 'dark-gift';
      return;
    }
    if (this.bgCombatHasKnownTrinket(oppPid, isDuo)) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      this.bg.bgSimUnsupportedReason = 'trinket';
      return;
    }
    // 异常局（P0-2）：白名单外的异常无法确认引擎支持度，按 Dark Gift 先例
    // fail-close（隐藏概率 + 原因标签），绝不带着未建模的异常出伪精确结果。
    if (this.bg.bgAnomalyCardId && !isBgSimProSupportedAnomaly(this.bg.bgAnomalyCardId)) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      this.bg.bgSimUnsupportedReason = 'anomaly';
      return;
    }
    // 白名单内的异常：pro 引擎按 gameState.anomalies 正确建模；
    // basic 引擎完全不懂异常 → 本局 basic 结果（占位与回退）一律隐藏，只出 pro。
    const anomalyActive = !!this.bg.bgAnomalyCardId;
    if (!mineCards || !oppCards || (isDuo && !duoTeams)) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      return;
    }
    this.bg.bgDuoDataReady = isDuo;
    const myTier = this.bgTechLevelForPlayer(this.cs.myPlayerId);
    const oppTier = oppPid ? this.bgTechLevelForPlayer(oppPid) : 1;
    const myHealth = this.bgEffectiveHealthForPlayer(this.cs.myPlayerId);
    const oppHealth = oppPid ? this.bgEffectiveHealthForPlayer(oppPid) : undefined;
    const capContext = this.bgDamageCapContext();
    const damageCap = getBgDamageCap(
      capContext?.currentTurn,
      capContext?.numberOfPlayersAlive,
      isDuo,
    );
    const damageCapKnown = damageCap !== undefined;
    const knownHealth = {
      mine: damageCapKnown && myHealth != null,
      opp: damageCapKnown && oppHealth != null,
    };
    this.bg.bgSimTiers = { mine: myTier, opp: oppTier };
    const mine = mineCards.map((c) => this.cardToSim(c));
    const opp = oppCards.map((c) => this.cardToSim(c));
    const myMate = duoTeams?.myMate.map((card) => this.cardToSim(card)) ?? [];
    const oppMate = duoTeams?.oppMate.map((card) => this.cardToSim(card)) ?? [];
    const proUnsupported = [...mine, ...opp, ...myMate, ...oppMate].some(
      (minion) => minion.megaWindfury,
    );
    if (!isDuo && !anomalyActive) {
      const basic = simulateBattle(
        mine,
        opp,
        myTier,
        oppTier,
        proUnsupported ? FULL_BASIC_ITERS : undefined,
        undefined,
        {
          myHealth,
          oppHealth,
          damageCapKnown,
          damageCap,
        },
      );
      // trinketsUnknown：上方守卫保证进到这里时日志里没有任何已知饰品，
      // 但日志无法证明对手「没有」饰品 → 所有出概率的结果都标注乐观偏差（P3-31）。
      this.bg.bgSimResult = { ...summarizeSimResult(basic, knownHealth), trinketsUnknown: true };
    } else {
      this.bg.bgSimResult = null;
    }
    if (proUnsupported) {
      if (isDuo) this.bg.bgDuoDataReady = false;
      return;
    }

    const myHero = [...this.bg.heroesBg.values()].find(
      (h) => h.playerId === this.cs.myPlayerId,
    )?.heroCardId;
    const oppHeroEid = oppPid ? this.bg.bgPlayerHero.get(oppPid) : undefined;
    const oppHero = oppHeroEid ? this.bg.heroesBg.get(oppHeroEid)?.heroCardId : undefined;
    const seq = ++this.bgSimProSeq;
    void simulateBattlePro(mine, opp, {
      myHero,
      oppHero,
      myTier,
      oppTier,
      myHealth,
      oppHealth,
      currentTurn: capContext?.currentTurn,
      numberOfPlayersAlive: capContext?.numberOfPlayersAlive,
      damageCapKnown,
      // 白名单内异常入引擎（P0-2）；名单外已在上方 fail-close，不会走到这里
      ...(anomalyActive ? { anomalies: [this.bg.bgAnomalyCardId!] } : {}),
      ...(duoTeams
        ? {
            myTeammate: {
              board: myMate,
              hero: this.bgHeroForPlayer(duoTeams.myMatePid),
              tier: this.bgTechLevelForPlayer(duoTeams.myMatePid),
              health: this.bgEffectiveHealthForPlayer(duoTeams.myMatePid),
            },
            oppTeammate: {
              board: oppMate,
              hero: this.bgHeroForPlayer(duoTeams.oppMatePid),
              tier: this.bgTechLevelForPlayer(duoTeams.oppMatePid),
              health: this.bgEffectiveHealthForPlayer(duoTeams.oppMatePid),
            },
          }
        : {}),
    }).then((pro) => {
      if (seq !== this.bgSimProSeq) return;
      if (!pro) {
        // 异常局 basic 不可信（不建模异常）：pro 失败时保持隐藏，不回退 basic。
        if (isDuo || anomalyActive) {
          this.bg.bgSimResult = null;
          if (isDuo) this.bg.bgDuoDataReady = false;
          this.onChange();
          return;
        }
        const fullBasic = simulateBattle(mine, opp, myTier, oppTier, FULL_BASIC_ITERS, undefined, {
          myHealth,
          oppHealth,
          damageCapKnown,
          damageCap,
        });
        this.bg.bgSimResult = { ...summarizeSimResult(fullBasic, knownHealth), trinketsUnknown: true };
        this.onChange();
        return;
      }
      this.bg.bgSimResult = { ...summarizeSimResult(pro, knownHealth), trinketsUnknown: true };
      this.onChange();
    });
  }

  private noteBgPoolSeen(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (!ev.cardId || this.cs.bgPoolCounted.has(ev.entityId)) return;
    if (this.isBgBobController(ev.controller)) return;
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    const card = this.cardsDb.get(ev.cardId);
    const isMinion = explicitType ? explicitType === 'MINION' : !card?.type || card.type === 'MINION';
    if (!isMinion) return;
    this.cs.bgPoolCounted.add(ev.entityId);
    const base = bgPoolBaseId(ev.cardId);
    const golden = this.bg.bgPremiumEntities.has(ev.entityId) || /_G$/i.test(ev.cardId);
    const n = golden ? 3 : 1;
    this.cs.bgPoolSeen.set(base, (this.cs.bgPoolSeen.get(base) ?? 0) + n);
  }

  private isBgBobController(pid: number): boolean {
    const heroEid = this.bg.bgPlayerHero.get(pid);
    const h = heroEid ? this.bg.heroesBg.get(heroEid) : undefined;
    const id = h?.heroCardId ?? '';
    return id === 'TB_BaconShopBob' || id === 'TB_BaconShop_HERO_PH' || /BaconShopBob/i.test(id);
  }

  private trackBgShop(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.from === 'PLAY' && ev.to !== 'PLAY') this.bg.bgShop.delete(ev.entityId);
    if (!ev.cardId || ev.to !== 'PLAY' || !this.isBgBobController(ev.controller)) return;
    const card = this.cardsDb.getByAlias(ev.cardId);
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    if (explicitType ? explicitType !== 'MINION' : card?.type !== 'MINION') return;
    this.bg.bgShop.set(ev.entityId, {
      cardId: ev.cardId,
      name: card?.name ?? ev.cardId,
      cost: card?.cost ?? 0,
    });
  }

  private noteBgHpCurve(): void {
    const mineH = [...this.bg.heroesBg.values()].find((h) => h.playerId === this.cs.myPlayerId);
    if (!mineH) return;
    const mine = Math.max(0, mineH.health - mineH.damage) + mineH.armor;
    const oppH = [...this.bg.heroesBg.values()].find(
      (h) => h.playerId > 0 && h.playerId === (this.bg.bgLastCombatOppPid || this.bg.bgNextOppPid),
    );
    const opp = oppH != null ? Math.max(0, oppH.health - oppH.damage) + oppH.armor : undefined;
    this.bg.bgHpCurve = snapshotBgHp(this.bg.bgHpCurve, {
      turn: this.cs.game.turn,
      mine,
      ...(opp != null ? { opp } : {}),
    });
  }

  /** 维护我方场上随从 Map（MINION 判定复用对手快照模式） */
  private trackBgMyPlayMinion(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.from === 'PLAY' && ev.to !== 'PLAY') {
      this.bg.bgMyPlayMinions.delete(ev.entityId);
      this.bg.bgMinionCombat.delete(ev.entityId);
    }
    if (ev.controller !== this.cs.myPlayerId || !ev.cardId || ev.to !== 'PLAY') return;
    const card = this.cardsDb.get(ev.cardId);
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    if (explicitType ? explicitType !== 'MINION' : card?.type !== 'MINION') return;
    this.bg.bgMyPlayMinions.set(ev.entityId, {
      cardId: ev.cardId,
      name: card?.name ?? ev.cardId,
      cost: card?.cost ?? 0,
    });
  }

  private refreshBgNextOppFlags(): void {
    for (const h of this.bg.heroesBg.values()) {
      h.isNextOpponent = h.playerId > 0 && h.playerId === this.bg.bgNextOppPid;
    }
  }

  /** zone：英雄入场注册；对手随从入 PLAY → lastBoard 缓冲；我方场上随从 Map */
  private trackBgZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    const isHero = explicitType ? explicitType === 'HERO' : this.looksLikeBgHero(ev.cardId);
    if (ev.to === 'PLAY' && ev.cardId && !isHero) this.noteBgPoolSeen(ev);
    if (ev.to === 'PLAY' && ev.cardId && isHero) {
      this.ensureBgHero(ev.entityId, ev.cardId, ev.controller);
      return;
    }
    if (ev.from === 'PLAY' && ev.to !== 'PLAY') {
      this.bg.bgPlayPos.delete(ev.entityId);
      if (this.bg.bgBoardCollecting) {
        this.bg.bgBoardBuf.delete(ev.entityId);
        for (const board of this.bg.bgDuoBoardBuf.values()) board.delete(ev.entityId);
      }
    }
    // 我方随从进/出 PLAY → 维护场上 Map（战斗开始时复制）
    this.trackBgMyPlayMinion(ev);
    this.trackBgShop(ev);
    // 对手随从首次成批出现：若尚未在收集，也开启一轮（保守：不依赖回合信号）
    if (ev.to === 'PLAY' && ev.cardId && ev.controller !== this.cs.myPlayerId && !isHero) {
      const card = this.cardsDb.get(ev.cardId);
      // CARDTYPE 可用时只信日志；缺失时再用卡库，二者都缺才保守兼容合成测试 id。
      if (explicitType ? explicitType !== 'MINION' : card?.type && card.type !== 'MINION') return;
      if (this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO')) {
        if (this.bg.bgBoardFrozen) return;
        if (!this.bg.bgBoardCollecting) this.beginBgBoardSnap();
        this.bg.bgDuoObservedPids.add(ev.controller);
        let board = this.bg.bgDuoBoardBuf.get(ev.controller);
        if (!board) {
          board = new Map();
          this.bg.bgDuoBoardBuf.set(ev.controller, board);
        }
        board.set(
          ev.entityId,
          this.makeBgBoardCard(ev.entityId, ev.cardId, card?.name ?? ev.cardId, card?.cost ?? 0),
        );
      }
      // Duo：队友随从绝不混入"对手阵容"（否则模拟胜率失真）。
      // 已知交手对手（bgNextOppPid）时仅收对手本人的随从；缺失时排除同队（TEAM_ID）
      if (
        this.bg.bgNextOppPid > 0
          ? ev.controller !== this.bg.bgNextOppPid
          : this.isBgTeammate(ev.controller)
      ) {
        return;
      }
      if (this.bg.bgBoardFrozen) return;
      if (!this.bg.bgBoardCollecting) this.beginBgBoardSnap();
      const name = card?.name ?? ev.cardId;
      const cost = card?.cost ?? 0;
      this.bg.bgBoardBuf.set(ev.entityId, this.makeBgBoardCard(ev.entityId, ev.cardId, name, cost));
      // 战斗中实时刷新，便于 UI 在回合切回前也能看到
      this.attachBgBoardLive();
    } else if (ev.from === 'PLAY' && ev.controller !== this.cs.myPlayerId) {
      this.bg.bgMinionCombat.delete(ev.entityId);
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
    this.noteBgDarkGift(ev.cardId);

    if (ev.to === 'PLAY' || ev.to === 'SETASIDE') {
      if (isBgAnomalyCard(card, ev.cardId)) {
        if (!this.bg.bgAnomalyCardId) this.bg.bgAnomalyCardId = ev.cardId;
        return;
      }
      if (isBgTrinketCard(card, ev.cardId)) {
        this.recordBgTrinket(ev.entityId, ev.cardId, ev.controller);
        return;
      }
    }

    // 已见种族仅在战棋局收集（避免普通对局污染）
    if (!this.bg.bgMode) return;
    if (this.looksLikeBgHero(ev.cardId)) return;
    if (card && card.type && card.type !== 'MINION') return;
    const races = card?.races;
    if (!races || races.length === 0) return;
    for (const r of races) {
      if (r && r !== 'ALL') this.bg.bgSeenRaces.add(r);
    }
  }

  private noteBgDarkGift(cardId: string): void {
    if (!/^BG36_MidGameEffect_.*e\d*$/i.test(cardId)) return;
    this.bg.bgDarkGiftSeen = true;
    this.failCloseBgDarkGift();
  }

  private applyConstructedHeroTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    const field = constructedHeroVitalField(ev.tag);
    if (!field) return;
    const pid = ev.controller;
    if (!pid) return;
    let v = this.cs.heroVitals.get(pid);
    if (!v) {
      v = { damage: 0, armor: 0 };
      this.cs.heroVitals.set(pid, v);
    }
    if (field === 'health') v.health = ev.value;
    else if (field === 'damage') v.damage = ev.value;
    else v.armor = ev.value;
  }

  private clearConstructedBoardCombat(entityId: number): void {
    this.cs.playAtk.delete(entityId);
    this.cs.playHp.delete(entityId);
    this.cs.playTaunt.delete(entityId);
    this.cs.playDivineShield.delete(entityId);
    this.cs.playPoisonous.delete(entityId);
    this.cs.playReborn.delete(entityId);
    this.cs.playWindfury.delete(entityId);
    this.cs.playStealth.delete(entityId);
    this.cs.playFrozen.delete(entityId);
    this.cs.playDormant.delete(entityId);
    this.cs.playLifesteal.delete(entityId);
    this.cs.playSilenced.delete(entityId);
    this.cs.playImmune.delete(entityId);
    this.cs.playCantAttack.delete(entityId);
    this.cs.titanUsed1.delete(entityId);
    this.cs.titanUsed2.delete(entityId);
    this.cs.titanUsed3.delete(entityId);
  }

  private applyConstructedBoardTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    const isMinion = ev.cardType === 'MINION' || this.cs.minionsInPlay.has(ev.entityId);
    if (!isMinion) return;
    if (ev.tag === 'HEALTH' || ev.tag === 'DAMAGE') {
      const cur = this.cs.playHp.get(ev.entityId) ?? { health: 0, damage: 0 };
      if (ev.tag === 'HEALTH') cur.health = ev.value;
      else cur.damage = ev.value;
      this.cs.playHp.set(ev.entityId, cur);
      return;
    }
    const flag =
      ev.tag === 'TAUNT'
        ? this.cs.playTaunt
        : ev.tag === 'DIVINE_SHIELD'
          ? this.cs.playDivineShield
          : ev.tag === 'POISONOUS' || ev.tag === 'VENOMOUS'
            ? this.cs.playPoisonous
            : ev.tag === 'REBORN'
              ? this.cs.playReborn
              : ev.tag === 'WINDFURY' || ev.tag === 'MEGA_WINDFURY'
                ? this.cs.playWindfury
                : ev.tag === 'STEALTH'
                  ? this.cs.playStealth
                  : ev.tag === 'FROZEN'
                    ? this.cs.playFrozen
                    : ev.tag === 'DORMANT'
                      ? this.cs.playDormant
                      : ev.tag === 'LIFESTEAL'
                        ? this.cs.playLifesteal
                        : ev.tag === 'SILENCED'
                          ? this.cs.playSilenced
                          : ev.tag === 'IMMUNE'
                            ? this.cs.playImmune
                            : ev.tag === 'CANT_ATTACK'
                              ? this.cs.playCantAttack
                              : null;
    if (!flag) return;
    if (ev.value > 0) flag.add(ev.entityId);
    else flag.delete(ev.entityId);
  }

  private failCloseBgDarkGift(): void {
    this.bgSimProSeq++;
    this.bg.bgSimResult = null;
    this.bg.bgSimTiers = null;
    this.bg.bgSimUnsupportedReason = 'dark-gift';
  }

  /** 记录饰品：我方进 bgMyTrinkets；对手尝试挂到英雄条目 */
  private recordBgTrinket(entityId: number, cardId: string, controller: number): void {
    if (this.cs.myPlayerId > 0 && controller === this.cs.myPlayerId) {
      if (!this.bg.bgMyTrinkets.has(entityId)) this.bg.bgMyTrinkets.set(entityId, cardId);
      // 我方也挂到英雄条目，便于与对手结构一致
      const myEid = this.bg.bgPlayerHero.get(this.cs.myPlayerId) ?? this.bg.bgMyHeroEid;
      const mine = myEid ? this.bg.heroesBg.get(myEid) : undefined;
      if (mine) this.pushHeroTrinket(mine, entityId, cardId);
      else this.queueBgTrinket(controller, entityId, cardId);
      return;
    }
    // 对手：按 controller(=playerId) 找英雄；找不到则跳过
    // （悬停对手价值大，但日志未必暴露对手饰品实体）
    const heroEid = this.bg.bgPlayerHero.get(controller);
    const hero = heroEid ? this.bg.heroesBg.get(heroEid) : undefined;
    if (hero) this.pushHeroTrinket(hero, entityId, cardId);
    else this.queueBgTrinket(controller, entityId, cardId);
  }

  private queueBgTrinket(playerId: number, entityId: number, cardId: string): void {
    if (playerId <= 0) return;
    let pending = this.bg.bgPendingTrinkets.get(playerId);
    if (!pending) {
      pending = new Map();
      this.bg.bgPendingTrinkets.set(playerId, pending);
    }
    pending.set(entityId, cardId);
  }

  private attachPendingBgTrinkets(hero: BgHeroEntry, playerId: number): void {
    const pending = this.bg.bgPendingTrinkets.get(playerId);
    if (!pending) return;
    for (const [entityId, cardId] of pending) this.pushHeroTrinket(hero, entityId, cardId);
    this.bg.bgPendingTrinkets.delete(playerId);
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
          this.bg.heroesBg.has(ev.entityId) ||
          ev.cardType === 'HERO' ||
          (!ev.cardType && !!ev.cardId && this.looksLikeBgHero(ev.cardId));
        if (asHero) {
          const h = this.ensureBgHero(ev.entityId, ev.cardId, ev.controller);
          if (!h) break;
          if (ev.tag === 'HEALTH') {
            h.health = ev.value;
            h.healthKnown = true;
          } else if (ev.tag === 'ARMOR') h.armor = ev.value;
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
      case 'MEGA_WINDFURY':
      case 'CLEAVE':
      case 'REBORN':
      case 'DEATHRATTLE': {
        // DEATHRATTLE 仅接收（模拟器不使用）；其余写入战斗缓存
        if (ev.tag !== 'DEATHRATTLE') this.applyBgMinionCombatTag(ev);
        break;
      }
      case 'PLAYER_TECH_LEVEL':
      case 'PLAYER_LEADERBOARD_PLACE': {
        // 这些 tag 通常挂在 Player 实体上；用 controller(=playerId) 找英雄
        let heroEid = this.bg.bgPlayerHero.get(ev.controller);
        let h = heroEid ? this.bg.heroesBg.get(heroEid) : undefined;
        // 兜底：若 tag 直接打在英雄实体上
        if (!h) h = this.bg.heroesBg.get(ev.entityId);
        if (!h && ev.controller) {
          // 英雄尚未注册时先占位（等 zone/HEALTH 补 cardId）
          h = this.ensureBgHero(ev.entityId, ev.cardId, ev.controller) ?? undefined;
        }
        if (!h) break;
        if (ev.tag === 'PLAYER_TECH_LEVEL') {
          const prev = h.techLevel;
          h.techLevel = ev.value;
          if (prev != null && ev.value > prev) {
            (h.tierUps ??= []).push({ tier: ev.value, turn: this.cs.game.turn });
          }
        } else h.place = ev.value;
        break;
      }
      case 'NEXT_OPPONENT_PLAYER_ID': {
        // 日志挂在我方玩家实体；值=对手 playerId。拿不准映射时仅记录，不强行猜
        this.bg.bgNextOppPid = ev.value;
        this.refreshBgNextOppFlags();
        break;
      }
    }
  }

  /** 更新随从 ATK/HEALTH/DAMAGE/关键字缓存 */
  private applyBgMinionCombatTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    let st = this.bg.bgMinionCombat.get(ev.entityId);
    if (!st) {
      st = { atk: 0, health: 0, damage: 0 };
      this.bg.bgMinionCombat.set(ev.entityId, st);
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
        if (on) st.poisonous = true;
        else delete st.poisonous;
        break;
      case 'VENOMOUS':
        if (on) st.venomous = true;
        else delete st.venomous;
        break;
      case 'WINDFURY':
        if (on) {
          st.windfury = true;
          st.windfuryOwn = true;
        } else {
          delete st.windfury;
          delete st.windfuryOwn;
        }
        break;
      case 'MEGA_WINDFURY':
        // 超级风怒同时视为风怒（旧消费端只认 windfury 也能受益）；
        // 关闭时若没有独立 WINDFURY tag 置位，连带清除 windfury
        if (on) {
          st.megaWindfury = true;
          st.windfury = true;
        } else {
          delete st.megaWindfury;
          if (!st.windfuryOwn) delete st.windfury;
        }
        break;
      case 'CLEAVE':
        if (on) st.cleave = true;
        else delete st.cleave;
        break;
      case 'REBORN':
        if (on) st.reborn = true;
        else delete st.reborn;
        break;
    }
    // 定义块收尾现已先发战斗 tag 再发 zone；此处仍刷新已在缓冲里的卡，
    // 覆盖战斗中后到的 TAG_CHANGE（以及若顺序再次被改回时的回归）。首次攻击后冻结。
    const buffered = this.bg.bgBoardBuf.get(ev.entityId);
    if (buffered && this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
      this.bg.bgBoardBuf.set(
        ev.entityId,
        this.makeBgBoardCard(ev.entityId, buffered.cardId, buffered.name, buffered.cost),
      );
      this.attachBgBoardLive();
    }
    if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
      for (const board of this.bg.bgDuoBoardBuf.values()) {
        const duoBuffered = board.get(ev.entityId);
        if (!duoBuffered) continue;
        board.set(
          ev.entityId,
          this.makeBgBoardCard(ev.entityId, duoBuffered.cardId, duoBuffered.name, duoBuffered.cost),
        );
      }
    }
  }

  bgVM(): BgVM | null {
    if (!this.bg.bgMode) return null;
    const heroes: BgHeroVM[] = [];
    for (const h of this.bg.heroesBg.values()) {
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
      const playerName = this.cs.playerNames.get(h.playerId);
      if (playerName) vm.playerName = playerName;
      if (h.techLevel != null) vm.techLevel = h.techLevel;
      if (h.place != null) vm.place = h.place;
      if (h.playerId === this.cs.myPlayerId) vm.isMine = true;
      if (h.isNextOpponent) vm.isNextOpponent = true;
      if (h.playerId > 0 && h.playerId === this.bg.bgLastCombatOppPid) vm.isLastCombatOpponent = true;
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
      if (h.tierUps && h.tierUps.length) vm.tierUps = h.tierUps.map((u) => ({ ...u }));
      heroes.push(vm);
    }
    // 无人能挂 lastBoard 时，把全局槽附到第一个带 isNextOpponent 的，否则第一个对手英雄
    if (this.bg.bgLastBoardGlobal.length > 0 && !heroes.some((x) => x.lastBoard?.length)) {
      const host =
        heroes.find((x) => x.isNextOpponent) ??
        heroes.find((x) => {
          const eid = [...this.bg.heroesBg.values()].find((h) => h.heroCardId === x.heroCardId);
          return eid && eid.playerId !== this.cs.myPlayerId;
        }) ??
        heroes[0];
      if (host) host.lastBoard = this.bg.bgLastBoardGlobal;
    }
    // 全局 boards 历史同理挂到宿主英雄
    if (this.bg.bgBoardsGlobal.length > 0 && !heroes.some((x) => x.boards?.length)) {
      const host =
        heroes.find((x) => x.isNextOpponent) ??
        heroes.find((x) => {
          const eid = [...this.bg.heroesBg.values()].find((h) => h.heroCardId === x.heroCardId);
          return eid && eid.playerId !== this.cs.myPlayerId;
        }) ??
        heroes[0];
      if (host) {
        host.boards = this.bg.bgBoardsGlobal.map((b) => ({
          turn: b.turn,
          cards: b.cards.map((c) => ({ ...c })),
        }));
      }
    }
    heroes.sort((a, b) => (a.place ?? 99) - (b.place ?? 99) || a.name.localeCompare(b.name));
    const out: BgVM = { heroes };
    const myGold = this.bg.bgGold.get(this.cs.myPlayerId);
    if (myGold != null) out.gold = myGold;
    const goldNext = this.bg.bgGoldNext.get(this.cs.myPlayerId);
    if (goldNext != null) out.goldNext = goldNext;
    const gemAtk = this.bg.bgBloodGemAtk.get(this.cs.myPlayerId);
    if (gemAtk != null) out.bloodGemAtk = gemAtk;
    const gemHp = this.bg.bgBloodGemHealth.get(this.cs.myPlayerId);
    if (gemHp != null) out.bloodGemHealth = gemHp;
    if (this.bg.bgHpCurve.length) out.hpCurve = this.bg.bgHpCurve.map((p) => ({ ...p }));
    if (this.bg.bgShop.size) {
      out.shop = [...this.bg.bgShop.values()].sort(
        (a, b) => a.cost - b.cost || a.name.localeCompare(b.name),
      );
    }
    const isDuo = !!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO');
    const simOppPid = this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
    const unsupportedReason =
      this.bg.bgSimUnsupportedReason ??
      (this.bg.bgDarkGiftSeen || this.bg.bgDarkGiftSeason ? 'dark-gift' : undefined) ??
      (this.bgCombatHasKnownTrinket(simOppPid, isDuo) ? 'trinket' : undefined) ??
      // 白名单外的异常（P0-2）：与 refreshBgSim 同口径 fail-close；
      // 排在 trinket 之后——两者都隐藏概率，标签取更具体的饰品原因
      (this.bg.bgAnomalyCardId && !isBgSimProSupportedAnomaly(this.bg.bgAnomalyCardId)
        ? 'anomaly'
        : undefined);
    if (unsupportedReason) {
      out.simUnsupportedReason = unsupportedReason;
    } else if (this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO') && !this.bg.bgDuoDataReady) {
      out.simUnsupportedReason = 'duo';
    }
    const simContext = this.bgDamageCapContext();
    if (simContext) out.simContext = simContext;
    if (this.bg.myCombatBoard) {
      out.myCombatBoard = {
        turn: this.bg.myCombatBoard.turn,
        cards: this.bg.myCombatBoard.cards.map((c) => ({ ...c })),
      };
    }
    if (this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO')) {
      const oppPid = this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
      const myMatePid = this.bgTeammateOf(this.cs.myPlayerId);
      const oppMatePid = this.bgTeammateOf(oppPid);
      const toDuoBoard = (playerId: number) => {
        const board = this.bg.bgDuoCombatBoards.get(playerId);
        if (!playerId || !board) return undefined;
        const heroCardId = this.bgHeroForPlayer(playerId);
        return {
          playerId,
          ...(heroCardId
            ? {
                heroCardId,
                heroName: this.cardsDb.get(heroCardId)?.name ?? heroCardId,
              }
            : {}),
          board: {
            turn: board.turn,
            cards: board.cards.map((card) => ({ ...card })),
          },
        };
      };
      const myTeammate = toDuoBoard(myMatePid);
      const oppTeammate = toDuoBoard(oppMatePid);
      if (myTeammate || oppTeammate) {
        out.duoBoards = {
          ...(myTeammate ? { myTeammate } : {}),
          ...(oppTeammate ? { oppTeammate } : {}),
        };
      }
    }
    if (this.bg.bgSimResult && !unsupportedReason) out.simResult = { ...this.bg.bgSimResult };
    else if (this.getSettings().showBgSim === false) out.simResult = null;
    if (this.bg.bgSimTiers) out.simTiers = { ...this.bg.bgSimTiers };
    if (this.bg.bgAnomalyCardId) {
      out.anomaly = {
        cardId: this.bg.bgAnomalyCardId,
        name: this.cardsDb.get(this.bg.bgAnomalyCardId)?.name ?? this.bg.bgAnomalyCardId,
      };
    }
    if (this.bg.bgMyTrinkets.size > 0) {
      out.myTrinkets = [...this.bg.bgMyTrinkets.values()].map((id) => ({
        cardId: id,
        name: this.cardsDb.get(id)?.name ?? id,
      }));
    }
    if (this.bg.bgSeenRaces.size > 0) {
      out.seenRaces = [...this.bg.bgSeenRaces].sort((a, b) => a.localeCompare(b));
    }
    if (this.bg.bgAvailableRaces.size > 0) {
      out.availableRaces = [...this.bg.bgAvailableRaces].sort((a, b) => a.localeCompare(b));
    }
    this.refreshBgTriplesNear();
    if (this.bg.bgTriplesNear.length) out.triplesNear = this.bg.bgTriplesNear.map((x) => ({ ...x }));
    return out;
  }

  /**
   * bgPoolVM 结果 memo。卡库分组引用 + 已见指纹；剩余张数随 PLAY 实体变化必须失效。
   */
  private bgPoolCache: {
    byTier: ReturnType<CardsDb['bgMinionsByTier']>;
    seenSig: string;
    vm: BgPoolVM;
  } | null = null;

  /** 战棋随从池；仅战棋局非空。remaining 按 8 人 16 张估算。 */
  bgPoolVM(): BgPoolVM | null {
    if (!this.bg.bgMode) return null;
    const byTier = this.cardsDb.bgMinionsByTier();
    const seenSig = [...this.cs.bgPoolSeen.entries()]
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([id, n]) => `${id}:${n}`)
      .join(',');
    const cached = this.bgPoolCache;
    if (cached && cached.byTier === byTier && cached.seenSig === seenSig) return cached.vm;
    const tiers = [...byTier.entries()]
      .sort(([a], [b]) => a - b)
      .map(([tier, cards]) => ({
        tier,
        minions: cards.map((c) => {
          const seen = this.cs.bgPoolSeen.get(bgPoolBaseId(c.id)) ?? 0;
          return {
            cardId: c.id,
            name: c.name,
            races: c.races ?? [],
            ...(seen > 0
              ? { seen, remaining: bgPoolRemaining(seen, BG_POOL_DEFAULT_COPIES) }
              : { remaining: BG_POOL_DEFAULT_COPIES }),
          };
        }),
      }));
    const vm: BgPoolVM = { tiers };
    this.bgPoolCache = { byTier, seenSig, vm };
    return vm;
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
      a.name.localeCompare(b.name);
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

  private dbfOf(cardId: string): number | null {
    if (!cardId) return null;
    const cached = this.dbfByCardId.get(cardId);
    if (cached !== undefined) return cached;
    const found = this.lookupDbfIn(cardId, this.entries);
    this.dbfByCardId.set(cardId, found);
    return found;
  }

  /** 对手卡组条目查找：优先 dbfId，变体按名字兜底 */
  private oppDbfOf(cardId: string): number | null {
    if (!cardId || !this.cs.oppDeckImported) return null;
    const cached = this.oppDbfByCardId.get(cardId);
    if (cached !== undefined) return cached;
    const found = this.lookupDbfIn(cardId, this.cs.oppEntries);
    this.oppDbfByCardId.set(cardId, found);
    return found;
  }

  private lookupDbfIn(cardId: string, entries: Map<number, DeckEntry>): number | null {
    const card = this.cardsDb.getByAlias(cardId);
    if (card?.dbfId && entries.has(card.dbfId)) return card.dbfId;
    // 变体卡（如核心系列/签名版）兜底：按名字匹配
    if (card) {
      for (const [dbf] of entries) {
        const c = this.cardsDb.getByDbf(dbf);
        if (c && c.name === card.name) return dbf;
      }
    }
    return null;
  }

  private oppDecRemaining(cardId: string): void {
    const dbf = this.oppDbfOf(cardId);
    if (dbf == null) return;
    const e = this.cs.oppEntries.get(dbf)!;
    if (e.remaining > 0) e.remaining--;
  }

  private oppIncRemaining(cardId: string): void {
    const dbf = this.oppDbfOf(cardId);
    if (dbf == null) return;
    const e = this.cs.oppEntries.get(dbf)!;
    if (e.remaining < e.initial) e.remaining++;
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
    const cur = this.cs.created.get(cardId) ?? 0;
    if (cur > 0) {
      this.cs.created.set(cardId, cur - 1);
      return;
    }
    // 隐藏洗入的牌离开牌库时才揭示身份：从未知桶扣
    const unk = this.cs.created.get('?') ?? 0;
    if (unk > 0) this.cs.created.set('?', unk - 1);
  }

  /** 创建者是否为裂魂者阿扎莉娜（JAIL_430）：其"敌方卡牌复制"不属于卡组码 */
  private isAzalinaCopy(creatorCardId?: string, creatorDbfId?: number): boolean {
    const byDbf = creatorDbfId ? this.cardsDb.getByDbf(creatorDbfId)?.id : undefined;
    const id = byDbf ?? creatorCardId ?? '';
    return stripSetPrefix(id) === 'JAIL_430';
  }

  private incRemaining(cardId: string): void {
    const dbf = this.dbfOf(cardId);
    if (dbf != null) {
      const e = this.entries.get(dbf)!;
      // 洗回不得超过卡组初始数量：溢出说明这张并非卡组原牌（同名获得牌），转记"获得"
      if (e.remaining < e.initial) {
        e.remaining++;
        return;
      }
    }
    this.incCreated(cardId);
  }

  private incCreated(cardId: string): void {
    const key = cardId || '?';
    this.cs.created.set(key, (this.cs.created.get(key) ?? 0) + 1);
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
    this.dbfByCardId.clear();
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
        if (cur) ((cur.initial += count), (cur.remaining += count));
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
      // 对局中导入（用户主动纠错）：不得把 remaining 重置回满编，
      // 按本局已发生的打出/磨牌/已知抽牌重算
      if (this.cs.game.inGame || this.cs.game.result) this.recomputeRemainingFromHistory();
    } catch {
      this.activeCode = null;
      this.activeSource = 'none';
      this.activeQualityKey = '';
      this.entries.clear();
      this.dbfByCardId.clear();
      this.sideboards.clear();
    }
  }

  /**
   * 乱斗的卡组绑定守卫：GT_TAVERNBRAWL 常见随机/预设卡组，排队时不打印卡组块。
   * 若本局没有比 usedQueueSeq（上一局 gameOver 时消费掉的 seq）更新的排队/编辑事件，
   * 说明 activeDeck 是上一局残留的 lastQueued —— 解绑为"乱斗未知卡组"（deckVM 显示空）。
   * 不清 decks.lastQueued 本身：换会话追赶重放等场景的语义保持不变。
   */
  private dropStaleBrawlDeck(): void {
    if (this.activeSource !== 'auto') return;
    const auto = this.autoCandidate();
    if (!auto || auto.seq > this.usedQueueSeq) return;
    this.activeCode = null;
    this.activeName = '';
    this.activeSource = 'none';
    this.activeQualityKey = '';
    this.entries.clear();
    this.dbfByCardId.clear();
    this.sideboards.clear();
  }

  /**
   * 对局中重建 entries 后按历史近似重算 remaining：
   * - 我方已打出（myPlayed；非卡组牌命不中条目，自然跳过）
   * - 从牌库被磨掉的牌（myGrave kind=milled）
   * - 从手牌被弃掉的牌（myGrave kind=discarded；此前从牌库抽出，须一并扣。
   *   获得牌同名弃置会带来轻微高估，可接受）
   * - 当前手牌中来自本人牌库的已知牌（myHand 且非"获得"）
   * died 不单独扣：随从打出后阵亡已由 myPlayed 覆盖，再扣即双扣。
   * 隐藏离库挂账（pendingDeckExit）身份未知，等 reveal 到达时走正常扣减；
   * 剩余误差由实时 counts 的未知牌行吸收。
   */
  private recomputeRemainingFromHistory(): void {
    const dec = (cardId: string, n: number) => {
      const dbf = this.dbfOf(cardId);
      if (dbf == null) return;
      const e = this.entries.get(dbf)!;
      e.remaining = Math.max(0, e.remaining - n);
    };
    const debitedOrigins = [...this.cs.myDeckDebited]
      .map((eid) => this.cs.myDeckOrigin.get(eid))
      .filter((id): id is string => !!id);
    if (debitedOrigins.length) {
      for (const cardId of debitedOrigins) dec(cardId, 1);
      return;
    }
    // 兼容未观察到实体级 DECK 事件的旧/不完整追赶日志。
    for (const [cardId, n] of this.cs.myPlayed) dec(cardId, n);
    for (const g of this.cs.myGrave.values()) {
      if (g.kind === 'milled' || g.kind === 'discarded') dec(g.cardId, g.count);
    }
    for (const [eid, cardId] of this.cs.myHand) {
      if (!cardId) continue;
      const gained = this.cs.myHandGained.get(eid);
      if (gained) {
        // 发现/偷取等真获得牌不占卡组条目；但"抽牌时无卡组可比对"被误标 foreign、
        // 现在能命中新卡组条目的，重新归属为卡组牌（导入正是用户在纠错）
        if (!gained.foreign || this.dbfOf(cardId) == null) continue;
        this.cs.myHandGained.delete(eid);
      }
      dec(cardId, 1);
    }
  }

  private noteMatchPlay(side: 'me' | 'opp', cardId: string): void {
    if (this.bg.bgMode) return;
    if (this.cs.playTimeline.length >= 400) return;
    this.cs.playTimeline.push({
      turn: Math.max(1, this.cs.game.turn || 1),
      side,
      cardId,
      name: this.cardsDb.get(cardId)?.name ?? cardId,
    });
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

  private logTimestamp(logTime?: string): number | undefined {
    const time = /^(\d{1,2}):(\d{2}):(\d{2})(?:\.(\d+))?$/.exec(logTime ?? '');
    if (!time) return undefined;
    // 实时会话可持续跨日，初始化时的 Power.log mtime 会逐渐过期；实时行必须锚到当前墙钟。
    // catchup 才使用读取时的文件 mtime，以保证重启后同一日志仍得到稳定日期。
    let anchor = this.catchup ? this.logSessionAnchorTs : Date.now();
    if (!anchor && this.logSessionKey) {
      const date = /(20\d{2})[_-](\d{2})[_-](\d{2})/.exec(
        path.basename(path.normalize(this.logSessionKey)),
      );
      if (date) {
        anchor = new Date(Number(date[1]), Number(date[2]) - 1, Number(date[3]), 12).getTime();
      }
    }
    if (!anchor) return undefined;
    const base = new Date(anchor);
    const millis = Number(`0.${time[4] ?? '0'}`) * 1000;
    let candidate = new Date(
      base.getFullYear(),
      base.getMonth(),
      base.getDate(),
      Number(time[1]),
      Number(time[2]),
      Number(time[3]),
      Math.floor(millis),
    ).getTime();
    // 文件最后写入刚过午夜时，前一晚 23:xx 的 CREATE_GAME 应归到前一天。
    if (candidate > anchor + 6 * 60 * 60 * 1000) candidate -= 24 * 60 * 60 * 1000;
    return candidate;
  }

  private buildMatchRecord(
    result: string,
    turns: number,
    recordedAt?: number,
    durationOverrideSec?: number,
  ): MatchRecord {
    const now = Date.now();
    const rec: MatchRecord = {
      ts: recordedAt ?? now,
      ...(this.cs.matchSourceKey ? { sourceKey: this.cs.matchSourceKey } : {}),
      gameType: this.cs.meta.gameType,
      formatType: this.cs.meta.formatType,
      scenarioId: this.cs.meta.scenarioId,
      myClass: this.classOfPlayer(this.cs.myPlayerId),
      oppClass: this.classOfPlayer(this.resolveOppPid()),
      myName: this.cs.myName,
      oppName: this.cs.oppName,
      result,
      turns,
      deckName: this.activeName || undefined,
      deckCode: this.activeCode ?? undefined,
      durationSec:
        durationOverrideSec ??
        (this.gameStartWall ? Math.round((now - this.gameStartWall) / 1000) : 0),
      myPlayed: this.playedList(this.cs.myPlayed),
      oppPlayed: this.playedList(this.cs.oppPlayed),
      ...(!this.bg.bgMode ? { timeline: this.cs.playTimeline.map((play) => ({ ...play })) } : {}),
      ...(this.cs.openingCoinPlay ? { coinPlay: this.cs.openingCoinPlay } : {}),
    };

    // 战棋：从 heroesBg 取我方英雄的名次与 cardId
    if (this.bg.bgMode) {
      // 战棋 TURN 每个"商店+战斗"循环推进 2：战绩记商店回合数（除 2 向上取整），
      // 与玩家感知的"第 N 回合"一致
      rec.turns = Math.ceil(turns / 2);
      const myHero = [...this.bg.heroesBg.values()].find((h) => h.playerId === this.cs.myPlayerId);
      if (myHero?.heroCardId) {
        rec.bgHeroCardId = myHero.heroCardId;
        rec.bgHeroName = this.cardsDb.get(myHero.heroCardId)?.name ?? myHero.heroCardId;
      }
      if (myHero?.place != null) {
        rec.bgPlace = myHero.place;
        // 战棋以前四为胜，沿用现有胜率统计口径（WON/LOST 对 8 人局语义弱）
        rec.result = myHero.place <= 4 ? 'WON' : 'LOST';
      }
      const snap = snapshotBgBoardExport(this.bgVM() ?? { heroes: [] });
      if (snap && (snap.mine.length || snap.opp.length)) {
        const { v: _v, ...combat } = snap;
        rec.bgLastCombat = combat;
      }
    }

    return rec;
  }

  /** pid 是否战棋 Duo 队友（TEAM_ID 同值；无队伍信息一律 false） */
  private isBgTeammate(pid: number): boolean {
    if (!pid || pid === this.cs.myPlayerId) return false;
    const mine = this.bg.bgTeamByPid.get(this.cs.myPlayerId);
    if (mine == null) return false;
    return this.bg.bgTeamByPid.get(pid) === mine;
  }

  private bgTeammateOf(pid: number): number {
    const team = this.bg.bgTeamByPid.get(pid);
    if (team == null) return 0;
    for (const [candidate, candidateTeam] of this.bg.bgTeamByPid) {
      if (candidate !== pid && candidateTeam === team) return candidate;
    }
    return 0;
  }

  /**
   * 统一的对手 playerId 解析（counts / countersVM / secretVM / oppVM / 战绩共用）。
   * 战棋：优先当前交手对手（NEXT_OPPONENT_PLAYER_ID）；缺失时任一"非我且非同队"，
   *       Duo 下绝不落到队友。
   * 构筑：候选（或日志见过的英雄/疲劳玩家）中的非我 playerId。
   * 无法确定返回 0——调用方须对 0 安全处理（Map.get(0) 均为 undefined，天然安全），
   * 不再硬编码 1↔2 兜底（那会把错误玩家当对手）。
   */
  private resolveOppPid(candidates?: number[]): number {
    const notMe = (pid: number) => pid > 0 && pid !== this.cs.myPlayerId;
    if (this.bg.bgMode) {
      if (this.bg.bgNextOppPid > 0 && (!candidates || candidates.includes(this.bg.bgNextOppPid))) {
        return this.bg.bgNextOppPid;
      }
      const pool = candidates ?? [...this.bg.heroesBg.values()].map((h) => h.playerId);
      for (const pid of pool) {
        if (notMe(pid) && !this.isBgTeammate(pid)) return pid;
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

  private classOfPlayer(pid: number): string | undefined {
    const hero = this.cs.heroes.get(pid);
    return hero ? this.cardsDb.classOf(hero) : undefined;
  }

  deckVM(): DeckVM | null {
    const hasLiveHand = this.cs.game.inGame && (this.cs.myHand.size > 0 || this.cs.mySecretCards.size > 0);
    if (this.activeSource === 'none' && this.entries.size === 0 && !hasLiveHand) return null;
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
    for (const [cardId, count] of this.cs.created) {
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

    const sumRemaining =
      cards.reduce((s, c) => s + c.remaining, 0) + createdCards.reduce((s, c) => s + c.count, 0);

    // 死亡骑士符文槽：各卡 runeCost 分量最大值（炉石规则；备牌区一并计入，
    // 与 deckAnalysis 口径一致）。非 DK / 无符文卡时不设字段。
    let runes: DeckVM['runes'];
    {
      let blood = 0;
      let frost = 0;
      let unholy = 0;
      const acc = (rc?: { blood?: number; frost?: number; unholy?: number }) => {
        if (!rc) return;
        blood = Math.max(blood, Number(rc.blood ?? 0) || 0);
        frost = Math.max(frost, Number(rc.frost ?? 0) || 0);
        unholy = Math.max(unholy, Number(rc.unholy ?? 0) || 0);
      };
      for (const e of this.entries.values()) acc(this.cardsDb.getByDbf(e.dbfId)?.runeCost);
      for (const cardMap of this.sideboards.values()) {
        for (const dbf of cardMap.keys()) acc(this.cardsDb.getByDbf(dbf)?.runeCost);
      }
      if (blood || frost || unholy) runes = { blood, frost, unholy };
    }

    this.noteOpeningCoinPlay();

    // 仅调度期物化：对局中且 turn≤1（含换牌过程与 TURN=1 起手揭示）
    let mulliganHand: DeckVM['mulliganHand'];
    if (this.cs.game.inGame && this.cs.game.turn <= 1 && this.cs.myHand.size > 0) {
      const list: { cardId: string; name: string; cost: number }[] = [];
      for (const cardId of this.cs.myHand.values()) {
        if (!cardId) continue;
        const card = this.cardsDb.get(cardId);
        list.push({ cardId, name: card?.name ?? cardId, cost: card?.cost ?? 0 });
      }
      list.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
      if (list.length) mulliganHand = list;
    }

    let currentHand: DeckVM['hand'];
    if (this.cs.game.inGame && this.cs.game.turn > 1 && this.cs.myHand.size > 0) {
      const list: { cardId: string; name: string; cost: number; pos?: number }[] = [];
      for (const [eid, cardId] of this.cs.myHand) {
        if (!cardId) continue;
        const card = this.cardsDb.get(cardId);
        const pos = this.cs.entityPos.get(eid);
        list.push({
          cardId,
          name: card?.name ?? cardId,
          cost: this.cs.entityCost.get(eid) ?? card?.cost ?? 0,
          ...(pos != null ? { pos } : {}),
        });
      }
      list.sort(
        (a, b) => (a.pos ?? 99) - (b.pos ?? 99) || a.cost - b.cost || a.name.localeCompare(b.name),
      );
      if (list.length) currentHand = list;
    }

    let mySecrets: DeckVM['secrets'];
    if (this.cs.mySecretCards.size > 0) {
      mySecrets = [];
      for (const cardId of this.cs.mySecretCards.values()) {
        const card = this.cardsDb.get(cardId);
        mySecrets.push({ cardId, name: card?.name ?? cardId, cost: card?.cost ?? 0 });
      }
    }

    let heroDbf: number | undefined;
    if (this.activeCode) {
      try {
        heroDbf = decodeDeckstring(this.activeCode).heroes[0];
      } catch {
        heroDbf = undefined;
      }
    }

    return {
      name: this.activeName,
      source: this.activeSource,
      code: this.activeCode ?? undefined,
      ...(heroDbf ? { heroDbf } : {}),
      totalRemaining: this.cs.game.inGame || this.cs.game.result ? this.cs.counts.myDeck : sumRemaining,
      handSize: this.cs.counts.myHand,
      cards,
      createdCards,
      unknownCount: this.unknownInDeckCount(),
      sideboards,
      ...(mulliganHand ? { mulliganHand } : {}),
      ...(currentHand ? { hand: currentHand } : {}),
      ...(mySecrets?.length ? { secrets: mySecrets } : {}),
      ...(runes ? { runes } : {}),
      // 乱斗异形计数（P3-26）：本局抽牌概率模型失真，渲染层应隐藏概率列
      ...(this.cs.brawlCountsAbnormal ? { drawOddsUnreliable: true } : {}),
    };
  }

  /**
   * 牌库中身份未知的牌数 = 实时牌库计数 − 已知卡组牌剩余 − 已知获得牌。
   * 覆盖：裂魂者阿扎莉娜的敌方复制（开局直接生成，卡组码不含）、隐藏洗入的牌等。
   */
  private unknownInDeckCount(): number {
    if (!this.cs.game.inGame && !this.cs.game.result) return 0;
    let known = 0;
    for (const e of this.entries.values()) known += e.remaining;
    for (const [id, n] of this.cs.created) if (id !== '?') known += n;
    return Math.max(0, this.cs.counts.myDeck - known);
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
  dynamicRelated(cardId: string): {
    kind: 'sideboard' | 'affected' | 'drawpool' | 'oracle' | 'genpool';
    oracleKind?: OracleKind;
    affectKind?: DeckAffectKind;
    cards: CardData[];
    unknownCount?: number;
    costBuckets?: Record<string, number>;
    poolSource?: NonNullable<GenPoolFilter['source']>;
    branches?: { label: string; cards: CardData[]; costBuckets: Record<string, number> }[];
  } | null {
    const card = this.cardsDb.get(cardId);
    if (card) {
      let ownerDbf: number | null =
        card.dbfId && this.sideboards.has(card.dbfId) ? card.dbfId : null;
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
      cards.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
      const unknownCount = this.unknownInDeckCount();
      if (cards.length === 0 && unknownCount === 0) return null;
      return { kind: 'affected', cards, unknownCount };
    }
    // 墓地机制池：白名单 + 名称启发式（恩佐斯/任何鳍/复活术）
    const poolKind = poolKindOf(baseId, card?.name);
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

  /** 已亡集合：对手回合 + 当前你的回合（「上一回合之后」）。无上一回合时含本局已发生的死亡。 */
  private diedAfterMyLastTurn(turns: number[] | undefined): boolean {
    return diedAfterMyLastTurn(turns, this.cs.game.turn, this.cs.game.myTurn);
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
        for (const c of part) seen.set(c.id, c);
      }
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
    if (source === 'oppClass' && !poolKlass) return [];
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

  private touchHeldOracle(entityId: number, cardId: string, resetSpells = false): void {
    const rec = this.cs.heldSpellCasts.get(entityId);
    // synthesized FULL_ENTITY 可先以匿名 CREATED→HAND 到达；等 SHOW 揭示后再判定，
    // 此时不能提前删除已恢复的 Held3 账和一次性重放标记。
    if (!cardId && resetSpells && this.cs.reconnectHeldReplay.has(entityId) && rec) return;
    if (oracleOf(cardId) !== 'held3') {
      this.cs.reconnectHeldReplay.delete(entityId);
      this.cs.heldSpellCasts.delete(entityId);
      return;
    }
    const replayingSameHeldEntity =
      resetSpells && this.cs.reconnectHeldReplay.delete(entityId) && !!rec && rec.cardId === cardId;
    if (!resetSpells && rec && this.cs.reconnectHeldReplay.has(entityId)) {
      // 匿名重放已由 SHOW 确认身份；消费保护，之后真实新持有期仍会清空。
      this.cs.reconnectHeldReplay.delete(entityId);
      if (rec.cardId !== cardId) {
        this.cs.heldSpellCasts.set(entityId, { cardId, spells: [] });
        return;
      }
    }
    if (!rec || (resetSpells && !replayingSameHeldEntity)) {
      this.cs.heldSpellCasts.set(entityId, { cardId, spells: [] });
    } else rec.cardId = cardId;
  }

  private noteOraclePlay(cardId: string, type: string | undefined, mechanics?: string[]): void {
    if (type === 'SPELL') {
      for (const [eid, rec] of this.cs.heldSpellCasts) {
        if (!this.cs.myHand.has(eid)) continue;
        if (rec.spells.length >= heldOracleCap(rec.cardId)) continue;
        rec.spells.push(cardId);
      }
    }
    // 31.4.2 起摄影师与快照每局仅生效一次；只由摄影师首次战吼冻结。
    if (oracleBaseId(cardId) === 'ETC_113' && this.cs.fizzleSnapshot === null) {
      this.cs.fizzleSnapshot = [...this.cs.myHand.values()];
    }
    if (type === 'MINION' && mechanics?.includes('BATTLECRY') && oracleOf(cardId) !== 'macaw') {
      this.cs.lastBattlecryCardId = cardId;
    }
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
    played.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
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
    summoned.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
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
      deck.sort((a, b) => a.cost - b.cost || a.name.localeCompare(b.name));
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

  /** 本地玩家名（主播模式遮罩等外部消费；未解析时为 undefined） */
  get localPlayerName(): string | undefined {
    return this.cs.myName;
  }

  gameVM(): GameVM {
    this.noteOpeningCoinPlay();
    return {
      ...this.cs.game,
      myClass: this.classOfPlayer(this.cs.myPlayerId),
      turnStartedAt: this.cs.game.inGame && this.cs.turnStartWall > 0 ? this.cs.turnStartWall : undefined,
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
  private noteOpeningCoinPlay(): void {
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
