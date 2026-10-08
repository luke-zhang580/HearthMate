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
      coinPlay: i % 2 === 0 ? 'coin' : 'play',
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
      coinPlay: i % 2 === 0 ? 'coin' : 'play',
    });
  }
  return records;
}

const MIN = 60 * 1000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/**
 * IR2-E-01 / IR2-E-02：健康态的宿主面。夹具是「每个可选字段都有值」的契约样本，照它渲染状态页
 * 几乎每一行都是 err；这里只留健康态需要的字段（口径同审阅替身 hm-review-shots/D2/lib/scenarios.mjs
 * 的 healthyHs：炉石在跑、日志配置就绪、侧车已附加、无边框窗口在前台、云端数据刚拉取过）。
 */
function healthyHs(base, now, overrides = {}) {
  const mr = base.hs.memReader;
  return {
    appVersion: base.hs.appVersion,
    hsPath: 'C:\\Program Files (x86)\\Hearthstone',
    logsDir: 'C:\\Program Files (x86)\\Hearthstone\\Logs\\Hearthstone_2026_09_23_19_42_11',
    scene: 'HUB',
    processRunning: true,
    updateSourceConfigured: false,
    cloudStatsUpdatedAt: now - 3 * HOUR,
    cloudStatsFetchedAt: now - 18 * MIN,
    memReader: {
      attached: true,
      scene: mr.scene,
      rankDetail: mr.rankDetail,
      sidecarVersion: mr.sidecarVersion,
      sidecarImpl: mr.sidecarImpl,
      offsetsSource: mr.offsetsSource,
      offsetsSchema: mr.offsetsSchema,
      capabilities: mr.capabilities,
    },
    hsWindow: { ...base.hs.hsWindow, mode: 'borderless', foreground: true, minimized: false },
    arenaRunsTotal: 6,
    arenaSeason: {
      games: 34,
      wins: 21,
      losses: 13,
      avgWins: 4.2,
      avgScore: 56.3,
      highWins: 9,
      startTs: now - 19 * DAY,
    },
    ...overrides,
  };
}

/** 竞技场职业梯队：11 个职业（hm-core 口径：playerClass 小写、wr 为百分数），按胜率降序 */
function arenaLadder(seed) {
  return CLASSES.map((klass, i) => {
    const games = 20_000 + ((i * 7_919 + seed * 104_729) % 80_000);
    const wr = 44 + ((i * 37 + seed * 11) % 120) / 10;
    return { playerClass: klass.toLowerCase(), games, wins: Math.round((games * wr) / 100), wr };
  }).sort((a, b) => b.wr - a.wr);
}

/**
 * r13 w3-switch：WASM 主窗的状态页与侧栏胶囊读宿主算好的 `status.page` / `status.health`（hm-app
 * `status_page.rs` / `status.rs`），TS 主窗不读它们（照旧按 hs / settings 现算）。夹具 appstate.sample.json 里那两份是
 * 契约往返用的占位（文案键都是假的），状态页场景要换成与本场景一致的结论条、err 行与胶囊，WASM 主窗上的结论条
 * 断言（IR-H-02 / IR2-E-01）才量得到与 TS 主窗同一类东西。口径照宿主：
 * - 结论条：`status.hero.ok`、`status.hero.errRow`（「{row}：{reason}」）、`status.hero.errRows`（复数，「共 {n} 项错误 · …」）；
 *   err 态的修复按钮沿用夹具里那颗（只为按钮行占位）；
 * - 胶囊：`status.health.ok` / `status.health.errors`（复数，「{n} 项错误」，即结论条里那段计数）；
 * - 只下发露出的行：这里只给 err 行（断言读 `.kv.err`），短因用原文；
 * - 首启旅程卡（`status.onboarding`）去掉：宿主在旅程卡展开时不复述安装目录 / 日志配置 / 卡牌数据三行的错误。
 * `errRows`：`[行 id, 组, 行名文案键, 短因原文]`，第一条是结论条复述的那条。
 */
