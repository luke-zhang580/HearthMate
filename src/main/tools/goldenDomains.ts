/**
 * P0-B：Power 之外各域的金标产出（deckstring / rules / cloud / matches / arena / time / counters）。
 *
 * 每个域的取样口径都写在对应函数的注释里。共同约束：
 *  - 一切输入都是本文件里**写死的确定性数据**或仓库内的夹具文件，不读墙钟、不联网；
 *  - Map / Set 一律转成按键排序的普通对象 / 数组（canonicalJson 拒绝 Map，见其注释）；
 *  - 涉及墙钟的存储（ArenaStore / MatchStore）注入固定时钟或在落盘前剥掉时间戳字段。
 */
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  decodeDeckstring,
  encodeDeckstring,
  extractDeckstring,
  deckListFingerprint,
  preferredDeckstring,
  heroDbfForClass,
  BASIC_HERO_CARD_ID,
  type DeckDefinition,
} from '../deckstring';
import {
  SECRET_MANUAL_ONLY_IDS,
  SECRET_TRIGGERS,
  compileSecretCondition,
  normalizeSecretId,
  secretTriggerInfo,
  secretsEliminatedBy,
  type SecretConditionRule,
  type SecretTrigger,
  type SecretTriggerCtx,
} from '../hs/secrets';
import {
  DRAW_POOL_RULES,
  POOL_RULES,
  cardMatchesDrawPool,
  drawPoolOf,
  hasDeclaredPoolRule,
  poolKindOf,
  type DrawPoolCard,
} from '../hs/poolRules';
import {
  ABYSSAL_COUNTER_CARDS,
  CORPSE_COUNTER_CARDS,
  CTHUN_COUNTER_CARDS,
  DRAGON_COUNTER_CARDS,
  EXCAVATE_COUNTER_CARDS,
  GALAKROND_COUNTER_CARDS,
  JADE_COUNTER_CARDS,
  LIBRAM_COUNTER_CARDS,
  POGO_COUNTER_CARDS,
  RELIC_COUNTER_CARDS,
  SCHOOL_COUNTER_CARDS,
  WATCH_POST_COUNTER_CARDS,
  bgPoolBaseId,
  bgPoolCopiesForTier,
  bgPoolRemaining,
  cthunPiecesCount,
  defaultCounterModes,
  idsTouchCounter,
  sanitizeCounterModes,
  titanAbilitiesUsed,
} from '../hs/specialCounters';
import { genPoolOf } from '../hs/outFinder';
import {
  SINGLETON_COUNTER_IDS,
  SPECIAL_COUNTER_IDS,
  counterSideAvailable,
  counterVisSelectValue,
  shouldShowCounter,
  type CounterVis,
} from '../../shared/counters.js';
import {
  parseArenaCardStats,
  parseArenaClassStats,
  parseArenaDiscoverPool,
  parseBgHeroStats,
  parseConstructedArchetypes,
  parseConstructedCardStats,
  winrateScaleOf,
  wrapCache,
  isCacheFresh,
  constructedCacheSliceKey,
} from '../cloudParse';
import {
  LogDayCursor,
  anchoredLogTimeMs,
  dayStartMs,
  lineTimeOfDayMs,
  logTimeOfDayMs,
  logTimeTicks,
  sessionDayStartMs,
} from '../hs/logTime';
import { MatchStore, matchArchivePath, appendMatchArchive } from '../stats';
import { ArenaStore } from '../arenaStore';
import type { MatchRecord } from '../types';
import { canonicalJsonFile } from './canonicalJson';
import { GOLDEN_NOW_MS, goldenNow } from './goldenClock';
import { feedArenaLog, loadBundledSnapshot, normalizeArenaRunIds } from './goldenPower';
import type { GoldenWriter } from './goldenWriter';

export interface DomainStat {
  cases: number;
}

/** 卡库快照抽样张数（夹具 `cards/snapshot-zhCN-sample.json` 的口径，勿改） */
const CARDS_SAMPLE_SIZE = 50;

/* ================================================================ 工具 */

/** Map → 按键排序的普通对象（canonicalJson 不接受 Map） */
function mapToObject<V>(map: ReadonlyMap<string, V>): Record<string, V> {
  const out: Record<string, V> = {};
  for (const key of [...map.keys()].sort()) out[key] = map.get(key)!;
  return out;
}

/** Set → 排序数组 */
function setToArray(set: ReadonlySet<string>): string[] {
  return [...set].sort();
}

/** 确定性伪随机（mulberry32）：同一 seed 每次跑出同一串 */
function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function errorOf(fn: () => unknown): { ok: true; value: unknown } | { ok: false; error: string } {
  try {
    return { ok: true, value: fn() };
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : String(err) };
  }
}

function tmpDir(tag: string): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), `hm-golden-${tag}-`));
}

/* ================================================================ deckstring */

/** 既有 deckstring.test.ts 里逐字用到的真实卡组码 */
const SAMPLE_CODE = 'AAEBAZ8FAvYC7Z8EDqECtAKcnwTrnwTJoATWoASe1AS6xwW8jwa0nga1ngalswbt5gaa/AcAAA==';

function b64(bytes: number[]): string {
  return Buffer.from(bytes).toString('base64');
}

function varint(n: number): number[] {
  const out: number[] = [];
  let v = n >>> 0;
  for (;;) {
    const b = v & 0x7f;
    v >>>= 7;
    if (v) out.push(b | 0x80);
    else {
      out.push(b);
      break;
    }
  }
  return out;
}

/**
 * `deckstring/`：
 *  - vectors.json —— 既有测试里出现过的真实码 / 边界码（含 60 张、4 英雄、备牌区）；
 *  - random-valid.json —— 用固定 seed 生成 200 条合法 DeckDefinition，编码后再解码；
 *    Rust 侧既要能解出同一份定义，也要能编出同一串码（编解码对偶都锁住）；
 *  - invalid.json —— 20 条非法码及其**错误消息**（消息本身是契约：ipc 层按消息分流）。
 */
