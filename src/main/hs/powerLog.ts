/**
 * Power.log 解析器：把炉石输出的 GameState.DebugPrintPower() 日志流
 * 还原成实体(entity)/标签(tag)状态机，并对外发出语义化事件。
 * 参考 HearthSim 社区（HDT / Firestone）对该日志格式的公开研究。
 */

export type PowerEvent =
  | { type: 'gameStart' }
  | { type: 'gameMeta'; buildNumber?: number; gameType?: string; formatType?: string; scenarioId?: number }
  | { type: 'localPlayer'; playerId: number; name?: string }
  | { type: 'turn'; turn: number; currentPlayerId: number }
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
      /** 创建者卡牌 dbfId（CREATOR_DBID 标签） */
      creatorDbfId?: number;
      /** 创建者卡牌 id（由 CREATOR 实体标签解析） */
      creatorCardId?: string;
    }
  | { type: 'counts'; hand: Record<number, number>; deck: Record<number, number> }
  | { type: 'hero'; playerId: number; heroCardId: string }
  | {
      type: 'attack';
      attackerController: number;
      attackerIsHero: boolean;
      targetController: number;
      targetIsHero: boolean;
    }
  | { type: 'fatigue'; playerId: number; value: number }
  | {
      type: 'entityTag';
      entityId: number;
      controller: number;
      cardId: string;
      tag: string;
      value: number;
    }
  | { type: 'gameOver'; result: string; turns: number; myName?: string; oppName?: string };

interface HsEntity {
  id: number;
  cardId: string;
  tags: Map<string, string>;
}

interface PlayerSlot {
  playerId: number;
  entityId: number;
  name?: string;
}

const UNKNOWN_PLAYER = 'UNKNOWN HUMAN PLAYER';

const RE_LINE = /^[DWEI] [\d:.]+\s+(.*)$/;
const RE_POWER = /^GameState\.DebugPrintPower\(\)\s+-\s?(.*)$/;
const RE_GAME_INFO = /^GameState\.DebugPrintGame\(\)\s+-\s+(.*)$/;
const RE_GAME_ENTITY = /^GameEntity EntityID=(\d+)/;
const RE_PLAYER_ENTITY = /^Player EntityID=(\d+) PlayerID=(\d+)/;
const RE_TAG = /^tag=(\S+) value=(.+?)\s*$/;
const RE_FULL_CREATE = /^FULL_ENTITY - Creating ID=(\d+) CardID=(\S*)\s*$/;
const RE_FULL_UPDATE = /^FULL_ENTITY - Updating (.+?) CardID=(\S*)\s*$/;
const RE_SHOW = /^SHOW_ENTITY - Updating (.+?) CardID=(\S*)\s*$/;
const RE_CHANGE = /^CHANGE_ENTITY - Updating Entity=(.+?) CardID=(\S*)\s*$/;
const RE_HIDE = /^HIDE_ENTITY - Entity=(.+?) tag=(\S+) value=(\S+)/;
const RE_TAG_CHANGE = /^TAG_CHANGE Entity=(.+?) tag=(\S+) value=(\S+)/;
const RE_BLOCK_START = /^BLOCK_START BlockType=(\w+) Entity=(.+?)(?: EffectCardId=| EffectIndex=|$)/;
const RE_REF_BRACKET_ID = /\bid=(\d+)/;
const RE_REF_BRACKET_CARD = /\bcardId=(\S*?)(?:\s|\])/;
const RE_REF_BRACKET_PLAYER = /\bplayer=(\d+)/;
const RE_REF_BRACKET_ZONE = /\bzone=(\w+)/;

export class PowerLogParser {
  onEvent: (ev: PowerEvent) => void = () => {};

  private entities = new Map<number, HsEntity>();
  private players = new Map<number, PlayerSlot>(); // playerId -> slot
  private gameEntityId = 0;
  private pendingDefId: number | null = null;
  private pendingIsCreate = false;
  private pendingRevealed = false;
  /** 定义块内推迟发出的 zone 变化（等全部标签就位） */
  private pendingZone: { from: string; to: string; fromController: number } | null = null;
  /** 定义块内推迟发出的控制权变化（若同块还有 zone 变化则并入 zone 事件） */
  private pendingCtrl: { from: number; to: number } | null = null;
  private heroWanted = new Map<number, number>(); // heroEntityId -> playerId
  private heroEmitted = new Set<number>(); // playerId
  private localPlayerId = 0;
  private mulliganPhase = false;
  private setupPhase = true;
  private lastTurn = 0;
  private currentPlayerId = 0;
  private playStack: { blockType: string; entityId: number }[] = [];
  private resultsByPid = new Map<number, string>();
  private meta: { buildNumber?: number; gameType?: string; formatType?: string; scenarioId?: number } = {};
  private running = false;
  private gameOverEmitted = false;

