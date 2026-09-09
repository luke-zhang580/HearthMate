import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';
import { normalizeCardId } from '../archetypes';
import { stripSetPrefix } from '../hs/poolRules';
import { stripCoreVanPrefix } from '../../shared/overlay.js';
import { stripSetPrefix as sharedStripSetPrefix } from '../../shared/cardId.js';
import { normalizeSecretId } from '../hs/secrets';
import { atLeastOneDrawProb } from '../../shared/hypergeom.js';

const SRC = path.resolve(__dirname, '../../../src');

test('CORE_/VAN_ 剥前缀：main 三处与 stripSetPrefix 同结果', () => {
  for (const id of ['CORE_BAR_801', 'VAN_EX1_294', 'Core_UNG_072', 'EX1_609', '']) {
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
  const oc = fs.readFileSync(path.join(SRC, 'shared/overlay.ts'), 'utf8');
  const pool = fs.readFileSync(path.join(SRC, 'main/hs/poolRules.ts'), 'utf8');
  const secrets = fs.readFileSync(path.join(SRC, 'main/hs/secrets.ts'), 'utf8');
  assert.match(arch, /from '\.\/hs\/poolRules'/);
  assert.match(arch, /return stripSetPrefix\(cardId\)/);
  assert.doesNotMatch(arch, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  assert.match(oc, /from '\.\/cardId\.js'/);
  assert.match(oc, /return stripSetPrefix\(cardId\)/);
  assert.doesNotMatch(oc, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  // poolRules 只再导出 src/shared/cardId.ts 的实现，自己不再持有正则
  assert.match(pool, /from '\.\.\/\.\.\/shared\/cardId\.js'/);
  assert.doesNotMatch(pool, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  // C-23：hs/* 不再为了一个 stripSetPrefix 绕道 poolRules，一律直连 shared/cardId
  for (const f of ['secrets', 'outFinder', 'handPools', 'oracles', 'deckAffect']) {
    const src = fs.readFileSync(path.join(SRC, `main/hs/${f}.ts`), 'utf8');
    assert.match(src, /import \{ stripSetPrefix \} from '\.\.\/\.\.\/shared\/cardId\.js'/, f);
    assert.doesNotMatch(src, /\{[^}]*\bstripSetPrefix\b[^}]*\} from '\.\/poolRules'/, f);
  }
  assert.match(secrets, /stripSetPrefix\(cardId\)/);
  assert.equal(stripSetPrefix, sharedStripSetPrefix);
});

test('overlayMath 剥前缀/缩放/回合数改为从 src/shared 单源 import（源码锁）+ 抽牌公式同口径', () => {
  const math = fs.readFileSync(path.join(SRC, 'renderer/src/overlayMath.ts'), 'utf8');
  // 渲染层不再持有自己的副本：本地不得定义这些名字，必须从 shared 再导出
  assert.doesNotMatch(math, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  assert.doesNotMatch(
    math,
    /function (clampBodyZoom|bgRound|stripCoreVanPrefix|cardLinkedToOpp|chipLinkedToDeck|oppCreatedLinkKeys|remainingDeckLinkKeys|turnTimerTone|turnProgressPct)\(/,
  );
  assert.match(math, /from '\.\.\/\.\.\/shared\/overlay\.js'/);
  assert.match(math, /from '\.\.\/\.\.\/shared\/cardId\.js'/);
  // 超几何只剩 src/shared/hypergeom.ts 一份实现（overlayMath 的 drawCumHint 直接调用它）
  assert.match(math, /from '\.\.\/\.\.\/shared\/hypergeom\.js'/);
  assert.equal(atLeastOneDrawProb(1, 3, 2), 1 - (2 / 3) * (1 / 2));
});

test('组卡器搜索 200ms 去抖（源码锁）', () => {
  const builder = fs.readFileSync(path.join(SRC, 'renderer/src/appBuilder.ts'), 'utf8');
  assert.match(builder, /void runBuilderSearch\(\);\s*\}, 200\)/);
});