function dumpDeckstring(writer: GoldenWriter): DomainStat {
  const vectors: unknown[] = [];
  const pushVector = (label: string, code: string) => {
    const decoded = errorOf(() => decodeDeckstring(code));
    vectors.push({
      label,
      code,
      ...(decoded.ok
        ? {
            decoded: decoded.value,
            reencoded: errorOf(() => encodeDeckstring(decoded.value as DeckDefinition)).ok
              ? encodeDeckstring(decoded.value as DeckDefinition)
              : null,
            fingerprint: deckListFingerprint(code) ?? null,
          }
        : { error: decoded.error }),
    });
  };
  pushVector('real-standard-paladin', SAMPLE_CODE);
  pushVector('four-heroes-boundary', b64([0x00, 1, 1, 4, 1, 1, 1, 1, 0, 0, 0]));
  pushVector(
    'sixty-cards-boundary',
    b64([0x00, 1, 1, 1, 7, ...varint(60), ...new Array<number>(60).fill(1), 0, 0]),
  );
  pushVector('sideboard-one-entry', b64([0x00, 1, 1, 1, 7, 1, 9, 0, 0, 1, 1, 10, 9, 0, 0]));
  pushVector('empty-lists', b64([0x00, 1, 1, 1, 7, 0, 0, 0]));
  pushVector('explicit-end-marker', b64([0x00, 1, 1, 1, 7, 0, 0, 0, 0]));

  const textVectors = [
    { label: 'share-text', text: `### 学徒圣骑士\n# 职业: 圣骑士\n#\n${SAMPLE_CODE}\n#\n` },
    { label: 'no-deck', text: 'no deck here' },
    { label: 'bare-code', text: SAMPLE_CODE },
    { label: 'oversize-prefix', text: `${'x'.repeat(300_000)}\n${SAMPLE_CODE}` },
  ].map((v) => ({
    label: v.label,
    extracted: extractDeckstring(v.text),
    preferred: preferredDeckstring(v.text),
  }));

  writer.writeText(
    'deckstring/vectors.json',
    canonicalJsonFile({
      vectors,
      textVectors,
      basicHeroCardId: BASIC_HERO_CARD_ID,
      heroDbfForClass: Object.keys(BASIC_HERO_CARD_ID)
        .sort()
        .map((klass) => ({ klass, dbf: heroDbfForClass(klass, () => undefined) ?? null })),
    }),
  );

  // 200 条随机合法码：固定 seed，牌表张数 / 副本数 / 备牌区随机但始终在合法域内
  const rand = mulberry32(0x9e3779b9);
  const pick = (n: number): number => Math.floor(rand() * n);
  const randomCases: unknown[] = [];
  for (let i = 0; i < 200; i++) {
    const heroCount = 1 + (i % 17 === 0 ? pick(3) : 0);
    const heroes: number[] = [];
    for (let h = 0; h < heroCount; h++) heroes.push(1 + pick(80_000));
    const format = 1 + pick(4);
    const cards: [number, number][] = [];
    const used = new Set<number>();
    let total = 0;
    const entries = 1 + pick(30);
    for (let e = 0; e < entries; e++) {
      let dbf = 1 + pick(120_000);
      while (used.has(dbf)) dbf = 1 + pick(120_000);
      const count = 1 + pick(3);
      if (total + count > 60) break;
      used.add(dbf);
      cards.push([dbf, count]);
      total += count;
    }
    const sideboards =
      i % 7 === 0 && cards.length
        ? [{ card: 1 + pick(120_000), owner: cards[0]![0], count: 1 }]
        : [];
    const def: DeckDefinition = { format, heroes, cards, sideboards };
    const code = encodeDeckstring(def);
    randomCases.push({ index: i, definition: def, code, decoded: decodeDeckstring(code) });
  }
  writer.writeText(
    'deckstring/random-valid.json',
    canonicalJsonFile({ seed: '0x9e3779b9', cases: randomCases }),
  );

  // 20 条非法码：逐条对应 decodeDeckstring 的一个拒绝理由
  const invalid = [
    { label: 'garbage-text', code: 'hello world!!' },
    { label: 'too-long-base64', code: 'A'.repeat(20_000) },
    { label: 'decoded-too-long', code: Buffer.alloc(9000).toString('base64') },
    { label: 'nonzero-reserved-byte', code: b64([0x01, 1, 1, 1, 7, 0, 0, 0]) },
    { label: 'unsupported-version', code: b64([0x00, 2, 1, 1, 7, 0, 0, 0]) },
    { label: 'too-many-heroes', code: b64([0x00, 1, 1, 5, 1, 1, 1, 1, 1, 0, 0, 0]) },
    { label: 'zero-heroes', code: b64([0x00, 1, 1, 0, 0, 0, 0]) },
    {
      label: 'list-count-absurd',
      code: b64([0x00, 1, 1, 1, 7, ...varint(1_000_000), ...new Array<number>(2000).fill(1)]),
    },
    {
      label: 'too-many-cards-61',
      code: b64([0x00, 1, 1, 1, 7, ...varint(61), ...new Array<number>(61).fill(1), 0, 0]),
    },
    {
      label: 'count-overflow',
      code: b64([0x00, 1, 1, 1, 7, 0, 0, 1, ...varint(9), ...varint(1_000_000_000)]),
    },
    {
      label: 'sideboard-list-too-long',
      code: b64([
        0x00,
        1,
        1,
        1,
        7,
        1,
        ...varint(1001),
        0,
        0,
        1,
        ...varint(1_000_000),
        ...new Array<number>(1000).fill(1),
      ]),
    },
    { label: 'varint-overflow', code: b64([0x00, 0x80, 0x80, 0x80, 0x80, 0x10, 1, 1, 7, 0, 0, 0]) },
    { label: 'non-canonical-varint', code: b64([0x00, 0x81, 0x00, 1, 1, 7, 0, 0, 0]) },
    { label: 'truncated-main-list', code: b64([0x00, 1, 1, 1, 7, 1]) },
    { label: 'truncated-sideboard', code: b64([0x00, 1, 1, 1, 7, 1, 9, 0, 0, 1, 1, 10]) },
    { label: 'unsupported-trailing-section', code: b64([0x00, 1, 1, 1, 7, 0, 0, 0, 2]) },
    { label: 'trailing-data-after-end', code: b64([0x00, 1, 1, 1, 7, 0, 0, 0, 0, 99]) },
    { label: 'empty-string', code: '' },
    { label: 'whitespace-only', code: '   ' },
    { label: 'single-zero-byte', code: b64([0x00]) },
  ].map((v) => {
    const r = errorOf(() => decodeDeckstring(v.code));
    return {
      label: v.label,
      code: v.code.length > 200 ? `<${v.code.length} chars>` : v.code,
      codeSha:
        v.code.length > 200 ? createHash('sha256').update(v.code, 'utf8').digest('hex') : null,
      ...(r.ok ? { unexpectedlyDecoded: r.value } : { error: r.error }),
    };
  });
  writer.writeText('deckstring/invalid.json', canonicalJsonFile(invalid));

  return { cases: vectors.length + randomCases.length + invalid.length };
}

