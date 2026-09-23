/**
 * 生成 hm-core 契约往返测试的 AppState 夹具
 * （`crates/hm-core/tests/fixtures/appstate.sample.json`）。
 *
 * 三段来源：
 * - `settings` 沿用夹具里已有的那一段（2026-09-22 之前由 TS `defaultSettings('en-US')` 生成；
 *   TS 主进程归档到 archive/electron-ts 后，设置默认值由 Rust `crates/hm-app/src/settings.rs`
 *   的 `AppSettings::default()` 独占，改动它时按 `cargo test -p hm-app settings` 的结果手工同步
 *   这一段，或直接用 `crates/hm-app/tests/fixtures/ts-default-settings.json` 替换）；
 * - `counters` 由 `src/shared/types.ts` 的 `CountersVM` 逐字段铺满；
 * - 其余各 VM 手写成「每个可选字段都有值」的饱和样本。
 *
 * Rust 侧 `cargo test -p hm-core --test contract_roundtrip` 反序列化后再序列化，
 * 与本文件逐字段比对：字段名对不上会被 serde 当未知字段丢掉，比对随即变红。
 *
 * 用法：node scripts/gen-rust-contract-fixture.mjs
 */
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const outFile = path.join(projectRoot, 'crates/hm-core/tests/fixtures/appstate.sample.json');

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

