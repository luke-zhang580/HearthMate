/**
 * Power.log 解析器：把炉石输出的 GameState.DebugPrintPower() 日志流
 * 还原成实体(entity)/标签(tag)状态机，并对外发出语义化事件。
 * 参考 HearthSim 社区（HDT / Firestone）对该日志格式的公开研究。
 */
import { isBattlegroundsType } from '../../shared/matches.js';
import { RE_LOG_LINE } from './logTime';

export type PowerEvent =
  | { type: 'gameStart'; synthesized?: boolean; reconnect?: boolean; logTime?: string }
  | {
      type: 'gameMeta';
      buildNumber?: number;
      gameType?: string;
      formatType?: string;
      scenarioId?: number;
    }
  | { type: 'localPlayer'; playerId: number; name?: string }
  | { type: 'turn'; turn: number; currentPlayerId: number }
  | { type: 'mulligan'; active: boolean }
  | {
      type: 'zone';
      entityId: number;
      cardId: string;
      controller: number;
      from: string;
      to: string;
      duringMulligan: boolean;
      beingPlayed: boolean;
      setupPhase: boolean;
      /** 品质：0 普通 / 1 金色 / 2 钻石 / 3 异画 */
      premium: number;
      /** 创建者卡牌 id（由 CREATOR 实体标签解析；拿不到则为 undefined） */
      creatorCardId?: string;
      /** 创建者卡牌 dbfId（CREATOR_DBID 标签，如裂魂者的敌方复制会携带） */
      creatorDbfId?: number;
      /** 移动前的控制者（换控+换区同块发生时与 controller 不同，如"洗进对手牌库"） */
      fromController?: number;
      /** 本次离开 SECRET 区发生在该奥秘自己的 TRIGGER 块内（=触发揭示，非被摧毁） */
      secretTriggered?: boolean;
      /** 实体带 DORMANT 标签（休眠入场不触发打出类奥秘） */
      dormant?: boolean;
      /** 实体带 DEATHRATTLE 标签（含动态赋予的亡语；救赎/轮回条件用） */
      deathrattle?: boolean;
      /** 实体带 REBORN 标签（复生占回腾出的格，与亡语同样阻断救赎/轮回排除） */
      reborn?: boolean;
      /** 日志 CARDTYPE（未揭示时可能为 INVALID / 缺省） */
      cardType?: string;
      /** CHANGE_ENTITY/TRANSFORMING_ENTITY 与本次区移动发生在同一定义块。 */
      identityChanged?: true;
      /** 该 CREATED→zone 来自 synthesized game 的初始实体快照，而非实时生成。 */
      synthesizedSnapshot?: true;
    }
  | {
      /** 控制权变更（精神控制/偷手牌/换手牌等），zone 不变 */
      type: 'controlChange';
      entityId: number;
      cardId: string;
      fromController: number;
      toController: number;
      zone: string;
    }
  | {
      /** 创建者信息后补（实体入区后才收到 CREATOR/CREATOR_DBID 标签） */
      type: 'creatorUpdate';
      entityId: number;
      controller: number;
      zone: string;
      creatorCardId?: string;
      creatorDbfId?: number;
    }
  | {
      type: 'reveal';
      entityId: number;
      cardId: string;
      controller: number;
      zone: string;
      premium: number;
      /** CHANGE_ENTITY / TRANSFORMING_ENTITY 改写身份，而非普通 SHOW 揭示。 */
      identityChanged?: true;
      /** 创建者卡牌 dbfId（CREATOR_DBID 标签） */
      creatorDbfId?: number;
      /** 创建者卡牌 id（由 CREATOR 实体标签解析） */
      creatorCardId?: string;
    }
  | {
      /**
       * 斗蛐蛐（META_DATA Meta=JOUST）：双方各从牌库亮一张，随后放回。
       * 身份因此已知、位置未知——对手牌库知识模型（L3）的一条来源。
       */
      type: 'joust';
      entityId: number;
      cardId: string;
      controller: number;
      zone: string;
    }
  | { type: 'counts'; hand: Record<number, number>; deck: Record<number, number> }
  | { type: 'hero'; playerId: number; heroCardId: string }
  | {
      type: 'attack';
      attackerController: number;
      attackerIsHero: boolean;
      targetController: number;
      targetIsHero: boolean;
      /** 目标当前带圣盾（自动防御矩阵不触发）；目标信息不足时 undefined */
      targetHasDivineShield?: boolean;
    }
  | {
      /**
       * 实体受到伤害：TAG_CHANGE DAMAGE 累计标签的正增量（与 HDT TagChangeActions
       * 的 value-prevValue 同口径）。仅构筑发出（战棋战斗的伤害洪水且奥秘助手不用）；
       * 定义块（FULL_ENTITY/SHOW 等，含重连/合成快照）内的 DAMAGE 走静默通道不发，
       * 防止快照差值伪造成伤害。护甲吸收不产生 DAMAGE 增量，故 amount 只会低估。
       * 英雄恒发；随从仅在可归因的攻击块内发（控制事件量）。
       */
      type: 'damage';
      entityId: number;
      controller: number;
      cardId: string;
      isHero: boolean;
      /** 本次伤害量（DAMAGE 标签单次增量，恒 >0） */
      amount: number;
      /**
       * 攻击归因：伤害发生在 ATTACK 块自身层级（非嵌套子块）、受击者是该块当前目标
       * （PROPOSED_DEFENDER 跟随重定向）、且 LAST_AFFECTED_BY 不矛盾时才给出。
       */
      attackerEntityId?: number;
      attackerController?: number;
      /** 攻击者 CARDTYPE 已确认为 MINION 才为 true；CARDTYPE 未知时缺省（不下结论） */
      attackerIsMinion?: boolean;
    }
  | { type: 'fatigue'; playerId: number; value: number }
  | {
      /** 发现/三选：EntityChoices 候选（ChoiceType=GENERAL） */
      type: 'discover';
      choiceId: number;
      playerId?: number;
      sourceCardId?: string;
      sourceEntityId?: number;
      cards: { entityId: number; cardId: string }[];
    }
  | { type: 'discoverEnd'; choiceId?: number }
  | {
      /** 玩家实体计数器标签（尸体/挖掘/最大法力/过载/英雄技能/克苏恩/青玉/祈求/碎片） */
      type: 'playerTag';
      playerId: number;
      tag: string;
      value: number;
    }
  | {
      type: 'entityTag';
      entityId: number;
      controller: number;
      cardId: string;
      tag: string;
      value: number;
      cardType?: string;
      /** 实体当前 ZONE；构筑英雄血甲只认 PLAY */
      zone?: string;
    }
  | {
      /** 战棋 Duo：玩家实体的 TEAM_ID（同队同值），tracker 用于队友识别 */
      type: 'playerTeam';
      playerId: number;
      teamId: number;
    }
  | {
      /** DebugPrintGame 玩家战网名（UNKNOWN HUMAN PLAYER 不下发） */
      type: 'playerName';
      playerId: number;
      name: string;
    }
  | {
      type: 'gameOver';
      result: string;
      turns: number;
      myName?: string;
      oppName?: string;
      /**
       * localPlayer 是否可信（战绩是否可记）。以下情形为 false：
       * localPlayerId 未解析（=0）、仅靠 turn≤1 揭示的弱启发解析、
       * 观战局（==== Begin Spectating 标记）、重连合成局（无 CREATE_GAME）。
       */
      localResolved: boolean;
      logTime?: string;
      /** 观战模式内结束的对局 */
      spectated?: boolean;
    };

interface HsEntity {
  id: number;
  cardId: string;
  tags: Map<string, string>;
}

/**
 * 英雄判定：CARDTYPE 已知时只信标签（避免 id 启发误伤随从）；
 * 无标签时按 id 启发（战棋英雄常为 TB_BaconShop_HERO_* / BGDUO_HERO_*，不带 HERO_ 前缀）。
 * 英雄伙伴 Buddy（TB_BaconShop_HERO_<n>_Buddy）是随从，显式排除。
 */
export function entityIsHero(e: { cardId: string; tags: Map<string, string> }): boolean {
  const ct = e.tags.get('CARDTYPE');
  if (ct) return ct === 'HERO';
  const id = e.cardId;
  if (!id) return false;
  if (/_Buddy(?:_G)?$/i.test(id)) return false;
  if (id.startsWith('HERO_') || id.startsWith('TB_BaconShop_HERO') || id.startsWith('BGDUO_HERO'))
    return true;
  if (id.startsWith('BG_Hero')) return true;
  return id.includes('_HERO_') || /_HERO\d*$/.test(id);
}

/** 战棋类对局判定单源在 src/shared/matches.ts（O-03）；这里再导出供 tracker / stats 沿用旧入口 */
export { isBattlegroundsType };

interface PlayerSlot {
  playerId: number;
  entityId: number;
  name?: string;
}

const UNKNOWN_PLAYER = 'UNKNOWN HUMAN PLAYER';

/** 单局内 handleLine 吞掉的异常达到该数即视为摄入故障，经 parseErrorReport 透出到状态页 */
export const PARSE_ERROR_ALERT_THRESHOLD = 10;
/** 局内实体表软上限：超过后在顶层 BLOCK_END 回收已进终态区的实体（见 recycleTerminalEntities） */
const ENTITY_SOFT_CAP = 3000;
/** 终态实体至少跨过这么多个回合才回收（亡语 / CREATOR 引用多在死亡当回合内完成） */
const ENTITY_RECYCLE_TURN_GRACE = 2;
/**
 * 回收前固化的创建者 cardId（L8）。不是炉石真实标签：实体表回收时写进快照，
 * 之后 CREATOR 指向的实体已不在表里也能答出「由 X 生成」。
 */
const CREATOR_CARDID_TAG = 'HM_CREATOR_CARDID';
/** 终态区：进入后实体不再回到对局（SETASIDE 不算，战棋阵容缓存会取回） */
const TERMINAL_ZONES = new Set(['GRAVEYARD', 'REMOVEDFROMGAME']);
/** 块栈深度上限：正常日志嵌套不过十几层，超限只可能是损坏日志漏了 BLOCK_END */
const MAX_PLAY_STACK = 64;

/** 行前缀：级别 + 时间；一次捕获时间段，避免热路径再跑第二遍正则（口径见 hs/logTime） */
const RE_LINE = RE_LOG_LINE;
const RE_POWER = /^GameState\.DebugPrintPower\(\)\s+-\s?(.*)$/;
const RE_GAME_INFO = /^GameState\.DebugPrintGame\(\)\s+-\s+(.*)$/;
const RE_CHOICES_HEAD =
  /^GameState\.DebugPrintEntityChoices\(\)\s+-\s+id=(\d+)\s+Player=(.+?)\s+.*?ChoiceType=(\w+)/;
