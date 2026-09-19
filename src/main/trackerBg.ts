/**
 * 战棋会话操作：读写 Tracker 的 bg/cs 会话块，不持有自己的对局状态。
 */
import {
  FULL_BASIC_ITERS,
  getBgDamageCap,
  simResultHasSamples,
  simulateBattle,
  summarizeSimResult,
  type SimMinion,
} from './bgSim';
import {
  isBgSimProSupportedAnomaly,
  prewarmBgSimPro,
  simulateBattlePro,
  type BgsPlayerGlobalInfoPatch,
  type SimSideExtras,
} from './bgSimPro';
import { bgEngineKnowsCard, classifyBgTrinkets } from './bgEngineCards';
import {
  boardCardToSimMinion,
  simBoardHasMegaWindfury,
  simDamageCapKnown,
  simKnownHealth,
  type SimBlockReason,
} from './bgSimSanitize';
import { compareCardName, compareKey } from './collate';
import type { CardsDb } from './cards';
import { bgPoolBaseId, bgPoolRemaining, bgPoolCopiesForTier } from './hs/specialCounters';
import type { PowerEvent } from './hs/powerLog';
import { racesToValidTribes } from '../shared/bgTribes.js';
import { bgMinionInAvailableRaces, bgPoolRemainingDoubt } from '../shared/bgView.js';
import { snapshotBgHp } from './bgHpCurve';
import type { BgSession, ConstructedSession } from './gameSession';
import type {
  AppSettings,
  BgBoardCardVM,
  BgHeroPickVM,
  BgHeroVM,
  BgPoolVM,
  BgSimUnknownInput,
  BgVM,
} from './types';
import {
  BG_BOARDS_MAX,
  bgTagEffectiveHealth,
  type BgBoardSnap,
  type BgHeroEntry,
} from './trackerModel';
import { isBgAnomalyCard, isBgTrinketCard } from './trackerModel';

/** 随从附魔 cardId 上限：防快照膨胀；与 sanitize / 引擎侧 8 条对齐 */
export const MAX_BG_ENCHANT_IDS = 8;

/** 一张金卡 / 三连体在共享池里占的份数（与 bgPoolBaseId 的注释同一口径） */
export const BG_GOLDEN_POOL_COPIES = 3;

/**
 * 从通用 ATTACHED 表收集挂在某随从上的附魔 cardId（全表线性扫描版，供单测与索引缺失时兜底）。
 * enchParent/enchCards 由 trackerCs 的 zone/ATTACHED 路径维护（战棋不提前 return），
 * 磁力/临时亡语等靠这些 cardId 进 pro 引擎 enchantments。
 * 生产路径走 BgOps.enchantIdsFor（反向索引，B-14）：enchParent 只在 ENCHANTMENT→GRAVEYARD
 * 时删除、单局单调膨胀，每张快照卡都全表扫一遍是 O(n·m)。
 */
export function collectEnchantCardIds(
  enchParent: ReadonlyMap<number, number>,
  enchCards: ReadonlyMap<number, string>,
  entityId: number,
): string[] | undefined {
  const ids: string[] = [];
  for (const [enchId, parent] of enchParent) {
    if (parent !== entityId) continue;
    const cardId = enchCards.get(enchId);
    if (!cardId) continue;
    ids.push(cardId);
    if (ids.length >= MAX_BG_ENCHANT_IDS) break;
  }
  return ids.length ? ids : undefined;
}

/** 反向索引：宿主 entityId → 附魔 entityId 列表（插入序 = 附着序） */
export function buildEnchantChildren(
  enchParent: ReadonlyMap<number, number>,
): Map<number, number[]> {
  const out = new Map<number, number[]>();
  for (const [enchId, parent] of enchParent) {
    const list = out.get(parent);
    if (list) list.push(enchId);
    else out.set(parent, [enchId]);
  }
  return out;
}

/** bgMinionCombat 软上限（B-15）：超过即清理不在任何活动集合里的条目 */
export const BG_MINION_COMBAT_SOFT_CAP = 1500;

export interface BgHost {
  bg: BgSession;
  cs: ConstructedSession;
  cardsDb: CardsDb;
  getSettings(): AppSettings;
  catchup: boolean;
  bgSimProSeq: number;
  bgSimDebounce: ReturnType<typeof setTimeout> | null;
  bgSimDebounceMs: number;
  onChange(): void;
}

export class BgOps {
  constructor(private readonly host: BgHost) {}