/* ================================================================ rules */

/**
 * 覆盖 DSL 全部 13 个算子的 ctx 矩阵。每个 ctx 都取「刚好满足」「刚好不满足」「字段缺省」
 * 三类值——DSL 的核心口径是「字段缺省 = 无法确认 = 不排除」，缺省分支必须被覆盖。
 */
function secretCtxMatrix(): { label: string; ctx: SecretTriggerCtx }[] {
  return [
    { label: 'empty', ctx: {} },
    { label: 'board-free-3', ctx: { ownerMinionsInPlay: 3, ownerBoardOccupancy: 3 } },
    { label: 'board-full-7', ctx: { ownerMinionsInPlay: 7, ownerBoardOccupancy: 7 } },
    {
      label: 'board-occupancy-7-minions-5',
      ctx: { ownerMinionsInPlay: 5, ownerBoardOccupancy: 7 },
    },
    { label: 'owner-hand-0', ctx: { ownerHandSize: 0 } },
    { label: 'owner-hand-3', ctx: { ownerHandSize: 3 } },
    { label: 'owner-hand-10', ctx: { ownerHandSize: 10 } },
    { label: 'actor-minions-0', ctx: { actorMinionsInPlay: 0 } },
    { label: 'actor-minions-1', ctx: { actorMinionsInPlay: 1 } },
    { label: 'actor-minions-4', ctx: { actorMinionsInPlay: 4 } },
    { label: 'owner-minions-1', ctx: { ownerMinionsInPlay: 1 } },
    { label: 'board-fully-known', ctx: { ownerMinionsInPlay: 2, ownerHasUnknownInPlay: false } },
    { label: 'board-has-unknown', ctx: { ownerMinionsInPlay: 2, ownerHasUnknownInPlay: true } },
    { label: 'played-0', ctx: { actorCardsPlayedThisTurn: 0 } },
    { label: 'played-3', ctx: { actorCardsPlayedThisTurn: 3 } },
    { label: 'drawn-1', ctx: { actorCardsDrawnThisTurn: 1 } },
    { label: 'drawn-4', ctx: { actorCardsDrawnThisTurn: 4 } },
    { label: 'attacker-hero', ctx: { attackerIsHero: true } },
    { label: 'attacker-minion', ctx: { attackerIsHero: false } },
    { label: 'target-divine-shield', ctx: { targetHasDivineShield: true } },
    { label: 'target-no-divine-shield', ctx: { targetHasDivineShield: false } },
    { label: 'died-with-deathrattle', ctx: { diedHasDeathrattle: true } },
    { label: 'died-no-deathrattle', ctx: { diedHasDeathrattle: false } },
    { label: 'actor-turn', ctx: { isActorTurn: true } },
    { label: 'opp-turn', ctx: { isActorTurn: false } },
    { label: 'entered-hand-this-turn', ctx: { playedEnteredHandThisTurn: true } },
    { label: 'entered-hand-earlier', ctx: { playedEnteredHandThisTurn: false } },
    { label: 'minion-damage-3', ctx: { minionDamageDealt: 3 } },
    { label: 'minion-damage-6', ctx: { minionDamageDealt: 6 } },
    {
      label: 'all-fields-permissive',
      ctx: {
        ownerMinionsInPlay: 1,
        ownerBoardOccupancy: 1,
        actorMinionsInPlay: 4,
        ownerHandSize: 0,
        actorCardsPlayedThisTurn: 5,
        actorCardsDrawnThisTurn: 5,
        playedEnteredHandThisTurn: true,
        targetHasDivineShield: false,
        attackerIsHero: false,
        diedHasDeathrattle: false,
        isActorTurn: true,
        ownerHasUnknownInPlay: false,
        minionDamageDealt: 10,
      },
    },
  ];
}

/** `rules/secrets.json`：每条 DSL 条件 × 全部 ctx 的判定矩阵 + 触发表派生查询 */
function dumpSecretRules(repoRoot: string, writer: GoldenWriter): DomainStat {
  const raw = JSON.parse(
    fs.readFileSync(path.join(repoRoot, 'data/rules/secrets.json'), 'utf8'),
  ) as { conditions?: Record<string, SecretConditionRule>; aliases?: Record<string, string> };
  const matrix = secretCtxMatrix();
  const conditionIds = Object.keys(raw.conditions ?? {}).sort();
  const conditions = conditionIds.map((cardId) => {
    const rule = raw.conditions![cardId]!;
    const fn = compileSecretCondition(cardId, rule);
    return {
      cardId,
      rule,
      results: matrix.map((m) => ({ ctx: m.label, eliminates: fn(m.ctx) })),
    };
  });

  const triggerIds = Object.keys(SECRET_TRIGGERS).sort();
  const triggers: SecretTrigger[] = [
    ...new Set(Object.values(SECRET_TRIGGERS).flat()),
  ].sort() as SecretTrigger[];
  const eliminations = triggers.map((trigger) => ({
    trigger,
    byCtx: matrix.map((m) => ({ ctx: m.label, ids: secretsEliminatedBy(trigger, m.ctx).sort() })),
    noCtx: secretsEliminatedBy(trigger).sort(),
  }));

  const aliasProbes = [
    ...Object.keys(raw.aliases ?? {}),
    ...triggerIds.slice(0, 40),
    'CORE_EX1_609',
    'VAN_EX1_609',
    'EX1_609',
    'WON_018',
    'NOT_A_SECRET',
    '',
  ].sort();

  writer.writeText(
    'rules/secrets.json',
    canonicalJsonFile({
      ctxMatrix: matrix,
      conditions,
      triggerTable: SECRET_TRIGGERS,
      manualOnly: setToArray(SECRET_MANUAL_ONLY_IDS),
      triggerInfo: Object.fromEntries(
        [...new Set([...triggerIds, ...aliasProbes])]
          .sort()
          .map((id) => [id, secretTriggerInfo(id)]),
      ),
      normalizeSecretId: Object.fromEntries(aliasProbes.map((id) => [id, normalizeSecretId(id)])),
      eliminations,
    }),
  );
  return { cases: conditions.length * matrix.length + eliminations.length };
}