const RE_CHOICES_SOURCE = /^GameState\.DebugPrintEntityChoices\(\)\s+-\s+Source=(.+)$/;
const RE_CHOICES_ENTITY = /^GameState\.DebugPrintEntityChoices\(\)\s+-\s+Entities\[(\d+)\]=(.+)$/;
const RE_CHOSEN_HEAD = /^GameState\.DebugPrintEntitiesChosen\(\)\s+-\s+id=(\d+)/;
const RE_REF_CARDID = /\bcardId=(\S*?)(?:\s|\])/;
const RE_GAME_ENTITY = /^GameEntity EntityID=(\d+)/;
/** 快照头部 GameEntity 块里的 STEP 值；没有则空串 */
export function stepOfSnapshotHead(lines: readonly string[]): string {
  let inGameEntity = false;
  for (const line of lines) {
    if (line.startsWith('GameEntity')) {
      inGameEntity = true;
      continue;
    }
    if (!inGameEntity) continue;
    const m = /^tag=STEP value=(\S+)/.exec(line);
    if (m) return m[1];
  }
  return '';
}
/**
 * STEP 是否表示「这局已经在打了」。重连快照重发 CREATE_GAME 时 GameEntity 带的是
 * 当前步骤（MAIN_* / FINAL_*）；真正的新对局这里是 INVALID / BEGIN_FIRST / 缺省。
 */
export function isInGameStep(step: string): boolean {
  return step.startsWith('MAIN_') || step.startsWith('FINAL_');
}
const RE_META_DATA = /^META_DATA - Meta=(\w+) Data=\S+ Info(?:Count)?=(\d+)/;
const RE_META_INFO = /^Info\[\d+\] = (.+)$/;
const RE_PLAYER_ENTITY = /^Player EntityID=(\d+) PlayerID=(\d+)/;
const RE_TAG = /^tag=(\S+) value=(.+?)\s*$/;
const RE_FULL_CREATE = /^FULL_ENTITY - Creating ID=(\d+) CardID=(\S*)\s*$/;
const RE_FULL_UPDATE = /^FULL_ENTITY - Updating (.+?) CardID=(\S*)\s*$/;
const RE_SHOW = /^SHOW_ENTITY - Updating (.+?) CardID=(\S*)\s*$/;
const RE_CHANGE = /^CHANGE_ENTITY - Updating Entity=(.+?) CardID=(\S*)\s*$/;
/** TRANSFORMING_ENTITY：变形过程中的 cardId 更新，语义同 CHANGE_ENTITY */
const RE_TRANSFORM =
  /^TRANSFORMING_ENTITY - (?:Updating (?:Entity=)?)?(?:Entity=|Id=)?(.+?) CardID=(\S*)\s*$/;
const RE_HIDE = /^HIDE_ENTITY - Entity=(.+?) tag=(\S+) value=(\S+)/;
const RE_TAG_CHANGE = /^TAG_CHANGE Entity=(.+?) tag=(\S+) value=(\S+)/;
const RE_BLOCK_START =
  /^BLOCK_START BlockType=(\w+) Entity=(.+?)(?: EffectCardId=| EffectIndex=|$)/;
const RE_REF_BRACKET_ID = /\bid=(\d+)/;
const RE_REF_BRACKET_CARD = /\bcardId=(\S*?)(?:\s|\])/;
const RE_REF_BRACKET_PLAYER = /\bplayer=(\d+)/;
const RE_REF_BRACKET_ZONE = /\bzone=(\w+)/;

/**
 * 实体定义块内必须等 CARDTYPE/ZONE/CONTROLLER 全部落定后再判定的战斗标签。
 * FULL_ENTITY 按 GameTag 数值序输出时，这些标签常早于身份/区域标签。
 */
const DEFERRED_COMBAT_TAGS = new Set([
  'HEALTH',
  'ARMOR',
  'DAMAGE',
  'ATK',
  'TAUNT',
  'DIVINE_SHIELD',
  'POISONOUS',
  'VENOMOUS',
  'WINDFURY',
  'MEGA_WINDFURY',
  'CLEAVE',
  'REBORN',
  'DEATHRATTLE',
  'STEALTH',
  'FROZEN',
  'DORMANT',
  'LIFESTEAL',
  'SILENCED',
  'IMMUNE',
  'CANT_ATTACK',
]);

export class PowerLogParser {
  onEvent: (ev: PowerEvent) => void = () => {};

  private entities = new Map<number, HsEntity>();
  private players = new Map<number, PlayerSlot>(); // playerId -> slot
  /**
   * counts 增量缓存（controller -> 张数）：由 setTagTracked 在每次
   * ZONE/CONTROLLER/CARDTYPE 写入时 ±1 维护，emitCounts 直接组装（O(玩家数)），
   * 免去区变时对全实体表的 O(N) 扫描。计数归零即删键，
   * 与全表扫描"无实体则无键"的键集合语义保持恒等。
   */
  private handCount = new Map<number, number>();
  private deckCount = new Map<number, number>();
  private gameEntityId = 0;
  private pendingDefId: number | null = null;
  private pendingIsCreate = false;
  private pendingSynthesizedSnapshot = false;
  private pendingRevealed = false;
  private pendingIdentityChanged = false;
  /** 定义块内推迟发出的 zone 变化（等全部标签就位） */
  private pendingZone: { from: string; to: string; fromController: number } | null = null;
  /**
   * PLAY 块内打出者 HAND→PLAY：等 BLOCK_END 再发，避免 ZONE 行先于 DORMANT
   * 的独立 TAG_CHANGE 把起始休眠当成普通打出。
   * 栈而非单槽（L10）：嵌套 PLAY 块时另一实体的挂起不得把前一条静默冲掉。
   */
  private pendingPlayZones: {
    entityId: number;
    from: string;
    to: string;
    fromController?: number;
  }[] = [];
  /** 定义块内推迟发出的控制权变化（若同块还有 zone 变化则并入 zone 事件） */
  private pendingCtrl: { from: number; to: number } | null = null;
  /** 定义块内出现过的战斗标签；收尾时按最终身份/区域仅发一次 */
  private pendingCombatTags = new Set<string>();
  /** 定义块内 CARDTYPE 改变了 HAND/DECK 计数槽；收尾统一发布一次。 */
  private pendingCountDirty = false;
  private heroWanted = new Map<number, number>(); // heroEntityId -> playerId
  /** 当前 HERO_ENTITY：playerId → heroEntityId。旧英雄仍留在 heroWanted 以免被回收。 */
  private currentHeroByPid = new Map<number, number>();
  private heroEmitted = new Set<number>(); // playerId
  private localPlayerId = 0;
  private mulliganPhase = false;
  private setupPhase = true;
  private lastTurn = 0;
  private currentPlayerId = 0;
  /** targetEntityId 仅 ATTACK 块使用：伤害归因的当前目标（PROPOSED_DEFENDER 可改写） */
  private playStack: { blockType: string; entityId: number; targetEntityId?: number }[] = [];
  private resultsByPid = new Map<number, string>();
  private meta: {
    buildNumber?: number;
    gameType?: string;
    formatType?: string;
    scenarioId?: number;
  } = {};
  private running = false;
  private gameOverEmitted = false;
  /**
   * 观战模式（"==== Begin Spectating/Begin Spectator … ===="…"==== End Spectator Mode ===="）。
   * 客户端会话级状态：一次观战可跨多局，故 resetGame/reset 不清除，仅标记行与
   * resetSpectating()（日志会话重建）改变它。
   */
  private spectating = false;
  /** localPlayer 是否由玩家名解析（false = 未解析或仅靠 turn≤1 揭示的弱启发） */
  private localViaNames = false;
  /**
   * 双方 BattleTag 同批打印（好友局 / 观战）时按"先被命名"暂定本地玩家；调度期只有本地手牌会被
   * SHOW_ENTITY 揭示，若揭示的是另一方即冲突：记下证据 pid，gameOver 按证据方给结果且不记战绩。
   */
  private localConflictPid = 0;
  /** 本局由重连快照合成（未见 CREATE_GAME），战绩不可信 */
  private synthesizedStart = false;
  /** synthesized 初始 FULL_ENTITY 枚举；首个真实 POWER/PLAY/TRIGGER 块开始后关闭。 */
  private synthesizedSnapshotActive = false;
  /**
   * 对局中重打的 CREATE_GAME（客户端内断线重连，L2）：CREATE_GAME 行本身还看不出是
   * 新对局还是重连快照——判据是紧随其后的 GameEntity 头部 STEP。先把 GameEntity 定义块
   * 缓存起来，读到该块之外的第一行时定夺，再按结论补发 gameStart 并重放缓存行。
   */
  private pendingCreateGame: { logTime?: string; lines: string[] } | null = null;
  /** 待接收的 META_DATA Meta=JOUST 的 Info 条数（有界，防畸形日志无限吸收） */
  private pendingJoustInfos = 0;
  /** 战棋：本地玩家实体最近一次 NEXT_OPPONENT_PLAYER_ID（gameOver.oppName 只认它） */
  private bgNextOppPid = 0;
  /** 进入终态区的实体 → 当时的回合数；顶层 BLOCK_END 时按软上限回收 */
  private terminalSince = new Map<number, number>();
  /** 上一次发出的 counts（值未变不重发） */
  private lastCounts: { hand: Record<number, number>; deck: Record<number, number> } | null = null;
  /** 上一次发出的 gameMeta 快照键（只在 meta 变化时发） */
  private lastMetaKey = '';
  /** 本局 handleLine 吞掉的异常数 / 最近一条异常文案（L-20 透出） */
  private parseErrorCount = 0;
  private lastParseError = '';
  /** 本局 onEvent 下游派发抛出的异常数 / 最近一条文案（P3 · HM-LOG） */
  private dispatchErrorCount = 0;
  private lastDispatchError = '';

  /**
   * onEvent 下游派发隔离（P3 · HM-LOG）。
   *
   * 以前下游消费者（tracker 的各 note 系列与 VM 重算）抛错会被 handleLine 的 try/catch 吞掉：
   * 一是**整行剩余的派发被一并中止**——解析器内部状态已经改了，事件却没发出去，
   * 记牌器与真实对局静默错位；二是被计成「畸形行」parse error，与真正的日志格式问题混在一起。
   *
   * 现在每个事件各自兜底：一个消费者抛错不影响同一行的其它事件；
   * 且下游抛异常从来不是正常日志形态，从第 1 次起就进 parseErrorReport
   * （不套用畸形行的 <10 次不打扰阈值）。
   */
  private dispatch(ev: PowerEvent): void {
    try {
      this.onEvent(ev);
    } catch (err) {
      this.dispatchErrorCount++;
      this.lastDispatchError = err instanceof Error ? err.message : String(err);
      if (this.dispatchErrorCount <= PARSE_ERROR_ALERT_THRESHOLD) {
        console.warn('[powerLog] event consumer threw on', ev.type, err);
      }
    }
  }

  handleLine(raw: string): void {
    try {
      this.dispatchLine(raw);
    } catch (err) {
      // 单行异常不得中断整局解析循环（畸形行 / 未知引用形态）；但要计数，
      // 超阈值经 parseErrorReport 透出到状态页，避免"记牌器忽然不动了"无从诊断
      this.parseErrorCount++;
      this.lastParseError = err instanceof Error ? err.message : String(err);
      if (this.parseErrorCount <= PARSE_ERROR_ALERT_THRESHOLD) {
        console.warn('[powerLog] skip malformed line:', raw, err);
      }
    }
  }