  handleLine(raw: string): void {
    const lm = RE_LINE.exec(raw);
    if (!lm) return;
    const rest = lm[1];

    const pm = RE_POWER.exec(rest);
    if (pm) {
      this.handlePower(pm[1]);
      return;
    }
    const gm = RE_GAME_INFO.exec(rest);
    if (gm) {
      this.handleGameInfo(gm[1].trim());
      return;
    }
  }

  private handlePower(payload: string): void {
    const t = payload.trim();
    if (!t) return;

    if (t === 'CREATE_GAME') {
      this.resetGame();
      this.running = true;
      this.onEvent({ type: 'gameStart' });
      return;
    }
    if (!this.running) return;

    let m: RegExpExecArray | null;

    if ((m = RE_TAG.exec(t))) {
      // 实体定义块内部的 tag 行
      if (this.pendingDefId != null) {
        const e = this.ensureEntity(this.pendingDefId);
        this.applyTag(e, m[1], m[2], this.pendingIsCreate);
      }
      return;
    }

    if ((m = RE_GAME_ENTITY.exec(t))) {
      this.closePending();
      const id = parseInt(m[1], 10);
      this.gameEntityId = id;
      this.ensureEntity(id);
      this.pendingDefId = id;
      this.pendingIsCreate = false;
      return;
    }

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

    if ((m = RE_FULL_CREATE.exec(t))) {
      this.closePending();
      const id = parseInt(m[1], 10);
      const e = this.ensureEntity(id);
      if (m[2]) e.cardId = m[2];
      this.pendingDefId = id;
      this.pendingIsCreate = true;
      this.pendingRevealed = false;
      return;
    }

    if ((m = RE_FULL_UPDATE.exec(t)) || (m = RE_SHOW.exec(t)) || (m = RE_CHANGE.exec(t))) {
      this.closePending();
      const e = this.resolveRef(m[1].replace(/^Entity=/, ''));
      if (!e) return;
      const newCard = m[2] ?? '';
      if (newCard && e.cardId !== newCard) {
        e.cardId = newCard;
        this.pendingRevealed = true;
      }
      this.pendingDefId = e.id;
      this.pendingIsCreate = false;
      return;
    }

    if ((m = RE_HIDE.exec(t))) {
      this.closePending();
      const e = this.resolveRef(m[1]);
      if (e) this.applyTag(e, m[2], m[3], false);
      return;
    }

    if ((m = RE_TAG_CHANGE.exec(t))) {
      this.closePending();
      const ref = m[1];
      const tag = m[2];
      const value = m[3];
      if (tag === 'PLAYSTATE') {
        this.handlePlayState(ref, value);
      }
      const e = this.resolveRef(ref);
      if (e) this.applyTag(e, tag, value, false);
      return;
    }

    if ((m = RE_BLOCK_START.exec(t))) {
      this.closePending();
      const blockType = m[1];
      const actor = this.resolveRef(m[2].replace(/^Entity=/, ''));
      this.playStack.push({ blockType, entityId: actor?.id ?? 0 });
      if (blockType === 'ATTACK' && actor) {
        const tm = /\bTarget=(.+?)(?: SubOption=|$)/.exec(t);
        const tgt = tm && tm[1] !== '0' ? this.resolveRef(tm[1]) : null;
        if (tgt) {
          const isHero = (e: HsEntity) => e.cardId.startsWith('HERO_') || e.tags.get('CARDTYPE') === 'HERO';
          this.onEvent({
            type: 'attack',
            attackerController: parseInt(actor.tags.get('CONTROLLER') ?? '0', 10),
            attackerIsHero: isHero(actor),
            targetController: parseInt(tgt.tags.get('CONTROLLER') ?? '0', 10),
            targetIsHero: isHero(tgt),
          });
        }
      }
      return;
    }

    if (t === 'BLOCK_END') {
      this.closePending();
      this.playStack.pop();
      return;
    }

    // 其他行（META_DATA / SUB_SPELL / …）：关闭当前实体定义块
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
      if (name && name !== UNKNOWN_PLAYER) slot.name = name;
      this.players.set(pid, slot);
      this.tryResolveLocalFromNames();
    }
    this.onEvent({ type: 'gameMeta', ...this.meta });
  }

  private tryResolveLocalFromNames(): void {
    if (this.localPlayerId || this.players.size < 2) return;
    const named = [...this.players.values()].filter((p) => p.name);
    if (named.length === 1) {
      this.setLocalPlayer(named[0].playerId);
    }
  }

  private setLocalPlayer(playerId: number): void {
    if (this.localPlayerId) return;
    this.localPlayerId = playerId;
    this.onEvent({ type: 'localPlayer', playerId, name: this.players.get(playerId)?.name });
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
      const pm = RE_REF_BRACKET_PLAYER.exec(r);
      if (pm && !e.tags.has('CONTROLLER')) e.tags.set('CONTROLLER', pm[1]);
      const zm = RE_REF_BRACKET_ZONE.exec(r);
      if (zm && !e.tags.has('ZONE')) e.tags.set('ZONE', zm[1]);
      return e;
    }
    if (r === 'GameEntity') return this.gameEntityId ? this.ensureEntity(this.gameEntityId) : null;
    for (const p of this.players.values()) {
      if (p.name === r) return this.ensureEntity(p.entityId);
    }
    // 未知玩家名（对手名字尚未揭示时），忽略
    return null;
  }

  private applyTag(e: HsEntity, tag: string, value: string, silentZone: boolean): void {
    const old = e.tags.get(tag);
    e.tags.set(tag, value);

    switch (tag) {
      case 'ZONE':
        if (!silentZone && old !== value && old !== undefined) {
          // 实体定义/更新块（SHOW_ENTITY 等）内部：ZONE 行可能先于 CREATOR_DBID/PREMIUM
          // 等标签出现，推迟到块结束（closePending）再发出，保证事件携带完整标签
          if (this.pendingDefId === e.id) {
            if (!this.pendingZone) {
              // 移动前控制者：若本块已有控制权变化取其旧值，否则取当前值
              const fromCtrl =
                this.pendingCtrl?.from ?? parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
              this.pendingZone = { from: old, to: value, fromController: fromCtrl };
            } else {
              this.pendingZone.to = value;
            }
          } else {
            this.emitZoneChange(e, old, value);
          }
        }
        break;
      case 'CREATOR':
      case 'CREATOR_DBID': {
        // 创建者标签在实体入区之后才补到（如对手手牌的衍生牌）：
        // 定义块内的由 zone/reveal 事件自带，这里只处理块外的独立 TAG_CHANGE
        if (silentZone || this.pendingDefId === e.id || old === value) break;
        const creatorCardId =
          tag === 'CREATOR' ? this.entities.get(parseInt(value, 10))?.cardId || undefined : undefined;
        const creatorDbfId = tag === 'CREATOR_DBID' ? parseInt(value, 10) || undefined : undefined;
        if (creatorCardId || creatorDbfId) {
          this.onEvent({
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
          this.onEvent({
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
      case 'STEP':
        if (value === 'BEGIN_MULLIGAN') {
          this.setupPhase = false;
          this.mulliganPhase = true;
        } else if (this.mulliganPhase && value !== 'BEGIN_MULLIGAN') {
          this.mulliganPhase = false;
        }
        if (this.setupPhase && (value === 'MAIN_READY' || value === 'MAIN_ACTION')) {
          this.setupPhase = false;
        }
        break;
      case 'STATE':
        if (value === 'COMPLETE' && e.id === this.gameEntityId) {
          this.emitGameOver();
        }
        break;
      case 'HERO_ENTITY': {
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          const heroEid = parseInt(value, 10);
          this.heroWanted.set(heroEid, pid);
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
      case 'FATIGUE': {
        const pid = this.playerIdOfEntity(e.id);
        if (pid) {
          this.onEvent({ type: 'fatigue', playerId: pid, value: parseInt(value, 10) || 0 });
        }
        break;
      }
      case 'ZONE_POSITION': {
        // 区内位置（对手手牌标记条按实际手牌左右顺序排列需要）
        this.onEvent({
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
      case 'PLAYER_TECH_LEVEL':
      case 'NEXT_OPPONENT_PLAYER_ID':
      case 'HEALTH':
      case 'ARMOR':
      case 'DAMAGE':
      // 战棋随从战斗属性（仅 GT_BATTLEGROUNDS* 下对 MINION 发出，避免构筑对局洪水）
      case 'ATK':
      case 'TAUNT':
      case 'DIVINE_SHIELD':
      case 'POISONOUS':
      case 'VENOMOUS':
      case 'WINDFURY':
      case 'REBORN':
      case 'DEATHRATTLE': {
        const cardType = e.tags.get('CARDTYPE') ?? '';
        const isHero = cardType === 'HERO';
        const isMinion = cardType === 'MINION';
        const bg =
          this.meta.gameType === 'GT_BATTLEGROUNDS' ||
          this.meta.gameType === 'GT_BATTLEGROUNDS_FRIENDLY';

        // HEALTH/ARMOR/DAMAGE：英雄始终发出；战棋下随从也发出（战斗快照需要）
        if (tag === 'HEALTH' || tag === 'ARMOR' || tag === 'DAMAGE') {
          if (!isHero && !(bg && isMinion && tag !== 'ARMOR')) break;
        } else if (tag === 'ATK' || tag === 'TAUNT' || tag === 'DIVINE_SHIELD' ||
          tag === 'POISONOUS' || tag === 'VENOMOUS' || tag === 'WINDFURY' ||
          tag === 'REBORN' || tag === 'DEATHRATTLE') {
          // 其余战斗关键字：仅战棋 MINION
          if (!bg || !isMinion) break;
        }

        const controller = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
        this.onEvent({
          type: 'entityTag',
          entityId: e.id,
          controller,
          cardId: e.cardId,
          tag,
          value: parseInt(value, 10) || 0,
        });
        break;
      }
    }
  }

  private playerIdOfEntity(entityId: number): number {
    for (const p of this.players.values()) {
      if (p.entityId === entityId) return p.playerId;
    }
    return 0;
  }

  private closePending(): void {
    if (this.pendingDefId == null) return;
    const e = this.entities.get(this.pendingDefId);
    this.pendingDefId = null;
    if (!e) {
      this.pendingZone = null;
      this.pendingCtrl = null;
      return;
    }

    if (this.pendingIsCreate) {
      this.pendingIsCreate = false;
      const zone = e.tags.get('ZONE') ?? '';
      this.emitZoneChange(e, 'CREATED', zone);
    }
    if (this.pendingZone) {
      const z = this.pendingZone;
      this.pendingZone = null;
      this.pendingCtrl = null; // 换控信息并入 zone 事件的 fromController
      this.emitZoneChange(e, z.from, z.to, z.fromController || undefined);
    } else if (this.pendingCtrl) {
      const c = this.pendingCtrl;
      this.pendingCtrl = null;
      this.onEvent({
        type: 'controlChange',
        entityId: e.id,
        cardId: e.cardId,
        fromController: c.from,
        toController: c.to,
        zone: e.tags.get('ZONE') ?? '',
      });
      this.emitCounts();
    }
    if (this.pendingRevealed) {
      this.pendingRevealed = false;
      const controller = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
      const zone = e.tags.get('ZONE') ?? '';
      // 本地玩家判定兜底：调度阶段只有"我"的手牌会被揭示
      if (!this.localPlayerId && controller && (zone === 'HAND' || zone === 'DECK') && this.lastTurn <= 1) {
        this.setLocalPlayer(controller);
      }
      const creatorEid = parseInt(e.tags.get('CREATOR') ?? '0', 10);
      this.onEvent({
        type: 'reveal',
        entityId: e.id,
        cardId: e.cardId,
        controller,
        zone,
        premium: parseInt(e.tags.get('PREMIUM') ?? '0', 10) || 0,
        creatorDbfId: parseInt(e.tags.get('CREATOR_DBID') ?? '0', 10) || undefined,
        creatorCardId: creatorEid ? this.entities.get(creatorEid)?.cardId || undefined : undefined,
      });
    }
    // 英雄实体揭示
    const heroPid = this.heroWanted.get(e.id);
    if (heroPid && e.cardId) this.emitHero(heroPid, e.cardId);
  }

  private emitHero(playerId: number, heroCardId: string): void {
    if (this.heroEmitted.has(playerId)) return;
    this.heroEmitted.add(playerId);
    this.onEvent({ type: 'hero', playerId, heroCardId });
  }

  private emitTurn(): void {
    this.onEvent({ type: 'turn', turn: this.lastTurn, currentPlayerId: this.currentPlayerId });
  }

  private emitZoneChange(e: HsEntity, from: string, to: string, fromController?: number): void {
    const controller = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
    const beingPlayed = this.playStack.some((b) => b.blockType === 'PLAY' && b.entityId === e.id);
    // CREATOR 标签值为创建者实体 id；解析其 cardId。CREATOR_DBID 直接透传 dbfId
    let creatorCardId: string | undefined;
    const creatorRaw = e.tags.get('CREATOR');
    if (creatorRaw) {
      const creatorEid = parseInt(creatorRaw, 10);
      if (creatorEid) {
        const creator = this.entities.get(creatorEid);
        if (creator?.cardId) creatorCardId = creator.cardId;
      }
    }
    const creatorDbfId = parseInt(e.tags.get('CREATOR_DBID') ?? '0', 10) || undefined;
    this.onEvent({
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
    });
    this.emitCounts();
  }

  private emitCounts(): void {
    const hand: Record<number, number> = {};
    const deck: Record<number, number> = {};
    for (const p of this.players.values()) {
      hand[p.playerId] = 0;
      deck[p.playerId] = 0;
    }
    for (const e of this.entities.values()) {
      const zone = e.tags.get('ZONE');
      if (zone !== 'HAND' && zone !== 'DECK') continue;
      const type = e.tags.get('CARDTYPE');
      if (type === 'PLAYER' || type === 'GAME' || type === 'ENCHANTMENT') continue;
      const c = parseInt(e.tags.get('CONTROLLER') ?? '0', 10);
      if (!c) continue;
      if (zone === 'HAND') hand[c] = (hand[c] ?? 0) + 1;
      else deck[c] = (deck[c] ?? 0) + 1;
    }
    this.onEvent({ type: 'counts', hand, deck });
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
        // 未知玩家名（对手名字此前未揭示）：认领给尚无名字的非本地玩家
        for (const p of this.players.values()) {
          if (!p.name && p.playerId !== this.localPlayerId) {
            p.name = r;
            pid = p.playerId;
            break;
          }
        }
      }
    }
    if (!pid) return;
    if (value === 'CONCEDED') {
      if (!this.resultsByPid.has(pid)) this.resultsByPid.set(pid, 'CONCEDED');
      return;
    }
    this.resultsByPid.set(pid, value);
  }

  private emitGameOver(): void {
    if (this.gameOverEmitted) return;
    this.gameOverEmitted = true;
    this.running = false;

    const myName = this.localPlayerId ? this.players.get(this.localPlayerId)?.name : undefined;
    let result = 'UNKNOWN';
    const mine = this.localPlayerId ? this.resultsByPid.get(this.localPlayerId) : undefined;
    if (mine && mine !== 'PLAYING' && mine !== 'INVALID') {
      result = mine === 'CONCEDED' ? 'LOST' : mine;
    } else {
      // 反推：用对手的结果取反（对手投降/离开 = 我方胜）
      for (const [pid, v] of this.resultsByPid) {
        if (pid === this.localPlayerId) continue;
        if (v === 'WON') result = 'LOST';
        else if (v === 'LOST' || v === 'CONCEDED') result = 'WON';
        else if (v === 'TIED') result = 'TIED';
        if (result !== 'UNKNOWN') break;
      }
    }
    let oppName: string | undefined;
    for (const p of this.players.values()) {
      if (p.playerId !== this.localPlayerId && p.name) oppName = p.name;
    }
    this.onEvent({ type: 'gameOver', result, turns: this.lastTurn, myName, oppName });
  }

  private resetGame(): void {
    this.entities.clear();
    this.players.clear();
    this.gameEntityId = 0;
    this.pendingDefId = null;
    this.pendingIsCreate = false;
    this.pendingRevealed = false;
    this.pendingZone = null;
    this.pendingCtrl = null;
    this.heroWanted.clear();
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
  }
}
