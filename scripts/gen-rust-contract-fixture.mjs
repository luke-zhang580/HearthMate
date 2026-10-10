/**
 * 生成 hm-core 契约往返测试的 AppState 夹具
 * （`crates/hm-core/tests/fixtures/appstate.sample.json`）。
 *
 * 三段来源：
 * - `settings` 沿用夹具里已有的那一段（2026-09-22 之前由 TS `defaultSettings('en-US')` 生成；
 *   TS 主进程归档到 archive/electron-ts 后，设置默认值由 Rust `crates/hm-app/src/settings.rs`
 *   的 `AppSettings::default()` 独占，改动它时按 `cargo test -p hm-app settings` 的结果手工同步
 *   这一段，或直接用 `crates/hm-app/tests/fixtures/ts-default-settings.json` 替换），再经 `withAnchors`
 *   给像素位置补上出厂值没有的 `anchor`（饱和覆盖用）。hm-core 的 `default_settings_match_ts` 因此拿
 *   ts-default-settings.json 对照 Rust 出厂值，`sample_settings_are_defaults_plus_saturated_anchors`
 *   锁「本段 = 出厂值 + anchor」；
 * - `counters` 由生成物 `src/shared/contract/constructed.ts` 的 `CountersVM` 逐字段铺满（D-1）；
 * - 其余各 VM 手写成「每个可选字段都有值」的饱和样本。
 *
 * Rust 侧 `cargo test -p hm-core --test contract_roundtrip` 反序列化后再序列化，
 * 与本文件逐字段比对：字段名对不上会被 serde 当未知字段丢掉，比对随即变红。
 *
 * 「每个可选字段都有值」由 `cargo test -p hm-app --test ts_contract` 的
 * `appstate_sample_covers_every_contract_path` 机械核对（IR-G-11）：按生成物逐层遍历 AppState，
 * 任何一条字段路径（含数组元素 / 映射值里的嵌套字段）在夹具里一次都没出现即红——契约加了字段，
 * 要在这里补上值再重跑本脚本。
 *
 * 用法：node scripts/gen-rust-contract-fixture.mjs
 */
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const outFile = path.join(projectRoot, 'crates/hm-core/tests/fixtures/appstate.sample.json');

/**
 * 像素位置设置（`OverlayPixelPos`）的可选 `anchor`（WP-3A / D-7）：出厂值没有它，饱和样本补一个
 * （已有的不动）。键从生成物 settings.ts 里按类型取——主播遮罩两项是 `OverlayRatioPos`，没有 anchor，
 * 写进去会被 serde 丢掉、往返变红。
 */
function withAnchors(settings) {
  const text = readFileSync(path.join(projectRoot, 'src/shared/contract/settings.ts'), 'utf8');
  const pixelKeys = [...text.matchAll(/(\w+): OverlayPixelPos\b/g)].map((m) => m[1]);
  if (pixelKeys.length === 0) throw new Error('生成物 settings.ts 里找不到 OverlayPixelPos 字段');
  const out = { ...settings };
  for (const key of pixelKeys) {
    const value = out[key];
    if (!value || typeof value !== 'object' || 'anchor' in value) continue;
    out[key] = { ...value, anchor: { h: 'right', x: 0.05, y: 0.125 } };
  }
  return out;
}

/** 夹具里已有的 `settings` 段：唯一来源已是 Rust，本脚本只负责把它原样带过去 */
function existingSettings() {
  try {
    const prev = JSON.parse(readFileSync(outFile, 'utf8'));
    if (prev && typeof prev.settings === 'object' && prev.settings !== null) return prev.settings;
  } catch {
    // 落到下面的报错
  }
  console.error(
    `[gen-fixture] ${path.relative(projectRoot, outFile)} 缺少可复用的 settings 段 —— ` +
      '设置默认值现由 Rust crates/hm-app/src/settings.rs 独占，请先从那里导出一份再重跑',
  );
  process.exit(1);
}

/**
 * 从生成物 src/shared/contract/constructed.ts 里把 CountersVM 的字段铺满（D-1 起契约由 Rust 生成；
 * ts-rs 的对象形状是 `{ a: T, b?: U, }`，字段注释是块注释）。
 */
