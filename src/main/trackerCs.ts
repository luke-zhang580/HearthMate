/**
 * 构筑会话操作：读写 Tracker 的 cs/bg 会话块，不持有自己的对局状态。
 */
import type { CardData, CardsDb, CardPoolFormat } from './cards';
import type { PowerEvent } from './hs/powerLog';
import { oracleBaseId, oracleOf, heldOracleCap } from './hs/oracles';
import {
  cardHasMechanic,
  cardIsElemental,
  EARTHEN_GOLEM_IDS,
  PLAYER_COUNTER_TAGS,
  TREANT_TOKEN_IDS,
} from './hs/specialCounters';
import { stripSetPrefix } from '../shared/cardId.js';
import { SecretTrigger, SecretTriggerCtx, secretsEliminatedBy } from './hs/secrets';
import type { QualityStore } from './quality';
import type { BgSession, ConstructedSession, DeckKnownEntry, DeckKnownSource } from './gameSession';
import type { AppSettings, BgBoardCardVM } from './types';
import { adoptHandBuffs, applyHandAttach, clearHandBuffs, detachEnchant } from './hs/handPools';
import { applyBaconSubsetTag } from '../shared/bgTribes.js';
import {
  NON_BOARD_OCCUPANCY_TYPES,
  isHsSecretCard,
  isHsSecretZoneQuest,
  type DeckEntry,
  type DeckIndex,
  type GraveKind,
} from './trackerModel';
import type { BgOps } from './trackerBg';

/**
 * zone 事件的子步骤顺序即语义（T-10）：
 * 1. applyDeckZone —— 牌库侧扣减 / 挂账 / 销账（按移动前控制者分边）
 * 2. applyHandZone —— 离手清理（含非卡组牌打出计数采样，须在登记删除前）
 * 3. applyDestZone —— 去向方结算（我方 / 对手：已打出 / 抽牌 / 手牌登记 / 奥秘触发）
 * 4. applySecretsZone —— 奥秘区进出
 * 5. collectGrave —— 墓地收集
 * 6. trackEffectsZone —— 武器 / 任务 / 地标
 * 7. trackMinionsInPlay —— 场上随从登记最后更新：奥秘触发看到的必须是"移动前"的场面
 * 顺序回归测试见 zonePipeline.test.ts。
 */
export const ZONE_PIPELINE = [
  'applyDeckZone',
  'applyHandZone',
  'applyDestZone',
  'applySecretsZone',
  'collectGrave',
  'trackEffectsZone',
  'trackMinionsInPlay',
] as const;
/** 最近保留的发现会话数（T-14：迟到的 EntitiesChosen 按 choiceId 归因） */
const RECENT_DISCOVERS_MAX = 4;
/** 本局打出序列的保留条数（L9）：超限走环形缓冲，丢最早的一条并置 truncated */
export const MAX_PLAY_TIMELINE = 400;

/** 构筑英雄生命标签白名单：其它 tag 不得写入护甲。 */
export function constructedHeroVitalField(tag: string): 'health' | 'damage' | 'armor' | undefined {
  if (tag === 'HEALTH') return 'health';
  if (tag === 'DAMAGE') return 'damage';
  if (tag === 'ARMOR') return 'armor';
  return undefined;
}

export interface CsHost {
  cs: ConstructedSession;
  bg: BgSession;
  cardsDb: CardsDb;
  getSettings(): AppSettings;
  catchup: boolean;
  bgOps: BgOps;
  /** 我方卡组条目 + dbf 缓存的单写端（T-08） */
  deck: DeckIndex;
  quality: QualityStore;
  activeQualityKey: string;
  classOfPlayer(pid: number): string | undefined;
  resolveOppPid(candidates?: number[]): number;
  /** 先后手判定（T-19）：事件路径调用，视图函数不再写状态 */
  noteOpeningCoinPlay(): void;
}

