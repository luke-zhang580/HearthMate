/**
 * 我方卡组：自动/手动卡组绑定、备牌区、品质档案套用、对局中剩余重算与 DeckVM。
 * 卡组身份字段（activeCode / activeName / activeSource / manualCode…）仍在 Tracker 上，这里只读写。
 */
import type { CardsDb } from './cards';
import { decodeDeckstring, extractDeckstring } from './deckstring';
import type { DecksLogParser } from './hs/decksLog';
import { compareCardName } from './collate';
import type { QualityStore } from './quality';
import type { ConstructedSession } from './gameSession';
import type { AppSettings, CardVM, CreatedCardVM, DeckVM, OwnHandCardVM } from './types';
import type { DeckEntry } from './trackerModel';

export interface DeckHost {
  cs: ConstructedSession;
  entries: Map<number, DeckEntry>;
  sideboards: Map<number, Map<number, number>>;
  dbfByCardId: Map<string, number | null>;
  cardsDb: CardsDb;
  decks: DecksLogParser;
  quality: QualityStore;
  activeQualityKey: string;
  activeCode: string | null;
  activeName: string;
  activeSource: 'auto' | 'manual' | 'none';
  manualCode: string | null;
  manualBaselineSeq: number;
  readonly usedQueueSeq: number;
  getSettings(): AppSettings;
  dbfOf(cardId: string): number | null;
  noteOpeningCoinPlay(): void;
  onChange(): void;
}

export class DeckOps {
  constructor(private readonly host: DeckHost) {}

  private get cs() {
    return this.host.cs;
  }
  private get entries() {
    return this.host.entries;
  }
  private get sideboards() {
    return this.host.sideboards;
  }
  private get dbfByCardId() {
    return this.host.dbfByCardId;
  }
  private get cardsDb() {
    return this.host.cardsDb;
  }
  private get decks() {
    return this.host.decks;
  }
  private get quality() {
    return this.host.quality;
  }
  private get activeQualityKey() {
    return this.host.activeQualityKey;
  }
  private set activeQualityKey(v: string) {
    this.host.activeQualityKey = v;
  }
  private get activeCode() {
    return this.host.activeCode;
  }
  private set activeCode(v: string | null) {
    this.host.activeCode = v;
  }
  private get activeName() {
    return this.host.activeName;
  }
  private set activeName(v: string) {
    this.host.activeName = v;
  }
  private get activeSource() {
    return this.host.activeSource;
  }
  private set activeSource(v: 'auto' | 'manual' | 'none') {
    this.host.activeSource = v;
  }
  private get manualCode() {
    return this.host.manualCode;
  }
  private set manualCode(v: string | null) {
    this.host.manualCode = v;
  }
  private get manualBaselineSeq() {
    return this.host.manualBaselineSeq;
  }
  private set manualBaselineSeq(v: number) {
    this.host.manualBaselineSeq = v;
  }
  private get usedQueueSeq() {
    return this.host.usedQueueSeq;
  }
  private getSettings() {
    return this.host.getSettings();
  }
  private dbfOf(cardId: string) {
    return this.host.dbfOf(cardId);
  }
  private noteOpeningCoinPlay() {
    this.host.noteOpeningCoinPlay();
  }
  private onChange() {
    this.host.onChange();
  }

  /** 自动检测候选：排队卡组与收藏编辑保存的卡组中较新者 */
  autoCandidate() {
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

  applyActiveDeck(): void {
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
  dropStaleBrawlDeck(): void {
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

  deckVM(): DeckVM | null {
    const hasLiveHand =
      this.cs.game.inGame && (this.cs.myHand.size > 0 || this.cs.mySecretCards.size > 0);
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
    cards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));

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
    createdCards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));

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
      sbCards.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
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
      list.sort((a, b) => a.cost - b.cost || compareCardName(a.name, b.name));
      if (list.length) mulliganHand = list;
    }

    let currentHand: DeckVM['hand'];
    if (this.cs.game.inGame && this.cs.game.turn > 1 && this.cs.myHand.size > 0) {
      const list: OwnHandCardVM[] = [];
      for (const [eid, cardId] of this.cs.myHand) {
        if (!cardId) continue;
        const card = this.cardsDb.get(cardId);
        const pos = this.cs.entityPos.get(eid);
        const baseCost = card?.cost;
        const cost = this.cs.entityCost.get(eid) ?? baseCost ?? 0;
        const item: OwnHandCardVM = {
          cardId,
          name: card?.name ?? cardId,
          cost,
          ...(pos != null ? { pos } : {}),
        };
        // 来源提示：获得（发现/偷取/复制/生成/卡组码外）、创建者、减费、在手回合、锻造
        if (baseCost != null && baseCost !== cost) item.baseCost = baseCost;
        if (this.cs.myHandGained.has(eid)) item.gained = true;
        const creator = this.cs.myHandCreator.get(eid);
        if (creator) {
          item.creatorCardId = creator;
          const creatorName = this.cardsDb.getByAlias(creator)?.name;
          if (creatorName) item.creatorName = creatorName;
        }
        const enter = this.cs.myHandEnterTurn.get(eid);
        const inferredTurns =
          enter && !enter.fromMulligan && this.cs.game.turn > 0 && enter.turn > 0
            ? Math.max(0, this.cs.game.turn - enter.turn)
            : 0;
        const turns = this.cs.turnsInHand.get(eid) ?? inferredTurns;
        if (turns > 0) item.turnsInHand = turns;
        if (this.cs.forgedEntities.has(eid)) item.forged = true;
        list.push(item);
      }
      list.sort(
        (a, b) =>
          (a.pos ?? 99) - (b.pos ?? 99) || a.cost - b.cost || compareCardName(a.name, b.name),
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
      totalRemaining:
        this.cs.game.inGame || this.cs.game.result ? this.cs.counts.myDeck : sumRemaining,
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
  unknownInDeckCount(): number {
    if (!this.cs.game.inGame && !this.cs.game.result) return 0;
    let known = 0;
    for (const e of this.entries.values()) known += e.remaining;
    for (const [id, n] of this.cs.created) if (id !== '?') known += n;
    return Math.max(0, this.cs.counts.myDeck - known);
  }
}