/** 从 src/shared/types.ts 里把 CountersVM 的字段铺满（198 项）。 */
function saturatedCounters() {
  const src = readFileSync(path.join(projectRoot, 'src/shared/types.ts'), 'utf8').split('\n');
  const start = src.findIndex((l) => l.startsWith('export interface CountersVM'));
  const end = src.indexOf('}', start + 1);
  const out = {};
  let n = 1;
  for (const line of src.slice(start + 1, end)) {
    const m = /^\s*(\w+)\??:\s*(.+?);$/.exec(line);
    if (!m) continue;
    const [, name, type] = m;
    if (type === 'number') out[name] = n++;
    else if (type === 'boolean') out[name] = n++ % 2 === 0;
    else if (type === 'string[]') out[name] = ['MURLOC', 'BEAST'];
    else if (type === '{ school: string; count: number }[]')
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

const bgTraits = {
  taunt: true,
  divineShield: true,
  poisonous: false,
  venomous: true,
  windfury: false,
  reborn: true,
  techLevel: 4,
  cleave: true,
  megaWindfury: false,
  enchantScriptNums: [1, 2],
  enchantScriptNums2: [3, 4],
};

const state = {
  seq: 17,
  arenaRevision: 3,
  matchesRevision: 42,
  lang: 'zh-CN',
  i18n: { 'status.title': '状态', 'deck.title': '我的卡组' },
  settings: existingSettings(),
  hs: {
    appVersion: '0.9.0',
    hsPath: 'C:/Hearthstone',
    logsDir: 'C:/Hearthstone/Logs',
    scene: 'GAMEPLAY',
    processRunning: true,
    processDetectionError: false,
    logConfigChanged: true,
    logConfigError: 'no log.config',
    logIngestError: 'catchup budget exceeded',
    updateAvailable: 'v1.2.3',
    updateCheckError: 'timeout',
    updateSourceConfigured: true,
    hotkeyRegisterError: 'Alt+H',
    autoLaunchError: 'denied',
    pendingMatchWrites: { retrying: 2, failed: 1, spillError: 'EACCES' },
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
    obsConnected: true,
    obsForeignRecording: false,
    obsAuthError: 'bad password',
    extraDeckWindowReady: true,
    twitchConnected: false,
    twitchAuthError: 'login failed',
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
      arenaChoices: ['CS2_029', 'CS2_032', 'EX1_050'],
      arenaPackages: [['CS2_029', 'CS2_032']],
      arenaPackagePopup: ['EX1_050'],
      error: 'read failed',
      offsetsSuspect: false,
      hoverCardId: 'CS2_029',
      bgShop: ['BG_CS2_029'],
      rankDetail: { standard: { league: 4, stars: 3, legend: 120 }, wild: { league: 5 } },
      bgRaces: ['MURLOC', 'BEAST'],
      sidecarVersion: '1.0.0',
      offsetsSchema: 'unity2019-22/v2',
      capabilities: ['scene', 'rank', 'hsWindow'],
      sidecarImpl: 'rust',
      offsetsSource: 'embedded',
      arenaDeckFrameStats: { 'run:none:5': { frames: 12, firstTs: 1, lastTs: 99 } },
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
    },
    arenaOffer: {
      cards: [
        {
          cardId: 'CS2_029',
          name: '火球术',
          cost: 4,
          wr: 56.5,
          wrKind: 'deck',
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
  },
  deck: {
    name: '奥秘法',
    source: 'auto',
    code: 'AAECAf0E',
    heroDbf: 637,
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
      },
    ],
    createdCards: [{ cardId: 'CS2_032', name: '暴风雪', cost: 6, count: 1 }],
    unknownCount: 1,
    sideboards: [
      {
        ownerDbfId: 90749,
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
      },
    ],
    runes: { blood: 1, frost: 2, unholy: 0 },
    record: { w: 7, l: 3, rate: 0.7 },
    topKnown: [{ ...cardLite('CS2_032', '暴风雪', 6), source: 'dredge', position: 'top' }],
    bottomKnown: [{ ...cardLite('EX1_050', '狡诈的盗贼', 2), source: 'joust', position: 3 }],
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
      },
    ],
    deckImported: true,
    deckModelReliable: false,
    archetype: { name: '奥秘法', matchedCount: 12, confidence: 0.82, ambiguous: false },
    guess: [{ ...cardLite('CS2_029', '火球术', 4), seen: true }],
    history: { wins: 2, losses: 1 },
    deckKnown: [{ ...cardLite('CS2_032', '暴风雪', 6), source: 'reveal', position: 'bottom' }],
  },
  game: {
    inGame: true,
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
  },
  grave: {
    mine: [{ cardId: 'CS2_029', name: '火球术', cost: 4, count: 1, kind: 'died' }],
    opp: [{ cardId: 'CS2_032', name: '暴风雪', cost: 6, count: 2, kind: 'discarded' }],
    pools: {
      resurrect: {
        count: 3,
        names: ['A', 'B'],
        cards: [{ cardId: 'CS2_029', name: '火球术', cost: 4, count: 1 }],
      },
      deathrattle: { count: 1, names: ['C'] },
      murloc: { count: 0, names: [] },
    },
  },
  board: {
    mine: [
      {
        entityId: 41,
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
      },
    ],
    opp: [{ entityId: 55, cardId: 'CS2_032', name: '暴风雪', cost: 6, playIndex: 2 }],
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
      },
    ],
    opp: [{ cardId: 'CS2_113', name: '任务', cost: 1, kind: 'quest' }],
  },
  discover: {
    sourceCardId: 'EX1_050',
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
  },
  bg: {
    heroes: [
      {
        heroCardId: 'TB_BaconShop_HERO_01',
        name: '英雄',
        health: 30,
        armor: 5,
        effectiveHealth: 35,
        techLevel: 4,
        place: 2,
        isMine: true,
        isNextOpponent: false,
        isLastCombatOpponent: true,
        lastBoard: [
          {
            ...bgTraits,
            cardId: 'BG_CS2_029',
            name: '随从',
            cost: 3,
            atk: 5,
            health: 6,
            enchantCardIds: ['ENCH_1', 'ENCH_2'],
          },
        ],
        playerName: 'Foo',
        boards: [
          {
            turn: 5,
            cards: [
              {
                ...bgTraits,
                cardId: 'BG_CS2_029',
                name: '随从',
                cost: 3,
                atk: 5,
                health: 6,
                enchantCardIds: ['ENCH_1'],
              },
            ],
          },
        ],
        trinkets: [{ cardId: 'TRK_1', name: '饰品' }],
        heroPowerCardId: 'HP_1',
        questRewards: ['QR_1'],
        tierUps: [{ tier: 3, turn: 6 }],
        avgPlace: 4.25,
        top4Pct: 52.5,
        top1Pct: 13.5,
        cloudN: 12000,
      },
    ],
    myCombatBoard: {
      turn: 6,
      cards: [
        {
          ...bgTraits,
          cardId: 'BG_CS2_029',
          name: '随从',
          cost: 3,
          atk: 5,
          health: 6,
          enchantCardIds: ['ENCH_1'],
        },
      ],
    },
    duoBoards: {
      myTeammate: {
        playerId: 2,
        heroCardId: 'H1',
        heroName: '队友',
        board: { turn: 6, cards: [] },
      },
      oppTeammate: { playerId: 3, board: { turn: 6, cards: [] } },
    },
    simUnsupportedReason: 'duo',
    simUnsupportedTrinkets: [{ cardId: 'TRK_2', name: '未实现饰品' }],
    simUnknownInputs: ['myTier', 'oppGlobalInfo'],
    simContext: { currentTurn: 9, numberOfPlayersAlive: 5, partial: true },
    simTiers: { mine: 4, opp: 5 },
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
      underground: [{ playerClass: 'mage', games: 120, wins: 480, wr: 55.5 }],
      normal: [{ playerClass: 'rogue', games: 90, wins: 300, wr: 51.25 }],
    },
  },
};

writeFileSync(outFile, JSON.stringify(state, null, 2) + '\n', 'utf8');
console.log(`[gen-fixture] 已写入 ${path.relative(projectRoot, outFile)}`);