function wasmStatus(state, { tone, errRows = [] }) {
  const status = state.status;
  if (!status?.page || !status?.health) return state;
  const rows = errRows.map(([id, group, , reason]) => ({
    id,
    group,
    tone: 'err',
    text: { raw: reason },
    actions: [],
  }));
  const first = errRows[0];
  const vars = first ? { row: { key: first[2] }, reason: { raw: first[3] } } : undefined;
  const lead =
    tone === 'ok'
      ? { key: 'status.hero.ok' }
      : errRows.length > 1
        ? { key: 'status.hero.errRows', vars, plural: errRows.length }
        : { key: 'status.hero.errRow', vars };
  const pill =
    tone === 'ok'
      ? { key: 'status.health.ok', plural: false }
      : { key: 'status.health.errors', n: errRows.length, plural: true };
  return {
    ...state,
    status: {
      ...status,
      onboarding: undefined,
      health: {
        ...status.health,
        kind: tone,
        err: errRows.length,
        warn: 0,
        unknown: 0,
        firstErr: first ? first[0] : undefined,
        firstWarn: undefined,
        firstUnknown: undefined,
        pill,
      },
      page: {
        ...status.page,
        rows,
        hero: { tone, lead, fixes: tone === 'ok' ? [] : status.page.hero.fixes },
      },
    },
  };
}

/**
 * 出厂用户的健康态 AppState：引导已走完、不在对局、可选集成（OBS / Twitch / 浏览器源）关闭，
 * 状态页全绿，结论条是「一切正常 · 等待对局」+ 常驻三颗主动作 +「更多」（D2-30 #7）。
 */
function healthyState(base, state, lang, now) {
  const db = base.cardsDb;
  return {
    ...state,
    settings: {
      ...base.settings,
      lang,
      uiMode: 'normal',
      onboardingDone: true,
      onboardingStep: 5,
      overlayHintsSeen: 9,
      lastSeenVersion: base.hs.appVersion,
      overlayEnabled: true,
      clickThroughLocked: false,
      overlayPreview: false,
      obsEnabled: false,
      twitchEnabled: false,
      httpOverlayEnabled: false,
      memoryReaderEnabled: true,
      cloudStatsEnabled: true,
    },
    hs: healthyHs(base, now),
    cardsDb: {
      status: 'ready',
      locale: lang === 'en-US' ? 'enUS' : 'zhCN',
      count: db.count,
      source: db.source,
      build: db.build,
      firestone: db.firestone,
    },
    game: { inGame: false, turn: 0, myTurn: false, myThinkSec: 0, oppThinkSec: 0 },
    cloud: {
      ...base.cloud,
      degraded: false,
      archetypesStale: false,
      arenaClasses: { underground: arenaLadder(1), normal: arenaLadder(2) },
    },
  };
}

/**
 * IR2（r7-uicss）：模式 / 结果列最容易折行的三类行混排——地下竞技场（「Underground Arena」）、
 * 战棋（「Place #8」）、天梯，英文 1000×700 下量行高是否参差（IR2-E-24）。
 * r8-ui（NEW-ui-css-02）：每 4 行挂一条笔记，量时间格的笔记标记是否被单元格省略号吞掉。
 */
function buildMixedMatches(now) {
  const records = [];
  let ts = now - 1000 * 60 * 60 * 24 * 7;
  for (let i = 0; i < 24; i += 1) {
    ts += 1000 * 60 * (29 + (i % 9));
    const kind = i % 3;
    const note = i % 4 === 1 ? { note: `smoke note ${i}` } : {};
    if (kind === 0) {
      records.push({
        ts,
        sourceKey: `mix-bg-${i}`,
        gameType: 'GT_BATTLEGROUNDS',
        formatType: 'FT_WILD',
        myName: 'Player',
        oppName: '',
        result: i % 2 ? 'WON' : 'LOST',
        turns: 11,
        durationSec: 1100,
        bgPlace: (i % 8) + 1,
        bgHeroCardId: `BG_SMOKE_HERO_${i}`,
        bgHeroName: `Smoke Hero ${i}`,
        ...note,
      });
    } else {
      records.push({
        ts,
        sourceKey: `mix-${kind === 1 ? 'ua' : 'rk'}-${i}`,
        gameType: kind === 1 ? 'GT_UNDERGROUND_ARENA' : 'GT_RANKED',
        formatType: 'FT_STANDARD',
        myClass: CLASSES[i % CLASSES.length],
        oppClass: CLASSES[(i + 4) % CLASSES.length],
        myName: 'Player',
        oppName: `Opp${i}`,
        result: i % 2 ? 'WON' : 'LOST',
        turns: 9,
        durationSec: 480,
        coinPlay: i % 2 ? 'coin' : 'play',
        ...note,
      });
    }
  }
  return records;
}