/** `rules/pools.json`：poolRules / drawPool / genPool / specialCounters 对一组卡 id 的判定 */
function dumpPoolRules(writer: GoldenWriter): DomainStat {
  const counterTables: Record<string, ReadonlySet<string>> = {
    ABYSSAL_COUNTER_CARDS,
    CORPSE_COUNTER_CARDS,
    CTHUN_COUNTER_CARDS,
    DRAGON_COUNTER_CARDS,
    EXCAVATE_COUNTER_CARDS,
    GALAKROND_COUNTER_CARDS,
    JADE_COUNTER_CARDS,
    LIBRAM_COUNTER_CARDS,
    POGO_COUNTER_CARDS,
    RELIC_COUNTER_CARDS,
    SCHOOL_COUNTER_CARDS,
    WATCH_POST_COUNTER_CARDS,
  };

  // 探针集：规则表全体 key + 前缀变体（CORE_/VAN_ 归一化路径）+ 几条表外 id
  const base = [...Object.keys(POOL_RULES), ...Object.keys(DRAW_POOL_RULES)].sort();
  const probes = [
    ...base,
    ...base.slice(0, 60).map((id) => `CORE_${id}`),
    ...base.slice(0, 60).map((id) => `VAN_${id}`),
    'CS2_029',
    'EX1_116',
    'NOT_A_CARD',
    '',
  ];
  const uniqueProbes = [...new Set(probes)].sort();

  const poolKinds = uniqueProbes.map((cardId) => ({
    cardId,
    declared: hasDeclaredPoolRule(cardId),
    kind: poolKindOf(cardId) ?? null,
    kindWithName: poolKindOf(cardId, '复活法术', 'SPELL') ?? null,
    drawPool: drawPoolOf(cardId) ?? null,
    genPool: genPoolOf(cardId) ?? null,
  }));

  // cardMatchesDrawPool：一组覆盖各字段的卡 × 全部 drawPool 过滤器
  const sampleCards: { label: string; card: DrawPoolCard }[] = [
    { label: 'minion-3-beast', card: { cost: 3, type: 'MINION', races: ['BEAST'] } },
    { label: 'minion-1-murloc', card: { cost: 1, type: 'MINION', races: ['MURLOC'] } },
    { label: 'spell-5-fire', card: { cost: 5, type: 'SPELL', spellSchool: 'FIRE' } },
    { label: 'weapon-2', card: { cost: 2, type: 'WEAPON' } },
    {
      label: 'minion-7-deathrattle',
      card: { cost: 7, type: 'MINION', mechanics: ['DEATHRATTLE'] },
    },
    { label: 'minion-0-taunt', card: { cost: 0, type: 'MINION', mechanics: ['TAUNT'] } },
    { label: 'hero-power', card: { cost: 2, type: 'HERO_POWER' } },
    {
      label: 'minion-10-dragon',
      card: { cost: 10, type: 'MINION', races: ['DRAGON'], attack: 8, health: 8 },
    },
  ];
  const drawPoolMatches = Object.keys(DRAW_POOL_RULES)
    .sort()
    .map((cardId) => ({
      cardId,
      filter: DRAW_POOL_RULES[cardId]!,
      matches: sampleCards.map((s) => ({
        card: s.label,
        match: cardMatchesDrawPool(s.card, DRAW_POOL_RULES[cardId]!),
      })),
    }));

  const counterIds = [...new Set(Object.values(counterTables).flatMap((t) => [...t]))].sort();
  writer.writeText(
    'rules/pools.json',
    canonicalJsonFile({
      poolKinds,
      sampleCards,
      drawPoolMatches,
      counterTables: Object.fromEntries(
        Object.keys(counterTables)
          .sort()
          .map((k) => [k, setToArray(counterTables[k]!)]),
      ),
      idsTouchCounter: Object.keys(counterTables)
        .sort()
        .map((name) => ({
          table: name,
          hitsFirst: idsTouchCounter(counterIds.slice(0, 1), counterTables[name]!),
          hitsNone: idsTouchCounter(['NOT_A_CARD'], counterTables[name]!),
          hitsAll: idsTouchCounter(counterIds, counterTables[name]!),
        })),
      bgPoolBaseId: [
        'BG_TB_BACON_HERO_01',
        'BGS_001',
        'BGS_001_G',
        'TB_BaconUps_001',
        'CS2_029',
        '',
      ].map((id) => ({ id, base: bgPoolBaseId(id) })),
    }),
  );
  return { cases: poolKinds.length + drawPoolMatches.length };
}

/* ================================================================ cloud */

