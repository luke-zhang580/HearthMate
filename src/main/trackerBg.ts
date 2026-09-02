/**
 * 战棋会话操作：读写 Tracker 的 bg/cs 会话块，不持有自己的对局状态。
 */
import {
  FULL_BASIC_ITERS,
  getBgDamageCap,
  simulateBattle,
  summarizeSimResult,
  type SimMinion,
} from './bgSim';
import { isBgSimProSupportedAnomaly, simulateBattlePro, type SimSideExtras } from './bgSimPro';
import { compareCardName } from './collate';
import type { CardsDb } from './cards';
import { bgPoolBaseId, bgPoolRemaining, bgPoolCopiesForTier } from './hs/specialCounters';
import type { PowerEvent } from './hs/powerLog';
import { racesToValidTribes } from './bgTribes';
import { snapshotBgHp } from './arenaSeason';
import type { BgSession, ConstructedSession } from './gameSession';
import type { AppSettings, BgBoardCardVM, BgHeroVM, BgPoolVM, BgSimResultVM, BgVM } from './types';
import {
  BG_BOARDS_MAX,
  bgTagEffectiveHealth,
  type BgBoardSnap,
  type BgHeroEntry,
} from './trackerModel';
import { isBgAnomalyCard, isBgTrinketCard } from './trackerModel';

/** 随从附魔 cardId 上限：防快照膨胀；与 sanitize / 引擎侧 8 条对齐 */
export const MAX_BG_ENCHANT_IDS = 8;

/**
 * 从通用 ATTACHED 表收集挂在某随从上的附魔 cardId。
 * enchParent/enchCards 由 trackerCs 的 zone/ATTACHED 路径维护（战棋不提前 return），
 * 磁力/临时亡语等靠这些 cardId 进 pro 引擎 enchantments。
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
  private get catchup() {
    return this.host.catchup;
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
    seenSig: string;
    vm: BgPoolVM;
  } | null = null;

  /**
   * 场+手「差一张三连」：非金色 MINION、同 cardId 恰好 2 只。
   * 不含商店（SETASIDE 混杂）；整场战斗冻结，避免 PLAY 克隆/阵亡搅乱。
   */
  refreshBgTriplesNear(): void {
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
    const enchants = collectEnchantCardIds(this.cs.enchParent, this.cs.enchCards, entityId);
    if (enchants) card.enchantCardIds = enchants;
    return card;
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
    if (!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO')) return;
    this.bg.bgDuoCombatBoards.clear();
    if (this.bg.myCombatBoard) {
      this.bg.bgDuoCombatBoards.set(this.cs.myPlayerId, {
        turn: this.bg.myCombatBoard.turn,
        cards: this.bg.myCombatBoard.cards.map((card) => ({ ...card })),
      });
    }
    const oppPid =
      this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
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

  bgEffectiveHealthForPlayer(playerId: number): number | undefined {
    const eid = this.bg.bgPlayerHero.get(playerId);
    const h = eid ? this.bg.heroesBg.get(eid) : undefined;
    if (!h) return undefined;
    return bgTagEffectiveHealth(h.health, h.damage, h.armor, h.healthKnown);
  }

  bgDamageCapContext(): { currentTurn: number; numberOfPlayersAlive: number } | undefined {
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

  cardToSim(c: BgBoardCardVM): SimMinion {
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
    if (c.enchantCardIds?.length) s.enchantCardIds = c.enchantCardIds.slice(0, MAX_BG_ENCHANT_IDS);
    return s;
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
    if (hero?.healthKnown && hero.health - hero.damage + hero.armor <= 0) return [];
    return null;
  }

  bgDuoTeams(oppPid: number): {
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

  completeFrozenDuoTeamBoards(): void {
    if (!this.bg.bgBoardFrozen) return;
    const oppPid =
      this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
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

  bgCombatHasKnownTrinket(oppPid: number, isDuo: boolean): boolean {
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
      for (const [, cardId] of this.cs.myHand) {
        if (!cardId) continue;
        const card = this.cardsDb.get(cardId);
        if (!card) continue;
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
    return out.heroPower || out.questRewards || out.hand || out.bloodGem ? out : undefined;
  }

  refreshBgSim(): void {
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
    const oppPid =
      this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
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
    // 空集合=未知，不传空数组（引擎空数组与全落同义，避免误读成「无部落」）
    const validTribes = racesToValidTribes(this.bg.bgAvailableRaces);
    // D5：英雄技能/任务奖励/手牌/血宝石增强输入（缺省 = 与旧输入完全一致）
    const myExtras = this.bgSimExtrasFor(this.cs.myPlayerId, true);
    const oppExtras = oppPid ? this.bgSimExtrasFor(oppPid, false) : undefined;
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
        this.bg.bgSimResult = {
          ...summarizeSimResult(fullBasic, knownHealth),
          trinketsUnknown: true,
        };
        this.onChange();
        return;
      }
      this.bg.bgSimResult = { ...summarizeSimResult(pro, knownHealth), trinketsUnknown: true };
      this.onChange();
    });
  }

  noteBgPoolSeen(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (!ev.cardId || this.cs.bgPoolCounted.has(ev.entityId)) return;
    if (this.isBgBobController(ev.controller)) return;
    const explicitType = ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined;
    const card = this.cardsDb.get(ev.cardId);
    const isMinion = explicitType
      ? explicitType === 'MINION'
      : !card?.type || card.type === 'MINION';
    if (!isMinion) return;
    this.cs.bgPoolCounted.add(ev.entityId);
    const base = bgPoolBaseId(ev.cardId);
    const golden = this.bg.bgPremiumEntities.has(ev.entityId) || /_G$/i.test(ev.cardId);
    const n = golden ? 3 : 1;
    this.cs.bgPoolSeen.set(base, (this.cs.bgPoolSeen.get(base) ?? 0) + n);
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

  noteBgHpCurve(): void {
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

  trackBgZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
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

  noteBgDarkGift(cardId: string): void {
    if (!/^BG36_MidGameEffect_.*e\d*$/i.test(cardId)) return;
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
      if (h.playerId > 0 && h.playerId === this.bg.bgLastCombatOppPid)
        vm.isLastCombatOpponent = true;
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
      const hpow = this.bg.bgHeroPowerByPid.get(h.playerId);
      if (hpow) vm.heroPowerCardId = hpow.cardId;
      const quests = this.bgQuestRewardsForPid(h.playerId);
      if (quests.length) vm.questRewards = quests;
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
    const isDuo = !!this.cs.meta.gameType?.includes('BATTLEGROUNDS_DUO');
    const simOppPid =
      this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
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
      const oppPid =
        this.bg.bgBoardOwnerPid || this.bg.bgNextOppPid || this.bg.bgLastCombatOppPid || 0;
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
    if (this.bg.bgTriplesNear.length)
      out.triplesNear = this.bg.bgTriplesNear.map((x) => ({ ...x }));
    return out;
  }

  bgPoolVM(): BgPoolVM | null {
    if (!this.bg.bgMode) {
      this.bgPoolCache = null;
      return null;
    }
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
          const copies = bgPoolCopiesForTier(tier);
          return {
            cardId: c.id,
            name: c.name,
            races: c.races ?? [],
            ...(seen > 0
              ? { seen, remaining: bgPoolRemaining(seen, copies) }
              : { remaining: copies }),
          };
        }),
      }));
    const vm: BgPoolVM = { tiers };
    this.bgPoolCache = { byTier, seenSig, vm };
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
