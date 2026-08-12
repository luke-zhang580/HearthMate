export interface CardVM {
  cardId: string;
  dbfId?: number;
  name: string;
  cost: number;
  rarity?: string;
  initial: number;
  remaining: number;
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
}

export interface OppVM {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: OppCardVM[];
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

export interface GameVM {
  inGame: boolean;
  turn: number;
  myTurn: boolean;
  gameType?: string;
  formatType?: string;
  myClass?: string;
  result?: string;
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
}