/** `cloud/<endpoint>/`：cloudStats.test 里各端点的样本载荷 → cloudParse 结果 */
function dumpCloud(writer: GoldenWriter): DomainStat {
  const endpoints: { name: string; inputs: unknown[]; parse: (input: unknown) => unknown }[] = [
    {
      name: 'bg-hero-stats',
      parse: (input) => mapToObject(parseBgHeroStats(input)),
      inputs: [
        {
          heroStats: [
            {
              heroCardId: 'BG_HERO_A',
              averagePosition: 3.42,
              dataPoints: 1000,
              placementDistribution: [
                { rank: 1, percentage: 12.5 },
                { rank: 2, percentage: 14 },
                { rank: 3, percentage: 13 },
                { rank: 4, percentage: 12.5 },
                { rank: 5, percentage: 12 },
              ],
            },
            { heroCardId: '', averagePosition: 4 },
            { notAHero: true },
          ],
        },
        { heroStats: [{ heroCardId: 'BG_NO_DIST', averagePosition: 4.1, dataPoints: 10 }] },
        {
          heroStats: [
            {
              heroCardId: 'BG_BAD_PCT',
              averagePosition: 3,
              dataPoints: 8,
              placementDistribution: [
                { rank: 1, percentage: -1 },
                { rank: 2, percentage: 101 },
                { rank: 3, percentage: Number.NaN },
                { rank: 4, percentage: '12' },
              ],
            },
          ],
        },
        null,
        {},
        { heroStats: 'not-an-array' },
      ],
    },
    {
      name: 'arena-class-stats',
      parse: (input) => mapToObject(parseArenaClassStats(input)),
      inputs: [
        {
          stats: [
            { playerClass: 'mage', playerHeroPower: 'HERO_08bp', totalGames: 100, totalsWins: 56 },
            { playerClass: 'mage', playerHeroPower: 'HERO_08ebp', totalGames: 50, totalsWins: 30 },
            { playerClass: 'warrior', totalGames: 10, totalsWins: 3 },
          ],
        },
        { stats: [] },
        null,
      ],
    },
    {
      name: 'constructed-archetypes',
      parse: (input) => mapToObject(parseConstructedArchetypes(input)),
      inputs: [
        {
          archetypeStats: [
            { name: 'pure-paladin', winrate: 0.55, totalGames: 1200 },
            { name: 'tempo-mage', winrate: 0.48, totalGames: 80 },
            { name: '', winrate: 0.5, totalGames: 1 },
          ],
        },
        {
          archetypeStats: [
            { name: 'big', winrate: 52.5, totalGames: 900 },
            { name: 'fringe', winrate: 0.6, totalGames: 500 },
            { name: 'nan-games', winrate: 50, totalGames: Number.NaN },
          ],
        },
        null,
      ],
    },
    {
      name: 'arena-discover-pool',
      parse: (input) => parseArenaDiscoverPool(input),
      inputs: [{ cardIds: ['CS2_029', 'EX1_116', '', 'CS2_029'] }, {}, null, { cardIds: 'nope' }],
    },
  ];

  for (const ep of endpoints) {
    writer.writeText(`cloud/${ep.name}/input.json`, canonicalJsonFile(ep.inputs));
    writer.writeText(
      `cloud/${ep.name}/parsed.json`,
      canonicalJsonFile(ep.inputs.map((i) => ep.parse(i))),
    );
  }

  // parseArenaCardStats 取两份载荷（match + draft），单独成组
  const arenaCardInputs = [
    {
      match: {
        stats: [
          {
            cardId: 'CS2_029',
            stats: { drawn: 100, drawnThenWin: 55, decksWithCard: 200, decksWithCardThenWin: 110 },
          },
          {
            cardId: 'EX1_294',
            stats: { drawn: 0, drawnThenWin: 0, decksWithCard: 50, decksWithCardThenWin: 25 },
          },
        ],
      },
      draft: {
        stats: [
          { cardId: 'CS2_029', statsByWins: { '0': { offered: 80, picked: 20 } } },
          { cardId: 'EX1_294', statsByWins: { '0': { offered: 40, picked: 10 } } },
        ],
      },
    },
    {
      match: {
        stats: [
          {
            cardId: 'CORE_CS2_029',
            stats: { drawn: 40, drawnThenWin: 20, decksWithCard: 80, decksWithCardThenWin: 44 },
          },
        ],
      },
      draft: {
        stats: [
          {
            cardId: 'CS2_029',
            statsByWins: { '0': { offered: 10, picked: 4 }, '6': { offered: 6, picked: 3 } },
          },
        ],
      },
    },
    { match: null, draft: null },
    { match: { stats: 'nope' }, draft: {} },
  ];
  writer.writeText('cloud/arena-card-stats/input.json', canonicalJsonFile(arenaCardInputs));
  writer.writeText(
    'cloud/arena-card-stats/parsed.json',
    canonicalJsonFile(
      arenaCardInputs.map((i) => mapToObject(parseArenaCardStats(i.match, i.draft))),
    ),
  );

  const constructedCardInputs = [
    [
      [
        {
          cardId: 'CS2_029',
          drawn: 100,
          drawnThenWin: 60,
          drawnBeforeMulligan: 50,
          keptInMulligan: 30,
          inHandAfterMulligan: 40,
          inHandAfterMulliganThenWin: 22,
        },
      ],
      [
        {
          cardId: 'CS2_029',
          drawn: 300,
          drawnThenWin: 150,
          drawnBeforeMulligan: 120,
          keptInMulligan: 40,
          inHandAfterMulligan: 90,
          inHandAfterMulliganThenWin: 45,
        },
      ],
    ],
    [[]],
    [],
  ];
  writer.writeText(
    'cloud/constructed-card-stats/input.json',
    canonicalJsonFile(constructedCardInputs),
  );
  writer.writeText(
    'cloud/constructed-card-stats/parsed.json',
    canonicalJsonFile(
      constructedCardInputs.map((i) =>
        parseConstructedCardStats(i as Parameters<typeof parseConstructedCardStats>[0]),
      ),
    ),
  );

  // 纯函数：单位判定 / 信封 / 缓存键
  writer.writeText(
    'cloud/pure/vectors.json',
    canonicalJsonFile({
      winrateScaleOf: [
        { input: [], probe: 0.5, out: winrateScaleOf([])(0.5) },
        { input: [0.5, 0.6], probe: 0.5, out: winrateScaleOf([0.5, 0.6])(0.5) },
        { input: [0.5, 60], probe: 0.5, out: winrateScaleOf([0.5, 60])(0.5) },
      ],
      wrapCache: wrapCache({ a: 1 }, GOLDEN_NOW_MS),
      isCacheFresh: [0, GOLDEN_NOW_MS, GOLDEN_NOW_MS - 11 * 3600_000].map((fetchedAt) => ({
        fetchedAt,
        fresh: isCacheFresh(fetchedAt, GOLDEN_NOW_MS),
      })),
      constructedCacheSliceKey: [
        ['standard', 'all', 'last-patch'],
        ['wild', 'legend', 'past-7'],
      ].map(([f, r, t]) => ({ args: [f, r, t], key: constructedCacheSliceKey(f!, r!, t!) })),
    }),
  );

  return { cases: endpoints.length + 3 };
}

/* ================================================================ matches */