export class CsOps {
  constructor(private readonly host: CsHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get bg() {
    return this.host.bg;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private get bgOps() {
    return this.host.bgOps;
  }
  private get deck() {
    return this.host.deck;
  }
  private get quality() {
    return this.host.quality;
  }
  private get activeQualityKey() {
    return this.host.activeQualityKey;
  }

  private classOfPlayer(pid: number) {
    return this.host.classOfPlayer(pid);
  }
  private resolveOppPid(candidates?: number[]) {
    return this.host.resolveOppPid(candidates);
  }

  /**
   * 事件分派入口：每个事件类型一个命名方法（T-10），方法体与原 switch 分支逐字相同。
   * zone 事件的七个子步骤顺序即语义，见 ZONE_PIPELINE / onZone。
   */
  handleGameEvent(ev: PowerEvent): void {
    switch (ev.type) {
      case 'zone':
        this.onZone(ev);
        break;
      case 'controlChange':
        this.onControlChange(ev);
        break;
      case 'creatorUpdate':
        this.onCreatorUpdate(ev);
        break;
      case 'entityTag':
        this.onEntityTag(ev);
        break;
      case 'fatigue':
        this.onFatigue(ev);
        break;
      case 'playerTag':
        this.onPlayerTag(ev);
        break;
      case 'discover':
        this.onDiscover(ev);
        break;
      case 'discoverEnd':
        this.onDiscoverEnd(ev);
        break;
      case 'attack':
        this.onAttack(ev);
        break;
      case 'damage':
        this.onDamage(ev);
        break;
      case 'counts':
        this.onCounts(ev);
        break;
      case 'hero':
        this.onHero(ev);
        break;
      case 'reveal':
        this.onReveal(ev);
        break;
      case 'joust':
        this.onJoust(ev);
        break;
      // 以下事件由 tracker 主体（会话 / 对局元数据 / 战绩）消费，不进构筑会话块；
      // 显式列出而非 default，让新增事件类型时由 switch-exhaustiveness-check 逼着表态（E-06）
      case 'gameStart':
      case 'gameMeta':
      case 'localPlayer':
      case 'turn':
      case 'mulligan':
      case 'playerTeam':
      case 'playerName':
      case 'gameOver':
        break;
    }
  }

  onZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    // 换牌窗只认 mulligan/STEP。zone.duringMulligan 是解析时快照，进缓冲后原样回放；
    // 若写回 game，localPlayer 迟到时会在 STEP 已关闭换牌窗之后把它重新抬成 true。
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
    // 对手手牌来源保护只对“权威快照仍在对手 HAND”有效；离手或到我手即失效。
    if (ev.to !== 'HAND' || ev.controller === this.cs.myPlayerId) {
      this.cs.reconnectOppHandReplay.delete(ev.entityId);
    }
    // 战棋会话字段只在战棋局 / GameType 尚未知时维护（T-23）：构筑热路径不写 bg.*
    if (this.bgEnvOpen()) {
      if (ev.premium > 0) this.bg.bgPremiumEntities.add(ev.entityId);
      else this.bg.bgPremiumEntities.delete(ev.entityId);
      if (this.bg.bgMode && ev.controller === this.cs.myPlayerId && ev.to === 'HAND') {
        if (ev.cardType && ev.cardType !== 'INVALID') {
          this.bg.bgHandTypes.set(ev.entityId, ev.cardType);
        }
      } else if (ev.from === 'HAND') {
        this.bg.bgHandTypes.delete(ev.entityId);
      }
    }
    // 裂魂者的敌方复制带 CREATOR/CREATOR_DBID 指向 JAIL_430：即使与卡组同名也不算卡组牌
    const azCopy = this.isAzalinaCopy(ev.creatorCardId, ev.creatorDbfId);
    // 开局发牌阶段生成的牌库不计（以卡组码为准）；
    // 例外：裂魂者的敌方复制就是在开局阶段带完整身份创建的，须计入"获得的牌"
    if (ev.setupPhase && ev.to === 'DECK' && ev.from === 'CREATED' && !azCopy) return;
    // 本局洗入牌库：任意非 DECK 区进入 DECK（含直接生成入库的炸弹/卷轴）；
    // 开局发牌、调度换回、重连合成快照不计。
    // 归边口径（T-24）：按目标牌库的控制者，而不是「谁洗的」——协同卡
    // （Knockback / Underbrush Tracker / Lie in Wait，Firestone cards-shuffled-into-deck）
    // 看的是「洗入你牌库的牌数」，对手往我牌库塞的炸弹也计入我方。
    if (
      !this.bg.bgMode &&
      ev.to === 'DECK' &&
      ev.from !== 'DECK' &&
      !ev.setupPhase &&
      !ev.duringMulligan &&
      !ev.synthesizedSnapshot &&
      ev.controller > 0
    ) {
      if (ev.controller === this.cs.myPlayerId) this.cs.myShuffled++;
      else this.cs.oppShuffled++;
    }

    // ---- ZONE_PIPELINE（顺序即语义，见文件头） ----
    this.applyDeckZone(ev, fromMine, azCopy);
    this.applyHandZone(ev, fromMine);
    if (ev.cardType === 'ENCHANTMENT' && ev.to === 'GRAVEYARD') {
      detachEnchant(this.handEnchantState(), ev.entityId);
    }
    // FULL_ENTITY 可能先发 ZONE_POSITION 再发 zone；离手/进场则丢掉站位
    if (ev.to !== 'HAND') this.cs.entityPos.delete(ev.entityId);
    this.applyDestZone(ev, mine, fromMine, azCopy);
    this.applySecretsZone(ev);
    // 墓地收集（双方）：阵亡 / 被弃 / 被磨
    if (ev.to === 'GRAVEYARD' && ev.cardId) this.collectGrave(mine, ev);
    // 场上持续物：武器 / 任务 / 地标（双方）
    this.trackEffectsZone(ev);
    // 酒馆战棋：英雄注册 + 对手阵容快照
    if (this.bg.bgMode) this.bgOps.trackBgZone(ev);
    // 环境信息：异常可能出现在 GameType 之前，故 GameType 未知时也扫；已知构筑则跳过（T-23）
    if (this.bgEnvOpen()) this.bgOps.trackBgEnvZone(ev);
    // 场上随从登记最后更新：奥秘触发（上面各分支内）看到的是"移动前"的场面
    this.trackMinionsInPlay(ev);
    // ---- pipeline 结束 ----
    if (ev.from === 'HAND') {
      this.cs.myHandEnterTurn.delete(ev.entityId);
      this.cs.entityCost.delete(ev.entityId);
    }
    // 任务进度缓存只对仍在局内的实体有意义（T-21）：离场即回收
    if (ev.to === 'GRAVEYARD' || ev.to === 'REMOVEDFROMGAME') {
      this.cs.questTagCache.delete(ev.entityId);
    }
    if (mine && ev.to === 'HAND') this.noteOpeningCoinPlayIfDue();
  }

  /** 战棋会话字段是否仍需维护：战棋局，或 GameType 尚未到达（异常可能先于 GameType） */
  private bgEnvOpen(): boolean {
    return this.bg.bgMode || !this.cs.meta.gameType;
  }

  /** 去向方结算：我方 / 对手各自一套（pipeline 第 3 步） */
  applyDestZone(
    ev: Extract<PowerEvent, { type: 'zone' }>,
    mine: boolean,
    fromMine: boolean,
    azCopy: boolean,
  ): void {
    if (mine) this.applyMyDestZone(ev, fromMine, azCopy);
    else this.applyOppDestZone(ev, fromMine);
  }

  /** 先后手只在调度窗口判定（T-19：由事件路径触发，不在视图函数里写状态） */
  private noteOpeningCoinPlayIfDue(): void {
    if (this.bg.bgMode || !this.cs.game.inGame || this.cs.game.turn > 1) return;
    this.host.noteOpeningCoinPlay();
  }

  onControlChange(ev: Extract<PowerEvent, { type: 'controlChange' }>): void {
    // 控制权变更（精神控制/偷手牌/换手牌/换库），zone 未变
    const toMe = ev.toController === this.cs.myPlayerId;
    const fromMe = ev.fromController === this.cs.myPlayerId;
    if (ev.zone === 'HAND') {
      if (toMe) {
        // 对手手牌被偷/换到我手：从对手手牌移除，计入我方"获得"
        this.cs.oppHand.delete(ev.entityId);
        this.cs.stolenHand.delete(ev.entityId);
        if (ev.cardId) this.cs.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign: false });
        this.cs.myHand.set(ev.entityId, ev.cardId);
        this.cs.myHandEnterTurn.set(ev.entityId, {
          turn: this.cs.game.turn,
          fromMulligan: false,
        });
        // 明确由另一玩家回控已证明不是 synthesized 的原我方 HAND 重放。
        if (ev.fromController > 0 && ev.fromController !== this.cs.myPlayerId) {
          this.cs.reconnectHeldReplay.delete(ev.entityId);
        }
        this.cs.reconnectOppHandReplay.delete(ev.entityId);
        // 从对方控制回到我方是新持有期；只有仍有效的 synthesized HAND 保护可幂等保留。
        this.touchHeldOracle(ev.entityId, ev.cardId, true);
      } else if (fromMe) {
        // 我的手牌被偷/换到对手手：反向登记
        this.cs.myHandGained.delete(ev.entityId);
        this.cs.myHand.delete(ev.entityId);
        this.cs.myHandCreator.delete(ev.entityId);
        this.cs.myHandEnterTurn.delete(ev.entityId);
        this.cs.reconnectHeldReplay.delete(ev.entityId);
        this.cs.reconnectOppHandReplay.delete(ev.entityId);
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
      if (!fromMe && toMe) {
        // 对手牌库的牌被永久转到我方：从对手牌库推算中扣除；
        // 同时登记为我方牌库里的生成牌（T-16）：之后抽出走 decCreatedOnly，
        // 不得扣我方卡组码里的同名条目。
        if (ev.cardId) {
          this.oppDecRemaining(ev.cardId);
          this.incCreated(ev.cardId);
        }
        this.cs.myDeckOrigin.set(ev.entityId, ev.cardId || '');
        this.cs.myDeckGenerated.add(ev.entityId);
        this.cs.myDeckDebited.delete(ev.entityId);
      } else if (fromMe && !toMe) {
        // 我方牌库的牌被永久转到对手：本人条目按离库扣一次（未扣过才扣），
        // 对手侧登记为生成牌，之后对手抽出不扣其导入卡组。
        if (ev.cardId && this.cs.myDeckOrigin.has(ev.entityId)) {
          if (!this.cs.myDeckDebited.has(ev.entityId)) {
            if (this.cs.myDeckGenerated.has(ev.entityId)) this.decCreatedOnly(ev.cardId);
            else this.decRemaining(ev.cardId);
            this.cs.myDeckDebited.add(ev.entityId);
          }
        }
        this.cs.oppDeckOrigin.set(ev.entityId, ev.cardId || '');
        this.cs.oppDeckGenerated.add(ev.entityId);
        this.cs.oppDeckDebited.delete(ev.entityId);
      }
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
              moved = this.bgOps.makeBgBoardCard(ev.entityId, mine.cardId, mine.name, mine.cost);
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
          if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) this.bgOps.attachBgBoardLive();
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
              this.bgOps.makeBgBoardCard(
                ev.entityId,
                mineBeforeMove.cardId,
                mineBeforeMove.name,
                mineBeforeMove.cost,
              ),
            );
            this.bgOps.attachBgBoardLive();
          }
        }
        if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
          this.bgOps.snapshotMyCombatBoard();
        }
        this.bgOps.refreshBgTriplesNear();
      }
    } else if (ev.zone === 'SECRET') {
      if (toMe) {
        // 奥秘被偷到我方（卡赞秘术师类）：不再是对手的活跃奥秘
        this.cs.activeSecrets.delete(ev.entityId);
        this.cs.secretCreators.delete(ev.entityId);
        this.cs.oppKnownSecrets.delete(ev.entityId);
        // 同样只收真·奥秘：偷取链路也可能搬动任务线实体
        if (this.isSecretCard(ev.cardId)) this.cs.mySecretCards.set(ev.entityId, ev.cardId);
      } else if (fromMe) {
        // 我方奥秘被偷：清幽灵条目，记入对手活跃奥秘；身份对我已知则登记 known
        this.cs.mySecretCards.delete(ev.entityId);
        this.cs.activeSecrets.set(ev.entityId, new Set());
        if (this.isSecretCard(ev.cardId)) this.cs.oppKnownSecrets.set(ev.entityId, ev.cardId);
      }
    }
  }

  onCreatorUpdate(ev: Extract<PowerEvent, { type: 'creatorUpdate' }>): void {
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
      if (this.cs.myHand.has(ev.entityId) && !this.cs.myHandCreator.has(ev.entityId)) {
        this.cs.myHandCreator.set(ev.entityId, cc);
      }
      if (this.cs.activeSecrets.has(ev.entityId) && !this.cs.secretCreators.has(ev.entityId)) {
        this.cs.secretCreators.set(ev.entityId, cc);
      }
    }
  }

  onEntityTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    if (ev.tag.startsWith('BACON_SUBSET_')) {
      applyBaconSubsetTag(this.bg.bgAvailableRaces, ev.tag, ev.value);
      return;
    }
    if (ev.tag === 'EXHAUSTED') {
      // D5：镜像英雄技能「本回合已用」（解析器只对 HERO_POWER 实体转发本 tag）
      for (const hp of this.bg.bgHeroPowerByPid.values()) {
        if (hp.entityId === ev.entityId) {
          hp.exhausted = ev.value > 0;
          break;
        }
      }
      return;
    }
    if (ev.tag === 'ZONE_POSITION') {
      if (this.bg.bgMode) {
        if (ev.value > 0) this.bg.bgPlayPos.set(ev.entityId, ev.value);
        else this.bg.bgPlayPos.delete(ev.entityId);
        if (this.bg.bgBoardCollecting && this.bg.bgBoardBuf.has(ev.entityId)) {
          this.bgOps.attachBgBoardLive();
        }
      }
      // 牌库内的位置变化（挖掘置底 / 「置于牌库顶」）：位置即情报（L4）
      if (ev.zone === 'DECK') {
        this.noteDeckPosition(ev.entityId, ev.controller, ev.value, ev.cardId);
      }
      // 场上随从的站位不入表（会每回合重排）；手牌或尚未落区的实体先记下，
      // 若随后 zone 不是 HAND 会在 zone 分支删掉。
      if (!this.cs.minionsInPlay.has(ev.entityId)) {
        this.cs.entityPos.set(ev.entityId, ev.value);
      }
      return;
    }
    if (ev.tag === 'COPIED_FROM_ENTITY_ID' || ev.tag === 'LINKED_ENTITY') {
      // 牌库里的复制牌（复制对手牌洗入等）：按源实体的已知身份反查（L3）
      if (ev.zone === 'DECK' && ev.value > 0) {
        const cardId = ev.cardId || this.knownCardIdOfEntity(ev.value);
        if (cardId) this.noteDeckKnown(ev.entityId, ev.controller, cardId, 'copied');
      }
      return;
    }
    if (ev.tag === 'PREMIUM') {
      if (ev.value > 0) this.bg.bgPremiumEntities.add(ev.entityId);
      else this.bg.bgPremiumEntities.delete(ev.entityId);
      return;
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
    if (this.bg.bgMode) this.bgOps.applyBgTag(ev);
    else if (ev.cardType === 'HERO' && constructedHeroVitalField(ev.tag)) {
      this.applyConstructedHeroTag(ev);
    }
    this.applyEffectTag(ev);
  }

  onFatigue(ev: Extract<PowerEvent, { type: 'fatigue' }>): void {
    this.cs.fatigue.set(ev.playerId, ev.value);
  }

  onPlayerTag(ev: Extract<PowerEvent, { type: 'playerTag' }>): void {
    const field = PLAYER_COUNTER_TAGS[ev.tag];
    if (field === 'corpses') this.cs.corpses.set(ev.playerId, ev.value);
    else if (field === 'corpsesSpent') this.cs.corpsesSpent.set(ev.playerId, ev.value);
    else if (field === 'excavate') this.cs.excavateTier.set(ev.playerId, ev.value);
    else if (field === 'maxResources') this.cs.maxResources.set(ev.playerId, ev.value);
    else if (field === 'overloadOwed') this.cs.overloadOwed.set(ev.playerId, ev.value);
    else if (field === 'overloadLocked') this.cs.overloadLocked.set(ev.playerId, ev.value);
    else if (field === 'overloadGame') this.cs.overloadThisGame.set(ev.playerId, ev.value);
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
  }

  onDiscover(ev: Extract<PowerEvent, { type: 'discover' }>): void {
    const session = {
      choiceId: ev.choiceId,
      playerId: ev.playerId,
      sourceCardId: ev.sourceCardId,
      cards: ev.cards.map((c) => ({ ...c })),
    };
    this.cs.discover = session;
    // 迟到的 EntitiesChosen 按 choiceId 归因（T-14）：保留最近几次会话
    this.cs.recentDiscovers.set(ev.choiceId, session);
    while (this.cs.recentDiscovers.size > RECENT_DISCOVERS_MAX) {
      const oldest = this.cs.recentDiscovers.keys().next().value;
      if (oldest === undefined) break;
      this.cs.recentDiscovers.delete(oldest);
    }
  }

  onDiscoverEnd(ev: Extract<PowerEvent, { type: 'discoverEnd' }>): void {
    // 我方发现次数：EntityChoices 来源卡带 DISCOVER 机制才计（抉择/其他三选不计；
    // 对手的发现在日志中不可见，故仅我方）。
    // choiceId 比对（T-14）：#2 面板已开、迟到的 EntitiesChosen(#1) 只结算 #1 的计数，
    // 不得关掉 #2 面板、也不得把 #1 的发现记到 #2 的来源卡上。
    const current = this.cs.discover;
    const d =
      ev.choiceId !== undefined && current?.choiceId !== ev.choiceId
        ? this.cs.recentDiscovers.get(ev.choiceId)
        : current;
    if (d && !this.bg.bgMode && (d.playerId == null || d.playerId === this.cs.myPlayerId)) {
      const src = d.sourceCardId ? this.cardsDb.getByAlias(d.sourceCardId) : undefined;
      if (cardHasMechanic(src, 'DISCOVER')) this.cs.myDiscovers++;
    }
    if (d) this.cs.recentDiscovers.delete(d.choiceId);
    if (d === current || ev.choiceId === undefined) this.cs.discover = null;
  }

  onAttack(ev: Extract<PowerEvent, { type: 'attack' }>): void {
    if (this.bg.bgMode && this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
      // 开战触发可能在 beginBgBoardSnap 后、首攻前改属性；双方都在同一冻结点重采样。
      this.bgOps.snapshotMyCombatBoard();
      this.bgOps.commitBgBoardSnap();
      this.bg.bgBoardFrozen = true;
    }
    // 本局英雄攻击次数（哮雷龙鹰 RLK_825 口径：双方独立；战棋战斗不计）
    if (!this.bg.bgMode && ev.attackerIsHero && ev.attackerController > 0) {
      if (ev.attackerController === this.cs.myPlayerId) this.cs.myHeroAttacks++;
      else this.cs.oppHeroAttacks++;
    }
    if (ev.attackerController !== this.cs.myPlayerId) {
      // 对手攻击是可确认动作边界：提交 END_MY_TURN 等多奥秘缓冲，
      // 不必等我方下一动作（否则会空过对手整回合）。
      this.beginSecretAction();
    } else if (
      ev.attackerController === this.cs.myPlayerId &&
      ev.targetController !== this.cs.myPlayerId
    ) {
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
  }

  onDamage(ev: Extract<PowerEvent, { type: 'damage' }>): void {
    // 己方回合内英雄受到的伤害（派对策划者沃娜 VAC_945 口径）：DAMAGE 增量，
    // 护甲吸收部分不计只会低估；对手侧按「非我方回合」归属。
    if (!this.bg.bgMode && ev.isHero && ev.controller > 0) {
      if (ev.controller === this.cs.myPlayerId) {
        if (this.cs.game.myTurn) this.cs.myDamageOnTurn += ev.amount;
      } else if (!this.cs.game.myTurn) {
        this.cs.oppDamageOnTurn += ev.amount;
      }
    }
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
  }

  onCounts(ev: Extract<PowerEvent, { type: 'counts' }>): void {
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
  }

  onHero(ev: Extract<PowerEvent, { type: 'hero' }>): void {
    this.cs.heroes.set(ev.playerId, ev.heroCardId);
  }

  onReveal(ev: Extract<PowerEvent, { type: 'reveal' }>): void {
    this.bgOps.noteBgDarkGift(ev.cardId);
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
    this.cs.oppKnownSecrets.delete(ev.entityId);
    // 偷取瞬间可能无 cardId，SHOW_ENTITY 后补揭示时再登记我方奥秘（只收真·奥秘，见 isSecretCard）
    if (
      ev.zone === 'SECRET' &&
      ev.controller === this.cs.myPlayerId &&
      this.isSecretCard(ev.cardId)
    ) {
      this.cs.mySecretCards.set(ev.entityId, ev.cardId);
    }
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
      const existing = this.cs.effects.get(ev.entityId);
      if (existing) existing.cardId = ev.cardId;
      if (existing?.kind === 'quest' || this.isQuestCard(ev.cardId)) {
        this.rememberQuest(ev.entityId, ev.cardId, ev.controller);
      }
    }
    if (this.bg.bgMode && ev.zone === 'PLAY' && ev.cardId) {
      // D5 采集（reveal 无 CARDTYPE，按卡库类型判定）：英雄技能揭示身份
      const revealed = this.cardsDb.get(ev.cardId);
      if (revealed?.type === 'HERO_POWER' && ev.controller) {
        this.bg.bgHeroPowerByPid.set(ev.controller, {
          cardId: ev.cardId,
          entityId: ev.entityId,
        });
      }
      const card = this.cardsDb.get(ev.cardId);
      const hero =
        card?.type === 'HERO' || this.bgOps.looksLikeBgHero(ev.cardId)
          ? this.bgOps.ensureBgHero(ev.entityId, ev.cardId, ev.controller)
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
          this.bgOps.makeBgBoardCard(
            ev.entityId,
            ev.cardId,
            card?.name ?? ev.cardId,
            card?.cost ?? 0,
          ),
        );
        if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) this.bgOps.attachBgBoardLive();
      }
      if (this.bg.bgBoardCollecting && !this.bg.bgBoardFrozen) {
        for (const board of this.bg.bgDuoBoardBuf.values()) {
          if (!board.has(ev.entityId)) continue;
          board.set(
            ev.entityId,
            this.bgOps.makeBgBoardCard(
              ev.entityId,
              ev.cardId,
              card?.name ?? ev.cardId,
              card?.cost ?? 0,
            ),
          );
        }
      }
      this.bgOps.refreshBgTriplesNear();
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
        this.noteMyHandCreator(ev.entityId, ev.creatorCardId, ev.creatorDbfId);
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
    // 牌库内揭示（探底 / 「看一眼」/ 对手侧的展示效果）：身份就此已知（L3）
    if (ev.zone === 'DECK' && ev.cardId) {
      this.noteDeckKnown(ev.entityId, ev.controller, ev.cardId, 'reveal');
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
    if (ev.controller === this.cs.myPlayerId && ev.zone === 'HAND') this.noteOpeningCoinPlayIfDue();
  }

  /**
   * 斗蛐蛐（L3）：双方各亮一张牌库牌后放回。身份就此已知、位置未知。
   * 只认仍在 DECK 区的实体——亮完即被抽走的那张会由 zone 事件自行销号。
   */
  onJoust(ev: Extract<PowerEvent, { type: 'joust' }>): void {
    if (ev.zone && ev.zone !== 'DECK') return;
    this.noteDeckKnown(ev.entityId, ev.controller, ev.cardId, 'joust');
  }

  /** 已知的实体身份：牌库知识模型 → 牌库来源表 → 手牌表（L3 的复制来源反查） */
  private knownCardIdOfEntity(entityId: number): string {
    return (
      this.cs.myDeckKnown.get(entityId)?.cardId ||
      this.cs.oppDeckKnown.get(entityId)?.cardId ||
      this.cs.myDeckOrigin.get(entityId) ||
      this.cs.oppDeckOrigin.get(entityId) ||
      this.cs.myHand.get(entityId) ||
      this.cs.oppHand.get(entityId)?.cardId ||
      ''
    );
  }

  /** 牌库已知牌的按边选表（L3/L4）；myPlayerId 未解析时按对手侧保守处理 */
  private deckKnownOf(controller: number): Map<number, DeckKnownEntry> {
    return controller === this.cs.myPlayerId ? this.cs.myDeckKnown : this.cs.oppDeckKnown;
  }

  /**
   * 记一张牌库内已知牌。同一实体可被多次证实（揭示后又被复制标记等）：
   * 保留首次来源，只补身份与位置——来源是给用户看的证据，后写的不比先写的更可信。
   */
  noteDeckKnown(
    entityId: number,
    controller: number,
    cardId: string,
    source: DeckKnownSource,
    position?: 'top' | 'bottom' | number,
  ): void {
    if (!entityId || !cardId || this.bg.bgMode) return;
    const known = this.deckKnownOf(controller);
    const prev = known.get(entityId);
    if (prev) {
      prev.cardId = cardId;
      if (position !== undefined) prev.position = position;
      return;
    }
    known.set(entityId, { cardId, source, ...(position !== undefined ? { position } : {}) });
  }

  /** 实体离开牌库（抽走 / 磨掉 / 被拉出）：知识模型只描述现在还在库里的牌 */
  private dropDeckKnown(entityId: number): void {
    this.cs.myDeckKnown.delete(entityId);
    this.cs.oppDeckKnown.delete(entityId);
  }

  /**
   * 牌库内实体的 ZONE_POSITION 变化（L4）。挖掘置底 / 「置于牌库顶」效果都表现为
   * 库内实体位置被重写；位置本身即已知信息，身份未知时也值得记（见 VM 的 '?' 槽）。
   */
  noteDeckPosition(entityId: number, controller: number, position: number, cardId = ''): void {
    if (this.bg.bgMode || position <= 0) return;
    const known = this.deckKnownOf(controller);
    // 我方牌库牌在自己的日志里本来就带 CardID：位置被效果指定的那一刻就是已知牌
    if (!known.has(entityId) && cardId) known.set(entityId, { cardId, source: 'dredge' });
    const prev = known.get(entityId);
    if (!prev) return;
    const count =
      controller === this.cs.myPlayerId ? this.cs.counts.myDeck : this.cs.counts.oppDeck;
    // 牌库顶 / 底才是情报；中间位置原样留着数字，由 UI 自行决定要不要展示
    prev.position = position === 1 ? 'top' : count > 0 && position === count ? 'bottom' : position;
    // 挖掘的身份来自同一次揭示、位置由效果指定：升级成 dredge 让 UI 能区分
    // 「我知道它在顶上」与「我只是知道它在库里」。洗入 / 复制的来源证据更强，保留原值。
    if (prev.source === 'reveal' && prev.position !== position) prev.source = 'dredge';
  }

  /* ---------------- zone 事件的行为保持拆分（对手双扣/洗回时序修复见各方法） ---------------- */

  /** 牌库侧结算：离库扣减 / 隐藏离库挂账 / 回库销账（按移动前控制者分边） */
  applyDeckZone(
    ev: Extract<PowerEvent, { type: 'zone' }>,
    fromMine: boolean,
    azCopy: boolean,
  ): void {
    if (ev.from === 'DECK' && ev.to !== 'DECK') {
      // 牌库知识模型只描述"现在还在库里"的牌（L3/L4）
      this.dropDeckKnown(ev.entityId);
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
      // 我方把牌洗进对手牌库（炸弹 / 卷轴类）：身份对我们完全已知（L3）。
      // 判据是"移动前在我这边、落到对手牌库"，而不是"谁施放的"。
      if (
        ev.cardId &&
        !ev.setupPhase &&
        !ev.synthesizedSnapshot &&
        this.cs.myPlayerId > 0 &&
        ev.controller !== this.cs.myPlayerId
      ) {
        // 从我这边过去的必定是我洗的；其余是"带着可见身份进他牌库"，按揭示记。
        const mine = (ev.fromController ?? ev.controller) === this.cs.myPlayerId;
        this.noteDeckKnown(ev.entityId, ev.controller, ev.cardId, mine ? 'shuffledByMe' : 'reveal');
      }
      // 隐藏挂账的实体又回到牌库：销账（净变化为零）。
      const pendingReturn = this.cs.pendingDeckExit.get(ev.entityId);
      this.cs.pendingDeckExit.delete(ev.entityId);
      const origins =
        ev.controller === this.cs.myPlayerId ? this.cs.myDeckOrigin : this.cs.oppDeckOrigin;
      const debited =
        ev.controller === this.cs.myPlayerId ? this.cs.myDeckDebited : this.cs.oppDeckDebited;
      const generated =
        ev.controller === this.cs.myPlayerId ? this.cs.myDeckGenerated : this.cs.oppDeckGenerated;
      const returningToSameDeck = pendingReturn?.mine === (ev.controller === this.cs.myPlayerId);
      if (returningToSameDeck) {
        // 隐藏离库（身份未知）后又回到同一副牌库：挂账证明本周期净变化为零，
        // 只补身份、不得记作生成牌。覆盖两种形态（T-17）：
        // - 重连权威快照把"隐藏离库后已回库"的同实体重放成 CREATED→DECK；
        // - 真实对局里经 HAND / PLAY 等区回库（洗回手牌类效果），此前只免疫 CREATED。
        if (ev.cardId) origins.set(ev.entityId, ev.cardId);
        debited.delete(ev.entityId);
        return;
      }
      if (
        ev.from === 'CREATED' &&
        ev.synthesizedSnapshot &&
        !ev.creatorCardId &&
        !ev.creatorDbfId &&
        !origins.has(ev.entityId)
      ) {
        // 合成快照把身份可见的原始库牌重放成 CREATED→DECK，且无 creator。
        // 不得 incCreated / generated.add；只补身份，幂等。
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

  handEnchantState(): {
    enchParent: Map<number, number>;
    enchCards: Map<number, string>;
    buffs: Map<number, Map<number, string>>;
  } {
    return {
      enchParent: this.cs.enchParent,
      enchCards: this.cs.enchCards,
      buffs: this.cs.oppHandBuffs,
    };
  }

  /** 手牌侧清理：离手时移除登记（双方） */
  applyHandZone(ev: Extract<PowerEvent, { type: 'zone' }>, fromMine: boolean): void {
    if (ev.from !== 'HAND' || ev.to === 'HAND') return;
    // 非起始卡组牌打出计数（法力巨人 / 科技恐龙口径）：登记删除前采样
    const playedNow = ev.beingPlayed || ev.to === 'PLAY' || ev.to === 'SECRET';
    if (playedNow && !this.bg.bgMode && ev.cardId) {
      if (fromMine) {
        if (this.cs.myHandGained.has(ev.entityId)) this.cs.myNotInDeckPlayed++;
      } else {
        const rec = this.cs.oppHand.get(ev.entityId);
        if (rec && (rec.origin === 'created' || !!rec.creatorCardId)) this.cs.oppNotInDeckPlayed++;
      }
    }
    if (fromMine) {
      this.cs.myHandGained.delete(ev.entityId);
      this.cs.myHand.delete(ev.entityId);
      this.cs.myHandCreator.delete(ev.entityId);
      if (!ev.beingPlayed) this.cs.heldSpellCasts.delete(ev.entityId);
    } else {
      if (ev.duringMulligan && ev.to === 'DECK') this.cs.mulliganCount++;
      this.cs.oppHand.delete(ev.entityId);
      // 离开对手手牌即不再是"被偷在手"（T-21：stolenHand 此前无删除）
      this.cs.stolenHand.delete(ev.entityId);
      clearHandBuffs({ buffs: this.cs.oppHandBuffs }, ev.entityId);
    }
  }

  /** 去向方为我时的结算（洗回/抽牌/手牌登记/已打出/亡随从） */
  applyMyDestZone(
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
      this.noteMyHandCreator(ev.entityId, ev.creatorCardId, ev.creatorDbfId);
      // 从非 HAND 区入手 = 新持有期（打出后闪现回手须清空上一期法术）；SHOW_ENTITY 不走这里
      this.touchHeldOracle(ev.entityId, ev.cardId, ev.from !== 'HAND');
    }
    // 我方手牌"获得"跟踪：非本人牌库抽牌入手（发现/偷取/复制/从对手牌库拉取），
    // 以及从本人牌库抽到但不在卡组码内的牌；裂魂者复制在起手/调度阶段也标记。
    // 合成重连快照（T-01）：整手牌被重放成 CREATED→HAND，身份未知——快照期不凭 CREATED
    // 标 gained（否则打出即 myNotInDeckPlayed++），只按断线前的快照原样恢复；
    // 裂魂者复制带 creator 证据，仍照常标记。
    if (ev.to === 'HAND' && ev.cardId && ev.synthesizedSnapshot && !azCopy) {
      const replayed = this.cs.reconnectMyHandGainedReplay.get(ev.entityId);
      if (replayed) {
        this.cs.reconnectMyHandGainedReplay.delete(ev.entityId);
        this.cs.myHandGained.set(ev.entityId, { cardId: ev.cardId, foreign: replayed.foreign });
      }
    } else if (
      ev.to === 'HAND' &&
      ev.cardId &&
      (azCopy || (!ev.setupPhase && !ev.duringMulligan))
    ) {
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
        if (type === 'SPELL') this.cs.mySpellMana += this.spellManaSpent(ev.entityId, card);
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
  applyOppDestZone(ev: Extract<PowerEvent, { type: 'zone' }>, fromMine: boolean): void {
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
        this.cs.oppPremium.set(
          ev.cardId,
          Math.max(this.cs.oppPremium.get(ev.cardId) ?? 0, ev.premium),
        );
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
        // 对手出牌是可确认动作边界：提交上一拍（含 END_MY_TURN）的多奥秘缓冲。
        this.beginSecretAction();
        this.cs.oppCardsPlayedThisTurn++;
        this.noteDragonPlayed(ev.cardId, false);
        this.noteSpellOrElemental(card, false);
        this.noteClassPlayed(ev.cardId, false);
        if (card?.type === 'SPELL') this.cs.oppSpellMana += this.spellManaSpent(ev.entityId, card);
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
      const replayed = this.cs.reconnectOppHandReplay.get(ev.entityId);
      if (replayed) {
        // 合成重放 CREATED→HAND 会误判 created：快照字段为准，仅补快照缺失的身份
        this.cs.reconnectOppHandReplay.delete(ev.entityId);
        const rec = { ...replayed };
        if (!rec.cardId && ev.cardId) rec.cardId = ev.cardId;
        if (!rec.creatorCardId && ev.creatorCardId) rec.creatorCardId = ev.creatorCardId;
        this.cs.oppHand.set(ev.entityId, rec);
      } else {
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
      }
      adoptHandBuffs(this.handEnchantState(), ev.entityId);
    }
  }

  /**
   * 真·奥秘：SPELL + SECRET，且不是任务。查不到不当奥秘——
   * 风暴城任务线阶段在 HSJSON 经常无 QUEST/SECRET，旧「缺卡就收下」会把「发现虚空碎片」收成我方奥秘。
   */
  private isSecretCard(cardId: string | undefined): boolean {
    if (!cardId) return false;
    return isHsSecretCard(this.cardsDb.getByAlias(cardId));
  }

  private isQuestCard(cardId: string | undefined): boolean {
    if (!cardId) return false;
    return isHsSecretZoneQuest(this.cardsDb.getByAlias(cardId));
  }

  /** 登记 SECRET 区任务，并清掉误收成奥秘的幽灵条目。 */
  private rememberQuest(entityId: number, cardId: string | undefined, controller: number): void {
    const cached = this.cs.questTagCache.get(entityId);
    const existing = this.cs.effects.get(entityId);
    let confirmed = false;
    if (existing?.kind === 'quest') {
      if (cardId) existing.cardId = cardId;
      if (controller > 0) existing.controller = controller;
      if (cached?.progress != null) existing.progress = cached.progress;
      if (cached?.total != null) existing.total = cached.total;
      confirmed = true;
    } else if (!existing && controller > 0 && this.isQuestCard(cardId)) {
      this.cs.effects.set(entityId, {
        entityId,
        cardId: cardId ?? '',
        controller,
        kind: 'quest',
        progress: cached?.progress,
        total: cached?.total,
      });
      confirmed = true;
    }
    if (!confirmed) return;
    this.cs.mySecretCards.delete(entityId);
    this.cs.activeSecrets.delete(entityId);
    this.cs.secretCreators.delete(entityId);
    this.cs.oppKnownSecrets.delete(entityId);
  }

  /** 奥秘区跟踪：对手盖下隐藏奥秘 / 奥秘离区 */
  applySecretsZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (
      ev.to === 'SECRET' &&
      ev.controller === this.cs.myPlayerId &&
      this.isSecretCard(ev.cardId)
    ) {
      this.cs.mySecretCards.set(ev.entityId, ev.cardId);
    } else if (ev.to === 'SECRET' && !ev.cardId && ev.controller === this.cs.myPlayerId) {
      // 我方奥秘 SHOW_ENTITY 迟到（T-15）：身份等 reveal 补登记，绝不进对手 activeSecrets
    } else if (ev.to === 'SECRET' && !ev.cardId) {
      // 对手侧盖下时无身份，只能先按奥秘收着；一旦 SHOW_ENTITY 揭示成任务，
      // 上面的揭示分支会把它从 activeSecrets 里删掉（那条本就无条件 delete）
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
      this.cs.oppKnownSecrets.delete(ev.entityId);
      this.cs.mySecretCards.delete(ev.entityId);
    }
  }

  /** 维护场上随从登记（奥秘条件 + 入场序）；MINION 进随从表，已知非占格类型不进未知项 */
  trackMinionsInPlay(ev: Extract<PowerEvent, { type: 'zone' }>): void {
    if (ev.to === 'PLAY') {
      const card = ev.cardId ? this.cardsDb.get(ev.cardId) : undefined;
      const type =
        card?.type || (ev.cardType && ev.cardType !== 'INVALID' ? ev.cardType : undefined);
      if (type === 'MINION') {
        const prev = this.cs.minionsInPlay.get(ev.entityId);
        // 首次进场（打出或召唤）才计入种族/衍生物入场计数；重连快照与开局不计
        if (!prev && !this.bg.bgMode && !ev.setupPhase && !ev.synthesizedSnapshot) {
          this.noteSummoned(ev.controller, ev.cardId, card);
        }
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
  secretCtx(): SecretTriggerCtx {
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
  beginSecretAction(): void {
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

  fireSecretTrigger(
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

  collectGrave(mine: boolean, ev: Extract<PowerEvent, { type: 'zone' }>): void {
    let kind: GraveKind | null = null;
    // 随从阵亡与武器从场上进墓地（被摧毁 / 替换）都记 died：武器亡语（斩星巨刃 GDB_726
    // 的圣契减费）靠这条入账（C-02）；机制池 / 阵亡计数只看随从，不受武器影响
    const fromPlayType = ev.from === 'PLAY' ? this.cardsDb.get(ev.cardId)?.type : undefined;
    if (fromPlayType === 'MINION' || fromPlayType === 'WEAPON') {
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

  /** 根据 zone 事件维护武器 / 任务 / 地标 */
  trackEffectsZone(ev: Extract<PowerEvent, { type: 'zone' }>): void {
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

    // 入场：任务进入 SECRET（含 HSJSON 未标 QUESTLINE 的风暴城任务线阶段）
    if (ev.to === 'SECRET' && this.isQuestCard(ev.cardId)) {
      this.rememberQuest(ev.entityId, ev.cardId, ev.controller);
    }
  }

  /** 应用 QUEST_PROGRESS / QUEST_PROGRESS_TOTAL / 武器耐久 / 地标冷却 */
  applyEffectTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    if (ev.tag === 'QUEST_PROGRESS' || ev.tag === 'QUEST_PROGRESS_TOTAL') {
      const cached = this.cs.questTagCache.get(ev.entityId) ?? {};
      if (ev.tag === 'QUEST_PROGRESS') cached.progress = ev.value;
      else cached.total = ev.value;
      this.cs.questTagCache.set(ev.entityId, cached);
      const existing = this.cs.effects.get(ev.entityId);
      if (existing?.kind === 'quest' || this.isQuestCard(ev.cardId)) {
        this.rememberQuest(ev.entityId, ev.cardId || undefined, ev.controller);
      }
      return;
    }
    const entry = this.cs.effects.get(ev.entityId);
    if (!entry) return;
    if (ev.tag === 'DURABILITY' && entry.kind === 'weapon') entry.durability = ev.value;
    else if (ev.tag === 'DAMAGE' && entry.kind === 'weapon') entry.damage = ev.value;
    else if (ev.tag === 'ATK' && entry.kind === 'weapon') entry.atk = ev.value;
    else if (ev.tag === 'LOCATION_ACTION_COOLDOWN' && entry.kind === 'location') {
      // 地标使用：冷却从 0（或未知）跳到 >0 视为一次使用（双方独立；战棋不计）
      if (!this.bg.bgMode && (entry.cooldown ?? 0) === 0 && ev.value > 0 && entry.controller > 0) {
        if (entry.controller === this.cs.myPlayerId) this.cs.myLocationsUsed++;
        else this.cs.oppLocationsUsed++;
      }
      entry.cooldown = ev.value;
    }
  }

  applyConstructedHeroTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
    const field = constructedHeroVitalField(ev.tag);
    if (!field) return;
    const pid = ev.controller;
    if (!pid) return;
    // 手牌/牌库/墓地英雄牌不得盖掉场上英雄；缺 zone 时信解析器已按 HERO_ENTITY 过滤。
    if (ev.zone && ev.zone !== 'PLAY') return;
    const bound = this.cs.heroEntityId.get(pid);
    if (bound != null && bound !== ev.entityId) {
      this.cs.heroEntityId.set(pid, ev.entityId);
      this.cs.heroVitals.set(pid, { damage: 0, armor: 0 });
    } else if (bound == null) {
      this.cs.heroEntityId.set(pid, ev.entityId);
    }
    let v = this.cs.heroVitals.get(pid);
    if (!v) {
      v = { damage: 0, armor: 0 };
      this.cs.heroVitals.set(pid, v);
    }
    if (field === 'health') v.health = ev.value;
    else if (field === 'damage') v.damage = ev.value;
    else v.armor = ev.value;
  }

  clearConstructedBoardCombat(entityId: number): void {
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

  applyConstructedBoardTag(ev: Extract<PowerEvent, { type: 'entityTag' }>): void {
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

  noteDragonPlayed(cardId: string, mine: boolean): void {
    if (!this.cardsDb.getByAlias(cardId)?.races?.includes('DRAGON')) return;
    if (mine) this.cs.myDragonsPlayed++;
    else this.cs.oppDragonsPlayed++;
  }

  /** 随从进场（打出或召唤）按种族/衍生物计数：龙 / 海盗 / 树人 / 土灵魔像（双方独立） */
  noteSummoned(controller: number, cardId: string, card: CardData | undefined): void {
    if (!controller) return;
    const mine = controller === this.cs.myPlayerId;
    const races = card?.races ?? [];
    if (races.includes('DRAGON')) {
      if (mine) this.cs.myDragonsSummoned++;
      else this.cs.oppDragonsSummoned++;
    }
    if (races.includes('PIRATE')) {
      if (mine) this.cs.myPiratesSummoned++;
      else this.cs.oppPiratesSummoned++;
    }
    const base = stripSetPrefix(cardId);
    if (TREANT_TOKEN_IDS.has(base)) {
      if (mine) this.cs.myTreants++;
      else this.cs.oppTreants++;
    }
    if (EARTHEN_GOLEM_IDS.has(base)) {
      if (mine) this.cs.myEarthenGolems++;
      else this.cs.oppEarthenGolems++;
    }
  }

  /**
   * 法术实际花费：手牌 COST 标签（含减费）优先，缺省卡库费用。
   * 对手手牌 COST 只在揭示定义块内出现（解析器不转发），故对手侧多为基础费用（只会高估）。
   */
  spellManaSpent(entityId: number, card: { cost?: number } | undefined): number {
    const cost = this.cs.entityCost.get(entityId) ?? card?.cost ?? 0;
    return Math.max(0, cost);
  }

  /** 我方手牌创建者登记（CREATOR 优先，CREATOR_DBID 兜底；已有登记不覆盖） */
  noteMyHandCreator(entityId: number, creatorCardId?: string, creatorDbfId?: number): void {
    if (this.cs.myHandCreator.has(entityId)) return;
    const cc =
      creatorCardId ?? (creatorDbfId ? this.cardsDb.getByDbf(creatorDbfId)?.id : undefined);
    if (cc) this.cs.myHandCreator.set(entityId, cc);
  }

  /** 本职业非中立牌打出次数（Lightray 等） */
  noteClassPlayed(cardId: string, mine: boolean): void {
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

  noteSpellOrElemental(card: { type?: string; races?: string[] } | undefined, mine: boolean): void {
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

  noteMatchPlay(side: 'me' | 'opp', cardId: string): void {
    if (this.bg.bgMode) return;
    // 环形缓冲（L9）：超长局丢最早的一条而不是从此静默停记——生成池的
    // lastPlayed / playedThisTurn 读的是最近的牌，旧口径会让它们永远停在第 400 张。
    while (this.cs.playTimeline.length >= MAX_PLAY_TIMELINE) {
      this.cs.playTimeline.shift();
      this.cs.playTimelineTruncated = true;
    }
    this.cs.playTimeline.push({
      turn: Math.max(1, this.cs.game.turn || 1),
      side,
      cardId,
      name: this.cardsDb.get(cardId)?.name ?? cardId,
    });
  }

  dbfOf(cardId: string): number | null {
    return this.deck.dbfOf(cardId, (id) => this.lookupDbfIn(id, this.deck.entries));
  }

  /** 我方卡组条目（T-08：读端显式早退，不再 `get(dbf)!`） */
  private myEntryOf(cardId: string): DeckEntry | undefined {
    return this.deck.entryOf(cardId, (id) => this.lookupDbfIn(id, this.deck.entries));
  }

  /** 对手卡组条目查找：优先 dbfId，变体按名字兜底 */
  oppDbfOf(cardId: string): number | null {
    if (!cardId || !this.cs.oppDeckImported) return null;
    const cached = this.cs.oppDbfByCardId.get(cardId);
    if (cached !== undefined) return cached;
    const found = this.lookupDbfIn(cardId, this.cs.oppEntries);
    this.cs.oppDbfByCardId.set(cardId, found);
    return found;
  }

  private oppEntryOf(cardId: string): DeckEntry | undefined {
    const dbf = this.oppDbfOf(cardId);
    return dbf == null ? undefined : this.cs.oppEntries.get(dbf);
  }

  lookupDbfIn(cardId: string, entries: Map<number, DeckEntry>): number | null {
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

  oppDecRemaining(cardId: string): void {
    const e = this.oppEntryOf(cardId);
    if (!e) return;
    if (e.remaining > 0) e.remaining--;
  }

  oppIncRemaining(cardId: string): void {
    const e = this.oppEntryOf(cardId);
    if (!e) return;
    if (e.remaining < e.initial) e.remaining++;
  }

  decRemaining(cardId: string): void {
    const e = this.myEntryOf(cardId);
    if (e && e.remaining > 0) {
      e.remaining--;
      return;
    }
    this.decCreatedOnly(cardId);
  }

  /** 只从"获得的牌"或未知桶扣（不动卡组码条目）：用于确知非卡组牌离开牌库 */
  decCreatedOnly(cardId: string): void {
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
  isAzalinaCopy(creatorCardId?: string, creatorDbfId?: number): boolean {
    const byDbf = creatorDbfId ? this.cardsDb.getByDbf(creatorDbfId)?.id : undefined;
    const id = byDbf ?? creatorCardId ?? '';
    return stripSetPrefix(id) === 'JAIL_430';
  }

  incRemaining(cardId: string): void {
    const e = this.myEntryOf(cardId);
    // 洗回不得超过卡组初始数量：溢出说明这张并非卡组原牌（同名获得牌），转记"获得"
    if (e && e.remaining < e.initial) {
      e.remaining++;
      return;
    }
    this.incCreated(cardId);
  }

  incCreated(cardId: string): void {
    const key = cardId || '?';
    this.cs.created.set(key, (this.cs.created.get(key) ?? 0) + 1);
  }

  /** 学习我方卡牌品质并持久化（金色/钻石/异画） */
  learnPremium(cardId: string, premium: number): void {
    const entry = this.myEntryOf(cardId);
    if (!entry) return;
    if ((entry.premium ?? 0) < premium) entry.premium = premium;
    this.quality.set(this.activeQualityKey, entry.dbfId, premium);
  }

  /**
   * Arena 的 Discover 池按官方规则包含 Wild；隐藏奥秘来源不明时也取该保守并集。
   * 七系列白名单只属于 draft 牌池，不能复用于生成候选。
   */
  constructedFormat(): CardPoolFormat {
    const gt = this.cs.meta.gameType ?? '';
    if (gt === 'GT_ARENA' || gt === 'GT_UNDERGROUND_ARENA') return 'wild';
    if (gt === 'GT_TAVERNBRAWL') return 'wild';
    return this.cs.game.formatType === 'FT_STANDARD' ? 'standard' : 'wild';
  }

  touchHeldOracle(entityId: number, cardId: string, resetSpells = false): void {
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

  noteOraclePlay(cardId: string, type: string | undefined, mechanics?: string[]): void {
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
}
