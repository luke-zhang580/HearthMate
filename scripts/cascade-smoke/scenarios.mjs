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

/**
 * IR2（r7-uicss）：模式 / 结果列最容易折行的三类行混排——地下竞技场（「Underground Arena」）、
 * 战棋（「Place #8」）、天梯，英文 1000×700 下量行高是否参差（IR2-E-24）。
 */
function buildMixedMatches(now) {
  const records = [];
  let ts = now - 1000 * 60 * 60 * 24 * 7;
  for (let i = 0; i < 24; i += 1) {
    ts += 1000 * 60 * (29 + (i % 9));
    const kind = i % 3;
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
        coinPlay: i % 2 ? 'coin' : 'noCoin',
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

/**
 * @param {string} name 场景名：modal | logconfig-error | matches-table | matches-bg | matches-export |
 *   settings-expert | matches-fail | matches-mixed | arena-runs | decklib-long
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
