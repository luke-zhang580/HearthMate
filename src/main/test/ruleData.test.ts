/**
 * 规则表外置（docs/12 §1.3-5 / §7.2-2）：data/rules/*.json 是唯一数据源，
 * 代码只做载入、校验与求值；奥秘条件走声明式 DSL，覆盖不了的留 lambda 兜底。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  loadRuleFile,
  ruleDataIssues,
  ruleGameBuild,
  stringListRecord,
  stringRecord,
  stringSet,
} from '../hs/ruleData';
import { ALL_RULE_TABLES } from '../hs/ruleTables';
import {
  compileSecretCondition,
  registerSecretCodeCondition,
  SECRET_MANUAL_ONLY_IDS,
  SECRET_TRIGGERS,
  secretsEliminatedBy,
  type SecretTriggerCtx,
} from '../hs/secrets';
import { GENERATED_GENPOOL, MANUAL_GENPOOL } from '../hs/outFinder';
import { DRAW_POOL_RULES, POOL_RULES } from '../hs/poolRules';
import { DECK_AFFECT_RULES } from '../hs/deckAffect';
import { ORACLE_RULES } from '../hs/oracles';
import { DRAGON_COUNTER_CARDS, PLAYER_COUNTER_TAGS } from '../hs/specialCounters';

const RULES_DIR = path.resolve(__dirname, '..', '..', '..', 'data', 'rules');
const readRules = (file: string): Record<string, unknown> =>
  JSON.parse(fs.readFileSync(path.join(RULES_DIR, file), 'utf8')) as Record<string, unknown>;

const FILES = [
  ['secrets.json', 'hearthmate.rules.secrets/1'],
  ['poolRules.json', 'hearthmate.rules.poolRules/1'],
  ['specialCounters.json', 'hearthmate.rules.specialCounters/1'],
  ['genPool.json', 'hearthmate.rules.genPool/1'],
  ['oracles.json', 'hearthmate.rules.oracles/1'],
  ['deckAffect.json', 'hearthmate.rules.deckAffect/1'],
] as const;

test('规则外置：六份 JSON 都带 schema / gameBuild / generatedAt，且能被载入', () => {
  assert.deepEqual(ruleDataIssues(), [], '正常仓库不应有载入问题');
  for (const [file, schema] of FILES) {
    const raw = readRules(file);
    assert.equal(raw.schema, schema, `${file} schema`);
    assert.match(String(raw.gameBuild), /^\d+$/, `${file} 必须登记 gameBuild`);
    assert.match(String(raw.generatedAt), /^\d{4}-\d{2}-\d{2}$/, `${file} generatedAt`);
    assert.notEqual(loadRuleFile(file, schema), null, `${file} 应能载入`);
  }
});

test('规则外置：各模块导出的表就是 JSON 里的内容（没有第二份写死的表）', () => {
  const secrets = readRules('secrets.json');
  assert.deepEqual(
    Object.keys(SECRET_TRIGGERS).sort(),
    Object.keys(secrets.triggers as object).sort(),
  );
  assert.deepEqual(
    [...SECRET_MANUAL_ONLY_IDS].sort(),
    [...(secrets.manualOnly as string[])].sort(),
  );

  const pools = readRules('poolRules.json') as {
    pool: { rules: object };
    drawPool: { rules: object };
  };
  assert.deepEqual(Object.keys(POOL_RULES).sort(), Object.keys(pools.pool.rules).sort());
  assert.deepEqual(Object.keys(DRAW_POOL_RULES).sort(), Object.keys(pools.drawPool.rules).sort());

  const genPool = readRules('genPool.json') as {
    generated: { rules: object };
    manual: { rules: object };
  };
  assert.deepEqual(
    Object.keys(GENERATED_GENPOOL).sort(),
    Object.keys(genPool.generated.rules).sort(),
  );
  assert.deepEqual(Object.keys(MANUAL_GENPOOL).sort(), Object.keys(genPool.manual.rules).sort());

  const counters = readRules('specialCounters.json') as {
    tables: Record<string, string[]>;
    playerCounterTags: Record<string, string>;
  };
  assert.deepEqual(
    [...DRAGON_COUNTER_CARDS].sort(),
    [...counters.tables.DRAGON_COUNTER_CARDS].sort(),
  );
  assert.deepEqual(
    Object.keys(PLAYER_COUNTER_TAGS).sort(),
    Object.keys(counters.playerCounterTags).sort(),
  );

  assert.deepEqual(
    Object.keys(ORACLE_RULES).sort(),
    Object.keys((readRules('oracles.json') as { rules: object }).rules).sort(),
  );
  assert.deepEqual(
    Object.keys(DECK_AFFECT_RULES).sort(),
    Object.keys((readRules('deckAffect.json') as { rules: object }).rules).sort(),
  );
});

test('规则外置：ruleMeta 用 JSON 文件头的 gameBuild 填每张表（§1.3-5 的空字段）', () => {
  const build = ruleGameBuild();
  assert.match(build, /^\d+$/, 'gameBuild 必须来自规则文件');
  assert.ok(ALL_RULE_TABLES.length >= 6);
  for (const table of ALL_RULE_TABLES) {
    assert.equal(table.gameBuild, build, `${table.name} 必须登记 gameBuild`);
  }
});

test('规则外置：文件缺失 / schema 不符按空表降级并留痕，不半份表继续跑', () => {
  const before = ruleDataIssues().length;
  assert.equal(loadRuleFile('不存在的表.json', 'x/1'), null);
  assert.equal(loadRuleFile('secrets.json', '错误的schema/9'), null);
  const issues = ruleDataIssues();
  assert.equal(issues.length, before + 2);
  assert.match(issues[issues.length - 1], /schema/);
});

test('规则外置：外部 JSON 的脏数据在入口就被过滤', () => {
  assert.deepEqual(stringRecord({ a: 'x', b: 1, c: '' }), { a: 'x' });
  assert.deepEqual(stringListRecord({ a: ['x', 2, 'y'], b: 'no' }), { a: ['x', 'y'] });
  assert.deepEqual([...stringSet(['a', 3, 'b'])], ['a', 'b']);
  assert.deepEqual([...stringSet('not an array')], []);
});

/* ---------------- 奥秘条件 DSL ---------------- */