  private get bg() {
    return this.host.bg;
  }
  private get cs() {
    return this.host.cs;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private getSettings() {
    return this.host.getSettings();
  }
  private get bgSimProSeq() {
    return this.host.bgSimProSeq;
  }
  private set bgSimProSeq(v: number) {
    this.host.bgSimProSeq = v;
  }
  private get bgSimDebounce() {
    return this.host.bgSimDebounce;
  }
  private set bgSimDebounce(v: ReturnType<typeof setTimeout> | null) {
    this.host.bgSimDebounce = v;
  }
  private get bgSimDebounceMs() {
    return this.host.bgSimDebounceMs;
  }
  private get onChange() {
    return this.host.onChange;
  }

  private bgPoolCache: {
    byTier: ReturnType<CardsDb['bgMinionsByTier']>;
    seenRev: number;
    /** B1：部落过滤与 Duo 口径都会改变整份 VM，命中缓存前必须一起比对 */
    racesKey: string;
    duo: boolean;
    /** T-23：随从池计数已迁到 BgSession，缓存的会话身份跟着换成 bg 而非 cs */
    session: BgSession;
    vm: BgPoolVM;
  } | null = null;
  /** bgPoolSeen 修订号（B-12）：只在占用变化时递增，替代每次广播排序拼签名 */
  private bgPoolSeenRev = 0;

  /**
   * 附魔反向索引（B-14）：宿主 entityId → 附魔 entityId。
   * 增量维护：ATTACHED tag（applyBgTag）与附魔离场（trackBgZone）各改一条；
   * 会话对象更换或与 enchParent 条目数不一致时整体重建（兜底任何漏掉的路径）。
   * 读取时逐条按 enchParent 复核，索引陈旧只会漏、不会错。
   */
  private enchIdx: {
    session: ConstructedSession;
    size: number;
    byParent: Map<number, number[]>;
    parentOf: Map<number, number>;
  } | null = null;

  /** bgVM 记忆化（B-12）：按各深拷贝源对象身份缓存，源未换即复用 */
  private readonly boardsVmMemo = new WeakMap<
    BgBoardSnap[],
    { len: number; last: BgBoardSnap | undefined; vm: BgVM['heroes'][number]['boards'] }
  >();
  private readonly snapVmMemo = new WeakMap<
    BgBoardSnap,
    { turn: number; cards: BgBoardCardVM[] }
  >();

  /**
   * 场+手「差一张三连」：非金色 MINION、同 cardId 恰好 2 只。
   * 不含商店（SETASIDE 混杂）；整场战斗冻结，避免 PLAY 克隆/阵亡搅乱。
   */
  refreshBgTriplesNear(): void {
    if (this.bg.bgBoardCollecting || this.bg.bgTriplesFrozen) return;
    this.bg.bgTriplesNear = this.computeBgTriplesNear();
  }

  /** 纯计算版（B-12）：bgVM 用它读当前值而不改写会话状态 */
  computeBgTriplesNear(): { cardId: string; name: string }[] {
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
    return [...counts.entries()]
      .filter(([, v]) => v.n === 2)
      .map(([cardId, v]) => ({ cardId, name: v.name }))
      .sort((a, b) => compareCardName(a.name, b.name));
  }

  looksLikeBgHero(cardId: string): boolean {
    if (!cardId) return false;
    // 英雄伙伴（Buddy）id 形如 TB_BaconShop_HERO_<n>_Buddy(_G)，是随从不是英雄
    if (/_Buddy(?:_G)?$/i.test(cardId)) return false;
    // 明确英雄：BaconShop 英雄 / 含 _HERO_ 段 / BGDUO 英雄
    if (cardId.startsWith('TB_BaconShop_HERO') || cardId.startsWith('TB_BaconShopBob')) return true;
    if (cardId.includes('_HERO_') || /_HERO\d*$/.test(cardId)) return true;
    if (cardId.startsWith('BGDUO_HERO') || cardId.startsWith('BG_Hero')) return true;
    return false;
  }

  ensureBgHero(entityId: number, cardId: string, playerId: number): BgHeroEntry | null {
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
    const currentMyHero = this.bg.bgMyHeroEid
      ? this.bg.heroesBg.get(this.bg.bgMyHeroEid)
      : undefined;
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

  beginBgBoardSnap(): void {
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
    this.pruneBgMinionCombat();
  }

  /**
   * B-15：bgMinionCombat 对任何收到战斗 tag 的实体都会建条目（含从未进 PLAY 的商店 /
   * SETASIDE 随从），而删除只发生在离开 PLAY 时，单局单调膨胀到百 KB 量级。
   * 超过软上限时，清掉不在任何活动集合（我方场上 / 我方手牌 / 商店 / 收集缓冲）里的条目；
   * 手牌与商店随从的属性来自早先的 FULL_ENTITY，进场时不会重发，因此必须保留。
   */
  pruneBgMinionCombat(): void {
    if (this.bg.bgMinionCombat.size <= BG_MINION_COMBAT_SOFT_CAP) return;
    const keep = new Set<number>();
    for (const eid of this.bg.bgMyPlayMinions.keys()) keep.add(eid);
    for (const eid of this.cs.myHand.keys()) keep.add(eid);
    for (const eid of this.bg.bgShop.keys()) keep.add(eid);
    for (const eid of this.bg.bgBoardBuf.keys()) keep.add(eid);
    for (const board of this.bg.bgDuoBoardBuf.values())
      for (const eid of board.keys()) keep.add(eid);
    for (const eid of [...this.bg.bgMinionCombat.keys()]) {
      if (!keep.has(eid)) this.bg.bgMinionCombat.delete(eid);
    }
  }

  makeBgBoardCard(entityId: number, cardId: string, name: string, cost: number): BgBoardCardVM {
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
    // ATTACHED 表在战棋路径同样填充（trackerCs 不因 bgMode 跳过）
    const enchants = this.enchantsFor(entityId);
    if (enchants) {
      card.enchantCardIds = enchants.cardIds;
      // 全 0 时不传：让引擎走自己的默认，而不是被一串显式 0 顶掉
      if (enchants.scriptNums.some((n) => n > 0)) card.enchantScriptNums = enchants.scriptNums;
      if (enchants.scriptNums2.some((n) => n > 0)) card.enchantScriptNums2 = enchants.scriptNums2;
    }
    return card;
  }

  /** 附魔反向索引读取（B-14）；见 enchIdx 注释 */
  enchantIdsFor(entityId: number): string[] | undefined {
    return this.enchantsFor(entityId)?.cardIds;
  }

  /**
   * 附魔 cardId 与其两个 TAG_SCRIPT_DATA_NUM（B5）。
   * 对应引擎 BoardEnchantment.tagScriptDataNum1 / tagScriptDataNum2：前者是「+N/+N」类
   * 附魔的攻击加成，后者是生命加成——血宝石附魔就把攻与血分记在这两个 tag 上，只喂 num1
   * 会让引擎按 +N/+0 结算。powerLog 已把两个 tag 落进 cs.scriptDataNum1 / 2，读不到记 0。
   */
  enchantsFor(
    entityId: number,
  ): { cardIds: string[]; scriptNums: number[]; scriptNums2: number[] } | undefined {
    const idx = this.ensureEnchIdx();
    const children = idx.byParent.get(entityId);
    if (!children?.length) return undefined;
    const cardIds: string[] = [];
    const scriptNums: number[] = [];
    const scriptNums2: number[] = [];
    for (const enchId of children) {
      // 逐条复核：索引陈旧时只漏不错
      if (this.cs.enchParent.get(enchId) !== entityId) continue;
      const cardId = this.cs.enchCards.get(enchId);
      if (!cardId) continue;
      cardIds.push(cardId);
      scriptNums.push(this.cs.scriptDataNum1.get(enchId) ?? 0);
      scriptNums2.push(this.cs.scriptDataNum2.get(enchId) ?? 0);
      if (cardIds.length >= MAX_BG_ENCHANT_IDS) break;
    }
    return cardIds.length ? { cardIds, scriptNums, scriptNums2 } : undefined;
  }

  private ensureEnchIdx(): NonNullable<BgOps['enchIdx']> {
    const idx = this.enchIdx;
    if (idx && idx.session === this.cs && idx.size === this.cs.enchParent.size) return idx;
    const byParent = buildEnchantChildren(this.cs.enchParent);
    const rebuilt = {
      session: this.cs,
      size: this.cs.enchParent.size,
      byParent,
      parentOf: new Map(this.cs.enchParent),
    };
    this.enchIdx = rebuilt;
    return rebuilt;
  }

  /** ATTACHED tag 到达（trackerCs.applyHandAttach 已更新 enchParent 之后）：增量维护索引 */
  noteEnchantAttached(enchId: number, parentId: number): void {
    const idx = this.ensureEnchIdx();
    const prev = idx.parentOf.get(enchId);
    if (prev != null && prev !== parentId) {
      const list = idx.byParent.get(prev);
      if (list) {
        const at = list.indexOf(enchId);
        if (at >= 0) list.splice(at, 1);
        if (!list.length) idx.byParent.delete(prev);
      }
      idx.parentOf.delete(enchId);
    }
    if (parentId > 0 && prev !== parentId) {
      idx.parentOf.set(enchId, parentId);
      const list = idx.byParent.get(parentId);
      if (list) list.push(enchId);
      else idx.byParent.set(parentId, [enchId]);
    }
    idx.size = this.cs.enchParent.size;
  }

  /** 附魔离场（trackerCs.detachEnchant 之后）：从索引摘除 */
  noteEnchantGone(enchId: number): void {
    const idx = this.ensureEnchIdx();
    const prev = idx.parentOf.get(enchId);
    if (prev != null) {
      const list = idx.byParent.get(prev);
      if (list) {
        const at = list.indexOf(enchId);
        if (at >= 0) list.splice(at, 1);
        if (!list.length) idx.byParent.delete(prev);
      }
      idx.parentOf.delete(enchId);
    }
    idx.size = this.cs.enchParent.size;
  }

  snapshotMyCombatBoard(): void {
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

  appendBoardsHistory(list: BgBoardSnap[], cards: BgBoardCardVM[]): void {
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
  applyBgBoardSnap(snap: BgBoardCardVM[], simNow = true): void {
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

  scheduleBgSimRefresh(): void {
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

  commitBgBoardSnap(): void {
    if (!this.bg.bgBoardCollecting && this.bg.bgBoardBuf.size === 0) return;
    this.bg.bgBoardCollecting = false;
    this.commitBgDuoBoards();
    const snap = this.bgBoardBufCards();
    this.bg.bgBoardBuf.clear();
    this.bg.bgDuoBoardBuf.clear();
    // 战斗收束：立即结算一次（并取消排队中的防抖模拟）
    this.applyBgBoardSnap(snap, true);
  }

  attachBgBoardLive(): void {
    const snap = this.bgBoardBufCards();
    // 战斗中逐随从入场：只同步 UI 阵容，模拟防抖
    this.applyBgBoardSnap(snap, false);
  }

  bgBoardBufCards(): BgBoardCardVM[] {
    return [...this.bg.bgBoardBuf.entries()]
      .sort(
        ([a], [b]) => (this.bg.bgPlayPos.get(a) ?? 99) - (this.bg.bgPlayPos.get(b) ?? 99) || a - b,
      )
      .map(([, card]) => ({ ...card }));
  }

  bgDuoBoardCards(playerId: number): BgBoardCardVM[] {
    const board = this.bg.bgDuoBoardBuf.get(playerId);
    if (!board) return [];
    return [...board.entries()]
      .sort(
        ([a], [b]) => (this.bg.bgPlayPos.get(a) ?? 99) - (this.bg.bgPlayPos.get(b) ?? 99) || a - b,
      )
      .map(([, card]) => ({ ...card }));
  }

  commitBgDuoBoards(): void {
    if (!this.bgIsDuo()) return;
    this.bg.bgDuoCombatBoards.clear();
    if (this.bg.myCombatBoard) {
      this.bg.bgDuoCombatBoards.set(this.cs.myPlayerId, {
        turn: this.bg.myCombatBoard.turn,
        cards: this.bg.myCombatBoard.cards.map((card) => ({ ...card })),
      });
    }
    const oppPid = this.bgSimOppPid();
    // 设计取舍（有测试锁定）：已知四人组中存活但未观测到随从的玩家按「真空盘」
    // 落盘，保证队伍关系齐全时双打模拟总能运行；代价是日志漏盘（如中途启动）
    // 会把缺数据当空场。若改为 fail-close 需同步改两条 Duo 用例，属产品裁定。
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

  bgTechLevelForPlayer(playerId: number): number {
    const eid = this.bg.bgPlayerHero.get(playerId);
    const h = eid ? this.bg.heroesBg.get(eid) : undefined;
    return h?.techLevel && h.techLevel > 0 ? h.techLevel : 1;
  }

  /**
   * 英雄有效生命的**唯一**算法（生命 − 伤害 + 护甲；生命未知或已出局 → undefined）。
   * 原先有三套写法并存：bgTagEffectiveHealth（模拟输入）、`health - damage + armor`
   * （存活判定）、`Math.max(0, health - damage) + armor`（血线曲线）。第三套在
   * 伤害超过生命时会把护甲当成「还剩这么多血」，与前两套对不上。
   */
  bgHeroHp(hero: BgHeroEntry | undefined): number | undefined {
    if (!hero) return undefined;
    return bgTagEffectiveHealth(hero.health, hero.damage, hero.armor, hero.healthKnown);
  }

  /** 英雄是否已出局；生命未知时返回 undefined（不猜「还活着」也不猜「死了」） */
  bgHeroEliminated(hero: BgHeroEntry | undefined): boolean | undefined {
    if (!hero?.healthKnown) return undefined;
    return (this.bgHeroHp(hero) ?? 0) <= 0;
  }

  bgEffectiveHealthForPlayer(playerId: number): number | undefined {
    const eid = this.bg.bgPlayerHero.get(playerId);
    return this.bgHeroHp(eid ? this.bg.heroesBg.get(eid) : undefined);
  }

  /**
   * 伤害上限上下文（B-08）。上限规则（getBgDamageCap / 引擎 damage-cap.js）只在
   * 存活数 ≤ 4 时取消封顶，≥ 5 时仅由回合数决定。已知生命的英雄里的存活数是真实
   * 存活数的下界，因此：
   * - 已知存活 ≥ 5：上限已可确定，不再要求「恰好 8 个 healthKnown 英雄」（放宽 <8），
   *   partial 标记告诉 UI 存活数只是下界；
   * - 8 人全部已知：精确；
   * - 否则（已知存活 ≤ 4 且有人未知）：无法区分「封顶 / 不封顶」→ undefined，
   *   pro 不封顶、basic 隐藏致死率，结果由 SimSummary.damageCapUnknown 标注。
   */
  bgDamageCapContext():
    { currentTurn: number; numberOfPlayersAlive: number; partial?: boolean } | undefined {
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
    const known = heroes.filter((hero) => hero.healthKnown);
    const numberOfPlayersAlive = known.filter((h) => this.bgHeroEliminated(h) === false).length;
    if (numberOfPlayersAlive <= 0) return undefined;
    const complete = heroes.length === 8 && known.length === 8;
    if (!complete && numberOfPlayersAlive < 5) return undefined;
    return {
      currentTurn: Math.max(1, Math.ceil((this.bg.bgBoardSnapTurn || this.cs.game.turn || 1) / 2)),
      numberOfPlayersAlive,
      ...(complete ? {} : { partial: true }),
    };
  }

  latestOppBoardCards(): BgBoardCardVM[] | null {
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

  /** 盘面卡 → 引擎随从：单源映射在 bgSimSanitize.boardCardToSimMinion（B-20），这里只裁附魔上限 */
  cardToSim(c: BgBoardCardVM): SimMinion {
    const s = boardCardToSimMinion(c);
    s.enchantCardIds = c.enchantCardIds?.length
      ? c.enchantCardIds.slice(0, MAX_BG_ENCHANT_IDS)
      : undefined;
    // 与 cardId 同步裁剪，保持逐下标对齐（B5）
    const clampNums = (nums: number[] | undefined): number[] | undefined =>
      s.enchantCardIds && nums && nums.length === c.enchantCardIds?.length
        ? nums.slice(0, MAX_BG_ENCHANT_IDS)
        : undefined;
    s.enchantScriptNums = clampNums(c.enchantScriptNums);
    s.enchantScriptNums2 = clampNums(c.enchantScriptNums2);
    return s;
  }

  /**
   * 本局是否双人战棋（Duo）。原先 8 处各写一遍 `meta.gameType?.includes(...)`，
   * 口径收敛到这里，日后模式标识变化只改一处。
   */
  bgIsDuo(): boolean {
    const gameType = this.cs.meta.gameType;
    return !!gameType && gameType.includes('BATTLEGROUNDS_DUO');
  }

  /** 当前交手对手 pid：盘面归属 > 下一对手 > 上次交手（四处表达式合一，B-20） */
  bgSimOppPid(): number {
    return this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
  }

  bgHeroForPlayer(playerId: number): string | undefined {
    const entityId = this.bg.bgPlayerHero.get(playerId);
    return entityId ? this.bg.heroesBg.get(entityId)?.heroCardId : undefined;
  }

  bgDuoBoardForPlayer(playerId: number): BgBoardCardVM[] | null {
    const snap = this.bg.bgDuoCombatBoards.get(playerId);
    if (snap) return snap.cards;
    const entityId = this.bg.bgPlayerHero.get(playerId);
    const hero = entityId ? this.bg.heroesBg.get(entityId) : undefined;
    // 已出局的玩家按真空盘参战（没有随从），而不是「盘面未知」
    if (this.bgHeroEliminated(hero) === true) return [];
    return null;
  }

  bgDuoTeams(oppPid: number): {
    myMatePid: number;
    oppMatePid: number;
    myMate: BgBoardCardVM[];
    oppMate: BgBoardCardVM[];
  } | null {
    if (!this.bgIsDuo()) return null;
    const myMatePid = this.bgTeammateOf(this.cs.myPlayerId);
    const oppMatePid = this.bgTeammateOf(oppPid);
    if (!myMatePid || !oppMatePid) return null;
    const myMate = this.bgDuoBoardForPlayer(myMatePid);
    const oppMate = this.bgDuoBoardForPlayer(oppMatePid);
    if (!myMate || !oppMate) return null;
    return { myMatePid, oppMatePid, myMate, oppMate };
  }

  completeFrozenDuoTeamBoards(): void {
    if (!this.bg.bgBoardFrozen) return;
    const oppPid = this.bgSimOppPid();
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
      if (this.bgHeroEliminated(hero) === true) continue;
      this.bg.bgDuoCombatBoards.set(playerId, {
        turn: this.bg.bgBoardSnapTurn || this.cs.game.turn,
        cards: this.bgDuoBoardCards(playerId),
      });
    }
  }

  /** 本场战斗涉及的玩家（Duo 含双方队友）；0 与重复项已去除 */
  bgCombatPids(oppPid: number, isDuo: boolean): number[] {
    const raw = [
      this.cs.myPlayerId,
      oppPid,
      ...(isDuo ? [this.bgTeammateOf(this.cs.myPlayerId), this.bgTeammateOf(oppPid)] : []),
    ];
    return [...new Set(raw.filter((pid) => pid > 0))];
  }

  /**
   * 某玩家已知的饰品（英雄条目 + 尚未挂上英雄的 pending + 我方 bgMyTrinkets），按 entityId 去重。
   * 三处来源合一：以前 fail-close 判定与 VM 展示各自只看其中一两处，口径会分叉。
   */
  bgTrinketsForPid(pid: number): { entityId: number; cardId: string }[] {
    if (pid <= 0) return [];
    const byEid = new Map<number, string>();
    const heroEid = this.bg.bgPlayerHero.get(pid);
    const hero = heroEid ? this.bg.heroesBg.get(heroEid) : undefined;
    for (const t of hero?.trinkets ?? []) byEid.set(t.entityId, t.cardId);
    for (const [entityId, cardId] of this.bg.bgPendingTrinkets.get(pid) ?? []) {
      byEid.set(entityId, cardId);
    }
    if (pid === this.cs.myPlayerId) {
      for (const [entityId, cardId] of this.bg.bgMyTrinkets) byEid.set(entityId, cardId);
    }
    return [...byEid.entries()].map(([entityId, cardId]) => ({ entityId, cardId }));
  }

  /** 本局是否出现过任何饰品（任一玩家）：用于判断当前是否饰品赛季（B10） */
  bgTrinketSeasonActive(): boolean {
    if (this.bg.bgMyTrinkets.size > 0) return true;
    for (const pending of this.bg.bgPendingTrinkets.values()) {
      if (pending.size > 0) return true;
    }
    for (const hero of this.bg.heroesBg.values()) {
      if (hero.trinkets?.length) return true;
    }
    return false;
  }

  /**
   * B2：本场战斗的饰品是否全部能进引擎。
   * 引擎实现了的饰品照常模拟（`SimSideExtras.trinkets`）；只有 cardMappings 里查不到的
   * 才整局 fail-close，并把是哪张报给 UI。引擎卡表尚未从 worker 回传时按未知 fail-close。
   */
  bgTrinketSupport(
    oppPid: number,
    isDuo: boolean,
  ): { block: boolean; unsupported: { cardId: string; name: string }[] } {
    const refs = this.bgCombatPids(oppPid, isDuo).flatMap((pid) =>
      this.bgTrinketsForPid(pid).map((t) => ({ ...t, playerId: pid })),
    );
    const support = classifyBgTrinkets(refs);
    if (!support.known) return { block: refs.length > 0, unsupported: [] };
    const seen = new Set<string>();
    const unsupported: { cardId: string; name: string }[] = [];
    for (const t of support.unsupported) {
      if (seen.has(t.cardId)) continue;
      seen.add(t.cardId);
      unsupported.push({ cardId: t.cardId, name: this.cardsDb.get(t.cardId)?.name ?? t.cardId });
    }
    return { block: unsupported.length > 0, unsupported };
  }

  /**
   * B10：结果是否要标「对手饰品未知」。
   * 日志能看到对手饰品时已经进了引擎输入，不必再标；本局根本没有饰品时更不该标。
   * 只有「本局确实是饰品赛季、而对手侧一张都没看见」才是真实的乐观偏差来源。
   * 局限：对手已亮出 1 张时无法证明没有第 2 张，此时不标（宁可少标，不做恒真警告）。
   */
  bgTrinketsUnknown(oppPid: number, isDuo: boolean): boolean {
    if (!this.bgTrinketSeasonActive()) return false;
    const theirPids = isDuo
      ? [oppPid, this.bgTeammateOf(oppPid)].filter((pid) => pid > 0)
      : oppPid > 0
        ? [oppPid]
        : [];
    if (!theirPids.length) return true;
    return theirPids.some((pid) => this.bgTrinketsForPid(pid).length === 0);
  }

  /**
   * B-13 / B-22 / B2：本局让模拟 fail-close 的原因与证据，**唯一**计算入口。
   * refreshBgSim（写会话）、bgLiveSimBlockReason（IPC 守卫）、bgVM（上屏）三处共用，
   * 以前各抄一遍判定链，任何一处漏改就会出现「概率消失但没有原因」或反之。
   * Duo 与 mega-windfury 不在这里：前者不是「不能算」而是「数据未就绪」，后者由
   * refreshBgSim 在盘面上判定后写入 bgSimUnsupportedReason。
   */
  bgSimBlock(): {
    reason?: 'trinket' | 'dark-gift' | 'anomaly';
    trinkets?: { cardId: string; name: string }[];
  } {
    if (!this.bg.bgMode) return {};
    // Dark Gift（B2）：按真实出现过的礼品实体/附魔判定，不再按 build 号锁死整个赛季
    if (this.bg.bgDarkGiftSeen) return { reason: 'dark-gift' };
    const isDuo = this.bgIsDuo();
    const trinkets = this.bgTrinketSupport(this.bgSimOppPid(), isDuo);
    if (trinkets.block) {
      return {
        reason: 'trinket',
        ...(trinkets.unsupported.length ? { trinkets: trinkets.unsupported } : {}),
      };
    }
    // 白名单外的异常（P0-2）：排在 trinket 之后——两者都隐藏概率，标签取更具体的饰品原因
    if (this.bg.bgAnomalyCardId && !isBgSimProSupportedAnomaly(this.bg.bgAnomalyCardId)) {
      return { reason: 'anomaly' };
    }
    return {};
  }

  /**
   * 双方阵容就绪且 showBgSim 时跑本地模拟，写入百分比胜率。
   * 先同步 basic 兜底，再异步 Firestone pro 覆盖；悬浮层「重摆」走 IPC。
   */
  /** D5：该 pid 在场的任务奖励 cardId（读不到即空表，不猜） */
  bgQuestRewardsForPid(pid: number): string[] {
    if (!pid) return [];
    const out: string[] = [];
    for (const q of this.bg.bgQuestRewardEids.values()) {
      if (q.pid === pid) out.push(q.cardId);
    }
    return out.slice(0, 4);
  }

  /**
   * D5：按 pid 组装模拟增强输入（英雄技能/任务奖励/手牌/血宝石），全部日志来源。
   * 任一项读不到就缺省——buildPlayer 对缺省项零改动，维持既有 fail-close。
   * 手牌仅我方可见；随从用卡库基础身材（手牌内 buff 日志不可见，宁缺勿猜增益）；
   * 卡库查不到 id 的手牌会被静默丢弃，引擎看到的手牌数可能偏少。
   */
  bgSimExtrasFor(pid: number, withHand: boolean): SimSideExtras | undefined {
    if (!pid) return undefined;
    const out: SimSideExtras = {};
    const hp = this.bg.bgHeroPowerByPid.get(pid);
    if (hp) {
      // used=「本回合已用」（引擎在战斗中随从死亡路径会消费它，如 HP_053）；
      // 取 HERO_POWER 实体 EXHAUSTED tag 的镜像，绝不可用本局累计次数——
      // 累计>0 会让引擎每场战斗都当「已用」凭空触发效果。tag 缺失时 false（安全向）。
      // 不对称性：对手在其招募阶段用技能，我方日志大概率看不到其 EXHAUSTED 变化，
      // 对手侧 used 实际恒为 false（未知按未用，安全向）——技能建模并非双方对称。
      out.heroPower = { cardId: hp.cardId, used: hp.exhausted === true };
    }
    const quests = this.bgQuestRewardsForPid(pid);
    if (quests.length) out.questRewards = quests;
    if (withHand && pid === this.cs.myPlayerId) {
      const hand: SimMinion[] = [];
      for (const [eid, cardId] of this.cs.myHand) {
        if (!cardId) continue;
        const card = this.cardsDb.get(cardId);
        if (!card) continue;
        // B-06：只有随从进 hand——法术 / 饰品 / 酒馆法术以 0/0 BoardEntity 混入会挤掉真随从。
        // 日志 CARDTYPE（bgHandTypes）优先，其次卡库；两者都不能确认为 MINION 时不猜。
        const type = this.bg.bgHandTypes.get(eid) ?? card.type;
        if (type !== 'MINION') continue;
        const m: SimMinion = {
          cardId,
          atk: Math.max(0, card.attack ?? 0),
          health: Math.max(0, card.health ?? 0),
        };
        if (card.techLevel != null) m.techLevel = card.techLevel;
        hand.push(m);
        if (hand.length >= 10) break;
      }
      if (hand.length) out.hand = hand;
    }
    const gemAtk = this.bg.bgBloodGemAtk.get(pid) ?? 0;
    const gemHp = this.bg.bgBloodGemHealth.get(pid) ?? 0;
    if (gemAtk > 0 || gemHp > 0) out.bloodGem = { atk: gemAtk, health: gemHp };
    // B2：只把引擎确有实现的饰品送进去。未建模的饰品在 bgSimBlock 已整局 fail-close，
    // 这里再筛一次是防御：任何绕过守卫的路径也不得带着未建模饰品出「精确」胜率。
    const trinkets = this.bgTrinketsForPid(pid)
      .filter((t) => bgEngineKnowsCard(t.cardId))
      .map((t) => {
        const scriptDataNum1 = this.cs.scriptDataNum1.get(t.entityId);
        return { cardId: t.cardId, ...(scriptDataNum1 ? { scriptDataNum1 } : {}) };
      });
    if (trinkets.length) out.trinkets = trinkets;
    const globalInfo = this.bgGlobalInfoFor(pid);
    if (globalInfo) out.globalInfo = globalInfo;
    return out.heroPower ||
      out.questRewards ||
      out.hand ||
      out.bloodGem ||
      out.trinkets ||
      out.globalInfo
      ? out
      : undefined;
  }

  refreshBgSim(): void {
    // B7：冷启动追赶重放的是历史日志，每条 zone 事件都跑一轮 basic+pro 毫无意义，
    // 还会把几百个作废任务塞进 worker 队列。追赶期改为只排一次防抖刷新：
    // 定时器回调落在 feedPower 之外（届时 host.catchup 已复位），用最终盘面算一次。
    if (this.host.catchup) {
      this.scheduleBgSimRefresh();
      return;
    }
    const isDuo = this.bgIsDuo();
    this.bg.bgDuoDataReady = false;
    this.bg.bgSimUnsupportedReason = undefined;
    this.bg.bgSimUnknownInputs = [];
    if (!this.bg.bgMode || this.getSettings().showBgSim === false) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      return;
    }
    const mineCards = this.bg.myCombatBoard?.cards;
    const oppPid = this.bgSimOppPid();
    const oppCards = isDuo ? this.bgDuoBoardForPlayer(oppPid) : this.latestOppBoardCards();
    const duoTeams = isDuo ? this.bgDuoTeams(oppPid) : null;
    // Dark Gift / 未建模饰品 / 白名单外异常：三条 fail-close 走同一判定（见 bgSimBlock）
    const block = this.bgSimBlock();
    if (block.reason) {
      this.bgSimProSeq++;
      this.bg.bgSimResult = null;
      this.bg.bgSimTiers = null;
      this.bg.bgSimUnsupportedReason = block.reason;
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
    const damageCapKnown = simDamageCapKnown(damageCap);
    const knownHealth = simKnownHealth({ damageCapKnown, myHealth, oppHealth });
    const summaryFlags = { damageCapKnown };
    // B10：只有「本局确实是饰品赛季、而对手侧一张饰品都没看见」时才标乐观偏差。
    // 恒真的警告等于没有警告——对手饰品日志可见时已进引擎输入，无饰品局更不该标。
    const trinketsUnknown = this.bgTrinketsUnknown(oppPid, isDuo);
    const trinketFlag = trinketsUnknown ? { trinketsUnknown: true } : {};
    // B4：记下本次模拟实际吃到的默认值，交给 bgVM 上屏（与结果同批产生，不会漂移）
    this.bg.bgSimUnknownInputs = this.bgSimUnknownInputs(oppPid, isDuo);
    this.bg.bgSimTiers = { mine: myTier, opp: oppTier };
    const mine = mineCards.map((c) => this.cardToSim(c));
    const opp = oppCards.map((c) => this.cardToSim(c));
    const myMate = duoTeams?.myMate.map((card) => this.cardToSim(card)) ?? [];
    const oppMate = duoTeams?.oppMate.map((card) => this.cardToSim(card)) ?? [];
    // 与 IPC 手动模拟同一判定（B-19）：含队友盘面
    const proUnsupported = simBoardHasMegaWindfury(mine, opp, myMate, oppMate);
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
      // P2-37：零样本结果不出概率（与饰品/异常等 fail-close 分支同口径）。
      this.bg.bgSimResult = simResultHasSamples(basic)
        ? {
            ...summarizeSimResult(basic, knownHealth, summaryFlags),
            ...trinketFlag,
          }
        : null;
    } else {
      this.bg.bgSimResult = null;
    }
    if (proUnsupported) {
      // 旧的在途 pro 结果对本盘面已无意义：递增 seq 作废
      this.bgSimProSeq++;
      if (isDuo) this.bg.bgDuoDataReady = false;
      // B-22：solo + 白名单异常 + 超级风怒 → basic 不可信、pro 不支持，概率消失必须有原因。
      // 与其余 fail-close 分支同一通道：refreshBgSim 开头已把该字段清空，无需另行失效
      if (!isDuo && anomalyActive) this.bg.bgSimUnsupportedReason = 'mega-windfury';
      return;
    }

    // B-07：我方与对手统一走 bgPlayerHero 权威映射。ensureBgHero 的匿名真英雄分支会让
    // 同一 playerId 短暂存在两条条目，heroesBg.values().find 会命中无 cardId 的占位。
    const myHero = this.bgHeroForPlayer(this.cs.myPlayerId);
    const oppHero = oppPid ? this.bgHeroForPlayer(oppPid) : undefined;
    const seq = ++this.bgSimProSeq;
    // 空集合=未知，不传空数组（引擎空数组与全落同义，避免误读成「无部落」）
    const validTribes = racesToValidTribes(this.bg.bgAvailableRaces);
    // D5：英雄技能/任务奖励/手牌/血宝石增强输入（缺省 = 与旧输入完全一致）
    const myExtras = this.bgSimExtrasFor(this.cs.myPlayerId, true);
    const oppExtras = oppPid ? this.bgSimExtrasFor(oppPid, false) : undefined;
    const proPromise = simulateBattlePro(mine, opp, {
      myHero,
      oppHero,
      myTier,
      oppTier,
      myHealth,
      oppHealth,
      currentTurn: capContext?.currentTurn,
      numberOfPlayersAlive: capContext?.numberOfPlayersAlive,
      damageCapKnown,
      // 「查看一局样本」链路：只在自动模拟这条流上要样本（交互重摆的 2.5 s 预算更紧）
      includeSamples: true,
      // 白名单内异常入引擎（P0-2）；名单外已在上方 fail-close，不会走到这里
      ...(anomalyActive ? { anomalies: [this.bg.bgAnomalyCardId!] } : {}),
      ...(validTribes ? { validTribes } : {}),
      ...(myExtras ? { myExtras } : {}),
      ...(oppExtras ? { oppExtras } : {}),
      ...(duoTeams
        ? {
            myTeammate: {
              board: myMate,
              hero: this.bgHeroForPlayer(duoTeams.myMatePid),
              tier: this.bgTechLevelForPlayer(duoTeams.myMatePid),
              health: this.bgEffectiveHealthForPlayer(duoTeams.myMatePid),
              ...((): { extras?: SimSideExtras } => {
                const e = this.bgSimExtrasFor(duoTeams.myMatePid, false);
                return e ? { extras: e } : {};
              })(),
            },
            oppTeammate: {
              board: oppMate,
              hero: this.bgHeroForPlayer(duoTeams.oppMatePid),
              tier: this.bgTechLevelForPlayer(duoTeams.oppMatePid),
              health: this.bgEffectiveHealthForPlayer(duoTeams.oppMatePid),
              ...((): { extras?: SimSideExtras } => {
                const e = this.bgSimExtrasFor(duoTeams.oppMatePid, false);
                return e ? { extras: e } : {};
              })(),
            },
          }
        : {}),
    });
    const applyPro = (pro: Awaited<typeof proPromise>): void => {
      if (seq !== this.bgSimProSeq) return;
      // P2-37：pro 返回非 null 但 won=tied=lost=0（引擎早停 / 输入退化）时不是「有结果」，
      // 走与 pro 失败完全相同的通道（Solo 回退 basic、Duo/异常局隐藏），不得编出 25/25/25。
      if (!pro || !simResultHasSamples(pro)) {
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
        this.bg.bgSimResult = simResultHasSamples(fullBasic)
          ? {
              ...summarizeSimResult(fullBasic, knownHealth, { ...summaryFlags, proFallback: true }),
              ...trinketFlag,
            }
          : null;
        this.onChange();
        return;
      }
      this.bg.bgSimResult = {
        ...summarizeSimResult(pro, knownHealth, summaryFlags),
        ...trinketFlag,
      };
      this.onChange();
    };
    // B-11：回调里 summarizeSimResult / onChange 抛错以前是未处理 rejection；
    // 现在按「pro 不可用」处理（Solo 回退 basic / Duo 与异常局隐藏），失败仍透出 warn。
    proPromise.then(applyPro).catch((err: unknown) => {
      console.warn('[bgSim] pro result handling failed', err);
      try {
        applyPro(null);
      } catch (inner) {
        console.warn('[bgSim] pro fallback failed', inner);
      }
    });
  }

  /**
   * B-13 / B-22：当前对局让自动模拟与手动模拟都必须 fail-close 的原因（与 bgVM 同口径）。
   * IPC 手动模拟据此拒绝绕过 UI 守卫的请求。非战棋局 → undefined。
   */
  bgLiveSimBlockReason(): SimBlockReason | undefined {
    if (!this.bg.bgMode) return undefined;
    const block = this.bgSimBlock();
    if (block.reason) return block.reason;
    if (this.bgIsDuo()) return 'duo';
    if (this.bg.bgSimUnsupportedReason === 'mega-windfury') return 'mega-windfury';
    return undefined;
  }

  /**
   * B-02：手动模拟（重摆 / 最佳站位 / 导入盘面）的增强输入，按当前 tracker 快照补齐。
   * 选主进程补齐而非渲染层随请求携带：BgVM 里没有「本回合已用」标志、没有手牌、
   * 没有对手血宝石，渲染层拿不全；而主进程的 bgSimExtrasFor 与自动模拟完全同源。
   * 入参英雄与快照英雄不一致（导入了别人的盘面）时对应侧不补，避免张冠李戴。
   */
  bgManualSimExtras(
    myHero: string | undefined,
    oppHero: string | undefined,
  ): { myExtras?: SimSideExtras; oppExtras?: SimSideExtras } {
    if (!this.bg.bgMode || !this.cs.myPlayerId) return {};
    const out: { myExtras?: SimSideExtras; oppExtras?: SimSideExtras } = {};
    const liveMyHero = this.bgHeroForPlayer(this.cs.myPlayerId);
    if (!myHero || !liveMyHero || myHero === liveMyHero) {
      const e = this.bgSimExtrasFor(this.cs.myPlayerId, true);
      if (e) out.myExtras = e;
    }
    const oppPid = this.bgSimOppPid();
    const liveOppHero = oppPid ? this.bgHeroForPlayer(oppPid) : undefined;
    if (oppPid && (!oppHero || !liveOppHero || oppHero === liveOppHero)) {
      const e = this.bgSimExtrasFor(oppPid, false);
      if (e) out.oppExtras = e;
    }
    return out;
  }

  /**
   * B1：随从池占用记账。口径 =「我方当前实际占着的份数」，不是「本局见过的份数」。
   *
   * 旧口径按「任何非 Bob 控制、进 PLAY 的随从都计一次，仅按 entityId 去重」，
   * 有两处按设计就会失真：对手每场战斗的盘面都是新建实体，同一只随从每交手一次
   * 多扣一份；我方卖出从不回补。结果「余 n」只会单调变小，并且越打越离谱。
   *
   * 新口径只记我方占用（进我方 PLAY 或我方 HAND 即占用，离开即释放），因此：
   * - Bob 商店与对手战斗盘面天然不计（控制者不是我）；
   * - 卖出 / 回手自动回补，无需识别「卖出」这个日志里并不存在的显式事件；
   * - 三连自然守恒：3 张普通离场 −3，金卡入场 +3（BG_GOLDEN_POOL_COPIES），净 0，
   *   旧版为此专门维护的 bgPoolGoldenCredit 抵扣账本可以整个删掉。
   *
   * 代价（已在 UI 标注）：其他 7 位玩家的消耗日志不可见，「余 n」只是上界。
   * 战斗窗口内不释放：战斗中随从进墓地是过程态，战后会回到场上，
   * 若照常释放会让「余 n」在每场战斗里来回跳。
   */
  noteBgPoolHolding(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (!this.bg.bgMode) return;
    const mine = this.cs.myPlayerId > 0 && ev.controller === this.cs.myPlayerId;
    const held = this.bg.bgPoolHeld.get(ev.entityId);
    const toHeldZone = ev.to === 'PLAY' || ev.to === 'HAND';
    if (held && !toHeldZone) {
      // 战斗窗口内的离场是过程态（阵亡 / 收尾），不释放份额
      if (this.bg.bgBoardCollecting || this.bg.bgBoardFrozen) return;
      this.bg.bgPoolHeld.delete(ev.entityId);
      this.bg.bgPoolCounted.delete(ev.entityId);
      const left = (this.bg.bgPoolSeen.get(held.base) ?? 0) - held.copies;
      if (left > 0) this.bg.bgPoolSeen.set(held.base, left);
      else this.bg.bgPoolSeen.delete(held.base);
      this.bgPoolSeenRev++;
      return;
    }
    if (held || !mine || !toHeldZone || !ev.cardId) return;
    if (this.isBgBobController(ev.controller)) return;
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    const card = this.cardsDb.get(ev.cardId);
    // 手牌里混着酒馆法术 / 饰品：日志 CARDTYPE 优先，缺失时才用卡库，都不能确认就不计
    const isMinion = explicitType
      ? explicitType === 'MINION'
      : ev.to === 'HAND'
        ? card?.type === 'MINION'
        : !card?.type || card.type === 'MINION';
    if (!isMinion) return;
    const base = bgPoolBaseId(ev.cardId);
    const golden = this.bg.bgPremiumEntities.has(ev.entityId) || /_G$/i.test(ev.cardId);
    const copies = golden ? BG_GOLDEN_POOL_COPIES : 1;
    this.bg.bgPoolHeld.set(ev.entityId, { base, copies });
    this.bg.bgPoolCounted.add(ev.entityId);
    this.bg.bgPoolSeen.set(base, (this.bg.bgPoolSeen.get(base) ?? 0) + copies);
    this.bgPoolSeenRev++;
  }

  /**
   * B5：从我方出牌流水推导引擎的全局计数（BgsPlayerGlobalInfo 子集）。
   *
   * 引擎里约 50 个全局计数以前**全是 0**，凡是读它们的卡（海盗 / 元素 / 野兽 /
   * 酒馆法术系）在模拟里都按「本局一次都没打过」结算。这里只从日志能直接数到的
   * 事件推导，且**只数我方**：对手的招募阶段日志不可见，对手侧继续留 0，
   * 并由 bgSimUnknownInputs 在 UI 上标注为未知，不冒充已知。
   *
   * 「本回合」类计数按 cs.game.turn 惰性清零。【待真机复验】酒馆法术的判定按
   * 「我方 SPELL / BATTLEGROUND_SPELL 离开 HAND」，真实日志里该类牌的 zone 时序未验证。
   */
  noteBgGlobalCounts(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (!this.bg.bgMode || this.cs.myPlayerId <= 0) return;
    if (ev.controller !== this.cs.myPlayerId) return;
    const counts = this.bg.bgGlobalCounts;
    const turn = this.cs.game.turn;
    if (counts.turn !== turn) {
      counts.turn = turn;
      counts.cardsPlayedTurn = 0;
      counts.elementalsPlayedTurn = 0;
      counts.tavernSpellsTurn = 0;
    }
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    const card = ev.cardId ? this.cardsDb.get(ev.cardId) : undefined;
    const type = explicitType ?? card?.type;
    if (ev.from === 'HAND' && (type === 'SPELL' || type === 'BATTLEGROUND_SPELL')) {
      counts.tavernSpellsGame++;
      counts.tavernSpellsTurn++;
      counts.cardsPlayedTurn++;
      return;
    }
    if (ev.to !== 'PLAY' || type !== 'MINION') return;
    if (ev.from === 'HAND') counts.cardsPlayedTurn++;
    if (this.bg.bgPremiumEntities.has(ev.entityId) || /_G$/i.test(ev.cardId)) counts.goldenPlayed++;
    for (const race of card?.races ?? []) {
      if (race === 'PIRATE') counts.piratesPlayed++;
      else if (race === 'BEAST') counts.beastsPlayed++;
      else if (race === 'ELEMENTAL') counts.elementalsPlayedTurn++;
    }
  }

  /** B5：我方全局计数 → 引擎 globalInfo（全 0 时不传，保持与旧输入一致） */
  bgGlobalInfoFor(pid: number): BgsPlayerGlobalInfoPatch | undefined {
    if (pid !== this.cs.myPlayerId) return undefined;
    const c = this.bg.bgGlobalCounts;
    const turnFresh = c.turn === this.cs.game.turn;
    const out: BgsPlayerGlobalInfoPatch = {
      ...(c.goldenPlayed ? { GoldenMinionsPlayedThisGame: c.goldenPlayed } : {}),
      ...(c.piratesPlayed ? { PiratesPlayedThisGame: c.piratesPlayed } : {}),
      ...(c.beastsPlayed ? { BeastsSummonedThisGame: c.beastsPlayed } : {}),
      ...(c.tavernSpellsGame ? { TavernSpellsCastThisGame: c.tavernSpellsGame } : {}),
      ...(turnFresh && c.tavernSpellsTurn ? { TavernSpellsCastThisTurn: c.tavernSpellsTurn } : {}),
      ...(turnFresh && c.cardsPlayedTurn ? { CardsPlayedThisTurn: c.cardsPlayedTurn } : {}),
      ...(turnFresh && c.elementalsPlayedTurn
        ? { ElementalsPlayedThisTurn: c.elementalsPlayedTurn }
        : {}),
    };
    return Object.keys(out).length ? out : undefined;
  }

  /**
   * B4：本次模拟里被默认值顶替的未知输入。
   *
   * 引擎对缺省项有硬编码默认：酒馆等级 → 1（低估英雄伤害）、英雄生命 → 40、
   * 英雄身份 → TB_BaconShop_HERO_08。这些默认值会实打实改变结果，却一直只有
   * damageCapUnknown 一项被标注。这里把它们收集出来交给 UI 明示。
   */
  bgSimUnknownInputs(oppPid: number, isDuo: boolean): BgSimUnknownInput[] {
    const out: BgSimUnknownInput[] = [];
    const myPid = this.cs.myPlayerId;
    const tierKnown = (pid: number): boolean => {
      const hero = this.bgHeroEntryForPlayer(pid);
      return !!hero?.techLevel && hero.techLevel > 0;
    };
    if (myPid > 0) {
      if (!tierKnown(myPid)) out.push('myTier');
      if (this.bgEffectiveHealthForPlayer(myPid) == null) out.push('myHealth');
      if (!this.bgHeroForPlayer(myPid)) out.push('myHero');
    }
    const theirPids = isDuo
      ? [oppPid, this.bgTeammateOf(oppPid)].filter((pid) => pid > 0)
      : oppPid > 0
        ? [oppPid]
        : [];
    if (!theirPids.length) {
      out.push('oppTier', 'oppHealth', 'oppHero');
    } else {
      if (theirPids.some((pid) => !tierKnown(pid))) out.push('oppTier');
      if (theirPids.some((pid) => this.bgEffectiveHealthForPlayer(pid) == null)) {
        out.push('oppHealth');
      }
      if (theirPids.some((pid) => !this.bgHeroForPlayer(pid))) out.push('oppHero');
    }
    // 对手招募阶段不可见 → 其全局计数恒为 0，属于结构性未知而非本局缺数据
    out.push('oppGlobalInfo');
    return out;
  }

  /**
   * 英雄选择阶段：识别我方 HAND 区的 HERO 候选。
   *
   * 选人时 3~4 个候选英雄以 CARDTYPE=HERO 进我方手牌，选定后中选的进 PLAY、其余移出对局。
   * 以前全仓没有任何 hero-choice 处理，云端 avgPlace/top4 只叠到「已入场的 8 个英雄」——
   * 也就是只有在选完之后才看得到数据，而决策就发生在选之前。
   *
   * 只在对局早期收集：局中换皮肤 / 替身之类同样会让 HERO 实体过手，不能当候选。
   * 【待真机复验】候选是否一定走 HAND 区、是否带 CARDTYPE=HERO，需真实战棋日志确认；
   * 识别不到时只是没有候选表，不会产生错误结论。
   */
  private static readonly HERO_PICK_MAX_TURN = 2;

  trackBgHeroPick(ev: Extract<PowerEvent, { type: 'zone' }>, isHero: boolean): void {
    if (!this.bg.bgMode || this.cs.myPlayerId <= 0) return;
    if (ev.from === 'HAND' && ev.to !== 'HAND') this.bg.bgHeroPicks.delete(ev.entityId);
    if (!isHero || ev.to !== 'HAND') return;
    if (ev.controller !== this.cs.myPlayerId) return;
    if (this.cs.game.turn > BgOps.HERO_PICK_MAX_TURN) return;
    if (!ev.cardId || this.isBgBobController(ev.controller)) return;
    this.bg.bgHeroPicks.set(ev.entityId, ev.cardId);
  }

  /** 候选英雄 VM（云端场均由 main 的 mergeBgHeroCloudStats 叠上去） */
  bgHeroPicksVm(): BgHeroPickVM[] {
    if (this.bg.bgHeroPicks.size === 0) return [];
    const seen = new Set<string>();
    const out: BgHeroPickVM[] = [];
    for (const cardId of this.bg.bgHeroPicks.values()) {
      if (seen.has(cardId)) continue;
      seen.add(cardId);
      out.push({ heroCardId: cardId, name: this.cardsDb.get(cardId)?.name ?? cardId });
    }
    return out.sort((a, b) => compareCardName(a.name, b.name));
  }

  isBgBobController(pid: number): boolean {
    const heroEid = this.bg.bgPlayerHero.get(pid);
    const h = heroEid ? this.bg.heroesBg.get(heroEid) : undefined;
    const id = h?.heroCardId ?? '';
    return id === 'TB_BaconShopBob' || id === 'TB_BaconShop_HERO_PH' || /BaconShopBob/i.test(id);
  }

  trackBgShop(ev: Extract<PowerEvent, { type: 'zone' }>): void {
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

  /** 英雄条目按 playerId 走 bgPlayerHero 权威映射（B-07，与 bgHeroForPlayer 同源） */
  bgHeroEntryForPlayer(playerId: number): BgHeroEntry | undefined {
    const entityId = playerId > 0 ? this.bg.bgPlayerHero.get(playerId) : undefined;
    return entityId ? this.bg.heroesBg.get(entityId) : undefined;
  }

  noteBgHpCurve(): void {
    // B-07：find(h => h.playerId === me) 会命中匿名真英雄阶段残留的 Player 占位（health=0）
    const mineH = this.bgHeroEntryForPlayer(this.cs.myPlayerId);
    if (!mineH) return;
    // 与模拟输入 / 存活判定同一算法；已出局或未知在曲线上记 0（曲线要有点，不能缺项）
    const mine = this.bgHeroHp(mineH) ?? 0;
    const oppH = this.bgHeroEntryForPlayer(this.bg.bgLastCombatOppPid || this.bg.bgNextOppPid);
    const opp = oppH ? (this.bgHeroHp(oppH) ?? 0) : undefined;
    this.bg.bgHpCurve = snapshotBgHp(this.bg.bgHpCurve, {
      turn: this.cs.game.turn,
      mine,
      ...(opp != null ? { opp } : {}),
    });
  }

  trackBgMyPlayMinion(ev: Extract<PowerEvent, { type: 'zone' }>): void {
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

  refreshBgNextOppFlags(): void {
    for (const h of this.bg.heroesBg.values()) {
      h.isNextOpponent = h.playerId > 0 && h.playerId === this.bg.bgNextOppPid;
    }
  }

  /**
   * B6：一进战棋对局就预热 pro worker（起线程 + 后台拉卡库）并取回引擎卡表。
   * 以前 worker 在第一场战斗才冷启动，1.0–1.2 s 的卡库加载正好压在用户最想看胜率的时刻；
   * 引擎卡表也要靠它回传，早一点拿到就能早一点判定饰品是否可模拟（B2）。
   */
  private bgProWarmedFor: BgSession | null = null;
  private ensureBgProWarm(): void {
    if (!this.bg.bgMode || this.bgProWarmedFor === this.bg) return;
    this.bgProWarmedFor = this.bg;
    prewarmBgSimPro();
  }

  trackBgZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    this.ensureBgProWarm();
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    const isHero = explicitType ? explicitType === 'HERO' : this.looksLikeBgHero(ev.cardId);
    // D5：英雄技能/任务奖励按日志符号 CARDTYPE 登记（读不到就不猜）；离场即清理
    if (ev.to === 'PLAY' && ev.cardId && ev.controller) {
      if (explicitType === 'HERO_POWER') {
        this.bg.bgHeroPowerByPid.set(ev.controller, { cardId: ev.cardId, entityId: ev.entityId });
      } else if (explicitType === 'BATTLEGROUND_QUEST_REWARD') {
        this.bg.bgQuestRewardEids.set(ev.entityId, { pid: ev.controller, cardId: ev.cardId });
      }
    } else if (ev.from === 'PLAY' && ev.to !== 'PLAY') {
      this.bg.bgQuestRewardEids.delete(ev.entityId);
      const hp = ev.controller ? this.bg.bgHeroPowerByPid.get(ev.controller) : undefined;
      if (hp && hp.entityId === ev.entityId) this.bg.bgHeroPowerByPid.delete(ev.controller);
    }
    // B-14：附魔离场（trackerCs 已 detachEnchant）→ 反向索引同步摘除
    if (explicitType === 'ENCHANTMENT' && ev.to !== 'PLAY' && ev.to !== 'HAND') {
      this.noteEnchantGone(ev.entityId);
    }
    // B-15：进墓地 / 移出游戏的实体不会再回到场上，战斗属性条目即刻释放（含从未进 PLAY 的）
    if (ev.to === 'GRAVEYARD' || ev.to === 'REMOVEDFROMGAME') {
      this.bg.bgMinionCombat.delete(ev.entityId);
    }
    if (!isHero) {
      this.noteBgPoolHolding(ev);
      this.noteBgGlobalCounts(ev);
    }
    this.trackBgHeroPick(ev, isHero);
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
      if (this.bgIsDuo()) {
        if (this.bg.bgBoardFrozen) return;
        // B-27 守卫：队伍关系与交手对手都已知时，只收录本场四人组的随从；
        // 日志若泄露其它组的战斗，不能把无关盘面写进 bgDuoObservedPids / bgDuoBoardBuf。
        // 关系未知时维持原行为（保守收集）。是否真会泄露需真实 Duo 日志核实。
        if (!this.bgDuoCombatParticipant(ev.controller)) return;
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

  /** B-27：Duo 下 pid 是否属于本场四人组；队伍或对手未知时放行（不猜） */
  bgDuoCombatParticipant(pid: number): boolean {
    if (pid <= 0) return false;
    const oppPid = this.bg.bgNextOppPid || this.bg.bgBoardOwnerPid || 0;
    const myMate = this.bgTeammateOf(this.cs.myPlayerId);
    if (!oppPid || !myMate) return true;
    const oppMate = this.bgTeammateOf(oppPid);
    if (!oppMate) return true;
    return pid === this.cs.myPlayerId || pid === myMate || pid === oppPid || pid === oppMate;
  }

  /**
   * 战棋对局环境：异常 + 饰品 + 已见种族。
   * 异常/饰品：进入 PLAY 或 SETASIDE 时按卡类型识别（可在 GameType/bgMode 之前记录）。
   * 对手饰品：若 zone 事件带 controller，挂到对应 BgHeroEntry；日志不可见则仅我方。
   * 已见种族：仅 bgMode 下渐进收集。
   */
  trackBgEnvZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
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

  /**
   * 噩梦礼品（Dark Gift）出现即 fail-close：引擎不建模礼品带来的战斗效果。
   * B2：判定只看「本局是否真出现过礼品实体/附魔」——卡库的 DARK_GIFTS 名单优先，
   * 名单缺失时退回 BG36 礼品附魔 id 形态。以前按 build 号 248348–250000 开窗，
   * 整个赛季不论有没有礼品都拿不到胜率；而窗口一过，真出现礼品也不再拦。
   */
  noteBgDarkGift(cardId: string): void {
    if (!cardId || this.bg.bgDarkGiftSeen) return;
    if (!this.cardsDb.isDarkGift(cardId) && !/^BG36_MidGameEffect_.*e\d*$/i.test(cardId)) return;
    this.bg.bgDarkGiftSeen = true;
    this.failCloseBgDarkGift();
  }

  failCloseBgDarkGift(): void {
    this.bgSimProSeq++;
    this.bg.bgSimResult = null;
    this.bg.bgSimTiers = null;
    this.bg.bgSimUnsupportedReason = 'dark-gift';
  }

  recordBgTrinket(entityId: number, cardId: string, controller: number): void {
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

  queueBgTrinket(playerId: number, entityId: number, cardId: string): void {
    if (playerId <= 0) return;
    let pending = this.bg.bgPendingTrinkets.get(playerId);
    if (!pending) {
      pending = new Map();
      this.bg.bgPendingTrinkets.set(playerId, pending);
    }
    pending.set(entityId, cardId);
  }

  attachPendingBgTrinkets(hero: BgHeroEntry, playerId: number): void {
    const pending = this.bg.bgPendingTrinkets.get(playerId);
    if (!pending) return;
    for (const [entityId, cardId] of pending) this.pushHeroTrinket(hero, entityId, cardId);
    this.bg.bgPendingTrinkets.delete(playerId);
  }

  pushHeroTrinket(hero: BgHeroEntry, entityId: number, cardId: string): void {
    if (!hero.trinkets) hero.trinkets = [];
    if (hero.trinkets.some((t) => t.entityId === entityId)) return;
    hero.trinkets.push({ entityId, cardId });
  }

  applyBgTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    switch (ev.tag) {
      case 'ATTACHED': {
        // trackerCs.applyHandAttach 已更新 enchParent；这里只同步反向索引（B-14）
        this.noteEnchantAttached(ev.entityId, ev.value);
        break;
      }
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
        // DEATHRATTLE 布尔 tag 本身不写入缓存：引擎不读该标志。
        // 亡语类附加效果经 enchParent/enchCards → enchantCardIds → BoardEntity.enchantments 恢复。
        if (ev.tag !== 'DEATHRATTLE') this.applyBgMinionCombatTag(ev);
        break;
      }
      case 'PLAYER_TECH_LEVEL':
      case 'PLAYER_LEADERBOARD_PLACE': {
        // 这些 tag 通常挂在 Player 实体上；用 controller(=playerId) 找英雄
        const heroEid = this.bg.bgPlayerHero.get(ev.controller);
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

  applyBgMinionCombatTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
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
      // 展示用剩余生命（不含护甲，护甲单独一栏）；与「有效生命」不是同一个量
      const hp = Math.max(0, h.health - h.damage);
      const effective = this.bgHeroHp(h);
      const vm: BgHeroVM = {
        heroCardId: h.heroCardId,
        name: card?.name ?? h.heroCardId,
        health: hp,
        armor: h.armor,
        // 手动模拟的生命输入走这里，与自动模拟同一算法（渲染层自算会在伤害>生命时偏高）
        ...(effective != null ? { effectiveHealth: effective } : {}),
      };
      const playerName = this.cs.playerNames.get(h.playerId);
      if (playerName) vm.playerName = playerName;
      if (h.techLevel != null) vm.techLevel = h.techLevel;
      if (h.place != null) vm.place = h.place;
      if (h.playerId === this.cs.myPlayerId) vm.isMine = true;
      if (h.isNextOpponent) vm.isNextOpponent = true;
      if (h.playerId > 0 && h.playerId === this.bg.bgLastCombatOppPid)
        vm.isLastCombatOpponent = true;
      if (h.lastBoard && h.lastBoard.length) vm.lastBoard = h.lastBoard;
      if (h.boards && h.boards.length) vm.boards = this.boardsVm(h.boards);
      if (h.trinkets && h.trinkets.length) {
        vm.trinkets = h.trinkets.map((t) => ({
          cardId: t.cardId,
          name: this.cardsDb.get(t.cardId)?.name ?? t.cardId,
        }));
      }
      if (h.tierUps && h.tierUps.length) vm.tierUps = h.tierUps.map((u) => ({ ...u }));
      const hpow = this.bg.bgHeroPowerByPid.get(h.playerId);
      if (hpow) vm.heroPowerCardId = hpow.cardId;
      const quests = this.bgQuestRewardsForPid(h.playerId);
      if (quests.length) vm.questRewards = quests;
      heroes.push(vm);
    }
    // 无人能挂 lastBoard 时，把全局槽附到第一个带 isNextOpponent 的，否则第一个对手英雄
    // （B-12：宿主查找以前是 heroes × heroesBg 的 O(n²) 扫描，改为一次建表）
    const needGlobalBoard =
      this.bg.bgLastBoardGlobal.length > 0 && !heroes.some((x) => x.lastBoard?.length);
    const needGlobalHistory =
      this.bg.bgBoardsGlobal.length > 0 && !heroes.some((x) => x.boards?.length);
    if (needGlobalBoard || needGlobalHistory) {
      const pidByHeroCard = new Map<string, number>();
      for (const h of this.bg.heroesBg.values()) {
        if (h.heroCardId && !pidByHeroCard.has(h.heroCardId)) {
          pidByHeroCard.set(h.heroCardId, h.playerId);
        }
      }
      const host =
        heroes.find((x) => x.isNextOpponent) ??
        heroes.find((x) => {
          const pid = pidByHeroCard.get(x.heroCardId);
          return pid != null && pid !== this.cs.myPlayerId;
        }) ??
        heroes[0];
      if (host && needGlobalBoard) host.lastBoard = this.bg.bgLastBoardGlobal;
      // 全局 boards 历史同理挂到宿主英雄
      if (host && needGlobalHistory) host.boards = this.boardsVm(this.bg.bgBoardsGlobal);
    }
    heroes.sort((a, b) => (a.place ?? 99) - (b.place ?? 99) || compareCardName(a.name, b.name));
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
        (a, b) => a.cost - b.cost || compareCardName(a.name, b.name),
      );
    }
    const isDuo = this.bgIsDuo();
    const simOppPid = this.bgSimOppPid();
    // fail-close 原因与 refreshBgSim / IPC 守卫同一入口（bgSimBlock）
    const block = this.bgSimBlock();
    const unsupportedReason = this.bg.bgSimUnsupportedReason ?? block.reason;
    if (unsupportedReason) {
      out.simUnsupportedReason = unsupportedReason;
      // B2：概率因未建模饰品消失时必须点名是哪张，否则用户只看到「不支持」
      if (unsupportedReason === 'trinket' && block.trinkets?.length) {
        out.simUnsupportedTrinkets = block.trinkets.map((t) => ({ ...t }));
      }
    } else if (isDuo && !this.bg.bgDuoDataReady) {
      out.simUnsupportedReason = 'duo';
    }
    const simContext = this.bgDamageCapContext();
    if (simContext) out.simContext = simContext;
    if (this.bg.myCombatBoard) out.myCombatBoard = this.snapVm(this.bg.myCombatBoard);
    if (isDuo) {
      const oppPid = simOppPid;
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
          board: this.snapVm(board),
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
    if (this.bg.bgSimResult && !unsupportedReason) {
      out.simResult = { ...this.bg.bgSimResult };
      // B4：默认值顶替过的输入随结果一起上屏；没有结果时标注无意义
      if (this.bg.bgSimUnknownInputs.length) {
        out.simUnknownInputs = [...this.bg.bgSimUnknownInputs];
      }
    } else if (this.getSettings().showBgSim === false) out.simResult = null;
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
    const heroPicks = this.bgHeroPicksVm();
    if (heroPicks.length) out.heroPicks = heroPicks;
    if (this.bg.bgSeenRaces.size > 0) {
      out.seenRaces = [...this.bg.bgSeenRaces].sort(compareKey);
    }
    if (this.bg.bgAvailableRaces.size > 0) {
      out.availableRaces = [...this.bg.bgAvailableRaces].sort(compareKey);
    }
    // B-12：视图模型不再改写会话状态。战斗中 / 冻结期读冻结快照，否则纯计算当前值
    const triples =
      this.bg.bgBoardCollecting || this.bg.bgTriplesFrozen
        ? this.bg.bgTriplesNear
        : this.computeBgTriplesNear();
    if (triples.length) out.triplesNear = triples.map((x) => ({ ...x }));
    return out;
  }

  /** boards 历史 VM 记忆化（B-12）：appendBoardsHistory 原地改数组，键取长度 + 末项身份 */
  private boardsVm(list: BgBoardSnap[]): BgVM['heroes'][number]['boards'] {
    const last = list[list.length - 1];
    const cached = this.boardsVmMemo.get(list);
    if (cached && cached.len === list.length && cached.last === last) return cached.vm;
    const vm = list.map((b) => this.snapVm(b));
    this.boardsVmMemo.set(list, { len: list.length, last, vm });
    return vm;
  }

  /** 单个快照 VM 记忆化：快照对象一经创建不再修改，按身份缓存即可 */
  private snapVm(snap: BgBoardSnap): { turn: number; cards: BgBoardCardVM[] } {
    const cached = this.snapVmMemo.get(snap);
    if (cached && cached.turn === snap.turn && cached.cards.length === snap.cards.length) {
      return cached;
    }
    const vm = { turn: snap.turn, cards: snap.cards.map((c) => ({ ...c })) };
    this.snapVmMemo.set(snap, vm);
    return vm;
  }

  bgPoolVM(): BgPoolVM | null {
    if (!this.bg.bgMode) {
      this.bgPoolCache = null;
      return null;
    }
    const byTier = this.cardsDb.bgMinionsByTier();
    const cached = this.bgPoolCache;
    // B-12：按 bgPoolSeen 修订号 + 会话身份记忆化，不再每次广播排序拼签名
    const racesKey = [...this.bg.bgAvailableRaces].sort(compareKey).join(',');
    const duo = this.bgIsDuo();
    if (
      cached &&
      cached.byTier === byTier &&
      cached.session === this.bg &&
      cached.seenRev === this.bgPoolSeenRev &&
      cached.racesKey === racesKey &&
      cached.duo === duo
    ) {
      return cached.vm;
    }
    // B1：本局轮出的部落不该继续占着列表——它们已经不会再出现在酒馆里。
    // 部落未知（BACON_SUBSET_* 未到）时不过滤，见 bgMinionInAvailableRaces。
    const available = this.bg.bgAvailableRaces;
    // B1：份数表是单人口径，Duo 另有一套 → 不可信时隐藏数字并给出原因，而不是照样显示
    const doubt = bgPoolRemainingDoubt(this.bgIsDuo());
    const tiers = [...byTier.entries()]
      .sort(([a], [b]) => a - b)
      .map(([tier, cards]) => ({
        tier,
        minions: cards
          .filter((c) => bgMinionInAvailableRaces(c.races, available))
          .map((c) => {
            const mine = this.bg.bgPoolSeen.get(bgPoolBaseId(c.id)) ?? 0;
            const copies = doubt ? undefined : bgPoolCopiesForTier(tier);
            return {
              cardId: c.id,
              name: c.name,
              races: c.races ?? [],
              ...(mine > 0
                ? { seen: mine, remaining: bgPoolRemaining(mine, copies) }
                : { remaining: copies }),
            };
          }),
      }))
      .filter((group) => group.minions.length > 0);
    const vm: BgPoolVM = { tiers, ...(doubt ? { remainingDoubt: doubt } : {}) };
    this.bgPoolCache = { byTier, seenRev: this.bgPoolSeenRev, session: this.bg, racesKey, duo, vm };
    return vm;
  }

  isBgTeammate(pid: number): boolean {
    if (!pid || pid === this.cs.myPlayerId) return false;
    const mine = this.bg.bgTeamByPid.get(this.cs.myPlayerId);
    if (mine == null) return false;
    return this.bg.bgTeamByPid.get(pid) === mine;
  }

  bgTeammateOf(pid: number): number {
    const team = this.bg.bgTeamByPid.get(pid);
    if (team == null) return 0;
    for (const [candidate, candidateTeam] of this.bg.bgTeamByPid) {
      if (candidate !== pid && candidateTeam === team) return candidate;
    }
    return 0;
  }
}
