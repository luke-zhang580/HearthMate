interface CardVM {
  cardId: string;
  dbfId?: number;
  name: string;
  cost: number;
  rarity?: string;
  initial: number;
  remaining: number;
}

interface CreatedCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

interface DeckVM {
  name: string;
  source: 'auto' | 'manual' | 'none';
  code?: string;
  totalRemaining: number;
  handSize: number;
  cards: CardVM[];
  createdCards: CreatedCardVM[];
}

interface OppCardVM {
  cardId: string;
  name: string;
  cost: number;
  count: number;
}

interface OppVM {
  klass?: string;
  name?: string;
  handSize: number;
  deckCount: number;
  played: OppCardVM[];
}

interface GameVM {
  inGame: boolean;
  turn: number;
  myTurn: boolean;
  gameType?: string;
  formatType?: string;
  myClass?: string;
  result?: string;
}

interface AppSettings {
  lang: 'zh-CN' | 'en-US';
  overlayEnabled: boolean;
  overlayPreview: boolean;
  overlayScale: number;
  overlayOpacity: number;
  clickThroughLocked: boolean;
  showOpponentPanel: boolean;
  autoDetectDeck: boolean;
  hsPath: string;
  overlayPosDeck: { x: number; y: number };
  overlayPosOpp: { x: number; y: number };
  overlaySizeDeck: { w: number; h: number };
  overlaySizeOpp: { w: number; h: number };
}

interface SecretCardVM {
  cardId: string;
  name: string;
  cost: number;
  possible: boolean;
}

interface SecretVM {
  count: number;
  candidates: SecretCardVM[];
}

interface CardLiteVM {
  cardId: string;
  name: string;
  cost: number;
  type?: string;
  rarity?: string;
}

interface CardDetailVM {
  card: CardLiteVM | null;
  related: CardLiteVM[];
}

interface MatchRecord {
  ts: number;
  gameType?: string;
  formatType?: string;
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

interface AppState {
  lang: string;
  i18n: Record<string, string>;
  settings: AppSettings;
  hs: {
    hsPath?: string;
    logsDir?: string;
    scene?: string;
    processRunning: boolean;
    logConfigChanged?: boolean;
  };
  cardsDb: {
    status: 'idle' | 'downloading' | 'ready' | 'error';
    locale: string;
    count: number;
    error?: string;
  };
  deck: DeckVM | null;
  opp: OppVM;
  game: GameVM;
  secrets: SecretVM | null;
}

interface Window {
  api: {
    getState(): Promise<AppState>;
    onState(cb: (s: AppState) => void): void;
    setLang(lang: string): Promise<void>;
    setSetting(patch: Partial<AppSettings>): Promise<void>;
    importDeck(text: string): Promise<{ ok: boolean; error: string | null }>;
    clearDeck(): Promise<void>;
    refreshCards(): Promise<void>;
    getMatches(): Promise<MatchRecord[]>;
    overlaySetIgnore(ignore: boolean): Promise<void>;
    openLogsDir(): Promise<void>;
    getCardDetails(cardId: string): Promise<CardDetailVM>;
    toggleSecret(cardId: string): Promise<void>;
  };
}
