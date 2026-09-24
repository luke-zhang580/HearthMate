/**
 * IR-E2-08-r1 冒烟场景：构造起真实 Chromium 需要的 `window.__HM_SCENARIO__`。
 *
 * `state` 以 `crates/hm-core/tests/fixtures/appstate.sample.json`（契约回环测试用的同一份
 * 「每个可选字段都有值」夹具，见 `crates/hm-core/tests/contract_roundtrip.rs`）为底，只覆盖
 * 每条冒烟检查需要的少数字段，避免手抄一份容易漂移的 AppState。`i18n` 换成仓库当前的真实
 * 词典（`locales/<lang>.json`），文案与生产一致，而不是 happy-dom 夹具那种缺键显示键名。
 */
import fs from 'node:fs';
import path from 'node:path';

/** 11 个职业，跨度取够生成有代表性的战绩分布（口径同 hm-core CardClass） */
const CLASSES = [
  'MAGE',
  'WARRIOR',
  'ROGUE',
  'HUNTER',
  'PALADIN',
  'PRIEST',
  'SHAMAN',
  'WARLOCK',
  'DRUID',
  'DEMONHUNTER',
  'DEATHKNIGHT',
];

function loadJson(repoRoot, rel) {
  return JSON.parse(fs.readFileSync(path.join(repoRoot, rel), 'utf8'));
}

/** 生成战绩：MAGE 记满 ≥100 场（对应 IR-E2-02 验收标准里点名的「≥100 胜的职业桶」），
 * 其余职业各几十场，凑够 IR-E2-03 需要的可滚动行数（>150 行）。 */
function buildMatches(now) {
  const records = [];
  let ts = now - 1000 * 60 * 60 * 24 * 90; // 90 天前起
  const push = (myClass, oppClass, result, i) => {
    ts += 1000 * 60 * (37 + (i % 11)); // 局间隔错开，避免同 ts 的排序歧义
    records.push({
      ts,
      sourceKey: `smoke-${myClass}-${oppClass}-${i}`,
      gameType: 'GT_RANKED',
      formatType: 'FT_STANDARD',
      myClass,
      oppClass,
      myName: 'Player',
      oppName: `Opp${i}`,
      result,
      turns: 8 + (i % 6),
      durationSec: 300 + (i % 5) * 240,
      deckCode: undefined,
      coinPlay: i % 2 === 0 ? 'coin' : 'noCoin',
    });
  };
  // MAGE：126 胜 34 负（>100 胜，四位数字符宽度也覆盖到）——.bar-text 应显示「126-34（79%）」
  for (let i = 0; i < 126; i += 1) push('MAGE', CLASSES[i % CLASSES.length], 'WON', i);
  for (let i = 0; i < 34; i += 1) push('MAGE', CLASSES[i % CLASSES.length], 'LOST', i);
  // 其余职业各 6 胜 4 负，凑滚动行数、也让 stats-by-class 有多行可比对右缘
  for (const klass of CLASSES.slice(1)) {
    for (let i = 0; i < 6; i += 1) push(klass, 'MAGE', 'WON', i);
    for (let i = 0; i < 4; i += 1) push(klass, 'MAGE', 'LOST', i);
  }
  return records;
}

/**
 * IR-E2-08-r2：战棋单人局——36 个英雄各 2 局，名次 1..8 轮转，让「按英雄」表（#matches-bg-heroes）
 * 有 36 行、比 700 高的视口还长，滚动后表头吸顶与否才量得出来；再配 40 局构筑，战绩表照样可滚。
 */
function buildBgMatches(now) {
  const records = [];
  let ts = now - 1000 * 60 * 60 * 24 * 30;
  for (let i = 0; i < 72; i += 1) {
    ts += 1000 * 60 * (31 + (i % 7));
    const hero = String((i % 36) + 1).padStart(2, '0');
    const place = (i % 8) + 1;
    records.push({
      ts,
      sourceKey: `smoke-bg-${i}`,
      gameType: 'GT_BATTLEGROUNDS',
      formatType: 'FT_WILD',
      myName: 'Player',
      oppName: '',
      result: place <= 4 ? 'WON' : 'LOST',
      turns: 10 + (i % 6),
      durationSec: 900 + (i % 5) * 120,
      bgPlace: place,
      bgHeroCardId: `BG_SMOKE_HERO_${hero}`,
      bgHeroName: `Smoke Hero ${hero}`,
    });
  }
  for (let i = 0; i < 40; i += 1) {
    ts += 1000 * 60 * (37 + (i % 11));
    records.push({
      ts,
      sourceKey: `smoke-bg-ranked-${i}`,
      gameType: 'GT_RANKED',
      formatType: 'FT_STANDARD',
      myClass: CLASSES[i % CLASSES.length],
      oppClass: CLASSES[(i + 3) % CLASSES.length],
      myName: 'Player',
      oppName: `Opp${i}`,
      result: i % 3 === 0 ? 'LOST' : 'WON',
      turns: 8 + (i % 6),
      durationSec: 300 + (i % 5) * 240,
      coinPlay: i % 2 === 0 ? 'coin' : 'noCoin',
    });
  }
  return records;
}