function saturatedCounters() {
  const text = readFileSync(
    path.join(projectRoot, 'src/shared/contract/constructed.ts'),
    'utf8',
  ).replace(/\/\*[\s\S]*?\*\//g, '');
  const head = 'export type CountersVM = {';
  const start = text.indexOf(head);
  if (start < 0) throw new Error('生成物里找不到 CountersVM');
  const body = text.slice(start + head.length, text.indexOf('};', start));
  const out = {};
  let n = 1;
  for (const raw of body.split(',')) {
    const m = /^\s*(\w+)\??:\s*(.+?)\s*$/.exec(raw);
    if (!m) continue;
    const [, name, type] = m;
    if (type === 'number') out[name] = n++;
    else if (type === 'boolean') out[name] = n++ % 2 === 0;
    else if (type === 'Array<string>') out[name] = ['MURLOC', 'BEAST'];
    else if (type === 'Array<SpellSchoolCountVM>')
      out[name] = [
        { school: 'FIRE', count: 2 },
        { school: 'FROST', count: 1 },
      ];
    else throw new Error(`CountersVM.${name} 的类型没见过：${type}`);
  }
  return out;
}

const cardLite = (cardId, name, cost) => ({
  cardId,
  name,
  cost,
  type: 'MINION',
  rarity: 'RARE',
  attack: 3,
  health: 4,
  mechanics: ['TAUNT', 'DEATHRATTLE'],
  pos: 2,
});

/** 状态页 / 首启文案（`UiText`）的满字段样本：嵌套的 vars / fallback / parts 各给一层 */
const UI_TEXT_FULL = {
  key: 'status.row.text',
  vars: { n: { num: 2.5 } },
  plural: 3,
  fallback: { raw: 'fallback' },
  raw: 'raw',
  parts: [{ key: 'misc.part' }],
  sepKey: 'misc.sep',
  sep: ' · ',
  format: 'clock',
  num: 1.5,
};

/**
 * 宿主皮肤 VM（`SkinVM`，WASM 批 3 w3-host-skin）的满字段样本：令牌表给两项；两份都带 `panelAlpha`
 * （非整数，免得 f64 往返写成 `1.0`）
 */
/** 卡组面板逐行口径（`CardVM` 末尾，w4-host-deckpanel O-01）：卡组 / 备牌 / 对手导入卡组的行都给满，覆盖检查逐路径记账 */
const CARD_PANEL_FIELDS = {
  drawOdds: {
    pct: '3.8%',
    within: [
      { draws: 2, pct: '7.7%' },
      { draws: 3, pct: '11.5%' },
    ],
  },
  meta: { line: UI_TEXT_FULL, note: 'cloud', sampleN: 1200 },
  linked: true,
  hidden: true,
  depleted: true,
};
/** 牌库已知牌的两段标签（`DeckKnownCardVM` 末尾） */
const KNOWN_TEXT_FIELDS = { sourceText: UI_TEXT_FULL, positionText: UI_TEXT_FULL };

const SKIN_VM_MAIN = {
  cssVars: { '--hm-base': '#151517', '--hm-accent': '#3b8de0' },
  base: 'dark',
  tileTone: 'dark',
  classScheme: 'wow',
  semanticScheme: 'default',
  // 契约 `panelAlpha` 是可选的（主窗宿主通常缺省）；路径覆盖检查按 `skin.main.*` 单独记账，这里也给满
  panelAlpha: 0.9,
};
const SKIN_VM_OVERLAY = {
  cssVars: { '--hm-surface-rgb': '15 16 22', '--hm-panel-image': 'none' },
  base: 'dark',
  tileTone: 'light',
  classScheme: 'frame',
  semanticScheme: 'deuteranopia',
  panelAlpha: 0.94,
};

const state = {
  seq: 17,
  arenaRevision: 3,
  matchesRevision: 42,
  lang: 'zh-CN',
  i18n: { 'status.title': '状态', 'deck.title': '我的卡组' },
  settings: withAnchors(existingSettings()),
  hs: {
    appVersion: '0.9.0',
    hsPath: 'C:/Hearthstone',
    logsDir: 'C:/Hearthstone/Logs',
    scene: 'GAMEPLAY',
    processRunning: true,
    processDetectionError: false,
    logConfigChanged: true,
    logConfigError: 'no log.config',
    logsSilent: true,
    hsPathRejected: 'notHs',
    logIngestError: 'catchup budget exceeded',
    // IR-E-05：日志摄入故障的结构化条目（每个可选字段都给值）
    logIngestIssues: [{ kind: 'read-failing', n: 3, file: 'Power.log', detail: 'os error 32' }],
    loopHealth: {
      restarts: 1,
      loops: [
        { name: 'StoreFlush', lastTickAt: 1758268800200, restarts: 1 },
        { name: 'DrainPersister', restarts: 0 },
      ],
    },
    updateAvailable: 'v1.2.3',
    updateCheckError: 'timeout',
    updateSourceConfigured: true,
    hotkeyRegisterError: 'Alt+H',
    // IR-E-08：每个注册失败的热键各一条；IR2-J-12：本应用内重复的带 reason / conflictsWith
    hotkeyRegisterFailures: [
      { key: 'hotkeyToggleOverlay', accel: 'Alt+H' },
      {
        key: 'hotkeyNextDeck',
        accel: 'Alt+H',
        reason: 'duplicate',
        conflictsWith: 'hotkeyToggleOverlay',
      },
    ],
    autoLaunchError: 'denied',
    pendingMatchWrites: { retrying: 2, failed: 1, spillError: 'EACCES' },
    lostMatches: { count: 1, lastAt: 1700000000000 },
    storeIssues: [
      {
        store: 'matches',
        kind: 'corrupt',
        ts: 1758268800123,
        backup: 'matches.corrupt-1.json',
        dropped: 3,
        total: 10,
        detail: 'bad json',
      },
      { store: 'arena', kind: 'read-error', ts: 1758268800124 },
    ],
    restoreNotice: {
      kind: 'deferred',
      files: 3,
      attempts: 1,
      error: 'EBUSY',
      ts: 1758268800125,
    },
    obsConnected: true,
    obsForeignRecording: false,
    obsAuthError: 'bad password',
    obsSecretIssue: 'missing',
    extraDeckWindowReady: true,
    twitchConnected: false,
    twitchAuthError: 'login failed',
    twitchSecretIssue: 'electron-ciphertext',
    obsRemoteBlocked: true,
    httpOverlayReady: true,
    httpOverlayTokenReset: false,
    cloudStatsUpdatedAt: 1758268800000,
    cloudStatsFetchedAt: 1758268800100,
    cloudStatsStaleAt: 1758268000000,
    memReader: {
      attached: true,
      scene: 1,
      rank: 'D5',
      bgRating: 8123,
      bgDuosRating: 7456,
      arenaChoices: ['CS2_029', 'CS2_032', 'EX1_050'],
      arenaPackages: [['CS2_029', 'CS2_032']],
      arenaPackagePopup: ['EX1_050'],
      error: 'read failed',
      offsetsSuspect: false,
      hoverCardId: 'CS2_029',
      bgShop: ['BG_CS2_029'],
      rankDetail: {
        standard: { league: 4, stars: 3, legend: 120, starScale: 50 },
        wild: { league: 5, stars: 2, legend: 999, starScale: 50 },
      },
      bgRaces: ['MURLOC', 'BEAST'],
      sidecarVersion: '1.0.0',
      offsetsSchema: 'unity2019-22/v2',
      capabilities: ['scene', 'rank', 'hsWindow'],
      sidecarImpl: 'rust',
      offsetsSource: 'embedded',
      arenaDeckFrameStats: { 'run:none:5': { frames: 12, firstTs: 1, lastTs: 99 } },
      accessDenied: false,
      arenaMiss: 'no-draft-scene',
    },
    hsWindow: {
      client: { x: 0, y: 0, width: 2560, height: 1440 },
      monitorWork: { x: 0, y: 0, width: 2560, height: 1392 },
      foreground: true,
      minimized: false,
      mode: 'borderless',
      dpi: 144,
      updatedAt: 1758268800123,
    },
    arenaRunsTotal: 87,
    arenaSeason: {
      games: 12,
      wins: 30,
      losses: 9,
      avgWins: 5.5,
      avgScore: 61.25,
      highWins: 10,
      startTs: 1756000000000,
      normal: { games: 7, wins: 18, losses: 6, avgWins: 5.25, highWins: 6 },
      underground: { games: 5, wins: 12, losses: 3, avgWins: 6.5, highWins: 4 },
    },
    arenaOffer: {
      cards: [
        {
          cardId: 'CS2_029',
          name: '火球术',
          cost: 4,
          wr: 56.5,
          wrKind: 'deck',
          wrTone: 'wr-high',
          n: 1200,
          pickRate: 41.2,
          pickRateHighWins: 48.1,
          pickRateImpact: 6.9,
          offeredN: 3000,
          wrLowerBound: 54.1,
          playedWr: 57.2,
          playedN: 900,
          deckImpact: 2.5,
          drawnImpact: 1.75,
          projectedDeckScore: 53.4,
          deckAdj: -0.5,
          rankScore: 88.25,
          recommended: true,
          synergies: ['spell'],
          lowData: false,
          isPackageCard: true,
          packageOf: 'EX1_050',
          packageAvg: 58.5,
          packageMin: 51.25,
          packageSize: 3,
          packageScored: 2,
          rarity: 'LEGENDARY',
        },
      ],
      source: 'memory',
      statsMode: 'underground',
      statsContext: 'mage',
      classWr: 51.5,
    },
    arenaDraftMode: 'Underground',
    cardSetsDegraded: true,
    catchup: { phase: 'replay', bytesDone: 1024, bytesTotal: 65536 },
    arenaRedraft: {
      runId: 'run-17',
      cards: [
        {
          cardId: 'CS2_029',
          name: '火球术',
          cost: 4,
          count: 1,
          score: 61.5,
          wr: 56.5,
          wrKind: 'drawn',
          n: 800,
          deckImpact: 1.5,
          lowData: false,
          replaceCount: 1,
        },
      ],
      replaceN: 5,
      statsMode: 'underground',
      statsContext: 'mage',
    },
    netHealth: { slow: true, slowSince: 1758268700000, cnFallbackError: 'HTTP 503' },
  },
  cardsDb: {
    status: 'ready',
    locale: 'zhCN',
    count: 5123,
    error: 'none',
    relatedError: { message: 'page failed', page: 3, attempts: 2 },
    firestone: { version: '14.2.1', related: 812 },
    source: 'cache',
    build: 231234,
    downloadedBytes: 1048576,
    totalBytes: 4194304,
    gameBuild: 231300,
    latestBuild: 231234,
    catchupNextAt: 1758270600000,
  },
  deck: {
    name: '奥秘法',
    source: 'auto',
    code: 'AAECAf0E',
    totalRemaining: 26,
    handSize: 4,
    cards: [
      {
        cardId: 'CS2_029',
        dbfId: 315,
        name: '火球术',
        cost: 4,
        rarity: 'COMMON',
        initial: 2,
        remaining: 1,
        premium: 1,
        // WASM 批 4（w4-host-deckpanel，O-01）：逐行口径（宿主 hm_core::deck_panel 叠）
        drawOdds: {
          pct: '3.8%',
          within: [
            { draws: 2, pct: '7.7%' },
            { draws: 3, pct: '11.5%' },
          ],
        },
        meta: { line: UI_TEXT_FULL, note: 'cloud', sampleN: 1200 },
        linked: true,
        hidden: true,
        depleted: true,
      },
    ],
    createdCards: [{ cardId: 'CS2_032', name: '暴风雪', cost: 6, count: 1 }],
    unknownCount: 1,
    sideboards: [
      {
        ownerCardId: 'ETC_080',
        ownerName: '乐队经理',
        cards: [
          {
            cardId: 'CS2_029',
            dbfId: 315,
            name: '火球术',
            cost: 4,
            rarity: 'COMMON',
            initial: 1,
            remaining: 1,
            premium: 2,
            ...CARD_PANEL_FIELDS,
          },
        ],
      },
    ],
    mulliganHand: [cardLite('CS2_029', '火球术', 4)],
    hand: [
      {
        cardId: 'CS2_029',
        name: '火球术',
        cost: 2,
        pos: 3,
        turn: 2,
        baseCost: 4,
        gained: true,
        creatorCardId: 'EX1_050',
        creatorName: '兽群呼唤',
        turnsInHand: 1,
        forged: true,
        stolen: true,
        sourceKind: 'stolen',
        costDelta: 'down',
        turnLabel: UI_TEXT_FULL,
      },
    ],
    runes: { blood: 1, frost: 2, unholy: 0 },
    record: { w: 7, l: 3, rate: 0.7, rateTone: 'wr-high' },
    topKnown: [
      {
        ...cardLite('CS2_032', '暴风雪', 6),
        source: 'dredge',
        position: 'top',
        sourceText: UI_TEXT_FULL,
        positionText: UI_TEXT_FULL,
      },
    ],
    bottomKnown: [
      {
        ...cardLite('EX1_050', '狡诈的盗贼', 2),
        source: 'joust',
        position: 3,
        ...KNOWN_TEXT_FIELDS,
      },
    ],
    modelTainted: true,
    linkKeys: ['CS2_029'],
    oddsColumn: true,
    metaNotes: { sample: UI_TEXT_FULL, cloud: UI_TEXT_FULL, cloudUnsliced: UI_TEXT_FULL },
    // r14-host-gaps：当前卡组在卡组库里那一套的 id（宿主查表面叠上）
    libDeckId: '18f0a1b2c3d000000000001',
  },
  opp: {
    klass: 'MAGE',
    name: 'Foo#1234',
    handSize: 5,
    deckCount: 22,
    played: [{ cardId: 'CS2_029', name: '火球术', cost: 4, count: 2, premium: 3 }],
    summoned: [
      {
        cardId: 'CS2_boar',
        name: '野猪',
        cost: 1,
        count: 3,
        creatorCardId: 'EX1_050',
        creatorName: '兽群呼唤',
        possibleCards: [{ cardId: 'CS2_boar', name: '野猪', cost: 1 }],
        gift: true,
        markers: ['TAUNT'],
      },
    ],
    hand: [
      {
        turn: 3,
        origin: 'drawn',
        pos: 2,
        cardId: 'CS2_029',
        name: '火球术',
        cost: 4,
        creatorCardId: 'EX1_050',
        creatorName: '兽群呼唤',
        turnsInHand: 2,
        forged: true,
        stolen: false,
        possibleCards: [{ cardId: 'CS2_029', name: '火球术', cost: 4 }],
        gift: true,
        markers: ['SECRET', 'COMBO'],
        buffs: [{ cardId: 'ENCH_1', name: '增益' }],
        poolKey: 'CONCOCTIONS',
        prepared: true,
        // WASM 批 4（w4-host-opppanel，O-02）：宿主口径的来源 / 已知 / 久持 / 入手回合
        sourceKind: 'drawn',
        known: true,
        aged: true,
        turnLabel: { kind: 'turn', round: 2 },
      },
    ],
    mulliganCount: 3,
    deck: [
      {
        cardId: 'CS2_029',
        dbfId: 315,
        name: '火球术',
        cost: 4,
        rarity: 'COMMON',
        initial: 2,
        remaining: 2,
        premium: 0,
        ...CARD_PANEL_FIELDS,
      },
    ],
    deckImported: true,
    deckModelReliable: false,
    archetype: {
      name: '奥秘法',
      matchedCount: 12,
      confidence: 0.82,
      ambiguous: false,
      historyGames: 9,
      cloudKey: 'secret-mage',
      // WASM 批 4（O-02）：宿主帧装配叠上的云端环境胜率
      cloudWr: { wr: 53.5, n: 12000 },
    },
    guess: [
      {
        ...cardLite('CS2_029', '火球术', 4),
        seen: true,
        prob: 0.62,
        core: true,
        unplayable: false,
        probPct: '62.0%',
      },
    ],
    history: { wins: 2, losses: 1 },
    deckKnown: [
      {
        ...cardLite('CS2_032', '暴风雪', 6),
        source: 'reveal',
        position: 'bottom',
        ...KNOWN_TEXT_FIELDS,
      },
    ],
    arenaPackageHints: [
      {
        face: cardLite('EX1_050', '狡诈的盗贼', 2),
        played: [cardLite('CS2_029', '火球术', 4)],
        rest: [cardLite('CS2_032', '暴风雪', 6)],
      },
    ],
    // r14-host-gaps：导入卡组行的概率列开关（宿主口径只在模型可信时给，这里照样给出以覆盖路径）
    oddsColumn: true,
  },
  game: {
    inGame: true,
    isArena: false,
    turn: 7,
    myTurn: true,
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    myClass: 'MAGE',
    result: 'WON',
    turnStartedAt: 1758268800000,
    myThinkSec: 12.5,
    oppThinkSec: 9.25,
    coinPlay: 'coin',
    duringMulligan: false,
    pendingOverflow: false,
    localUnresolved: false,
    unsupportedMode: 'mercenaries',
    myHeroHp: 24,
    myHeroArmor: 3,
    oppHeroHp: 18,
    oppHeroArmor: 0,
    myMana: 5,
    oppMana: 2,
    myManaMax: 7,
    oppManaMax: 7,
    myHeroAtk: 2,
    oppHeroAtk: 0,
    mySpellPower: 1,
    oppSpellPower: 0,
    matchStartedAt: 1758268000000,
    playTimelineTruncated: true,
    // WASM 批 4（w4-host-stage，O-07g）：主播遮罩主贴片的收起时刻（主播模式开着且对局中才给）
    streamerMaskUntil: 1758268020000,
  },
  secrets: {
    count: 2,
    candidates: [
      {
        cardId: 'EX1_287',
        name: '法术反制',
        cost: 3,
        possible: true,
        triggers: ['spell'],
        manualOnly: false,
        conditional: true,
        manual: false,
      },
    ],
    known: [cardLite('EX1_287', '法术反制', 3)],
    // WASM 批 4（O-02）：仍可能的候选数
    possibleCount: 1,
  },
  grave: {
    // WASM 批 4（O-02）：阵亡行池标记（两侧路径各要一个实例）
    mine: [
      {
        cardId: 'CS2_029',
        name: '火球术',
        cost: 4,
        count: 1,
        kind: 'died',
        poolMarks: ['deathrattle'],
      },
    ],
    opp: [
      {
        cardId: 'CS2_032',
        name: '暴风雪',
        cost: 6,
        count: 2,
        kind: 'discarded',
        poolMarks: ['murloc'],
      },
    ],
    pools: {
      resurrect: {
        count: 3,
        names: ['A', 'B'],
        cards: [{ cardId: 'CS2_029', name: '火球术', cost: 4, count: 1 }],
      },
      deathrattle: {
        count: 1,
        names: ['C'],
        cards: [{ cardId: 'EX1_012', name: '血法师萨尔诺斯', cost: 2, count: 1 }],
      },
      murloc: {
        count: 1,
        names: ['D'],
        cards: [{ cardId: 'CS2_168', name: '鱼人袭击者', cost: 1, count: 1 }],
      },
      badges: ['resurrect', 'deathrattle', 'murloc'],
    },
    oppPools: {
      resurrect: {
        count: 1,
        names: ['E'],
        cards: [{ cardId: 'CS2_032', name: '暴风雪', cost: 6, count: 1 }],
      },
      deathrattle: {
        count: 1,
        names: ['F'],
        cards: [{ cardId: 'FP1_007', name: '蛛魔之卵', cost: 2, count: 1 }],
      },
      murloc: {
        count: 1,
        names: ['G'],
        cards: [{ cardId: 'EX1_506', name: '鱼人猎潮者', cost: 2, count: 1 }],
      },
      badges: ['resurrect', 'murloc'],
    },
    // WASM 批 4（O-02）：两侧张数合计
    mineTotal: 1,
    oppTotal: 2,
  },
  board: {
    mine: [
      {
        cardId: 'CS2_029',
        name: '火球术',
        cost: 4,
        playIndex: 1,
        atk: 3,
        health: 4,
        taunt: true,
        divineShield: false,
        poisonous: true,
        reborn: false,
        windfury: true,
        stealth: false,
        frozen: true,
        dormant: false,
        lifesteal: true,
        silenced: false,
        immune: true,
        cantAttack: false,
        titanUsed: 2,
        // WASM 批 4（O-02）：关键词短标与身材文字
        marks: ['taunt', 'poison', 'windfury', 'frozen', 'lifesteal', 'immune'],
        atkHp: '3/4',
      },
    ],
    opp: [
      { cardId: 'CS2_032', name: '暴风雪', cost: 6, playIndex: 2 },
      {
        cardId: 'EX1_012',
        name: '血法师萨尔诺斯',
        cost: 2,
        playIndex: 3,
        atk: 1,
        health: 1,
        taunt: false,
        divineShield: true,
        poisonous: false,
        reborn: true,
        windfury: false,
        stealth: true,
        frozen: false,
        dormant: true,
        lifesteal: false,
        silenced: true,
        immune: false,
        cantAttack: true,
        titanUsed: 0,
        marks: ['shield', 'reborn', 'stealth', 'dormant', 'silence', 'cantAttack'],
        atkHp: '1/1',
      },
    ],
  },
  counters: saturatedCounters(),
  effects: {
    mine: [
      {
        cardId: 'CS2_112',
        name: '灰烬使者',
        cost: 5,
        kind: 'weapon',
        progress: 1,
        total: 3,
        durability: 5,
        damage: 2,
        atk: 5,
        cooldown: 1,
        uses: 2,
        // WASM 批 4（O-02）：武器攻/剩余耐久、任务达成（饱和样本，两项同给）；r13-host-p3 ① 起是 UiText，
        // 饱和样本两侧都给全字段的 UI_TEXT_FULL（覆盖守卫逐条数 UiText 的子路径）
        atkDurability: UI_TEXT_FULL,
        done: true,
      },
    ],
    opp: [
      { cardId: 'CS2_113', name: '任务', cost: 1, kind: 'quest' },
      {
        cardId: 'CS2_114',
        name: '武器',
        cost: 3,
        kind: 'weapon',
        progress: 2,
        total: 4,
        durability: 1,
        damage: 3,
        atk: 3,
        cooldown: 0,
        uses: 1,
        atkDurability: UI_TEXT_FULL,
        done: true,
      },
    ],
  },
  discover: {
    sourceName: '发现源',
    cards: [{ cardId: 'CS2_029', name: '火球术', cost: 4, inArenaPool: true, wr: 55.5, wrN: 900 }],
  },
  session: {
    wins: 4,
    losses: 2,
    tied: 1,
    streak: { result: 'WON', count: 3 },
    bgGames: 2,
    bgAvgPlace: 3.5,
    bgPlaces: [1, 0, 1],
    bgTop1: 1,
    bgTop4: 2,
    bgRatingDelta: -25,
    bgDuoGames: 3,
    bgDuoAvgPlace: 2.25,
    bgDuoTop1: 1,
    bgDuoTop2: 2,
    bgDuoRatingDelta: 40,
    bgDuoPlaces: [1, 1, 0, 1],
  },
  bg: {
    heroes: [
      {
        heroCardId: 'TB_BaconShop_HERO_01',
        name: '英雄',
        health: 30,
        armor: 5,
        techLevel: 4,
        place: 2,
        isMine: true,
        isNextOpponent: false,
        isLastCombatOpponent: true,
        lastBoard: [
          {
            cardId: 'BG_CS2_029',
            name: '随从',
            cost: 3,
            atk: 5,
            health: 6,
          },
        ],
        boards: [
          {
            turn: 5,
            cards: [
              {
                cardId: 'BG_CS2_029',
                name: '随从',
                cost: 3,
                atk: 5,
                health: 6,
              },
            ],
          },
        ],
        trinkets: [{ cardId: 'TRK_1', name: '饰品' }],
        tierUps: [{ tier: 3, turn: 6 }],
        avgPlace: 4.25,
        top4Pct: 52.5,
        top1Pct: 13.5,
        cloudN: 12000,
        // IR-B-07：Duo 我方队友那一行的标记（这一行是我方自己，给 false）
        isTeammate: false,
      },
    ],
    myCombatBoard: {
      turn: 6,
      cards: [
        {
          cardId: 'BG_CS2_029',
          name: '随从',
          cost: 3,
          atk: 5,
          health: 6,
        },
      ],
    },
    duoBoards: {
      myTeammate: {
        heroCardId: 'H1',
        heroName: '队友',
        board: {
          turn: 6,
          cards: [{ cardId: 'BG_CS2_029', name: '随从', cost: 3, atk: 5, health: 6 }],
        },
      },
      oppTeammate: {
        heroCardId: 'H3',
        heroName: '对手队友',
        board: {
          turn: 6,
          cards: [{ cardId: 'BG_CS2_030', name: '随从乙', cost: 2, atk: 2, health: 3 }],
        },
      },
    },
    anomaly: { cardId: 'ANOM_1', name: '异常' },
    myTrinkets: [{ cardId: 'TRK_1', name: '饰品' }],
    seenRaces: ['MURLOC'],
    availableRaces: ['MURLOC', 'BEAST'],
    triplesNear: [{ cardId: 'BG_CS2_029', name: '随从' }],
    gold: 7,
    goldNext: 8,
    bloodGemAtk: 2,
    bloodGemHealth: 2,
    hpCurve: [
      { turn: 1, mine: 40, opp: 38 },
      { turn: 2, mine: 36 },
    ],
    shop: [cardLite('BG_CS2_029', '随从', 3)],
    oppMmr: [{ name: 'Foo', rating: 9000, rank: 12, approx: true }],
    heroPicks: [
      { heroCardId: 'H2', name: '候选', avgPlace: 4.1, top4Pct: 55.5, top1Pct: 14.25, cloudN: 999 },
    ],
    // WP-4C（F1-07）：饰品 / 黑暗赠礼选择候选，每个可选字段都给值
    offer: {
      kind: 'darkGift',
      candidates: [
        {
          cardId: 'BG25_040',
          name: '候选',
          statId: 'BG36_MidGameEffect_000t13',
          giftName: '礼品',
          cloudAvgPlace: 3.77,
          cloudPickPct: 33.6,
          cloudN: 37860,
          myOffered: 4,
          myPicked: 2,
          myAvgPlace: 3.5,
        },
      ],
    },
    // IR-B-07：Duo 局标记（样本里 duoBoards 也有值）
    isDuo: true,
  },
  bgPool: {
    tiers: [
      {
        tier: 1,
        minions: [
          { cardId: 'BG_CS2_029', name: '随从', races: ['MURLOC'], seen: 3, remaining: 15 },
        ],
      },
    ],
    remainingDoubt: 'duo',
  },
  metaStats: {
    CS2_029: {
      wr: 55.5,
      mullKeep: 61.25,
      mullWr: 58.5,
      wrN: 1200,
      mullKeepN: 800,
      mullWrN: 700,
      wrReliable: true,
      mullKeepReliable: false,
      mullWrReliable: true,
      wrSliced: true,
      mullKeepSliced: false,
      mullWrSliced: true,
    },
  },
  metaStatsSources: { CS2_029: { wr: 'cloud', mullKeep: 'local', mullWr: 'sample' } },
  metaStatsSample: false,
  // WASM 批 1（w1-host）：主窗健康胶囊 / 结论条的宿主口径（StatusVM）；饱和样本每条路径都给值
  status: {
    health: {
      kind: 'err',
      err: 1,
      warn: 1,
      unknown: 1,
      rows: [{ id: 'st-hspath', group: 'game', kind: 'err' }],
      groups: [{ group: 'game', err: 1, pending: 1 }],
      firstErr: 'st-hspath',
      firstWarn: 'st-cards',
      firstUnknown: 'st-mem',
      pill: { key: 'status.pill.err', n: 1, plural: false },
    },
    arenaContext: true,
    // WASM 批 2（w2-host-status）：状态页整页 + 首启引导。UiText 每个出现位置都给满字段（递归位置只展开一层，
    // 见 ts_contract.rs 覆盖检查的递归守卫）；num 用非整数，免得 f64 往返写成 `5.0`
    page: {
      rows: [
        {
          id: 'st-hspath',
          group: 'game',
          tone: 'err',
          text: UI_TEXT_FULL,
          tipRaw: UI_TEXT_FULL,
          actions: [
            {
              kind: 'deepLink',
              labelKey: 'status.fix.open',
              anchor: 'set-hspath',
              messageKey: 'status.fix.done',
            },
          ],
        },
      ],
      groups: [{ group: 'game', text: UI_TEXT_FULL }],
      hero: {
        tone: 'err',
        lead: UI_TEXT_FULL,
        fixes: [
          {
            kind: 'recheck',
            labelKey: 'status.recheck',
            anchor: 'st-hspath',
            messageKey: 'status.recheck.done',
          },
        ],
      },
      session: {
        value: UI_TEXT_FULL,
        sub: UI_TEXT_FULL,
        bucket: 'solo',
        metrics: [{ metric: 'games', labelKey: 'status.session.games', value: '3' }],
      },
      preview: { labelKey: 'status.preview', on: false },
      footerTip: true,
      restoreToast: { id: 1, tone: 'info', text: UI_TEXT_FULL, sticky: false },
    },
    onboarding: {
      active: true,
      steps: [
        {
          done: false,
          err: true,
          loading: false,
          text: UI_TEXT_FULL,
          action: {
            kind: 'repickHsPath',
            labelKey: 'onboard.pick',
            anchor: 'set-hspath',
            messageKey: 'onboard.picked',
          },
        },
      ],
      ready: 1,
      allDone: false,
      uiModePick: 'normal',
      previewMarkDue: false,
      previewStepValue: 0,
      toggles: [
        {
          key: 'memoryReaderEnabled',
          id: 'onboard-memory-reader',
          labelKey: 'onboard.privacy.memory',
          hintKey: 'onboard.privacy.memoryHint',
          on: true,
        },
      ],
    },
  },
  cloud: {
    degraded: true,
    archetypesStale: true,
    archetypesPatch: '36.2',
    archetypes: { 奥秘法: { wr: 53.5, n: 12000 } },
    constructed: {
      source: 'Firestone',
      format: 'standard',
      rank: 'legend-diamond',
      time: 'last-patch',
      updatedAt: 1758268800000,
      fetchedAt: 1758268800100,
      aggregate: false,
      archetypeId: 17,
      archetypeName: '奥秘法',
      matchedCards: 22,
      coinPlay: 'play',
      opponentClass: 'mage',
    },
    arenaClasses: {
      underground: [{ playerClass: 'mage', games: 120, wins: 480, wr: 55.5, wrTone: 'wr-mid' }],
      normal: [{ playerClass: 'rogue', games: 90, wins: 300, wr: 51.25, wrTone: 'wr-mid' }],
    },
  },
  // WASM 批 4（w4-host-overlay，O-00）：悬浮层阶段机 OverlayVM；可选的 phase / solo.deckPhase 都给值
  overlay: {
    scene: 'opp',
    matchKey: '1758268800000|1',
    settling: false,
    phase: 'nodeck',
    panels: {
      deck: true,
      opp: true,
      bg: false,
      arenaStage: false,
      secretCands: true,
      mulliganStage: false,
      oppHandMarkers: true,
      secretsInDeck: false,
    },
    solo: { deckPhase: 'waiting', bg: false, arena: false },
    autoExpand: ['fxMine', 'fxOpp', 'secrets'],
    // WASM 批 4（w4-host-stage，O-04 / O-07d）：留牌舞台逐格评分与对手手牌标记胶囊；可选字段都给值，
    // 五处 UiText 都给满字段（宿主口径里 tone 只在可信时给、prepared / aged 只写 true，这里照样给出以覆盖路径）
    mulligan: {
      cards: [
        {
          cardId: 'CS2_029',
          name: '火球术',
          pos: 1,
          keepPct: 61.5,
          keepWr: 52.25,
          trusted: true,
          tone: 'keep',
          lowSample: false,
          advice: UI_TEXT_FULL,
          keepText: UI_TEXT_FULL,
          wrText: UI_TEXT_FULL,
          sample: UI_TEXT_FULL,
          // r14-host-gaps：格的整段悬停提示（卡名 · 留牌一句）
          tip: UI_TEXT_FULL,
        },
      ],
      withHead: true,
    },
    handMarkers: {
      compact: false,
      chips: [
        {
          turn: UI_TEXT_FULL,
          badge: 'stolen',
          prepared: true,
          cost: 4,
          name: '暴风城勇…',
          buffs: 2,
          aged: true,
          // r14-host-gaps：入手的游戏回合
          round: 2,
        },
      ],
    },
  },
  // WASM 批 4（w4-host-badges，O-03）：悬浮层计数徽章（CounterBadgeVM）；三处 UiText 都给满字段，
  // danger / zero 只写 true（宿主口径），这里照样给出以覆盖路径
  counterBadges: [
    {
      id: 'fatigue',
      side: 'mine',
      tone: 'resource',
      label: UI_TEXT_FULL,
      text: UI_TEXT_FULL,
      tip: UI_TEXT_FULL,
      visible: true,
      danger: true,
      zero: true,
    },
  ],
  // WASM 批 3（w3-host-skin）：宿主皮肤 VM（AppState.skin，低频分片）；`autoLight` 也给满（基底跟随系统时才有）
  skin: {
    main: SKIN_VM_MAIN,
    overlay: SKIN_VM_OVERLAY,
    autoLight: { main: SKIN_VM_MAIN, overlay: SKIN_VM_OVERLAY },
  },
  // WASM 批 5（w5-host-arena，O-06）：竞技场选秀悬浮层（AppState.arenaDraft）；舞台与列表两份、全部 UiText 给满字段，
  // 可选字段都给值（宿主实际按 kind 只填其中几项，这里只为覆盖路径）
  arenaDraft: {
    stage: {
      kind: 'offer',
      cards: [
        {
          cardId: 'CS2_029',
          recommended: true,
          lowData: true,
          tip: UI_TEXT_FULL,
          sample: UI_TEXT_FULL,
          stats: [{ label: UI_TEXT_FULL, value: '1.20', tone: 'impact-pos' }],
          package: '52.3 / 47.0 · 2/3',
        },
      ],
      withHead: true,
      note: UI_TEXT_FULL,
      redraft: UI_TEXT_FULL,
      miss: UI_TEXT_FULL,
    },
    list: {
      kind: 'offer',
      sub: UI_TEXT_FULL,
      waiting: UI_TEXT_FULL,
      statsMiss: UI_TEXT_FULL,
      rows: [
        {
          cardId: 'CS2_029',
          right: UI_TEXT_FULL,
          pct: UI_TEXT_FULL,
          tip: UI_TEXT_FULL,
          package: UI_TEXT_FULL,
        },
      ],
      redraft: {
        sub: UI_TEXT_FULL,
        rows: [{ cardId: 'CS2_033', right: UI_TEXT_FULL, pct: UI_TEXT_FULL, tip: UI_TEXT_FULL }],
      },
    },
  },
  // WASM 批 4（w4-host-opppanel，O-02）：对手面板 OppPanelVM（只发悬浮层类窗口）；UiText 都给满字段，
  // 可选的 subTip / handCount / mulligan / secrets.possible 都给值
  oppPanel: {
    chips: [{ kind: 'archetype', text: UI_TEXT_FULL, prio: 1 }],
    subTip: UI_TEXT_FULL,
    handCount: UI_TEXT_FULL,
    mulligan: UI_TEXT_FULL,
    sections: { secrets: true, grave: true, effects: false, playOrder: true, guess: true },
    guessInferred: true,
    secrets: { title: UI_TEXT_FULL, possible: UI_TEXT_FULL, demo: false, floatReady: true },
    // r14-host-gaps：对手面板告警（推算不可靠 / 整局三条）与推测分节键值提示
    alerts: [{ tone: 'unknown', text: UI_TEXT_FULL }],
    ingestAlerts: [{ tone: 'err', text: UI_TEXT_FULL }],
    guessTip: [{ key: UI_TEXT_FULL, value: UI_TEXT_FULL }],
  },
  // WASM 批 4（w4-host-deckpanel，O-01）：卡组面板的面板级 VM（AppState.deckPanel）；三处 UiText 给满字段
  deckPanel: {
    alerts: [{ tone: 'unknown', text: UI_TEXT_FULL }],
    session: {
      face: UI_TEXT_FULL,
      rows: [{ labelKey: 'session.bgAvg', labelTemplate: true, value: '3.3' }],
    },
    think: UI_TEXT_FULL,
    // r14-host-gaps：回合行「回合 N」
    turnNo: UI_TEXT_FULL,
  },
  // WASM 批 5（w5-host-bg，O-05）：战棋面板 BgPanelVM；可选字段都给值，UiText 一律满字段（每条 UiText 路径都要覆盖）
  bgPanel: {
    // r13-host-p3 ⑤（IR-F-07）：战棋告警行，形状同卡组面板 alerts
    alerts: [{ tone: 'err', text: UI_TEXT_FULL }],
    sub: [{ kind: 'turn', text: UI_TEXT_FULL, prio: 1 }],
    goldTip: UI_TEXT_FULL,
    env: {
      tribes: {
        label: UI_TEXT_FULL,
        tip: UI_TEXT_FULL,
        approx: true,
        races: [{ race: 'MURLOC', text: UI_TEXT_FULL, pinned: true }],
      },
      shop: [{ cardId: 'BG_MURLOC', name: '鱼人', want: true, pin: 'race', tip: UI_TEXT_FULL }],
      oppMmr: UI_TEXT_FULL,
    },
    hpCurve: {
      minePoints: '0,2 100,5.6',
      oppPoints: '0,2 100,9.2',
      mineLegend: UI_TEXT_FULL,
      oppLegend: UI_TEXT_FULL,
      tip: { title: UI_TEXT_FULL, rows: [{ key: UI_TEXT_FULL, value: UI_TEXT_FULL }] },
    },
    heroPicks: [{ heroCardId: 'TB_BaconShop_HERO_01', name: '英雄', stat: UI_TEXT_FULL }],
    offer: {
      kind: 'darkGift',
      title: UI_TEXT_FULL,
      hint: UI_TEXT_FULL,
      rows: [
        {
          cardId: 'BG_A',
          label: UI_TEXT_FULL,
          cloud: UI_TEXT_FULL,
          mine: UI_TEXT_FULL,
          mineLow: true,
        },
      ],
    },
    heroes: [
      {
        heroCardId: 'TB_BaconShop_HERO_01',
        place: { tone: 'top4', tip: UI_TEXT_FULL },
        hpText: '10+3',
        hpLow: true,
        tier: {
          lastUpRound: 6,
          tip: { title: UI_TEXT_FULL, rows: [{ key: UI_TEXT_FULL, value: UI_TEXT_FULL }] },
        },
        cloud: { text: UI_TEXT_FULL, tip: UI_TEXT_FULL },
        trinkets: '甲 · 乙',
        board: {
          latest: 1,
          recent: [{ index: 1, label: UI_TEXT_FULL }],
          encounters: UI_TEXT_FULL,
        },
      },
    ],
    lastCombat: {
      oppBoard: {
        turn: 9,
        cards: [{ cardId: 'BG_O', name: '随从', cost: 2, atk: 3, health: 4 }],
      },
      columns: [{ side: 'oppTeammate', title: UI_TEXT_FULL }],
    },
    session: {
      bucket: 'duo',
      text: UI_TEXT_FULL,
      // r13-host-p3 ②：labelTemplate 与卡组面板「今日」胶囊同一种形状
      metrics: [{ labelKey: 'session.duoAvg', labelTemplate: true, value: '2.3' }],
      places: '1×1 · 4×1',
    },
    pins: { minions: ['BG_MECH'], races: ['MURLOC'], remember: true },
    pool: {
      races: [{ race: 'MECHANICAL', text: UI_TEXT_FULL, pinned: false }],
      pinned: [{ tier: 1, cardId: 'BG_MECH' }],
      pinnedRows: ['BG_MECH', 'BG_MURLOC'],
      pinnedMinions: ['BG_MECH'],
    },
  },
};

writeFileSync(outFile, JSON.stringify(state, null, 2) + '\n', 'utf8');
console.log(`[gen-fixture] 已写入 ${path.relative(projectRoot, outFile)}`);
