export interface CardVM {
  cardId: string;
  dbfId?: number;
  name: string;
  cost: number;
  rarity?: string;
  initial: number;
  remaining: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

export interface CreatedCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

export interface DeckVM {
  name: string;
  source: 'auto' | 'manual' | 'none';
  code?: string;
  totalRemaining: number;
  handSize: number;
  cards: CardVM[];
  createdCards: CreatedCardVM[];
}

export interface OppCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  /** 品质：1 金色 / 2 钻石 / 3 异画（无则普通） */
  premium?: number;
}

export interface OppHandCardVM {
  turn: number;
  origin: 'start' | 'drawn' | 'created';
  cardId?: string;
  name?: string;
  cost?: number;
  /** 生成该牌的创建者卡牌 id（来自日志 CREATOR） */
  creatorCardId?: string;
  creatorName?: string;
}

export interface OppVM {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: OppCardVM[];
  hand: OppHandCardVM[];
  mulliganCount: number;
  /** 导入的对手卡组剩余推算；未导入时为空数组 */
  deck: CardVM[];
  deckImported: boolean;
}

export interface SecretCardVM {
  cardId: string;
  name: string;
  cost: number;
  possible: boolean;
}

export interface SecretVM {
  count: number;
  candidates: SecretCardVM[];
}

export interface GraveCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
  kind: 'died' | 'discarded' | 'milled';
}

export interface GraveVM {
  mine: GraveCardVM[];
  opp: GraveCardVM[];
}

export interface CardLiteVM {
  cardId: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
}

export interface CardDetailVM {
  card: CardLiteVM | null;
  related: CardLiteVM[];
}

export interface CountersVM {
  myFatigue: number;
  oppFatigue: number;
  myMinionsDied: number;
  oppMinionsDied: number;
  mySpellSchools: { school: string; count: number }[];
  oppSpellSchools: { school: string; count: number }[];
  myCardsDrawn: number;
}

/** 场上持续物：武器 / 任务进度 / 地标 */
export interface EffectVM {
  cardId: string;
  name: string;
  cost: number;
  kind: 'weapon' | 'quest' | 'location';
  progress?: number;
  total?: number;
}

export interface EffectsVM {
  mine: EffectVM[];
  opp: EffectVM[];
}

export interface GameVM {
  inGame: boolean;
  turn: number;
  myTurn: boolean;
  gameType?: string;
  formatType?: string;
  myClass?: string;
  result?: string;
  /** 当前回合开始墙钟时间（epoch ms）；catchup / 非对局时 undefined */
  turnStartedAt?: number;
  myThinkSec: number;
  oppThinkSec: number;
}

export interface HsVM {
  hsPath?: string;
  logsDir?: string;
  scene?: string;
  processRunning: boolean;
  logConfigChanged?: boolean;
}

export interface CardsDbVM {
  status: 'idle' | 'downloading' | 'ready' | 'error';
  locale: string;
  count: number;
  error?: string;
}

export interface OverlayPos {
  x: number;
  y: number;
}

export interface OverlaySize {
  w: number;
  h: number;
}

export interface AppSettings {
  lang: 'zh-CN' | 'en-US';
  overlayEnabled: boolean;
  overlayPreview: boolean;
  overlayScale: number;
  overlayOpacity: number;
  clickThroughLocked: boolean;
  showOpponentPanel: boolean;
  autoDetectDeck: boolean;
  hsPath: string;
  overlayPosDeck: OverlayPos;
  overlayPosOpp: OverlayPos;
  overlaySizeDeck: OverlaySize;
  overlaySizeOpp: OverlaySize;
}

/** 对局中打出的牌（写入战绩时已解析好 name） */
export interface MatchPlayedCard {
  cardId: string;
  name: string;
  count: number;
}

export interface MatchRecord {
  ts: number;
  gameType?: string;
  formatType?: string;
  scenarioId?: number;
  myClass?: string;
  oppClass?: string;
  myName?: string;
  oppName?: string;
  result: string;
  turns: number;
  deckName?: string;
  deckCode?: string;
  durationSec: number;
  /** 我方本局打出的牌；旧记录可能缺失 */
  myPlayed?: MatchPlayedCard[];
  /** 对手本局打出的牌；旧记录可能缺失 */
  oppPlayed?: MatchPlayedCard[];
  /** 用户笔记（文字版战斗回顾） */
  note?: string;
}

export interface AppState {
  lang: string;
  i18n: Record<string, string>;
  settings: AppSettings;
  hs: HsVM;
  cardsDb: CardsDbVM;
  deck: DeckVM | null;
  opp: OppVM;
  game: GameVM;
  secrets: SecretVM | null;
  grave: GraveVM | null;
  counters: CountersVM | null;
  effects: EffectsVM | null;
}