function rec(ts: number, over: Partial<MatchRecord> = {}): MatchRecord {
  return {
    ts,
    sourceKey: `m-${ts}`,
    result: ts % 2 ? 'WON' : 'LOST',
    turns: 8,
    durationSec: 300,
    myClass: 'MAGE',
    oppClass: 'ROGUE',
    gameType: 'GT_RANKED',
    formatType: 'FT_STANDARD',
    ...over,
  };
}

/** issues() 里带 Date.now 与 `.corrupt-<ts>` 文件名：落盘前归一，只留结构性字段 */
function normalizeIssues(issues: readonly Record<string, unknown>[]): unknown[] {
  return issues.map((i) => {
    const { ts: _ts, backup, ...rest } = i;
    return { ...rest, ...(backup === undefined ? {} : { hasBackup: true }) };
  });
}

const BASE = Date.UTC(2026, 0, 15, 12);
const DAY = 86_400_000;

/** `matches/<case>/`：WAL + snapshot → MatchStore 重放后的 list / summary / page */
function dumpMatches(writer: GoldenWriter): DomainStat {
  const cases: {
    name: string;
    snapshot: unknown;
    wal: unknown[];
    archive?: MatchRecord[];
  }[] = [
    {
      name: 'snapshot-only',
      snapshot: [rec(BASE), rec(BASE + DAY), rec(BASE + 2 * DAY, { myClass: 'DRUID' })],
      wal: [],
    },
    {
      name: 'wal-append-and-note',
      snapshot: [rec(BASE), rec(BASE + DAY)],
      wal: [
        { op: 'append', rec: rec(BASE + 2 * DAY, { result: 'TIED' }) },
        { op: 'append', rec: rec(BASE + 3 * DAY) },
        { op: 'note', key: `m-${BASE + DAY}`, note: '这局被记了一条笔记' },
        { op: 'sidecar', key: `m-${BASE}`, bgRating: 7200 },
      ],
    },
    {
      name: 'wal-broken-tail',
      snapshot: [rec(BASE)],
      wal: [
        { op: 'append', rec: rec(BASE + DAY) },
        '{"op":"append","rec":{"ts":',
        { op: 'nonsense' },
        { op: 'append', rec: rec(BASE + 2 * DAY) },
      ],
    },
    {
      name: 'snapshot-corrupt-elements',
      snapshot: [rec(BASE), { ts: 'not-a-number' }, null, rec(BASE + DAY), { result: 'WON' }],
      wal: [],
    },
    {
      name: 'snapshot-root-corrupt',
      snapshot: '{ this is not json',
      wal: [{ op: 'append', rec: rec(BASE + DAY) }],
    },
    {
      name: 'with-archive',
      snapshot: [rec(BASE + 10 * DAY), rec(BASE + 11 * DAY)],
      wal: [],
      archive: [
        rec(BASE, { myClass: 'WARRIOR' }),
        rec(BASE + DAY),
        rec(BASE + 2 * DAY, { gameType: 'GT_ARENA' }),
        rec(Date.UTC(2026, 5, 15, 12), { result: 'TIED' }),
      ],
    },
    {
      name: 'mixed-modes-for-filters',
      snapshot: [
        rec(BASE, { gameType: 'GT_RANKED', myClass: 'MAGE', oppClass: 'DRUID', result: 'WON' }),
        rec(BASE + DAY, { gameType: 'GT_ARENA', myClass: 'ROGUE', result: 'LOST' }),
        rec(BASE + 2 * DAY, { gameType: 'GT_BATTLEGROUNDS', myClass: undefined, bgPlace: 2 }),
        rec(BASE + 3 * DAY, { gameType: 'GT_CASUAL', formatType: 'FT_WILD', result: 'WON' }),
        rec(BASE + 4 * DAY, { gameType: 'GT_RANKED', deckCode: 'AAE', deckName: '测试卡组' }),
      ],
      wal: [],
    },
  ];

  for (const c of cases) {
    const dir = tmpDir('matches');
    try {
      const file = path.join(dir, 'matches.json');
      const snapshotText =
        typeof c.snapshot === 'string' ? c.snapshot : `${JSON.stringify(c.snapshot, null, 1)}\n`;
      fs.writeFileSync(file, snapshotText);
      const walText = c.wal
        .map((op) => (typeof op === 'string' ? op : JSON.stringify(op)))
        .map((line) => `\n${line}\n`)
        .join('');
      if (walText) fs.writeFileSync(`${file}.wal`, walText);
      if (c.archive) appendMatchArchive(matchArchivePath(file), c.archive);

      const store = new MatchStore(file);
      const expected = {
        list: store.list(),
        total: store.list().length,
        archivedCount: store.archivedCount(),
        archiveIndex: store.archiveIndex(),
        archiveMonths: store.archiveMonths(),
        page_0_2: store.page(0, 2),
        page_1_2: store.page(1, 2),
        page_all_with_archive: store.page(0, 50, undefined, undefined, { includeArchived: true }),
        summary: store.summary(),
        summary_ranked: store.summary({ gameType: 'GT_RANKED' }),
        summary_with_archive: store.summary(undefined, { includeArchived: true }),
        issues: normalizeIssues(store.issues() as unknown as Record<string, unknown>[]),
      };
      writer.writeText(`matches/${c.name}/snapshot.json`, snapshotText);
      writer.writeText(`matches/${c.name}/wal.jsonl`, walText);
      if (c.archive) {
        writer.writeText(
          `matches/${c.name}/archive.jsonl`,
          `${c.archive.map((r) => JSON.stringify(r)).join('\n')}\n`,
        );
      }
      writer.writeText(`matches/${c.name}/expected.json`, canonicalJsonFile(expected));
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
  return { cases: cases.length };
}

/* ================================================================ arena */

const ARENA_L = (s: string, time = '12:34:56.0000000'): string => `D ${time} ${s}`;

/** `arena/<case>/`：Arena.log / Decks.log 片段 → ArenaStore 轮次表 */
function dumpArena(repoRoot: string, writer: GoldenWriter): DomainStat {
  const fixtureDir = path.join(repoRoot, 'src/main/test/fixtures/arena-underground-2026-09-10');
  const cases: { name: string; arena: string[]; decks?: string[] }[] = [
    {
      name: 'draft-basic',
      arena: [
        ARENA_L('DraftManager.OnBegin()'),
        ARENA_L('DraftManager.OnHeroChosen(): hero=whatever Hero Card = HERO_08'),
        ARENA_L('Client chooses: 火球术 (CS2_029)'),
        ARENA_L('Client chooses: 水元素 (CS2_033)'),
        ARENA_L('some unrelated noise'),
        ARENA_L('DraftManager.OnChoicesAndContents()'),
        ARENA_L('Draft deck contains card EX1_116'),
        ARENA_L('Draft deck contains card CS2_029'),
      ],
    },
    {
      name: 'draft-mode-underground-then-done',
      arena: [
        ARENA_L('DraftManager.OnBegin()'),
        ARENA_L('DraftManager.OnHeroChosen(): hero=whatever Hero Card = HERO_01'),
        ARENA_L('Client chooses: 斩杀 (EX1_607)'),
        ARENA_L('DraftManager.OnChoicesAndContents()'),
        ARENA_L('Draft deck contains card EX1_607'),
        ARENA_L('DraftManager.OnDraftModeChanged() - mode=DRAFTING'),
        ARENA_L('DraftManager.OnDraftModeChanged() - mode=IN_REWARDS'),
      ],
    },
    {
      name: 'redraft',
      arena: [
        ARENA_L('DraftManager.OnBegin()'),
        ARENA_L('DraftManager.OnHeroChosen(): hero=whatever Hero Card = HERO_05'),
        ARENA_L('Client chooses: 奥术飞弹 (EX1_277)'),
        ARENA_L('DraftManager.OnChoicesAndContents()'),
        ARENA_L('Draft deck contains card EX1_277'),
        ARENA_L('DraftManager.OnBeginRedraft()'),
        ARENA_L('Client chooses: 火球术 (CS2_029)'),
      ],
    },
    {
      name: 'multi-day-times',
      arena: [
        ARENA_L('DraftManager.OnBegin()', '23:50:00.0000000'),
        ARENA_L('DraftManager.OnHeroChosen(): hero=x Hero Card = HERO_02', '23:55:00.0000000'),
        ARENA_L('Client chooses: 治疗之环 (EX1_621)', '00:10:00.0000000'),
        ARENA_L('Client chooses: 圣光术 (CS1_112)', '01:00:00.0000000'),
      ],
    },
    {
      name: 'real-fixture-arena-log',
      arena: fs
        .readFileSync(path.join(fixtureDir, 'Arena.log'), 'utf8')
        .split('\n')
        .filter((l) => l.length > 0)
        .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l)),
      decks: fs
        .readFileSync(path.join(fixtureDir, 'Decks.log'), 'utf8')
        .split('\n')
        .filter((l) => l.length > 0)
        .map((l) => (l.endsWith('\r') ? l.slice(0, -1) : l)),
    },
  ];

  for (const c of cases) {
    const dir = tmpDir('arena');
    const store = new ArenaStore(path.join(dir, 'arena.json'), {
      persistDebounceMs: 0,
      now: goldenNow,
    });
    try {
      feedArenaLog(store, c.arena);
      writer.writeText(`arena/${c.name}/Arena.log`, `${c.arena.join('\r\n')}\r\n`);
      if (c.decks) writer.writeText(`arena/${c.name}/Decks.log`, `${c.decks.join('\r\n')}\r\n`);
      const runs = store.list();
      writer.writeText(
        `arena/${c.name}/runs.json`,
        canonicalJsonFile(
          normalizeArenaRunIds(
            {
              runs,
              current: store.current() ?? null,
              draftMode: store.draftMode() ?? null,
              issues: normalizeIssues(store.issues() as unknown as Record<string, unknown>[]),
              nowMs: GOLDEN_NOW_MS,
            },
            runs,
          ),
        ),
      );
    } finally {
      store.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
  return { cases: cases.length };
}

/* ================================================================ time */

/** `time/`：logTime 的多日锚点向量（L7 的全部导出面） */
function dumpTime(writer: GoldenWriter): DomainStat {
  const timeParts = [
    '00:00:00.0000000',
    '01:02:03.5000000',
    '1:02:03',
    '10:00:00.0000000',
    '23:59:59.9999999',
    '00:00:01.5',
    '坏时间',
    '',
    '24:00:00',
    '9:5:3',
  ];
  const lines = [
    'D 00:00:02.0000000 x',
    'I 12:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME',
    'W 23:50:00.1234567 something',
    'E 06:30:00 no fraction',
    '没有级别前缀的行',
    'D not-a-time body',
  ];
  const anchors = [
    Date.UTC(2026, 8, 18, 0, 30),
    Date.UTC(2026, 8, 18, 12, 0),
    Date.UTC(2026, 8, 18, 23, 30),
    0,
  ];
  const sessionKeys = [
    'Hearthstone_2026_09_17_20_00_00',
    'Hearthstone_2026-09-17_20_00_00',
    'Hearthstone_no_date',
    '',
  ];

  // LogDayCursor：一段跨三天的时刻序列（含乱序回退），逐步输出
  const cursorRuns = [
    {
      label: 'three-days-forward',
      startDay: Date.UTC(2026, 8, 15),
      limit: Date.UTC(2026, 8, 18, 12),
      tods: ['09:00:00', '18:00:00', '08:00:00', '20:00:00', '07:00:00', '21:00:00'],
    },
    {
      label: 'out-of-order-not-a-day-flip',
      startDay: Date.UTC(2026, 8, 15),
      limit: Date.UTC(2026, 8, 15, 23),
      tods: ['09:00:00', '09:05:00', '09:04:30', '09:06:00'],
    },
    {
      label: 'clamped-by-limit',
      startDay: Date.UTC(2026, 8, 15),
      limit: Date.UTC(2026, 8, 15, 10),
      tods: ['09:00:00', '20:00:00', '05:00:00'],
    },
    { label: 'inactive-cursor', startDay: 0, limit: Date.UTC(2026, 8, 15, 10), tods: ['09:00:00'] },
  ].map((run) => {
    const cursor = new LogDayCursor();
    cursor.reset(run.startDay);
    return {
      label: run.label,
      startDay: run.startDay,
      limit: run.limit,
      active: cursor.active,
      steps: run.tods.map((tod) => ({
        tod,
        ts: cursor.active ? cursor.resolve(logTimeOfDayMs(tod)!, run.limit) : null,
      })),
    };
  });

  writer.writeText(
    'time/vectors.json',
    canonicalJsonFile({
      tz: 'UTC',
      logTimeOfDayMs: timeParts.map((t) => ({ input: t, out: logTimeOfDayMs(t) })),
      logTimeTicks: lines.map((l) => ({ input: l, out: logTimeTicks(l) })),
      lineTimeOfDayMs: lines.map((l) => ({ input: l, out: lineTimeOfDayMs(l) })),
      dayStartMs: anchors.map((a) => ({ input: a, out: dayStartMs(a) })),
      sessionDayStartMs: sessionKeys.map((k) => ({ input: k, out: sessionDayStartMs(k) })),
      anchoredLogTimeMs: anchors.flatMap((anchor) =>
        ['23:50:00', '10:00:00', '00:10:00'].map((tod) => ({
          anchor,
          tod,
          out: anchoredLogTimeMs(logTimeOfDayMs(tod)!, anchor),
        })),
      ),
      logDayCursor: cursorRuns,
    }),
  );
  return { cases: cursorRuns.length + timeParts.length };
}

/* ================================================================ counters */

/** `counters/`：shared/counters 与 specialCounters 的纯函数向量（对局内计数值见 power/**\/vm.json） */
function dumpCounters(writer: GoldenWriter): DomainStat {
  const vis: CounterVis[] = ['auto', 'always', 'never'];
  writer.writeText(
    'counters/vectors.json',
    canonicalJsonFile({
      specialCounterIds: [...SPECIAL_COUNTER_IDS],
      singletonCounterIds: setToArray(SINGLETON_COUNTER_IDS as ReadonlySet<string>),
      defaultCounterModes: defaultCounterModes(),
      shouldShowCounter: [...vis, undefined].flatMap((mode) =>
        [true, false].map((auto) => ({
          mode: mode ?? null,
          auto,
          out: shouldShowCounter(mode, auto),
        })),
      ),
      counterVisSelectValue: ['auto', 'always', 'never', 'nonsense', ''].map((v) => ({
        input: v,
        out: counterVisSelectValue(v),
      })),
      counterSideAvailable: SPECIAL_COUNTER_IDS.flatMap((id) =>
        (['mine', 'opp'] as const).map((side) => ({
          id,
          side,
          out: counterSideAvailable(id, side),
        })),
      ),
      sanitizeCounterModes: [
        undefined,
        null,
        {},
        { dragon: { mine: 'always', opp: 'never' } },
        { dragon: { mine: 'nonsense' } },
        'not-an-object',
      ].map((raw) => ({ input: raw ?? null, out: sanitizeCounterModes(raw) ?? null })),
      cthunPiecesCount: [
        [0, 0, 0, 0],
        [1, 0, 0, 0],
        [1, 1, 1, 1],
        [2, 3, 4, 5],
      ].map(([e, b, m, h]) => ({ args: [e, b, m, h], out: cthunPiecesCount(e!, b!, m!, h!) })),
      titanAbilitiesUsed: [
        [0, 0, 0],
        [1, 0, 1],
        [1, 1, 1],
      ].map(([a, b, c]) => ({ args: [a, b, c], out: titanAbilitiesUsed(a!, b!, c!) })),
      bgPoolCopiesForTier: [undefined, 0, 1, 2, 3, 4, 5, 6, 7, 8].map((tier) => ({
        tier: tier ?? null,
        out: bgPoolCopiesForTier(tier) ?? null,
      })),
      bgPoolRemaining: [
        [0, undefined],
        [0, 18],
        [5, 18],
        [20, 18],
      ].map(([seen, copies]) => ({
        seen,
        copies: copies ?? null,
        out: bgPoolRemaining(seen!, copies) ?? null,
      })),
    }),
  );
  return { cases: 1 };
}

/* ================================================================ 入口 */

/**
 * 卡库快照抽样（`crates/hm-golden/tests/cards_snapshot.rs` 的夹具）。
 *
 * 这份夹具原先由 W1-cards-cloud 用一条 `node -e` 现场产生并直接提交。`GoldenWriter.commit()`
 * 会先整棵删除 `fixtures/golden/` 再落盘（为的是「再生一次逐字节相同、不留僵尸文件」），
 * 于是任何**不由导出器产出**的夹具在下一次 `npm run dump-golden` 时被静默删掉——
 * 而 cards_snapshot.rs 在文件缺失时 `println!("skip")` 直接返回，门禁不会红（§9.1 的零匹配静默绿）。
 * 把它收进导出器，两边就只有一个来源。
 *
 * 抽样口径与原命令一致、且确定性：按 `sha256(id)` 十六进制升序取前 50 张。
 */
function dumpCardsSnapshotSample(repoRoot: string, writer: GoldenWriter): DomainStat {
  const { cards, info } = loadBundledSnapshot(repoRoot);
  const sample = [...cards]
    .sort((a, b) => {
      const ha = createHash('sha256').update(a.id).digest('hex');
      const hb = createHash('sha256').update(b.id).digest('hex');
      return ha < hb ? -1 : ha > hb ? 1 : 0;
    })
    .slice(0, CARDS_SAMPLE_SIZE);
  writer.writeText(
    'cards/snapshot-zhCN-sample.json',
    canonicalJsonFile({
      _comment:
        '由 node -e 从 data/cards-snapshot-zhCN.json.gz 现场产生（W1-cards-cloud 自建夹具）；抽样口径：按 sha256(id) 升序取前 50。',
      locale: info.locale,
      build: info.build,
      generatedAt: info.generatedAt,
      cardCount: info.cardCount,
      cards: sample,
    }),
  );
  return { cases: sample.length };
}

export function dumpOtherDomains(
  repoRoot: string,
  writer: GoldenWriter,
): Record<string, DomainStat> {
  return {
    cards: dumpCardsSnapshotSample(repoRoot, writer),
    deckstring: dumpDeckstring(writer),
    'rules/secrets': dumpSecretRules(repoRoot, writer),
    'rules/pools': dumpPoolRules(writer),
    cloud: dumpCloud(writer),
    matches: dumpMatches(writer),
    arena: dumpArena(repoRoot, writer),
    time: dumpTime(writer),
    counters: dumpCounters(writer),
  };
}
