import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';
import { normalizeCardId } from '../archetypes';
import { stripSetPrefix } from '../hs/poolRules';
import { stripCoreVanPrefix } from '../overlayCounters';
import { normalizeSecretId } from '../hs/secrets';
import { atLeastOneDrawProb } from '../hs/holdChance';

const SRC = path.resolve(__dirname, '../../../src');

// 剥前缀契约输入：main 单源与 renderer 复制须对同批输入产出一致结果。
const STRIP_CONTRACT_INPUTS = [
  'CORE_BAR_801',
  'VAN_EX1_294',
  'Core_UNG_072',
  'EX1_609',
  'CORE_CORE_X', // 只剥一层
  'VANITY_1', // 非前缀不误剥
  '',
];

test('CORE_/VAN_ 剥前缀：main 三处与 stripSetPrefix 同结果', () => {
  for (const id of STRIP_CONTRACT_INPUTS) {
    const stripped = stripSetPrefix(id);
    assert.equal(normalizeCardId(id), stripped);
    assert.equal(stripCoreVanPrefix(id), stripped);
  }
  assert.equal(stripSetPrefix('CORE_EX1_294'), 'EX1_294');
  assert.equal(normalizeSecretId('CORE_EX1_611'), 'EX1_611');
  assert.equal(normalizeSecretId('WON_018'), 'EX1_609');
});

test('CORE_/VAN_ 剥前缀：main 走 stripSetPrefix 单源（源码锁）', () => {
  const arch = fs.readFileSync(path.join(SRC, 'main/archetypes.ts'), 'utf8');
  const oc = fs.readFileSync(path.join(SRC, 'main/overlayCounters.ts'), 'utf8');
  const secrets = fs.readFileSync(path.join(SRC, 'main/hs/secrets.ts'), 'utf8');
  assert.match(arch, /from '\.\/hs\/poolRules'/);
  assert.match(arch, /return stripSetPrefix\(cardId\)/);
  assert.doesNotMatch(arch, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  assert.match(oc, /from '\.\/hs\/poolRules'/);
  assert.match(oc, /return stripSetPrefix\(cardId\)/);
  assert.doesNotMatch(oc, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  assert.match(secrets, /from '\.\/poolRules'/);
  assert.match(secrets, /stripSetPrefix\(cardId\)/);
});

test('overlayMath 剥前缀/缩放/抽牌公式与 main 同口径（renderer 不能 import main）', () => {
  const math = fs.readFileSync(path.join(SRC, 'renderer/src/overlayMath.ts'), 'utf8');
  assert.match(math, /return cardId\.replace\(\/\^\(CORE_\|VAN_\)\/i, ''\)/);
  // 行为等价锁（强于字符串存在性）：从 renderer 源码提取 stripCoreVanPrefix 的正则字面量，
  // 对同批契约输入执行，断言与 main 单源 stripSetPrefix 逐一相等。任一侧口径漂移即 fail，
  // 消除"改一忘一"——跨进程物理单源需改 rootDir/module（破坏产物路径断言），故以此加固。
  const reLit =
    /stripCoreVanPrefix\(cardId: string\): string \{\s*return cardId\.replace\((\/.+?\/[a-z]*),/.exec(
      math,
    );
  assert.ok(reLit, '未能从 overlayMath 源码提取 stripCoreVanPrefix 正则');
  const body = reLit[1];
  const lastSlash = body.lastIndexOf('/');
  const rendererStrip = (id: string): string =>
    id.replace(new RegExp(body.slice(1, lastSlash), body.slice(lastSlash + 1)), '');
  for (const id of STRIP_CONTRACT_INPUTS) {
    assert.equal(rendererStrip(id), stripSetPrefix(id), `renderer 剥前缀须与 main 同结果: ${id}`);
  }
  assert.match(math, /return Math\.max\(0\.7, Math\.min\(v, 2\.2\)\)/);
  assert.match(math, /return Math\.ceil\(turn \/ 2\)/);
  // drawAtLeastOneProb(N, r, k) 与 holdChance.atLeastOneDrawProb(r, N, k) 同公式、参数顺序对调
  assert.match(
    math,
    /export function drawAtLeastOneProb\(N: number, r: number, k: number\): number/,
  );
  assert.equal(atLeastOneDrawProb(1, 3, 2), 1 - (2 / 3) * (1 / 2));
});

test('组卡器搜索与收藏搜索均 200ms 去抖（源码锁）', () => {
  const builder = fs.readFileSync(path.join(SRC, 'renderer/src/appBuilder.ts'), 'utf8');
  assert.match(builder, /void runBuilderSearch\(\);\s*\}, 200\)/);
  assert.match(
    builder,
    /collection-search[\s\S]*setTimeout\(\(\) => \{[\s\S]*renderCollection\(\);[\s\S]*\}, 200\)/,
  );
});