/** IR2-E-32 / IR2-E-12：一轮已结束的 26 张选牌，含 1280 宽三列时会被截的英文长卡名 */
const ARENA_PICK_NAMES = [
  'Afflicted Devastator',
  'Ominous Nightmares',
  'Sir Finley, Sea Guide',
  'Frostbitten Freebooter',
  'Mistress of Mixtures',
  'Flame Imp',
  'Sunfury Protector',
  'Reliquary of Souls',
  'Cathedral of Atonement',
  'Nightshade Tea',
  'Brann Bronzebeard',
  'Snowfury Giant',
  'Ravenous Felhunter',
  'Crystalsmith Kangor',
  'Stormpike Quartermaster',
  'Frost Nova',
  'Arcane Intellect',
  'Nerubian Egg',
  'Tomb Warden',
  'Loatheb',
  'Devouring Ectoplasm',
  'Demolisher',
  'Infested Watcher',
  'Plague Scientist',
  'Earthen Ring Farseer',
  'Dragonbane Shot',
];

function buildArenaRuns(now) {
  return [
    {
      id: 'run-smoke-1',
      startTs: now - 1000 * 60 * 60 * 26,
      heroCardId: 'HERO_08',
      heroName: 'Jaina Proudmoore',
      picks: ARENA_PICK_NAMES.map((name, i) => ({
        cardId: `SMOKE_PICK_${i}`,
        name,
        cost: (i % 9) + 1,
        wr: 45 + (i % 13),
        n: 900 + i * 17,
        wrKind: 'deck',
        rankScore: 48 + (i % 9),
      })),
      done: true,
      mode: 'normal',
      format: 'normal',
      wins: 5,
      losses: 3,
      score: 55.2,
    },
  ];
}