/* ───────────── 悬浮层场景（IR2 r7-overlay：贴屏部件与面板的几何互避） ─────────────
   与 src/test/fixtures/overlayHost.ts 的 baseOverlayState 同构：出厂设置夹具
   （crates/hm-app/tests/fixtures/ts-default-settings.json，settings_compat.rs 锁着与 Rust 出厂值一致）
   + 只填渲染层真正读到的 VM 字段。不用 appstate.sample.json：那份「每个可选字段都有值」，
   战棋 / 选秀 / 不支持模式同时在，悬浮层会被切到别的模式。 */

/** 真实金标形态的 9 张对手手牌（D2 ovl-constructed 同源；下标 2 是生成、已预备、被增益的已揭示牌） */
function goldenOppHand() {
  const turns = [1, 3, 3, 5, 7, 9, 11, 11, 11];
  return turns.map((turn, i) => {
    const base = { turn, origin: 'drawn', pos: i + 1 };
    if (i === 2)
      return {
        ...base,
        origin: 'created',
        prepared: true,
        cardId: 'EX1_012',
        name: 'Bloodmage Thalnos',
        cost: 2,
        buffs: [{ cardId: 'EX1_009e', name: 'Enrage' }],
        turnsInHand: 3,
      };
    if (i === 4 || i === 7) return { ...base, origin: 'created', creatorCardId: 'TLC_461' };
    if (i === 6)
      return { ...base, cardId: 'EX1_287', name: 'Counterspell', cost: 3, markers: ['SECRET'] };
    return base;
  });
}

/** n 张的构筑卡组 VM（卡名 / 卡图不依赖卡库：卡图 404 时行照常排版） */
function smokeDeck(n, extra = {}) {
  const cards = Array.from({ length: n }, (_, i) => ({
    cardId: `SMOKE_${String(i).padStart(3, '0')}`,
    name: `Smoke Card ${i + 1}`,
    cost: i % 8,
    remaining: 1,
    initial: 1,
    rarity: 'COMMON',
  }));
  return {
    name: 'Smoke Deck',
    code: 'AAA',
    source: 'manual',
    unknownCount: 0,
    sideboards: [],
    createdCards: [],
    cards,
    totalRemaining: n,
    handSize: 0,
    hand: [],
    topKnown: [],
    bottomKnown: [],
    ...extra,
  };
}

function overlayBase(repoRoot, lang, i18n, settings = {}) {
  const defaults = loadJson(repoRoot, 'crates/hm-app/tests/fixtures/ts-default-settings.json');
  return {
    seq: 1,
    arenaRevision: 0,
    matchesRevision: 0,
    lang,
    i18n,
    settings: { ...defaults, lang, ...settings },
    hs: {
      processRunning: true,
      scene: 'GAMEPLAY',
      updateSourceConfigured: false,
      hsWindow: { client: {}, updatedAt: 1 },
    },
    cardsDb: {},
    deck: null,
    opp: {
      handSize: 0,
      deckCount: 30,
      played: [],
      summoned: [],
      hand: [],
      deck: [],
      mulliganCount: 0,
      deckImported: false,
      deckModelReliable: false,
    },
    game: { inGame: false },
    secrets: null,
    grave: null,
    board: null,
    counters: null,
    effects: null,
    discover: null,
    session: null,
    bg: null,
    bgPool: null,
    metaStats: null,
    metaStatsSources: null,
    metaStatsSample: false,
    cloud: null,
  };
}

const OVERLAY_GAME = {
  inGame: true,
  turn: 7,
  myTurn: true,
  myThinkSec: 0,
  oppThinkSec: 0,
  gameType: 'GT_RANKED',
  formatType: 'FT_STANDARD',
  matchStartedAt: Date.UTC(2026, 8, 24, 11, 50, 0),
};

