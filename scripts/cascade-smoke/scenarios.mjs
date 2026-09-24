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
 * @param {string} name 场景名：modal | logconfig-error | matches-table | matches-bg | matches-export
 *   | status-ok | status-err-many | arena-ladder
 * @param {object} opts { repoRoot, lang }
 */
export function scenario(name, opts) {
  const repoRoot = opts.repoRoot;
  const lang = opts.lang || 'zh-CN';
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
    case 'status-ok':
      // IR2-E-01：出厂健康态的结论条——短文案 + 3 颗主动作 +「更多」
      return {
        label: 'main',
        state: healthyState(base, state, lang, now),
        matches: [],
        archived: [],
      };
    case 'status-err-many': {
      // IR2-E-01：故障叠满（同审阅替身 err-many）。err 行 5 条：进程检测 / 热键 / 开机自启 /
      // 战绩落库 / 存档；按优先级复述「存档」这一条（原因最长：两条存档问题 + 备份文件名），
      // 另有 warn（日志配置待重启 / 循环重启 / 原型库过期）与 unknown（本地玩家未识别）
      const healthy = healthyState(base, state, lang, now);
      return {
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
    default:
      throw new Error(`unknown scenario: ${name}`);
  }
}