  /**
   * 本局解析异常摘要：畸形行超过阈值才给出（正常日志偶发畸形行不打扰），
   * 下游派发异常则第 1 次就给出（见 dispatch 注释）。
   * 主进程 buildState 合并进 AppState.hs.logIngestError。
   */
  parseErrorReport(): { count: number; last: string } | undefined {
    if (this.dispatchErrorCount > 0) {
      const parseTail = this.parseErrorCount
        ? `; ${this.parseErrorCount} malformed lines (${this.lastParseError})`
        : '';
      return {
        count: this.parseErrorCount + this.dispatchErrorCount,
        last: `event dispatch failed ×${this.dispatchErrorCount}: ${this.lastDispatchError}${parseTail}`,
      };
    }
    if (this.parseErrorCount < PARSE_ERROR_ALERT_THRESHOLD) return undefined;
    return { count: this.parseErrorCount, last: this.lastParseError };
  }

  private dispatchLine(raw: string): void {
    // BOM 容错：解码出口（logWatcher）已统一剥除，这里兜底防止首行被行首锚定丢掉
    if (raw.charCodeAt(0) === 0xfeff) raw = raw.slice(1);
    const lm = RE_LINE.exec(raw);
    if (!lm) return;
    const logTime = lm[1];
    const rest = lm[2];

    // 观战标记：无 GameState 前缀的独立行（HDT 同款识别）。观战局战绩不可信
    if (rest.startsWith('====')) {
      if (rest.includes('Begin Spectat')) this.spectating = true;
      else if (rest.includes('End Spectator')) this.spectating = false;
      return;
    }

    // 热路径：先粗筛再上正则，避免每行都跑两条完整匹配
    if (rest.startsWith('GameState.DebugPrintPower()')) {
      const pm = RE_POWER.exec(rest);
      if (pm) this.handlePower(pm[1], logTime);
      return;
    }
    // 待定的 CREATE_GAME 块只由 Power 行续写；换到别的通道即说明该块已结束（L2）
    if (this.pendingCreateGame) this.settlePendingCreateGame();
    if (rest.startsWith('GameState.DebugPrintGame()')) {
      const gm = RE_GAME_INFO.exec(rest);
      if (gm) this.handleGameInfo(gm[1].trim());
      return;
    }
    if (rest.startsWith('GameState.DebugPrintEntityChoices()')) {
      this.handleEntityChoices(rest);
      return;
    }
    if (rest.startsWith('GameState.DebugPrintEntitiesChosen()')) {
      this.handleEntitiesChosen(rest);
    }
  }

  private pendingDiscover: {
    id: number;
    playerId?: number;
    choiceType: string;
    sourceCardId?: string;
    sourceEntityId?: number;
    cards: { entityId: number; cardId: string }[];
  } | null = null;

  private handleEntityChoices(rest: string): void {
    const head = RE_CHOICES_HEAD.exec(rest);
    if (head) {
      // 新 head 到达时不得 flush 重发旧快照（跨轮询批次会短暂显示上一轮选项）。
      // 有进行中的选择则先发清除，再开始积累新候选；单批次 head+候选路径不受影响。
      if (this.pendingDiscover) {
        const prevId = this.pendingDiscover.id;
        this.pendingDiscover = null;
        this.dispatch({ type: 'discoverEnd', choiceId: prevId });
      }
      const playerRef = head[2].trim();
      const pid = this.resolvePlayerRef(playerRef);
      this.pendingDiscover = {
        id: parseInt(head[1], 10),
        ...(pid ? { playerId: pid } : {}),
        choiceType: head[3],
        cards: [],
      };
      return;
    }
    if (!this.pendingDiscover) return;
    const src = RE_CHOICES_SOURCE.exec(rest);
    if (src) {
      const e = this.resolveRef(src[1]);
      const cardM = RE_REF_CARDID.exec(src[1]);
      if (e) this.pendingDiscover.sourceEntityId = e.id;
      if (cardM?.[1]) this.pendingDiscover.sourceCardId = cardM[1];
      else if (e?.cardId) this.pendingDiscover.sourceCardId = e.cardId;
      return;
    }
    const ent = RE_CHOICES_ENTITY.exec(rest);
    if (ent) {
      const e = this.resolveRef(ent[2]);
      const cardM = RE_REF_CARDID.exec(ent[2]);
      const cardId = cardM?.[1] || e?.cardId || '';
      const entityId = e?.id ?? 0;
      if (entityId && cardId) this.pendingDiscover.cards.push({ entityId, cardId });
      this.emitDiscoverSnapshot();
    }
  }

  private handleEntitiesChosen(rest: string): void {
    const head = RE_CHOSEN_HEAD.exec(rest);
    if (head) {
      this.flushDiscover();
      this.dispatch({ type: 'discoverEnd', choiceId: parseInt(head[1], 10) });
    }
  }

  private emitDiscoverSnapshot(): void {
    const d = this.pendingDiscover;
    if (!d || d.choiceType.toUpperCase() !== 'GENERAL' || d.cards.length === 0) return;
    this.dispatch({
      type: 'discover',
      choiceId: d.id,
      ...(d.playerId ? { playerId: d.playerId } : {}),
      ...(d.sourceCardId ? { sourceCardId: d.sourceCardId } : {}),
      ...(d.sourceEntityId ? { sourceEntityId: d.sourceEntityId } : {}),
      // 候选对象 push 后不再变更，下游（trackerCs）自己另存一份拷贝：
      // 每条候选都重建 k 个对象是 O(k²) 分配，这里只复制数组本身（L-19）
      cards: d.cards.slice(),
    });
  }

  private flushDiscover(): void {
    this.emitDiscoverSnapshot();
    this.pendingDiscover = null;
  }

  /**
   * 定夺缓存的 CREATE_GAME（L2）。快照头部 GameEntity 的 STEP 已进入 MAIN_* / FINAL_*
   * 说明这局早就开打了——同一局的重连快照，而不是新对局：标 reconnect 让 Tracker 走
   * 快照恢复而不是 resetAfterGame，并打开 synthesizedSnapshotActive，使随后整副牌库 /
   * 整手牌的 CREATED→DECK/HAND 按「快照对齐」而不是对局中「获得」处理。
   */
  private settlePendingCreateGame(): void {
    const pending = this.pendingCreateGame;
    if (!pending) return;
    this.pendingCreateGame = null;
    const step = stepOfSnapshotHead(pending.lines);
    const reconnect = isInGameStep(step);
    this.resetGame();
    this.running = true;
    this.synthesizedSnapshotActive = reconnect;
    this.dispatch({
      type: 'gameStart',
      ...(reconnect ? { reconnect: true } : {}),
      ...(pending.logTime ? { logTime: pending.logTime } : {}),
    });
    for (const line of pending.lines) this.handlePower(line, pending.logTime);
  }

  /**
   * 玩家引用 → playerId。名字匹配必须精确（L6）：子串匹配会把 `Bob#1` 的发现事件
   * 归给 `Bob#12`。先按完整 BattleTag 全等，引用不带 `#` 时再按去掉 `#id` 的全名全等。
   */
  private resolvePlayerRef(ref: string): number {
    const name = ref.trim();
    if (name) {
      for (const p of this.players.values()) {
        if (p.name === name) return p.playerId;
      }
      if (!name.includes('#')) {
        for (const p of this.players.values()) {
          if (p.name && p.name.slice(0, p.name.lastIndexOf('#')) === name) return p.playerId;
        }
      }
    }
    const idM = /\bplayer=(\d+)/i.exec(ref) || /\bid=(\d+)/.exec(ref);
    if (idM) {
      const eid = parseInt(idM[1], 10);
      const pid = this.playerIdOfEntity(eid);
      if (pid) return pid;
      if (this.players.has(eid)) return eid;
    }
    return 0;
  }