/** IR2-E-43：卡组库长短名混排（含最小尺寸 820×600 中文下会把按钮挤到第二行的英文长名） */
function buildDeckLib(now) {
  const names = [
    ['冰法 · 天梯上分', 'MAGE'],
    ['Cannon Warrior (Legend #412 list, updated after patch 36.4)', 'WARRIOR'],
    ['亡语牧', 'PRIEST'],
    ['奥秘骑 — 狂野实验版（别删）', 'PALADIN'],
    ['Rogue', 'ROGUE'],
  ];
  return names.map(([name, klass], i) => ({
    id: `smoke-deck-${i}`,
    name,
    code: `AAECAf0EBsmoke${i}`,
    klass,
    tags: [],
    notes: '',
    createdAt: now - (40 - i * 5) * 86_400_000,
    updatedAt: now - (10 - i) * 86_400_000,
  }));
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
 *   | status-ok | status-err-many | arena-ladder | settings-expert | matches-fail | matches-mixed
 *   | arena-runs | decklib-long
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
        state: wasmStatus(
          {
            ...state,
            hs: {
              ...state.hs,
              logConfigError: longErr,
              logConfigChanged: false,
              processRunning: false,
            },
          },
          { tone: 'err', errRows: [['st-logconfig', 'game', 'status.logConfig', longErr]] },
        ),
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
    case 'status-ok':
      // IR2-E-01：出厂健康态的结论条——短文案 + 3 颗主动作 +「更多」
      return {
        label: 'main',
        state: wasmStatus(healthyState(base, state, lang, now), { tone: 'ok' }),
        matches: [],
        archived: [],
      };
    case 'status-err-many': {
      // IR2-E-01：故障叠满（同审阅替身 err-many）。err 行 5 条：进程检测 / 热键 / 开机自启 /
      // 战绩落库 / 存档；按优先级复述「存档」这一条（原因最长：两条存档问题 + 备份文件名），
      // 另有 warn（日志配置待重启 / 循环重启 / 原型库过期）与 unknown（本地玩家未识别）
      const healthy = healthyState(base, state, lang, now);
      const sc = {
        label: 'main',
        state: {
          ...healthy,
          hs: healthyHs(base, now, {
            logConfigChanged: true,
            processDetectionError: true,
            hotkeyRegisterError: 'Control+Shift+Alt+F12',
            autoLaunchError: 'registry write denied',
            pendingMatchWrites: { retrying: 2, failed: 1, spillError: 'EACCES: permission denied' },
            storeIssues: [
              {
                store: 'matches',
                kind: 'corrupt',
                ts: now - HOUR,
                backup: 'matches.json.corrupt-1789819200000',
                dropped: 3,
                total: 1204,
              },
              { store: 'decks', kind: 'persist-failed', ts: now - HOUR, detail: 'disk full' },
            ],
            loopHealth: {
              restarts: 3,
              loops: [
                { name: 'watcher', restarts: 2, lastTickAt: now - 5000 },
                { name: 'memory', restarts: 1 },
              ],
            },
            updateAvailable: 'v0.9.3',
            updateSourceConfigured: true,
          }),
          cloud: { ...healthy.cloud, archetypesStale: true, archetypesPatch: '36.2' },
          game: { ...healthy.game, localUnresolved: true },
        },
        matches: [],
        archived: [],
      };
      // WASM 主窗：同样复述「存档」这一条（宿主 pick_first_err 的优先级）、共 5 条 err 行
      sc.state = wasmStatus(sc.state, {
        tone: 'err',
        errRows: [
          [
            'st-store',
            'data',
            'status.storeIssue',
            'matches: corrupt, 3 / 1204 dropped (backup matches.json.corrupt-1789819200000) · decks: persist-failed (disk full)',
          ],
          ['st-process', 'game', 'status.process', 'process detection failed'],
          ['st-pending-matches', 'data', 'status.pendingMatches', 'EACCES: permission denied'],
          ['st-hotkey', 'system', 'status.hotkey', 'Control+Shift+Alt+F12'],
          ['st-autolaunch', 'system', 'status.autoLaunch', 'registry write denied'],
        ],
      });
      return sc;
    }
    case 'arena-ladder': {
      // IR2-E-02：竞技场右栏职业梯队（普通 / 地下各 11 行）。专家模式：竞技场页常驻侧栏，
      // 不依赖「有竞技场上下文才出现」的普通模式口径
      const healthy = healthyState(base, state, lang, now);
      return {
        label: 'main',
        state: { ...healthy, settings: { ...healthy.settings, uiMode: 'expert' } },
        matches: [],
        archived: [],
        arenaRuns: [],
      };
    }
    case 'settings-expert':
      // IR2-E-04 / 05 / 07 / 31：专家模式设置页（夹具里 OBS / Twitch / 浏览器源 / 提示音都关着 → 依赖行压暗）
      return {
        label: 'main',
        state: { ...state, settings: { ...state.settings, uiMode: 'expert' } },
        matches: [],
        archived: [],
      };
    case 'matches-fail':
      // IR2-E-08：战绩首页拉取失败（本地战绩库读失败），且手上没有任何记录
      return {
        label: 'main',
        state,
        matches: [],
        archived: [],
        fail: { get_match_page: 'reject' },
      };
    case 'matches-mixed':
      // IR2-E-24：地下竞技场 / 战棋 / 天梯混排
      return { label: 'main', state, matches: buildMixedMatches(now), archived: [] };
    case 'arena-runs':
      // IR2-E-12 / IR2-E-32：竞技场页（专家模式才在侧栏）
      return {
        label: 'main',
        state: { ...state, settings: { ...state.settings, uiMode: 'expert' } },
        matches: [],
        archived: [],
        arenaRuns: buildArenaRuns(now),
      };
    case 'decklib-long':
      // IR2-E-43：卡组库（专家模式才在侧栏）
      return {
        label: 'main',
        state: { ...state, settings: { ...state.settings, uiMode: 'expert' } },
        matches: [],
        archived: [],
        deckLib: buildDeckLib(now),
      };
    default:
      throw new Error(`unknown scenario: ${name}`);
  }
}
