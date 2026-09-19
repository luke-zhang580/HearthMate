/**
 * 规则表一致性（C-12）：6 张卡牌 id 表 × HearthstoneJSON 快照夹具。
 * 表本身已外置到 data/rules/*.json（本文件经各模块的导出读到的就是 JSON 内容）；
 * 夹具由 scripts/build-rule-fixture.mjs 生成，只含表内 id；表里新增一个夹具没有的 id
 * 就会在这里报警——先对着 HSJSON 核实，再重生成夹具。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { ALL_RULE_TABLES, allRuleCardIds } from '../hs/ruleTables';
import type { RuleTable } from '../hs/ruleMeta';
import {
  GENERATED_GENPOOL,
  GENPOOL_RULES,
  MANUAL_GENPOOL,
  genPoolNeedsKlass,
} from '../hs/outFinder';
import { DRAW_POOL_RULES, POOL_RULES, poolKindOf } from '../hs/poolRules';
import { SECRET_MANUAL_ONLY_IDS, SECRET_TRIGGER_CONDITIONS, SECRET_TRIGGERS } from '../hs/secrets';
import { SPECIAL_COUNTER_IDS } from '../../shared/counters.js';
import { defaultCounterModes } from '../hs/specialCounters';

interface RuleCard {
  id: string;
  name: string;
  type: string;
  cost: number;
  cardClass?: string;
  classes?: string[];
  mechanics?: string[];
  races?: string[];
  spellSchool?: string;
  rarity?: string;
  set?: string;
  collectible?: boolean;
  text?: string;
}

const FIXTURE = path.join(
  __dirname,
  '..',
  '..',
  '..',
  'src',
  'main',
  'test',
  'fixtures',
  'ruleCards.json',
);

function loadFixture(): Map<string, RuleCard> {
  const raw = JSON.parse(fs.readFileSync(FIXTURE, 'utf8')) as { cards: RuleCard[] };
  return new Map(raw.cards.map((c) => [c.id, c]));
}

const cards = loadFixture();

test('ruleTables: 每张表都登记了 src 与核对日期，表名不重复', () => {
  const names = new Set<string>();
  for (const t of ALL_RULE_TABLES) {
    assert.ok(t.src.length > 0, `${t.name} 缺 src`);
    assert.match(t.verified, /^\d{4}-\d{2}-\d{2}$/, `${t.name} verified`);
    assert.ok(!names.has(t.name), `重复登记 ${t.name}`);
    names.add(t.name);
    assert.ok(t.ids.length > 0, `${t.name} 空表`);
  }
  // 六张表的家族都在：墓地池 / 抽牌池 / 生成池 / Oracle / 减费联动 / 奥秘 / 计数器
  for (const must of [
    'POOL_RULES',
    'DRAW_POOL_RULES',
    'GENERATED_GENPOOL',
    'MANUAL_GENPOOL',
    'ORACLE_RULES',
    'DECK_AFFECT_RULES',
    'SECRET_TRIGGERS',
    'LIBRAM_CARDS',
  ]) {
    assert.ok(names.has(must), `未登记 ${must}`);
  }
});

test('ruleTables: 表内每个 id 都存在于 HSJSON 快照夹具（改卡 / 拼错即报警）', () => {
  const missing: string[] = [];
  for (const t of ALL_RULE_TABLES) {
    for (const id of t.ids) if (!cards.has(id)) missing.push(`${t.name}:${id}`);
  }
  assert.deepEqual(missing, [], '夹具缺 id：先核对 HSJSON，再 node scripts/build-rule-fixture.mjs');
  // 夹具不含表外 id（夹具与表同步生成，多出来说明表删了 id 但没重生成夹具）
  const referenced = new Set(allRuleCardIds());
  const extra = [...cards.keys()].filter((id) => !referenced.has(id));
  assert.deepEqual(extra, [], '夹具有表外 id：重跑 scripts/build-rule-fixture.mjs');
});

function checkExpect(t: RuleTable, c: RuleCard): string | null {
  const e = t.expect;
  if (!e) return null;
  if (e.types && !e.types.includes(c.type)) {
    return `${t.name}:${c.id} 类型 ${c.type} 不在 ${e.types.join('/')}`;
  }
  if (e.set && c.set !== e.set) return `${t.name}:${c.id} 系列 ${c.set} ≠ ${e.set}`;
  if (e.mechanic && !(c.mechanics ?? []).includes(e.mechanic)) {
    return `${t.name}:${c.id} 缺机制 ${e.mechanic}`;
  }
  // 名称 / 卡文类断言允许登记免检 id（理由写在登记处）；类型 / 系列 / 机制不给豁免
  if (e.exceptions?.includes(c.id)) return null;
  if (e.namePattern && !e.namePattern.test(c.name)) {
    return `${t.name}:${c.id} 名称「${c.name}」不匹配`;
  }
  if (e.textPattern && !e.textPattern.test(c.text ?? '')) return `${t.name}:${c.id} 卡文不匹配`;
  if (
    e.namePatternOrText &&
    !e.namePatternOrText.test(c.name) &&
    !e.namePatternOrText.test(c.text ?? '')
  ) {
    return `${t.name}:${c.id} 名称与卡文都不匹配`;
  }
  return null;
}

test('ruleTables: 免检 id 必须真的在表里，且只用于名称 / 卡文类断言（不许豁免类型）', () => {
  for (const t of ALL_RULE_TABLES) {
    const e = t.expect;
    if (!e?.exceptions) continue;
    for (const id of e.exceptions) {
      assert.ok(t.ids.includes(id), `${t.name} 免检了表外 id ${id}`);
    }
    assert.ok(
      e.namePattern || e.textPattern || e.namePatternOrText,
      `${t.name} 登记了免检却没有名称 / 卡文断言`,
    );
  }
});

test('ruleTables: 类型 / 机制 / 名称 / 卡文符合各表语义', () => {
  const problems: string[] = [];
  for (const t of ALL_RULE_TABLES) {
    for (const id of t.ids) {
      const c = cards.get(id);
      if (!c) continue;
      const p = checkExpect(t, c);
      if (p) problems.push(p);
    }
  }
  assert.deepEqual(problems, []);
});

test('ruleTables: 生成池语义——手写表覆盖生成表、需要职业的规则有职业来源', () => {
  for (const id of Object.keys(MANUAL_GENPOOL)) {
    assert.deepEqual(GENPOOL_RULES[id], MANUAL_GENPOOL[id], `${id} 手写规则应压过生成表`);
  }
  // Discover 缺省排除自身；随机生成（非 Discover）一律 excludeSelf: false（C-06）
  const c = cards;
  let randomWithoutFlag = 0;
  let discoverWithFlag = 0;
  for (const [id, f] of Object.entries(GENERATED_GENPOOL)) {
    if (MANUAL_GENPOOL[id]) continue;
    const text = c.get(id)?.text ?? '';
    if (f.branches) continue;
    const isDiscover = /\bDiscover\b/i.test(text);
    if (!isDiscover && f.excludeSelf !== false) randomWithoutFlag++;
    if (isDiscover && !/\brandom\b/i.test(text) && f.excludeSelf === false) discoverWithFlag++;
  }
  assert.equal(randomWithoutFlag, 0, '随机生成规则缺 excludeSelf: false');
  assert.equal(discoverWithFlag, 0, '纯 Discover 规则不该写 excludeSelf: false');
  // 需要职业的收藏池规则：要么 anyClass / poolClasses，要么 classOnly / excludePlayerClass（都合法）
  for (const [id, f] of Object.entries(GENPOOL_RULES)) {
    if (genPoolNeedsKlass(f)) {
      assert.ok(!f.anyClass, `${id} anyClass 与需要职业矛盾`);
    }
  }
});

test('ruleTables: 墓地池 / 抽牌池 / 生成池 id 的名称兜底不变量对全夹具真名成立（C-01）', () => {
  for (const id of [...Object.keys(GENPOOL_RULES), ...Object.keys(DRAW_POOL_RULES)]) {
    if (POOL_RULES[id]) continue;
    const c = cards.get(id);
    if (!c) continue;
    assert.equal(poolKindOf(id, c.name, c.type), undefined, `${id}「${c.name}」被名称兜底命中`);
  }
  for (const [id, kind] of Object.entries(POOL_RULES)) {
    const c = cards.get(id)!;
    assert.equal(poolKindOf(id, c.name, c.type), kind, id);
  }
});

test('ruleTables: 奥秘条件表 / 仅手动表是触发表子集；奥秘全是 SECRET 法术', () => {
  for (const id of Object.keys(SECRET_TRIGGER_CONDITIONS)) assert.ok(SECRET_TRIGGERS[id], id);
  for (const id of SECRET_MANUAL_ONLY_IDS) assert.ok(SECRET_TRIGGERS[id], id);
  for (const id of Object.keys(SECRET_TRIGGERS)) {
    const c = cards.get(id)!;
    assert.equal(c.type, 'SPELL', id);
    assert.ok(c.mechanics?.includes('SECRET'), `${id} 不是奥秘`);
  }
});

test('ruleTables: 计数器 id 数组即联合类型定义源，默认模式表键集与之相同（C-20）', () => {
  assert.deepEqual(Object.keys(defaultCounterModes()), [...SPECIAL_COUNTER_IDS]);
  assert.equal(new Set(SPECIAL_COUNTER_IDS).size, SPECIAL_COUNTER_IDS.length, '无重复 id');
});