  private handlePower(payload: string, logTime?: string): void {
    const t = payload.trim();
    if (!t) return;

    if (t === 'CREATE_GAME') {
      // 对局中重打 CREATE_GAME = 客户端内断线重连（同一局重发全量实体快照）。
      // 是不是重连要看 GameEntity 头部的 STEP，先缓存该块再定夺（L2）。
      if (this.running) {
        this.pendingCreateGame = { ...(logTime ? { logTime } : {}), lines: [] };
        return;
      }
      this.resetGame();
      this.running = true;
      this.dispatch({ type: 'gameStart', ...(logTime ? { logTime } : {}) });
      return;
    }
    if (this.pendingCreateGame) {
      // GameEntity 定义行与它的 tag= 续行属于待定块；其余行标志该块结束
      if (t.startsWith('GameEntity') || t.startsWith('tag=')) {
        this.pendingCreateGame.lines.push(t);
        return;
      }
      this.settlePendingCreateGame();
      // 不 return：本行继续按常规解析
    }
    if (!this.running) {
      // 崩溃重连：新会话目录的 Power.log 没有 CREATE_GAME，直接以完整实体快照续写。
      // GameEntity 定义行只出现在每局快照头部，据此合成一次伪对局开始接管快照；
      // 该局战绩不可信（synthesizedStart → gameOver.localResolved=false）。
      if (!RE_GAME_ENTITY.test(t)) return;
      this.resetGame();
      this.running = true;
      this.synthesizedStart = true;
      this.synthesizedSnapshotActive = true;
      this.dispatch({
        type: 'gameStart',
        synthesized: true,
        ...(logTime ? { logTime } : {}),
      });
      // 不 return：本行继续按 GameEntity 定义解析
    }

    let m: RegExpExecArray | null;

    // 按前缀分流，避免每行依次 exec 8+ 条正则（TAG_CHANGE 是热路径）
    if (t.startsWith('tag=')) {
      if ((m = RE_TAG.exec(t))) {
        if (this.pendingDefId != null) {
          const e = this.ensureEntity(this.pendingDefId);
          this.applyTag(e, m[1], m[2], this.pendingIsCreate, logTime);
        }
        return;
      }
    } else if (t.startsWith('GameEntity')) {
      if ((m = RE_GAME_ENTITY.exec(t))) {
        this.closePending();
        const id = parseInt(m[1], 10);
        this.gameEntityId = id;
        this.ensureEntity(id);
        this.pendingDefId = id;
        this.pendingIsCreate = false;
        return;
      }
    } else if (t.startsWith('Player ')) {
      if ((m = RE_PLAYER_ENTITY.exec(t))) {
        this.closePending();
        const entityId = parseInt(m[1], 10);
        const playerId = parseInt(m[2], 10);
        this.ensureEntity(entityId);
        const slot = this.players.get(playerId) ?? { playerId, entityId };
        slot.entityId = entityId;
        this.players.set(playerId, slot);
        this.pendingDefId = entityId;
        this.pendingIsCreate = false;
        return;
      }
    } else if (t.startsWith('FULL_ENTITY - Creating')) {
      if ((m = RE_FULL_CREATE.exec(t))) {
        this.closePending();
        const id = parseInt(m[1], 10);
        const prior = this.entities.get(id);
        const priorZone = prior?.tags.get('ZONE');
        const priorCardId = prior?.cardId ?? '';
        const e = this.ensureEntity(id);
        // 重连快照重放会对已知实体再次 Creating：ZONE 相同视为快照对齐（不发 zone 事件），
        // ZONE 不同走 pendingZone、按 TAG_CHANGE 语义只发一次；
        // 此前身份未知的实体经快照携带 cardId 揭示时补发 reveal
        this.pendingRevealed = !!prior && !!m[2] && priorCardId !== m[2];
        this.pendingIdentityChanged = false;
        if (m[2]) e.cardId = m[2];
        this.pendingDefId = id;
        this.pendingIsCreate = priorZone === undefined;
        this.pendingSynthesizedSnapshot = this.synthesizedSnapshotActive;
        return;
      }
    } else if (
      t.startsWith('FULL_ENTITY - Updating') ||
      t.startsWith('SHOW_ENTITY') ||
      t.startsWith('CHANGE_ENTITY') ||
      t.startsWith('TRANSFORMING_ENTITY')
    ) {
      if (
        (m = RE_FULL_UPDATE.exec(t)) ||
        (m = RE_SHOW.exec(t)) ||
        (m = RE_CHANGE.exec(t)) ||
        (m = RE_TRANSFORM.exec(t))
      ) {
        this.closePending();
        const e = this.resolveRef(m[1].replace(/^Entity=/, ''));
        if (!e) return;
        const newCard = m[2] ?? '';
        if (newCard && e.cardId !== newCard) {
          e.cardId = newCard;
          this.pendingRevealed = true;
          this.pendingIdentityChanged =
            t.startsWith('CHANGE_ENTITY') || t.startsWith('TRANSFORMING_ENTITY');
        }
        this.pendingDefId = e.id;
        this.pendingIsCreate = false;
        return;
      }
    } else if (t.startsWith('HIDE_ENTITY')) {
      if ((m = RE_HIDE.exec(t))) {
        this.closePending();
        const e = this.resolveRef(m[1]);
        if (e) this.applyTag(e, m[2], m[3], false, logTime);
        return;
      }
    } else if (t.startsWith('TAG_CHANGE')) {
      if ((m = RE_TAG_CHANGE.exec(t))) {
        this.closePending();
        const ref = m[1];
        const tag = m[2];
        const value = m[3];
        if (tag === 'PLAYSTATE') {
          this.handlePlayState(ref, value);
        }
        const e = this.resolveRef(ref);
        if (e) this.applyTag(e, tag, value, false, logTime);
        return;
      }
    } else if (t.startsWith('BLOCK_START')) {
      if ((m = RE_BLOCK_START.exec(t))) {
        this.closePending();
        this.synthesizedSnapshotActive = false;
        const blockType = m[1];
        const actor = this.resolveRef(m[2].replace(/^Entity=/, ''));
        const frame: { blockType: string; entityId: number; targetEntityId?: number } = {
          blockType,
          entityId: actor?.id ?? 0,
        };
        // 深度上限：损坏日志漏 BLOCK_END 时丢最老的帧，栈不得无界增长
        if (this.playStack.length >= MAX_PLAY_STACK) this.playStack.shift();
        this.playStack.push(frame);
        if (blockType === 'ATTACK' && actor) {
          const tm = /\bTarget=(.+?)(?: SubOption=|$)/.exec(t);
          const tgt = tm && tm[1] !== '0' ? this.resolveRef(tm[1]) : null;
          if (tgt) {
            frame.targetEntityId = tgt.id;
            this.dispatch({
              type: 'attack',
              attackerController: parseInt(actor.tags.get('CONTROLLER') ?? '0', 10),
              attackerIsHero: entityIsHero(actor),
              targetController: parseInt(tgt.tags.get('CONTROLLER') ?? '0', 10),
              targetIsHero: entityIsHero(tgt),
              // 仅当目标经过完整定义（有 CARDTYPE 标签）才下结论：
              // bracket 引用会补写 CONTROLLER/ZONE，tags.size>0 不能证明信息完整
              targetHasDivineShield: tgt.tags.has('CARDTYPE')
                ? tgt.tags.get('DIVINE_SHIELD') === '1'
                : undefined,
            });
          }
        }
        return;
      }
    } else if (t === 'BLOCK_END') {
      this.closePending();
      const ending = this.playStack[this.playStack.length - 1];
      if (ending?.blockType === 'PLAY') this.flushPendingPlayZone();
      this.playStack.pop();
      if (this.playStack.length === 0) this.recycleTerminalEntities();
      return;
    }

    // META_DATA Meta=JOUST：双方各亮一张牌库牌（L3 的一条身份来源）。
    // 头行给出 InfoCount，随后的 Info[i] 才带实体引用，用一个有界计数器接住。
    const meta = RE_META_DATA.exec(t);
    if (meta) {
      this.closePending();
      this.pendingJoustInfos = meta[1] === 'JOUST' ? Math.min(parseInt(meta[2], 10) || 0, 16) : 0;
      return;
    }
    if (this.pendingJoustInfos > 0) {
      const info = RE_META_INFO.exec(t);
      if (info) {
        this.pendingJoustInfos--;
        const e = this.resolveRef(info[1]);
        const cardId = RE_REF_CARDID.exec(info[1])?.[1] || e?.cardId || '';
        if (e && cardId) {
          this.dispatch({
            type: 'joust',
            entityId: e.id,
            cardId,
            controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
            zone: e.tags.get('ZONE') ?? '',
          });
        }
        return;
      }
      this.pendingJoustInfos = 0;
    }

    // 其他行（SUB_SPELL / 畸形前缀）：关闭当前实体定义块
    this.closePending();
  }

  private handleGameInfo(t: string): void {
    let m: RegExpExecArray | null;
    if ((m = /^BuildNumber=(\d+)/.exec(t))) {
      this.meta.buildNumber = parseInt(m[1], 10);
    } else if ((m = /^GameType=(\S+)/.exec(t))) {
      this.meta.gameType = m[1];
    } else if ((m = /^FormatType=(\S+)/.exec(t))) {
      this.meta.formatType = m[1];
    } else if ((m = /^ScenarioID=(\d+)/.exec(t))) {
      this.meta.scenarioId = parseInt(m[1], 10);
    } else if ((m = /^PlayerID=(\d+), PlayerName=(.+)$/.exec(t))) {
      const pid = parseInt(m[1], 10);
      const name = m[2].trim();
      const slot = this.players.get(pid) ?? { playerId: pid, entityId: 0 };
      if (name && name !== UNKNOWN_PLAYER) {
        slot.name = name;
        this.dispatch({ type: 'playerName', playerId: pid, name });
      }
      this.players.set(pid, slot);
      this.tryResolveLocalFromNames();
      return;
    }
    // 每局 6–10 行 DebugPrintGame，下游按快照幂等：只在 meta 真变化时发
    const key = `${this.meta.buildNumber ?? ''}|${this.meta.gameType ?? ''}|${this.meta.formatType ?? ''}|${this.meta.scenarioId ?? ''}`;
    if (key === this.lastMetaKey) return;
    this.lastMetaKey = key;
    this.dispatch({ type: 'gameMeta', ...this.meta });
  }

  /**
   * 天梯局对手初始为 UNKNOWN HUMAN PLAYER，唯一有名者即本地；好友局 / 观战双方真名同批打印，
   * 先被命名者只是暂定，由 noteSetupReveal 用调度期揭示交叉校验（冲突 → 不记战绩）。
   */
  private tryResolveLocalFromNames(): void {
    if (this.players.size < 2) return;
    const named = [...this.players.values()].filter((p) => p.name);
    if (named.length !== 1) return;
    const namedPid = named[0]!.playerId;
    if (!this.localPlayerId) {
      this.setLocalPlayer(namedPid, true);
      return;
    }
    // CREATE_GAME 常先揭示起手、后打印 BattleTag：弱启发已锁同一 pid 时升级为名字解析。
    if (!this.localViaNames && namedPid === this.localPlayerId) {
      this.localViaNames = true;
    }
  }

  private namedPlayerCount(): number {
    let n = 0;
    for (const p of this.players.values()) if (p.name) n++;
    return n;
  }

  /**
   * 开局/调度阶段手牌/牌库揭示只发生在本地玩家身上：
   * - 尚未解析 local 时作弱启发解析（战绩不可信，除非随后唯一 BattleTag 与之重合并升级）；
   * - 已按玩家名解析、且对方也有真名（同批打印，谁先命名并不可靠）时做交叉校验，
   *   揭示方不是暂定 local 即冲突。战棋所有玩家都有名且无手牌揭示语义，不参与校验。
   */
  private noteSetupReveal(controller: number, zone: string): void {
    if (!controller || (zone !== 'HAND' && zone !== 'DECK')) return;
    // 只用开局/调度阶段。MAIN 里对手打出牌也会 SHOW_ENTITY 且 zone 仍是 HAND，
    // 不能凭 lastTurn≤1 把对方出牌当成「本地手牌揭示」而标冲突。
    if (!this.setupPhase && !this.mulliganPhase) return;
    if (!this.localPlayerId) {
      this.setLocalPlayer(controller, false);
      return;
    }
    if (
      controller !== this.localPlayerId &&
      this.localViaNames &&
      !this.localConflictPid &&
      this.namedPlayerCount() >= 2 &&
      !isBattlegroundsType(this.meta.gameType)
    ) {
      this.localConflictPid = controller;
    }
  }

  private setLocalPlayer(playerId: number, viaNames: boolean): void {
    if (this.localPlayerId) return;
    this.localPlayerId = playerId;
    this.localViaNames = viaNames;
    this.dispatch({ type: 'localPlayer', playerId, name: this.players.get(playerId)?.name });
  }

  private ensureEntity(id: number): HsEntity {
    let e = this.entities.get(id);
    if (!e) {
      e = { id, cardId: '', tags: new Map() };
      this.entities.set(id, e);
    }
    return e;
  }

  /** 实体引用可能是：数字 id、[entityName=… id=… cardId=… player=…]、GameEntity、玩家名 */
  private resolveRef(ref: string): HsEntity | null {
    const r = ref.trim();
    if (/^\d+$/.test(r)) return this.ensureEntity(parseInt(r, 10));
    if (r.startsWith('[')) {
      const im = RE_REF_BRACKET_ID.exec(r);
      if (!im) return null;
      const e = this.ensureEntity(parseInt(im[1], 10));
      const cm = RE_REF_BRACKET_CARD.exec(r);
      if (cm && cm[1] && !e.cardId) e.cardId = cm[1];
      let countChanged = false;
      const pm = RE_REF_BRACKET_PLAYER.exec(r);
      if (pm && !e.tags.has('CONTROLLER')) {
        countChanged = this.setTagTracked(e, 'CONTROLLER', pm[1]) || countChanged;
      }
      const zm = RE_REF_BRACKET_ZONE.exec(r);
      if (zm && !e.tags.has('ZONE')) {
        countChanged = this.setTagTracked(e, 'ZONE', zm[1]) || countChanged;
      }
      if (countChanged) {
        if (this.pendingDefId === e.id) this.pendingCountDirty = true;
        else this.emitCounts();
      }
      return e;
    }
    if (r === 'GameEntity') return this.gameEntityId ? this.ensureEntity(this.gameEntityId) : null;
    for (const p of this.players.values()) {
      if (p.name === r) return this.ensureEntity(p.entityId);
    }
    // 对手 BattleTag 尚未写入 / GameInfo 对 UNKNOWN HUMAN PLAYER 不落 name：
    // CURRENT_PLAYER 仍会用该字符串引用玩家实体。唯一无名非本地槽可认领。
    const claimed = this.claimUnnamedOpponent(r);
    if (claimed?.entityId) return this.ensureEntity(claimed.entityId);
    return null;
  }