const OVERLAY_SECRETS = {
  count: 1,
  known: [],
  candidates: [
    {
      cardId: 'EX1_287',
      name: 'Counterspell',
      cost: 3,
      possible: true,
      triggers: ['SPELL_PLAYED'],
    },
    {
      cardId: 'EX1_294',
      name: 'Mirror Entity',
      cost: 3,
      possible: true,
      triggers: ['MINION_PLAYED'],
    },
    { cardId: 'EX1_289', name: 'Ice Barrier', cost: 3, possible: true, triggers: ['ATTACK'] },
  ],
};

/** 悬浮层场景：ovl-constructed | ovl-mulligan | ovl-waiting；opts.settings 覆盖出厂设置 */
function overlayScenario(name, repoRoot, lang, i18n, settings) {
  const st = overlayBase(repoRoot, lang, i18n, settings);
  if (name === 'ovl-waiting') {
    st.hs.scene = 'HUB';
    return { label: 'overlay', state: st, matches: [], archived: [] };
  }
  st.game = { ...OVERLAY_GAME };
  st.deck = smokeDeck(30);
  st.opp = { ...st.opp, klass: 'MAGE', handSize: 9, deckCount: 17, hand: goldenOppHand() };
  st.secrets = OVERLAY_SECRETS;
  if (name === 'ovl-mulligan') {
    st.game = { ...st.game, turn: 1, myTurn: false, duringMulligan: true };
    st.opp = { ...st.opp, handSize: 3, hand: goldenOppHand().slice(0, 3) };
    st.secrets = null;
    st.deck = smokeDeck(30, {
      mulliganHand: [0, 1, 2, 3].map((i) => ({
        cardId: `SMOKE_${String(i).padStart(3, '0')}`,
        name: `Smoke Card ${i + 1}`,
        cost: i,
        pos: i + 1,
      })),
    });
  }
  return { label: 'overlay', state: st, matches: [], archived: [] };
}

/**
 * @param {string} name 场景名：modal | logconfig-error | matches-table | matches-bg | matches-export
 *   | ovl-constructed | ovl-mulligan | ovl-waiting（悬浮层，配合 openScenario 的 page: 'overlay'）
 * @param {object} opts { repoRoot, lang, settings? }（settings 只作用于悬浮层场景）
 */
export function scenario(name, opts) {
  const repoRoot = opts.repoRoot;
  const lang = opts.lang || 'zh-CN';
  if (name.startsWith('ovl-')) {
    const localeFile = lang === 'en-US' ? 'en-US.json' : 'zh-CN.json';
    const i18n = loadJson(repoRoot, path.join('locales', localeFile));
    return overlayScenario(name, repoRoot, lang, i18n, opts.settings || {});
  }
  const base = loadJson(repoRoot, 'crates/hm-core/tests/fixtures/appstate.sample.json');
  const localeFile = lang === 'en-US' ? 'en-US.json' : 'zh-CN.json';
  const i18n = loadJson(repoRoot, path.join('locales', localeFile));
  const now = Date.UTC(2026, 8, 24, 12, 0, 0);
  const state = { ...base, lang, i18n, seq: 1 };

  switch (name) {
    case 'modal':
      // IR-H-01：状态页，点侧栏版本号弹「关于」——不需要特殊 state，用 base 即可
      return { label: 'main', state, matches: [], archived: [] };
    case 'logconfig-error': {
      // IR-H-02：结论条要复述的错误足够长（含路径 + 技术串），验证不溢出卡片 / 窗口
      const longErr =
        "Configuration failed: EPERM: operation not permitted, open 'C:\\Users\\Alice\\AppData\\Local\\Blizzard\\Hearthstone\\log.config' · 2 errors in the last 5 minutes · retrying with backoff";
      return {
        label: 'main',
        state: {
          ...state,
          hs: {
            ...state.hs,
            logConfigError: longErr,
            logConfigChanged: false,
            processRunning: false,
          },
        },
        matches: [],
        archived: [],
      };
    }
    case 'matches-table':
    case 'matches-export': {
      const matches = buildMatches(now);
      const sc = { label: 'main', state, matches, archived: [] };
      if (name === 'matches-export') {
        // IR-E2-04：英文长路径（不可断行的长词），1000×700 出厂窗宽下测页头是否被撑出横向滚动
        sc.exportPath =
          'C:\\Users\\Alice\\Documents\\HearthMate\\exports\\matches-underground-arena-and-battlegrounds-duo-20260924-full.csv';
      }
      return sc;
    }
    case 'matches-bg':
      // IR-E2-08-r2：战棋「按英雄」表的表头 sticky（R5-X1 两张表都中）
      return { label: 'main', state, matches: buildBgMatches(now), archived: [] };
    default:
      throw new Error(`unknown scenario: ${name}`);
  }
}