const CTX: SecretTriggerCtx = {
  ownerMinionsInPlay: 2,
  ownerBoardOccupancy: 2,
  actorMinionsInPlay: 3,
  ownerHandSize: 4,
  actorCardsPlayedThisTurn: 3,
  actorCardsDrawnThisTurn: 2,
  playedEnteredHandThisTurn: true,
  targetHasDivineShield: false,
  attackerIsHero: false,
  diedHasDeathrattle: false,
  isActorTurn: true,
  ownerHasUnknownInPlay: false,
  minionDamageDealt: 5,
};

test('奥秘 DSL：各算子按语义求值，条件满足才放行', () => {
  const yes = (op: string, extra: Record<string, unknown> = {}) =>
    compileSecretCondition('X', { all: [{ op, ...extra }] })(CTX);
  assert.equal(yes('boardFree', { side: 'owner' }), true);
  assert.equal(yes('handLt', { side: 'owner', value: 10 }), true);
  assert.equal(yes('handLt', { side: 'owner', value: 3 }), false);
  assert.equal(yes('minionsAtLeast', { side: 'actor', value: 3 }), true);
  assert.equal(yes('minionsAtLeast', { side: 'actor', value: 4 }), false);
  assert.equal(yes('minionsExactly', { side: 'owner', value: 2 }), true);
  assert.equal(yes('boardFullyKnown', { side: 'owner' }), true);
  assert.equal(yes('actorPlayedAtLeast', { value: 3 }), true);
  assert.equal(yes('actorDrawnAtLeast', { value: 3 }), false);
  assert.equal(yes('attackerIsMinion'), true);
  assert.equal(yes('targetNoDivineShield'), true);
  assert.equal(yes('diedNoDeathrattle'), true);
  assert.equal(yes('actorTurn'), true);
  assert.equal(yes('playedEnteredHandThisTurn'), true);
  assert.equal(yes('minionDamageAtLeast', { value: 3 }), true);
  assert.equal(yes('minionDamageAtLeast', { value: 9 }), false);
});

test('奥秘 DSL：ctx 字段缺省 / 算子不认识一律判否（宁可漏排除）', () => {
  assert.equal(
    compileSecretCondition('X', { all: [{ op: 'boardFree', side: 'owner' }] })({}),
    false,
  );
  assert.equal(compileSecretCondition('X', { all: [{ op: '没这个算子' }] })(CTX), false);
  assert.equal(compileSecretCondition('X', { all: [] })(CTX), false, '空规则视为表脏');
  assert.equal(
    compileSecretCondition('X', {
      all: [{ op: 'actorTurn' }, { op: 'minionsAtLeast', side: 'owner', value: 9 }],
    })(CTX),
    false,
    'all 是逐条与',
  );
});

test('奥秘 DSL：impl=code 转交代码兜底，未登记时永不排除', () => {
  const unregistered = compileSecretCondition('NO_CODE_YET', { impl: 'code' });
  assert.equal(unregistered(CTX), false, '没有兜底实现 = 永不自动排除');
  registerSecretCodeCondition('HAS_CODE', (ctx) => ctx.ownerHandSize === 4);
  const registered = compileSecretCondition('HAS_CODE', { impl: 'code' });
  assert.equal(registered(CTX), true);
  assert.equal(registered({}), false);
});

test('奥秘 DSL：真实规则仍按原语义排除（满场不排除召唤类、满手不排除入手类）', () => {
  // 镜像实体 EX1_294：奥秘方场满时不得排除
  const full: SecretTriggerCtx = { ownerBoardOccupancy: 7, ownerMinionsInPlay: 7 };
  assert.equal(secretsEliminatedBy('MINION_PLAYED', full).includes('EX1_294'), false);
  const free: SecretTriggerCtx = {
    ownerBoardOccupancy: 1,
    ownerMinionsInPlay: 1,
    ownerHandSize: 3,
  };
  assert.equal(secretsEliminatedBy('MINION_PLAYED', free).includes('EX1_294'), true);
  // 寒冰克隆 ICC_082：满手不得排除
  assert.equal(
    secretsEliminatedBy('MINION_PLAYED', { ownerHandSize: 10, ownerBoardOccupancy: 1 }).includes(
      'ICC_082',
    ),
    false,
  );
  assert.equal(secretsEliminatedBy('MINION_PLAYED', free).includes('ICC_082'), true);
  // 仅手动表里的奥秘永不自动排除
  for (const id of SECRET_MANUAL_ONLY_IDS) {
    for (const trigger of SECRET_TRIGGERS[id] ?? []) {
      assert.equal(secretsEliminatedBy(trigger, free).includes(id), false, `${id} 只能手动排除`);
    }
  }
});