  /**
   * 把尚未落名的非本地玩家认领为 `name`。
   * 歧义（0 或 ≥2 个候选）不认领。哨兵名 UNKNOWN HUMAN PLAYER 只解析、不写入 name，
   * 以免挡住随后的真实 BattleTag。
   */
  private claimUnnamedOpponent(name: string): { playerId: number; entityId: number } | undefined {
    const unnamed = [...this.players.values()].filter((p) => !p.name && p.entityId);
    const candidates = this.localPlayerId
      ? unnamed.filter((p) => p.playerId !== this.localPlayerId)
      : unnamed;
    if (candidates.length !== 1) return undefined;
    const p = candidates[0]!;
    if (name && name !== UNKNOWN_PLAYER) p.name = name;
    return p;
  }

  /**
   * 实体对 counts 的贡献（HAND/DECK 区、CARDTYPE 非 PLAYER/GAME/ENCHANTMENT、
   * CONTROLLER>0），不可计数返回 null。判定口径与旧版 emitCounts 全表扫描一致。
   */
  private countSlot(e: HsEntity): { zone: string; controller: number } | null {
    const zone = e.tags.get('ZONE');
    if (zone !== 'HAND' && zone !== 'DECK') return null;
    const type = e.tags.get('CARDTYPE');
    if (type === 'PLAYER' || type === 'GAME' || type === 'ENCHANTMENT') return null;
    const controller = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
    if (!controller) return null;
    return { zone, controller };
  }

  /**
   * 实体标签的唯一写入口（applyTag 顶部 + resolveRef 的 bracket 补写都走这里）。
   * ZONE/CONTROLLER/CARDTYPE 影响 counts：写入前后计算贡献差并增量维护缓存，
   * 与事件是否发出无关（pendingZone 推迟/静默创建块不影响计数的即时正确性）。
   * 覆盖的变化路径：TAG_CHANGE、FULL_ENTITY 创建/收尾、SHOW/CHANGE/TRANSFORMING
   * 块内 tag 行、HIDE_ENTITY、控制权变化（zone 不变时在两个玩家间迁移）。
   */
  private setTagTracked(e: HsEntity, tag: string, value: string): boolean {
    if (tag !== 'ZONE' && tag !== 'CONTROLLER' && tag !== 'CARDTYPE') {
      e.tags.set(tag, value);
      return false;
    }
    if (tag === 'ZONE') {
      if (TERMINAL_ZONES.has(value)) this.terminalSince.set(e.id, this.lastTurn);
      else this.terminalSince.delete(e.id);
    }
    const before = this.countSlot(e);
    e.tags.set(tag, value);
    const after = this.countSlot(e);
    if (before?.zone === after?.zone && before?.controller === after?.controller) return false;
    if (before) this.bumpCount(before.zone, before.controller, -1);
    if (after) this.bumpCount(after.zone, after.controller, +1);
    return true;
  }

  /**
   * 局内实体表只在 resetGame 清空；长局（战棋）数万实体 × 十余标签可堆到 ~20 MB。
   * 顶层 BLOCK_END 且实体数超软上限时，回收已进 GRAVEYARD/REMOVEDFROMGAME 至少
   * ENTITY_RECYCLE_TURN_GRACE 回合、且未被 playStack / 定义块 / 玩家槽 / 英雄槽引用的实体。
   * 被回收的 id 若再被 [ ] 引用，resolveRef 会按引用携带的 cardId/zone/player 重建。
   */
  private recycleTerminalEntities(): void {
    if (this.entities.size <= ENTITY_SOFT_CAP || this.terminalSince.size === 0) return;
    const referenced = new Set<number>();
    for (const b of this.playStack) {
      referenced.add(b.entityId);
      if (b.targetEntityId) referenced.add(b.targetEntityId);
    }
    if (this.pendingDefId != null) referenced.add(this.pendingDefId);
    for (const pending of this.pendingPlayZones) referenced.add(pending.entityId);
    for (const p of this.players.values()) referenced.add(p.entityId);
    const doomed: number[] = [];
    for (const [id, since] of this.terminalSince) {
      if (this.lastTurn - since < ENTITY_RECYCLE_TURN_GRACE) continue;
      if (referenced.has(id) || this.heroWanted.has(id) || id === this.gameEntityId) continue;
      const e = this.entities.get(id);
      if (e && !TERMINAL_ZONES.has(e.tags.get('ZONE') ?? '')) {
        this.terminalSince.delete(id);
        continue;
      }
      doomed.push(id);
    }
    if (!doomed.length) return;
    this.freezeCreatorCardIds(new Set(doomed));
    for (const id of doomed) {
      this.entities.delete(id);
      this.terminalSince.delete(id);
    }
  }

  /**
   * 回收前把 CREATOR→cardId 固化进引用方的实体快照（L8）。CREATOR 存的是创建者实体 id，
   * 创建者被回收后按 id 查 cardId 只能得 undefined，衍生牌就此丢掉「由 X 生成」。
   */
  private freezeCreatorCardIds(doomed: ReadonlySet<number>): void {
    for (const e of this.entities.values()) {
      if (e.tags.has(CREATOR_CARDID_TAG)) continue;
      const creatorEid = parseInt(e.tags.get('CREATOR') ?? '0', 10);
      if (!creatorEid || !doomed.has(creatorEid)) continue;
      const cardId = this.entities.get(creatorEid)?.cardId;
      if (cardId) e.tags.set(CREATOR_CARDID_TAG, cardId);
    }
  }

  /** 创建者的 cardId：优先回收前固化下来的快照，其次按实体 id 现查（L8） */
  private creatorCardIdOf(e: HsEntity): string | undefined {
    const frozen = e.tags.get(CREATOR_CARDID_TAG);
    if (frozen) return frozen;
    const creatorEid = parseInt(e.tags.get('CREATOR') ?? '0', 10);
    if (!creatorEid) return undefined;
    return this.entities.get(creatorEid)?.cardId || undefined;
  }

  private bumpCount(zone: string, controller: number, delta: number): void {
    const map = zone === 'HAND' ? this.handCount : this.deckCount;
    const next = (map.get(controller) ?? 0) + delta;
    if (next > 0) map.set(controller, next);
    else map.delete(controller);
  }

  private applyTag(
    e: HsEntity,
    tag: string,
    value: string,
    silentZone: boolean,
    logTime?: string,
  ): void {
    const old = e.tags.get(tag);
    const countChanged = this.setTagTracked(e, tag, value);

    // 定义块内先缓存最终值，避免 GameTag 数值序导致身份未知时漏发；
    // 同时不在块内即时发出，防止收尾重放产生重复副作用。
    if (this.pendingDefId === e.id && DEFERRED_COMBAT_TAGS.has(tag)) {
      this.pendingCombatTags.add(tag);
      return;
    }

    if (tag.startsWith('BACON_SUBSET_') && e.id === this.gameEntityId) {
      this.dispatch({
        type: 'entityTag',
        entityId: e.id,
        controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
        cardId: e.cardId,
        tag,
        value: parseInt(value, 10) || 0,
        cardType: e.tags.get('CARDTYPE') || undefined,
      });
      return;
    }

    switch (tag) {
      case 'CARDTYPE':
        if (countChanged) {
          if (this.pendingDefId === e.id) this.pendingCountDirty = true;
          else this.emitCounts();
        }
        break;
      case 'ZONE':
        if (!silentZone && old !== value) {
          // 首次 ZONE 赋值（实体未经 FULL_ENTITY 定义就直接 TAG_CHANGE/SHOW 到某区）
          // 也要发事件，否则漏记抽牌/手牌/奥秘：视为 CREATED→value。
          // GameEntity / 玩家实体的初始 ZONE 除外（属于开局定义，不是移动）。
          if (old === undefined && this.isMetaEntity(e)) break;
          const fromZone = old ?? 'CREATED';
          // 实体定义/更新块（SHOW_ENTITY 等）内部：ZONE 行可能先于 CREATOR_DBID/PREMIUM
          // 等标签出现，推迟到块结束（closePending）再发出，保证事件携带完整标签
          if (this.pendingDefId === e.id) {
            if (!this.pendingZone) {
              // 移动前控制者：若本块已有控制权变化取其旧值，否则取当前值
              const fromCtrl =
                this.pendingCtrl?.from ?? parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
              this.pendingZone = { from: fromZone, to: value, fromController: fromCtrl };
            } else {
              this.pendingZone.to = value;
            }
          } else {
            this.flushPendingPlayZoneFor(e.id);
            const playActor = this.playStack.some(
              (b) => b.blockType === 'PLAY' && b.entityId === e.id,
            );
            if (playActor && value === 'PLAY' && fromZone !== 'PLAY') {
              // 深度上限与 playStack 同源：损坏日志漏 BLOCK_END 时丢最老的挂起
              if (this.pendingPlayZones.length >= MAX_PLAY_STACK) this.pendingPlayZones.shift();
              this.pendingPlayZones.push({
                entityId: e.id,
                from: fromZone,
                to: value,
                fromController: parseInt(e.tags.get('CONTROLLER') ?? '0', 10) || undefined,
              });
            } else {
              this.emitZoneChange(e, fromZone, value);
              if (value === 'PLAY') this.emitCachedConstructedPlayCombat(e);
              if (value === 'HAND') this.emitCachedHandCost(e);
            }
          }
        }
        break;
      case 'CREATOR':
      case 'CREATOR_DBID': {
        // 创建者标签在实体入区之后才补到（如对手手牌的衍生牌）：
        // 定义块内的由 zone/reveal 事件自带，这里只处理块外的独立 TAG_CHANGE
        if (silentZone || this.pendingDefId === e.id || old === value) break;
        const creatorCardId = tag === 'CREATOR' ? this.creatorCardIdOf(e) : undefined;
        const creatorDbfId = tag === 'CREATOR_DBID' ? parseInt(value, 10) || undefined : undefined;
        if (creatorCardId || creatorDbfId) {
          this.dispatch({
            type: 'creatorUpdate',
            entityId: e.id,
            controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
            zone: e.tags.get('ZONE') ?? '',
            creatorCardId,
            creatorDbfId,
          });
        }
        break;
      }
      case 'CONTROLLER': {
        // 控制权变更（精神控制/偷手牌/换库等）。创建块（silentZone）与初始赋值不算
        if (silentZone || old === undefined || old === value) break;
        const fromC = parseInt(old, 10);
        const toC = parseInt(value, 10);
        if (!fromC || !toC || fromC === toC) break;
        if (this.pendingDefId === e.id) {
          if (!this.pendingCtrl) this.pendingCtrl = { from: fromC, to: toC };
          else this.pendingCtrl.to = toC;
        } else {
          this.dispatch({
            type: 'controlChange',
            entityId: e.id,
            cardId: e.cardId,
            fromController: fromC,
            toController: toC,
            zone: e.tags.get('ZONE') ?? '',
          });
          this.emitCounts();
        }
        break;
      }
      case 'TURN':
        if (e.id === this.gameEntityId) {
          this.lastTurn = parseInt(value, 10) || this.lastTurn;
          this.emitTurn();
        }
        break;
      case 'CURRENT_PLAYER': {
        const pid = this.playerIdOfEntity(e.id);
        if (pid && value === '1') {
          this.currentPlayerId = pid;
          this.emitTurn();
        }
        break;
      }
      case 'PROPOSED_DEFENDER': {
        // 攻击目标被改写（误导/崇高牺牲等重定向）：伤害归因必须跟随真实防御者。
        // 该标签挂在 GameEntity 上；更新最近一层 ATTACK 块的目标
        if (e.id === this.gameEntityId) {
          const tid = parseInt(value, 10);
          for (let i = this.playStack.length - 1; i >= 0; i--) {
            const b = this.playStack[i]!;
            if (b.blockType === 'ATTACK') {
              if (tid > 0) b.targetEntityId = tid;
              break;
            }
          }
        }
        break;
      }
      case 'STEP':
        if (value === 'BEGIN_MULLIGAN') this.setupPhase = false;
        if (e.id === this.gameEntityId) {
          if (value === 'BEGIN_MULLIGAN' && !this.mulliganPhase) {
            this.mulliganPhase = true;
            this.dispatch({ type: 'mulligan', active: true });
          } else if (this.mulliganPhase && value !== 'BEGIN_MULLIGAN') {
            this.mulliganPhase = false;
            this.dispatch({ type: 'mulligan', active: false });
          }
        }
        if (this.setupPhase && (value === 'MAIN_READY' || value === 'MAIN_ACTION')) {
          this.setupPhase = false;
        }
        // 额外回合：TURN 递增后 CURRENT_PLAYER 不变。MAIN_START_TRIGGERS 在正常切回合时
        // 晚于 CURRENT_PLAYER 切换；若此时仍是原玩家，tracker 用上一拍 TURN 的
        // currentPlayer 快照判断，不会把每个我方回合都当成额外回合。
        // 不用 MAIN_READY / MAIN_ACTION：前者可能早于 CURRENT_PLAYER，后者是测试收尾探针。
        // tracker 对无翻边的 turn 事件不切思考墙钟，因此这里每回合多发一次是安全的。
        if (e.id === this.gameEntityId && value === 'MAIN_START_TRIGGERS') {
          this.emitTurn();
        }
        break;
      case 'STATE':
        if (value === 'COMPLETE' && e.id === this.gameEntityId) {
          this.emitGameOver(logTime);
        }
        break;
      case 'HERO_ENTITY': {
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          const heroEid = parseInt(value, 10);
          if (heroEid) {
            this.heroWanted.set(heroEid, pid);
            this.currentHeroByPid.set(pid, heroEid);
          } else {
            this.currentHeroByPid.delete(pid);
          }
          const hero = this.entities.get(heroEid);
          if (hero?.cardId) this.emitHero(pid, hero.cardId);
        }
        break;
      }
      case 'PLAYER_ID': {
        const pid = parseInt(value, 10);
        if (pid) {
          const slot = this.players.get(pid) ?? { playerId: pid, entityId: e.id };
          slot.entityId = e.id;
          this.players.set(pid, slot);
        }
        break;
      }
      case 'TEAM_ID': {
        // 战棋 Duo：玩家实体携带 TEAM_ID（同队同值）。仅对玩家实体发出，
        // 供 tracker 识别队友（队友随从/计数不得混入"对手"侧）
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          this.dispatch({ type: 'playerTeam', playerId: pid, teamId: parseInt(value, 10) || 0 });
        }
        break;
      }
      case 'FATIGUE': {
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          this.dispatch({ type: 'fatigue', playerId: pid, value: parseInt(value, 10) || 0 });
        }
        break;
      }
      case 'CORPSES':
      case 'CORPSES_SPENT_THIS_GAME':
      case 'CURRENT_EXCAVATE_TIER':
      case 'MAXRESOURCES':
      case 'OVERLOAD_OWED':
      case 'OVERLOAD_LOCKED':
      case 'OVERLOAD_THIS_GAME':
      case 'NUM_TIMES_HERO_POWER_USED_THIS_GAME':
      case 'RESOURCES':
      case 'RESOURCES_USED':
      case 'BACON_NUM_GOLD_NEXT_TURN':
      case 'BACON_GOLD_NEXT_TURN':
      case 'BACON_BLOODGEMBUFFATKVALUE':
      case 'BACON_BLOODGEMBUFFHEALTHVALUE':
      case 'BLOOD_GEM_ATK':
      case 'BLOOD_GEM_HEALTH': {
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          this.dispatch({
            type: 'playerTag',
            playerId: pid,
            tag,
            value: parseInt(value, 10) || 0,
          });
        }
        break;
      }
      case 'JADE_GOLEM':
      case 'PLAYED_CTHUN_EYE':
      case 'PLAYED_CTHUN_BODY':
      case 'PLAYED_CTHUN_MAW':
      case 'PLAYED_CTHUN_HEART': {
        // 只认玩家实体。青玉魔像随从若带 JADE_GOLEM，用 CONTROLLER 会盖掉玩家计数。
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          this.dispatch({
            type: 'playerTag',
            playerId: pid,
            tag,
            value: parseInt(value, 10) || 0,
          });
        }
        break;
      }
      case 'INVOKE_COUNTER':
      case 'CTHUN_ATTACK_BUFF':
      case 'CTHUN_HEALTH_BUFF':
      case 'IMBUES_THIS_GAME':
      case 'STARSHIP_LAUNCH_COST_DISCOUNT': {
        // 祈求/灌注/星舰可能挂在英雄上；克苏恩加成常挂在 SETASIDE 代理随从上。
        const pid = this.playerIdOfEntity(e.id) || parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
        if (pid) {
          this.dispatch({
            type: 'playerTag',
            playerId: pid,
            tag,
            value: parseInt(value, 10) || 0,
          });
        }
        break;
      }
      case 'CURRENT_SPELLPOWER': {
        // 玩家实体优先；部分客户端把合计法伤挂在英雄上，用 CONTROLLER 兜底。
        const pid =
          this.playerIdOfEntity(e.id) ||
          (e.tags.get('CARDTYPE') === 'HERO' ? parseInt(e.tags.get('CONTROLLER') ?? '0', 10) : 0);
        if (pid) {
          this.dispatch({
            type: 'playerTag',
            playerId: pid,
            tag,
            value: parseInt(value, 10) || 0,
          });
        }
        break;
      }
      // COPIED_FROM_ENTITY_ID / LINKED_ENTITY 是复制来源（L3）：牌库里的复制牌据此反查原牌身份。
      // TAG_SCRIPT_DATA_NUM_1 / 2 是附魔的一对数值（血宝石：攻记 NUM_1、血记 NUM_2），
      // 两个都收下引擎才结算得对。
      case 'ZONE_POSITION':
      case 'COPIED_FROM_ENTITY_ID':
      case 'LINKED_ENTITY':
      case 'DURABILITY':
      case 'LOCATION_ACTION_COOLDOWN':
      case 'FORGED':
      case 'NUM_TURNS_IN_HAND':
      case 'ATTACHED':
      case 'TAG_SCRIPT_DATA_NUM_1':
      case 'TAG_SCRIPT_DATA_NUM_2':
      case 'TITAN_ABILITY_USED_1':
      case 'TITAN_ABILITY_USED_2':
      case 'TITAN_ABILITY_USED_3': {
        this.dispatch({
          type: 'entityTag',
          entityId: e.id,
          controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
          cardId: e.cardId,
          tag,
          value: parseInt(value, 10) || 0,
          cardType: e.tags.get('CARDTYPE') || undefined,
          // 牌库知识模型要按区分流（L3/L4）：库内位置与手牌站位语义完全不同
          zone: e.tags.get('ZONE') || undefined,
        });
        break;
      }
      case 'COST': {
        if (this.pendingDefId === e.id) break;
        if (e.tags.get('ZONE') === 'HAND') this.emitEntityTag(e, tag, value);
        break;
      }
      case 'PREMIUM': {
        // 战棋三连提示必须按实体品质排除金色随从，不能依赖并不通用的 `_G` cardId 约定。
        this.dispatch({
          type: 'entityTag',
          entityId: e.id,
          controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
          cardId: e.cardId,
          tag,
          value: parseInt(value, 10) || 0,
        });
        break;
      }
      case 'QUEST_PROGRESS':
      case 'QUEST_PROGRESS_TOTAL':
      case 'PLAYER_LEADERBOARD_PLACE':
      case 'PLAYER_TECH_LEVEL': {
        this.emitEntityTag(e, tag, value);
        break;
      }
      case 'NEXT_OPPONENT_PLAYER_ID': {
        // 战棋：只记本地玩家实体上的交手对手，gameOver.oppName 据此取名（不取"最后一个有名者"）
        const pid = this.playerIdOfEntity(e.id);
        if (pid && pid === this.localPlayerId) this.bgNextOppPid = parseInt(value, 10) || 0;
        this.emitEntityTag(e, tag, value);
        break;
      }
      case 'DAMAGE': {
        // 语义伤害事件只走独立 TAG_CHANGE 到达的路径：定义块内的 DAMAGE 在上方
        // DEFERRED_COMBAT_TAGS 分支已提前返回，收尾重放（closePending→emitCombatTag）
        // 也不经过本 case，快照/重连差值不会伪造伤害
        this.maybeEmitDamageTaken(e, old, value);
        this.emitCombatTag(e, tag, value);
        break;
      }
      case 'EXHAUSTED': {
        // 战棋英雄技能「本回合已用」信号（D5）：仅 HERO_POWER 实体需要转发；
        // 游戏在回合开始自行把该 tag 复位为 0，下游镜像即自动复位。
        if ((e.tags.get('CARDTYPE') ?? '') === 'HERO_POWER') this.emitEntityTag(e, tag, value);
        break;
      }
      case 'HEALTH':
      case 'ARMOR':
      case 'ATK':
      case 'TAUNT':
      case 'DIVINE_SHIELD':
      case 'POISONOUS':
      case 'VENOMOUS':
      case 'WINDFURY':
      case 'MEGA_WINDFURY':
      case 'CLEAVE':
      case 'REBORN':
      case 'DEATHRATTLE':
      case 'STEALTH':
      case 'FROZEN':
      case 'DORMANT':
      case 'LIFESTEAL':
      case 'SILENCED':
      case 'IMMUNE':
      case 'CANT_ATTACK': {
        this.emitCombatTag(e, tag, value);
        break;
      }
    }
  }

  private emitEntityTag(e: HsEntity, tag: string, value: string): void {
    const zone = e.tags.get('ZONE');
    this.dispatch({
      type: 'entityTag',
      entityId: e.id,
      controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
      cardId: e.cardId,
      tag,
      value: parseInt(value, 10) || 0,
      cardType: e.tags.get('CARDTYPE') || undefined,
      ...(zone ? { zone } : {}),
    });
  }

  /**
   * 构筑当前英雄：有 HERO_ENTITY 时只认该实体；尚未绑定时只认 PLAY 区，
   * 避免手牌/牌库/SETASIDE 英雄牌的印刷 HEALTH/ARMOR 盖掉场上英雄。
   */
  private isConstructedCurrentHero(e: HsEntity): boolean {
    const pid = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
    const current = pid ? this.currentHeroByPid.get(pid) : undefined;
    if (current != null) return current === e.id;
    return (e.tags.get('ZONE') ?? '') === 'PLAY';
  }

  /** 按实体最终身份/区域过滤并发出战斗标签。 */
  private emitCombatTag(e: HsEntity, tag: string, value: string): void {
    const cardType = e.tags.get('CARDTYPE') ?? '';
    const isHero = cardType === 'HERO';
    const isMinion = cardType === 'MINION';
    const bg = isBattlegroundsType(this.meta.gameType);

    // HEALTH/ARMOR/DAMAGE：战棋英雄始终发出；构筑只发当前在场英雄（HERO_ENTITY / PLAY）。
    // 战棋随从也发出（战斗快照需要）；构筑武器 DAMAGE 用于耐久；构筑 PLAY 随从用于场面攻血。
    const zone = e.tags.get('ZONE') ?? '';
    const constructedPlayMinion = !bg && isMinion && zone === 'PLAY';
    if (tag === 'HEALTH' || tag === 'ARMOR' || tag === 'DAMAGE') {
      const isWeapon = cardType === 'WEAPON';
      if (isHero) {
        if (!bg && !this.isConstructedCurrentHero(e)) return;
      } else if (
        !(bg && isMinion && tag !== 'ARMOR') &&
        !(tag === 'DAMAGE' && isWeapon) &&
        !(constructedPlayMinion && tag !== 'ARMOR')
      ) {
        return;
      }
    } else if (tag === 'ATK') {
      if (bg) {
        if (!isMinion) return;
      } else {
        const isWeapon = cardType === 'WEAPON';
        if (!isMinion && !isHero && !isWeapon) return;
        if (zone !== 'PLAY') return;
      }
    } else {
      // 其余战斗关键字：战棋随从；构筑仅 PLAY 区（入场序展示嘲讽/圣盾）
      if (!isMinion) return;
      if (!bg && zone !== 'PLAY') return;
    }

    this.emitEntityTag(e, tag, value);
  }

  /**
   * 「实体受到 X 点伤害」语义事件（构筑奥秘助手的伤害维度）。
   * 口径：DAMAGE 累计标签的单次正增量（HDT TagChangeActions 同源：value-prevValue）；
   * 护甲吸收不产生增量、治疗为负增量，均不发事件——只低估、不高估。
   * 战棋不发（战斗伤害洪水且奥秘助手仅构筑）。归因三重防御：
   * 1) 栈顶必须是 ATTACK 块本身（嵌套 TRIGGER/POWER 子块的伤害不是本次挥击）；
   * 2) 受击者必须是该块当前目标（PROPOSED_DEFENDER 已跟随重定向）；
   * 3) 受击者的 LAST_AFFECTED_BY 已知且与攻击者矛盾时放弃归因。
   * 英雄恒发（含无归因形态）；随从仅在归因成立时发（不确定则不发，宁可漏排除）。
   */
  private maybeEmitDamageTaken(e: HsEntity, old: string | undefined, value: string): void {
    if (isBattlegroundsType(this.meta.gameType)) return;
    const amount = (parseInt(value, 10) || 0) - (old !== undefined ? parseInt(old, 10) || 0 : 0);
    if (amount <= 0) return;
    const cardType = e.tags.get('CARDTYPE');
    const isHero = cardType === 'HERO';
    const top = this.playStack[this.playStack.length - 1];
    let attacker: HsEntity | undefined;
    if (top && top.blockType === 'ATTACK' && top.targetEntityId === e.id && top.entityId > 0) {
      const a = this.entities.get(top.entityId);
      const lab = parseInt(e.tags.get('LAST_AFFECTED_BY') ?? '0', 10);
      if (a && (!lab || lab === a.id)) attacker = a;
    }
    if (!isHero && !(cardType === 'MINION' && attacker)) return;
    this.dispatch({
      type: 'damage',
      entityId: e.id,
      controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
      cardId: e.cardId,
      isHero,
      amount,
      ...(attacker
        ? {
            attackerEntityId: attacker.id,
            attackerController: parseInt(attacker.tags.get('CONTROLLER') ?? '0', 10),
            ...(attacker.tags.has('CARDTYPE')
              ? { attackerIsMinion: attacker.tags.get('CARDTYPE') === 'MINION' }
              : {}),
          }
        : {}),
    });
  }

  private static readonly CONSTRUCTED_PLAY_COMBAT_TAGS = [
    'ATK',
    'HEALTH',
    'DAMAGE',
    'TAUNT',
    'DIVINE_SHIELD',
    'POISONOUS',
    'VENOMOUS',
    'REBORN',
    'WINDFURY',
    'MEGA_WINDFURY',
    'STEALTH',
    'FROZEN',
    'DORMANT',
    'LIFESTEAL',
    'SILENCED',
    'IMMUNE',
    'CANT_ATTACK',
  ] as const;

  /**
   * 构筑手牌中的战斗标签会被有意过滤；实体之后只以 ZONE 变化入场时，
   * 需用缓存值初始化场攻/血/关键词。战棋战斗标签在任意区域都会发出，不在这里重复。
   * 块内路径（closePending）与块外路径（TAG_CHANGE ZONE→PLAY）共用本函数，BG 门禁只此一处；
   * skip 为本块已发出的标签。
   */
  private emitCachedConstructedPlayCombat(e: HsEntity, skip: readonly string[] = []): void {
    if (isBattlegroundsType(this.meta.gameType)) return;
    for (const tag of PowerLogParser.CONSTRUCTED_PLAY_COMBAT_TAGS) {
      if (skip.length && skip.includes(tag)) continue;
      const value = e.tags.get(tag);
      if (value !== undefined) this.emitCombatTag(e, tag, value);
    }
  }

  private emitCachedHandCost(e: HsEntity): void {
    if (e.tags.get('ZONE') !== 'HAND') return;
    const value = e.tags.get('COST');
    if (value !== undefined) this.emitEntityTag(e, 'COST', value);
  }

  private playerIdOfEntity(entityId: number): number {
    for (const p of this.players.values()) {
      if (p.entityId === entityId) return p.playerId;
    }
    return 0;
  }

  /** 是否 GameEntity / 玩家实体（其初始 ZONE 赋值不算区移动） */
  private isMetaEntity(e: HsEntity): boolean {
    if (e.id === this.gameEntityId) return true;
    const ct = e.tags.get('CARDTYPE');
    if (ct === 'GAME' || ct === 'PLAYER') return true;
    return this.playerIdOfEntity(e.id) > 0;
  }

  /** BLOCK_END：发出最近一条挂起的打出区移动（LIFO，与嵌套 PLAY 块的结束顺序一致） */
  private flushPendingPlayZone(): void {
    this.emitPendingPlayZone(this.pendingPlayZones.pop());
  }

  /** 同一实体再次移区前先把它自己的挂起发掉，不动栈里别人的（L10） */
  private flushPendingPlayZoneFor(entityId: number): void {
    const at = this.pendingPlayZones.findIndex((item) => item.entityId === entityId);
    if (at < 0) return;
    this.emitPendingPlayZone(this.pendingPlayZones.splice(at, 1)[0]);
  }

  private emitPendingPlayZone(
    pending: { entityId: number; from: string; to: string; fromController?: number } | undefined,
  ): void {
    if (!pending) return;
    const e = this.entities.get(pending.entityId);
    if (!e) return;
    this.emitZoneChange(e, pending.from, pending.to, pending.fromController);
    if (pending.to === 'PLAY') this.emitCachedConstructedPlayCombat(e);
    if (pending.to === 'HAND') this.emitCachedHandCost(e);
  }

  private closePending(): void {
    if (this.pendingDefId == null) return;
    const e = this.entities.get(this.pendingDefId);
    const combatTags = [...this.pendingCombatTags];
    const countDirty = this.pendingCountDirty;
    const synthesizedSnapshot = this.pendingSynthesizedSnapshot;
    const identityChanged = this.pendingIdentityChanged;
    this.pendingCombatTags.clear();
    this.pendingCountDirty = false;
    this.pendingSynthesizedSnapshot = false;
    this.pendingDefId = null;
    if (!e) {
      // 防御分支（定义块实体总经 ensureEntity 建立）：把块级状态全部清干净，不留到下一块
      this.pendingZone = null;
      this.pendingCtrl = null;
      this.pendingIsCreate = false;
      this.pendingRevealed = false;
      this.pendingIdentityChanged = false;
      return;
    }

    // CARDTYPE/ZONE/CONTROLLER 已齐。战斗 tag 必须在 zone 之前发出：
    // 战棋阵容快照在 CREATED→PLAY 时拷贝战斗缓存，后发会变成白板随从。
    for (const tag of combatTags) {
      const value = e.tags.get(tag);
      if (value !== undefined) this.emitCombatTag(e, tag, value);
    }
    const attached = e.tags.get('ATTACHED');
    if (attached && e.tags.get('CARDTYPE') === 'ENCHANTMENT') {
      this.dispatch({
        type: 'entityTag',
        entityId: e.id,
        controller: parseInt(e.tags.get('CONTROLLER') ?? '0', 10),
        cardId: e.cardId,
        tag: 'ATTACHED',
        value: parseInt(attached, 10) || 0,
        cardType: 'ENCHANTMENT',
      });
    }

    let enteredPlay = false;
    let countsPublished = false;
    if (this.pendingIsCreate) {
      this.pendingIsCreate = false;
      const zone = e.tags.get('ZONE') ?? '';
      this.emitZoneChange(e, 'CREATED', zone, undefined, { synthesizedSnapshot });
      countsPublished = true;
      enteredPlay = zone === 'PLAY';
    }
    if (this.pendingZone) {
      const z = this.pendingZone;
      this.pendingZone = null;
      this.pendingCtrl = null; // 换控信息并入 zone 事件的 fromController
      this.emitZoneChange(e, z.from, z.to, z.fromController || undefined, { identityChanged });
      countsPublished = true;
      enteredPlay = z.to === 'PLAY';
    } else if (this.pendingCtrl) {
      const c = this.pendingCtrl;
      this.pendingCtrl = null;
      this.dispatch({
        type: 'controlChange',
        entityId: e.id,
        cardId: e.cardId,
        fromController: c.from,
        toController: c.to,
        zone: e.tags.get('ZONE') ?? '',
      });
      this.emitCounts();
      countsPublished = true;
    }
    if (this.pendingRevealed) {
      this.pendingRevealed = false;
      this.pendingIdentityChanged = false;
      const controller = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
      const zone = e.tags.get('ZONE') ?? '';
      // 本地玩家判定兜底（弱启发）与双名局交叉校验：调度阶段只有"我"的手牌会被揭示。
      // 观战时被揭示的是"被观战者"，故弱启发解析的 local 不可用于战绩（localViaNames=false）
      this.noteSetupReveal(controller, zone);
      this.dispatch({
        type: 'reveal',
        entityId: e.id,
        cardId: e.cardId,
        controller,
        zone,
        premium: parseInt(e.tags.get('PREMIUM') ?? '0', 10) || 0,
        ...(identityChanged ? { identityChanged: true as const } : {}),
        creatorDbfId: parseInt(e.tags.get('CREATOR_DBID') ?? '0', 10) || undefined,
        creatorCardId: this.creatorCardIdOf(e),
      });
    }
    // 英雄实体揭示
    const heroPid = this.heroWanted.get(e.id);
    if (heroPid && e.cardId) this.emitHero(heroPid, e.cardId);
    // 块内已发过的战斗标签不重复；块外缓存的（手牌期被过滤的）按入场补发，BG 门禁同块外路径
    if (enteredPlay) this.emitCachedConstructedPlayCombat(e, combatTags);
    if ((e.tags.get('ZONE') ?? '') === 'HAND') this.emitCachedHandCost(e);
    if (countDirty && !countsPublished) this.emitCounts();
  }

  private emitHero(playerId: number, heroCardId: string): void {
    if (this.heroEmitted.has(playerId)) return;
    this.heroEmitted.add(playerId);
    this.dispatch({ type: 'hero', playerId, heroCardId });
  }

  private emitTurn(): void {
    this.dispatch({ type: 'turn', turn: this.lastTurn, currentPlayerId: this.currentPlayerId });
  }

  private emitZoneChange(
    e: HsEntity,
    from: string,
    to: string,
    fromController?: number,
    opts?: { identityChanged?: boolean; synthesizedSnapshot?: boolean },
  ): void {
    const controller = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
    const beingPlayed = this.playStack.some((b) => b.blockType === 'PLAY' && b.entityId === e.id);
    // CREATOR 标签值为创建者实体 id；解析其 cardId。CREATOR_DBID 直接透传 dbfId
    const creatorCardId = this.creatorCardIdOf(e);
    const creatorDbfId = parseInt(e.tags.get('CREATOR_DBID') ?? '0', 10) || undefined;
    // 触发揭示 vs 被摧毁：离开 SECRET 区且处于该奥秘自己的 TRIGGER 块内才算触发
    // （照明弹/秘法吞噬者的摧毁走 POWER 块，不应作废其他奥秘的排除）
    const secretTriggered =
      from === 'SECRET' &&
      to !== 'SECRET' &&
      this.playStack.some((b) => b.blockType === 'TRIGGER' && b.entityId === e.id);
    this.dispatch({
      type: 'zone',
      entityId: e.id,
      cardId: e.cardId,
      controller,
      from,
      to,
      duringMulligan: this.mulliganPhase,
      beingPlayed,
      setupPhase: this.setupPhase,
      premium: parseInt(e.tags.get('PREMIUM') ?? '0', 10) || 0,
      creatorCardId,
      creatorDbfId,
      fromController: fromController && fromController !== controller ? fromController : undefined,
      secretTriggered,
      dormant: e.tags.get('DORMANT') === '1',
      deathrattle: e.tags.get('DEATHRATTLE') === '1',
      reborn: e.tags.get('REBORN') === '1',
      cardType: e.tags.get('CARDTYPE') || undefined,
      ...(opts?.identityChanged ? { identityChanged: true as const } : {}),
      ...(opts?.synthesizedSnapshot ? { synthesizedSnapshot: true as const } : {}),
    });
    this.emitCounts();
  }

  private emitCounts(): void {
    // 直接从增量缓存组装：玩家键恒为 0 兜底，非玩家 controller 仅在有牌时出现，
    // 与旧版全表扫描的键集合/数值恒等（powerLog.test 有对照断言）
    const hand: Record<number, number> = {};
    const deck: Record<number, number> = {};
    for (const p of this.players.values()) {
      hand[p.playerId] = 0;
      deck[p.playerId] = 0;
    }
    for (const [c, n] of this.handCount) hand[c] = n;
    for (const [c, n] of this.deckCount) deck[c] = n;
    // 值未变不发：每次区变都会走到这里，绝大多数只动一侧计数
    const last = this.lastCounts;
    if (last && sameCounts(last.hand, hand) && sameCounts(last.deck, deck)) return;
    this.lastCounts = { hand, deck };
    this.dispatch({ type: 'counts', hand, deck });
  }

  /** PLAYSTATE 的实体引用可能是玩家名、数字实体 id 或 [] 引用，统一解析到 playerId */
  private handlePlayState(ref: string, value: string): void {
    const r = ref.trim();
    let pid = 0;
    if (/^\d+$/.test(r)) {
      pid = this.playerIdOfEntity(parseInt(r, 10));
    } else if (r.startsWith('[')) {
      const e = this.resolveRef(r);
      pid = e ? this.playerIdOfEntity(e.id) : 0;
    } else {
      for (const p of this.players.values()) {
        if (p.name === r) pid = p.playerId;
      }
      if (!pid) {
        const claimed = this.claimUnnamedOpponent(r);
        if (claimed) pid = claimed.playerId;
      }
    }
    if (!pid) return;
    if (value === 'CONCEDED') {
      // 开局已写 PLAYING，投降只能覆盖非终局态；日志止于 CONCEDED（无后续 LOST）时结果仍可判
      const prev = this.resultsByPid.get(pid);
      if (prev === undefined || prev === 'PLAYING' || prev === 'INVALID') {
        this.resultsByPid.set(pid, 'CONCEDED');
      }
      return;
    }
    this.resultsByPid.set(pid, value);
  }

  private emitGameOver(logTime?: string): void {
    if (this.gameOverEmitted) return;
    this.gameOverEmitted = true;
    this.running = false;

    // 双名局交叉校验冲突：调度期揭示证明本地是另一方，结果/姓名按证据方给（胜负不反转），
    // 但下游按 localPlayerId 记的牌不可信 → localResolved=false 不记战绩
    const localPid = this.localConflictPid || this.localPlayerId;
    const myName = localPid ? this.players.get(localPid)?.name : undefined;
    let result = 'UNKNOWN';
    const mine = localPid ? this.resultsByPid.get(localPid) : undefined;
    if (mine && mine !== 'PLAYING' && mine !== 'INVALID') {
      result = mine === 'CONCEDED' ? 'LOST' : mine;
    } else {
      // 反推：用对手的结果取反（对手投降/离开 = 我方胜）
      for (const [pid, v] of this.resultsByPid) {
        if (pid === localPid) continue;
        if (v === 'WON') result = 'LOST';
        else if (v === 'LOST' || v === 'CONCEDED') result = 'WON';
        else if (v === 'TIED') result = 'TIED';
        if (result !== 'UNKNOWN') break;
      }
    }
    let oppName: string | undefined;
    if (isBattlegroundsType(this.meta.gameType)) {
      // 战棋大厅 8 人都有名，"最后一个有名者"是无关玩家；只认当前交手对手，没有就不写
      const opp = this.bgNextOppPid ? this.players.get(this.bgNextOppPid) : undefined;
      if (opp && opp.playerId !== localPid) oppName = opp.name;
    } else {
      const myTeam = this.teamIdOf(localPid);
      for (const p of this.players.values()) {
        if (p.playerId === localPid || !p.name) continue;
        // 同队（TEAM_ID 相同）的是队友，不是对手
        if (myTeam != null && this.teamIdOf(p.playerId) === myTeam) continue;
        oppName = p.name;
      }
    }
    // 战绩可信门槛：local 已解析且由玩家名解析（弱启发不算）、双名局校验无冲突、非观战、非重连合成局
    const localResolved =
      this.localPlayerId > 0 &&
      this.localViaNames &&
      !this.localConflictPid &&
      !this.spectating &&
      !this.synthesizedStart;
    this.dispatch({
      type: 'gameOver',
      result,
      turns: this.lastTurn,
      myName,
      oppName,
      localResolved,
      ...(logTime ? { logTime } : {}),
      ...(this.spectating ? { spectated: true } : {}),
    });
  }

  /** 玩家实体的 TEAM_ID（战棋 Duo；无该 tag 返回 null） */
  private teamIdOf(playerId: number): number | null {
    const slot = this.players.get(playerId);
    const raw = slot ? this.entities.get(slot.entityId)?.tags.get('TEAM_ID') : undefined;
    if (raw === undefined) return null;
    const n = parseInt(raw, 10);
    return Number.isFinite(n) ? n : null;
  }

  /**
   * 释放本局实体表并停止解析。CREATE_GAME 走 resetGame（保持 running=true）；
   * Tracker 在对局结束 / 会话重置时调用本方法回收内存。
   * 不可从 gameStart 回调里调用（会把刚置 true 的 running 打回 false）。
   */
  reset(): void {
    this.resetGame();
    this.running = false;
  }

  /**
   * 观战状态的显式写入口（L-16）。除日志里的 "==== Begin/End Spectat…" 真行外，
   * LogWatcher 追赶期的守卫经 spectate-guard 事件 → Tracker.setSpectateGuard 直达这里，
   * 不再合成伪日志行塞进 power-lines 通道。
   */
  setSpectating(on: boolean): void {
    this.spectating = on;
  }

  /**
   * 清除观战标记。观战是客户端会话级状态（一次观战跨多局），对局级 reset 不清；
   * 仅在日志会话重建（炉石重启/换目录）时由 Tracker.resetSession 调用。
   */
  resetSpectating(): void {
    this.setSpectating(false);
  }

  /** 测试用：跨局内存回归，暴露内部集合尺寸 */
  debugStats(): { entities: number; playStack: number; players: number } {
    return {
      entities: this.entities.size,
      playStack: this.playStack.length,
      players: this.players.size,
    };
  }

  /**
   * 测试用：counts 对照快照（玩家 id 列表 + 全实体标签副本）。
   * 供测试侧用独立的"全表重算"参考实现校验增量缓存恒等，不进任何运行时路径。
   */
  debugCountsSnapshot(): { playerIds: number[]; entities: { tags: Record<string, string> }[] } {
    return {
      playerIds: [...this.players.keys()],
      entities: [...this.entities.values()].map((e) => ({ tags: Object.fromEntries(e.tags) })),
    };
  }

  private resetGame(): void {
    this.entities.clear();
    this.players.clear();
    this.handCount.clear();
    this.deckCount.clear();
    this.gameEntityId = 0;
    this.pendingDefId = null;
    this.pendingIsCreate = false;
    this.pendingSynthesizedSnapshot = false;
    this.pendingRevealed = false;
    this.pendingIdentityChanged = false;
    this.pendingZone = null;
    this.pendingPlayZones = [];
    this.pendingCtrl = null;
    this.pendingCombatTags.clear();
    this.pendingCountDirty = false;
    this.heroWanted.clear();
    this.currentHeroByPid.clear();
    this.heroEmitted.clear();
    this.localPlayerId = 0;
    this.mulliganPhase = false;
    this.setupPhase = true;
    this.lastTurn = 0;
    this.currentPlayerId = 0;
    this.playStack = [];
    this.resultsByPid.clear();
    this.meta = {};
    this.gameOverEmitted = false;
    this.localViaNames = false;
    this.localConflictPid = 0;
    this.synthesizedStart = false;
    this.synthesizedSnapshotActive = false;
    this.pendingCreateGame = null;
    this.pendingJoustInfos = 0;
    this.pendingDiscover = null;
    this.bgNextOppPid = 0;
    this.terminalSince.clear();
    this.lastCounts = null;
    this.lastMetaKey = '';
    this.parseErrorCount = 0;
    this.lastParseError = '';
    this.dispatchErrorCount = 0;
    this.lastDispatchError = '';
    // spectating 有意保留：观战会话跨多局，由 ==== 标记行 / resetSpectating() 控制
  }
}

function sameCounts(a: Record<number, number>, b: Record<number, number>): boolean {
  const ea = Object.entries(a);
  if (ea.length !== Object.keys(b).length) return false;
  const bs: Record<string, number> = b;
  for (const [k, v] of ea) if (bs[k] !== v) return false;
  return true;
}
