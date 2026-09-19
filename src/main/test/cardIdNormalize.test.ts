import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';
import { normalizeCardId } from '../archetypes';
import { isTheCoin, stripSetPrefix } from '../../shared/cardId.js';
import { normalizeSecretId } from '../hs/secrets';

const SRC = path.resolve(__dirname, '../../../src');

test('CORE_/VAN_ 剥前缀：main 三处与 stripSetPrefix 同结果', () => {
  for (const id of ['CORE_BAR_801', 'VAN_EX1_294', 'Core_UNG_072', 'EX1_609', '']) {
    const stripped = stripSetPrefix(id);
    assert.equal(normalizeCardId(id), stripped);
  }
  assert.equal(stripSetPrefix('CORE_EX1_294'), 'EX1_294');
  assert.equal(normalizeSecretId('CORE_EX1_611'), 'EX1_611');
  assert.equal(normalizeSecretId('WON_018'), 'EX1_609');
});

test('isTheCoin：经典 id、CORE_ 复刻与资料片皮肤；排除附魔/剧情币', () => {
  assert.equal(isTheCoin('GAME_005'), true);
  assert.equal(isTheCoin('CORE_GAME_005'), true);
  assert.equal(isTheCoin('REV_COIN2'), true);
  assert.equal(isTheCoin('TLC_COIN1'), true);
  assert.equal(isTheCoin('JAIL_EVENT_COIN'), true);
  assert.equal(isTheCoin('AT_COIN'), true);
  assert.equal(isTheCoin('GAME_005e'), false);
  assert.equal(isTheCoin('BOM_02_OneCoin_01s'), false);
  assert.equal(isTheCoin('CS2_029'), false);
  assert.equal(isTheCoin(''), false);
});

test('CORE_/VAN_ 剥前缀：main 走 stripSetPrefix 单源（源码锁）', () => {
  const arch = fs.readFileSync(path.join(SRC, 'main/archetypes.ts'), 'utf8');
  // shared/overlay 已拆成 src/shared/overlay/*.ts（overlay.ts 只剩再导出桶），
  // 扫描面跟着换成用到剥前缀的那三份实现，别对着 20 行的桶断言「确实用了」——零匹配会静默全绿
  const ocFiles = ['shared/overlay/bg.ts', 'shared/overlay/panel.ts', 'shared/overlay/pop.ts'];
  const oc = ocFiles.map((f) => fs.readFileSync(path.join(SRC, f), 'utf8')).join('\n');
  const pool = fs.readFileSync(path.join(SRC, 'main/hs/poolRules.ts'), 'utf8');
  const secrets = fs.readFileSync(path.join(SRC, 'main/hs/secrets.ts'), 'utf8');
  // D-17：archetypes 直接从 src/shared/cardId.ts 取唯一实现，不再经 poolRules 转手
  assert.match(arch, /from '\.\.\/shared\/cardId\.js'/);
  assert.match(arch, /return stripSetPrefix\(cardId\)/);
  assert.doesNotMatch(arch, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  // O-03：shared/overlay 不再包一层 stripCoreVanPrefix，直接用 shared/cardId 的唯一实现
  assert.match(oc, /from '\.\.\/cardId\.js'/);
  assert.doesNotMatch(oc, /stripCoreVanPrefix/);
  assert.doesNotMatch(oc, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  assert.match(oc, /stripSetPrefix\(/);
  // poolRules 自己也从 src/shared/cardId.ts 取实现，不再持有正则、也不再二次导出（C-23 收尾）
  assert.match(pool, /from '\.\.\/\.\.\/shared\/cardId\.js'/);
  assert.doesNotMatch(pool, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
  assert.doesNotMatch(pool, /export \{ stripSetPrefix \}/, 'poolRules 不再转手导出 stripSetPrefix');
  // C-23：调用方一律直连 shared/cardId，不为一个函数绕道 poolRules
  for (const f of [
    'hs/secrets',
    'hs/outFinder',
    'hs/handPools',
    'hs/oracles',
    'hs/deckAffect',
    'hs/poolRules',
    'trackerCs',
    'arenaPickScore',
  ]) {
    const src = fs.readFileSync(path.join(SRC, `main/${f}.ts`), 'utf8');
    // 只要求从单源 import stripSetPrefix；同一条 import 里带上 cardIdLookupKeys 等同源函数是合规的
    assert.match(
      src,
      /import \{[^}]*\bstripSetPrefix\b[^}]*\} from '\.\.?\/(\.\.\/)?shared\/cardId\.js'/,
      f,
    );
    assert.doesNotMatch(src, /\{[^}]*\bstripSetPrefix\b[^}]*\} from '\.[^']*poolRules'/, f);
  }
  assert.match(secrets, /stripSetPrefix\(cardId\)/);
  // D-17：tracker.ts 的行内 CORE_|VAN_ 正则也换成单源函数
  const trackerSrc = fs.readFileSync(path.join(SRC, 'main/tracker.ts'), 'utf8');
  assert.match(trackerSrc, /import \{ isTheCoin \} from '\.\.\/shared\/cardId\.js'/);
  assert.match(trackerSrc, /isTheCoin\(cardId\)/);
  assert.doesNotMatch(trackerSrc, /=== 'GAME_005'/);
  assert.doesNotMatch(trackerSrc, /replace\(\/\^\(CORE_\|VAN_\)\/i/);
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
  assert.match(math, /cardIdLookupKeys/);
});

test('组卡器搜索 200ms 去抖（源码锁）', () => {
  const builder = fs.readFileSync(path.join(SRC, 'renderer/src/appBuilder.ts'), 'utf8');
  assert.match(builder, /void runBuilderSearch\(\);\s*\}, 200\)/);
});

test('D-17 单源锁：数据侧文件不得再写行内 CORE_/VAN_ 正则或自造多键查找', () => {
  const owned = [
    'main/cards.ts',
    'main/cloudStats.ts',
    'main/cloudParse.ts',
    'main/archetypes.ts',
    'main/firestonePack.ts',
    'main/metaStats.ts',
  ];
  for (const rel of owned) {
    const src = fs.readFileSync(path.join(SRC, rel), 'utf8');
    assert.doesNotMatch(src, /replace\(\/\^\(CORE_\|VAN_\)\/i/, `${rel} 仍有行内归一正则`);
  }
  // 三套多键查找收敛到 shared/cardId.cardIdLookupKeys
  const cardId = fs.readFileSync(path.join(SRC, 'shared/cardId.ts'), 'utf8');
  assert.match(cardId, /export function cardIdLookupKeys/);
  const parse = fs.readFileSync(path.join(SRC, 'main/cloudParse.ts'), 'utf8');
  assert.doesNotMatch(parse, /function arenaDraftLookupKey/);
  assert.match(parse, /from '\.\.\/shared\/cardId\.js'/);
  const pack = fs.readFileSync(path.join(SRC, 'main/firestonePack.ts'), 'utf8');
  assert.doesNotMatch(pack, /export function cardIdLookupKeys/);
  const arch = fs.readFileSync(path.join(SRC, 'main/archetypes.ts'), 'utf8');
  assert.doesNotMatch(arch, /export function lookupCoreVan/);
});

test('D-16 源码锁：云缓存读写与 gunzip 不再在主线程同步执行', () => {
  const cloud = fs.readFileSync(path.join(SRC, 'main/cloudStats.ts'), 'utf8');
  assert.doesNotMatch(cloud, /gunzipSync/);
  assert.doesNotMatch(cloud, /readFileSync|writeFileSync|existsSync/);
  assert.match(cloud, /writeFileAtomicAsync/);
  assert.match(cloud, /parseMaybeGzJson/);
  const fetchSafe = fs.readFileSync(path.join(SRC, 'main/fetchSafe.ts'), 'utf8');
  assert.match(fetchSafe, /export async function parseMaybeGzJson/);
  assert.match(fetchSafe, /promisify\(zlib\.gunzip\)/);
});

test('D-27 / D-28 源码锁：一行谓词包装与生产零调用的导出已删除', () => {
  const removed: [string, string[]][] = [
    [
      'main/cloudParse.ts',
      [
        'cloudRefreshAllowed',
        'cloudRefreshStillCurrent',
        'constructedStatsNonEmpty',
        'cloudKeepIfNonEmpty',
        'arenaCloudShouldBumpRevision',
        'cloudServicePresent',
        'cloudRetryShouldSchedule',
        'constructedDeckKeyUnchanged',
        'unwrapCache',
      ],
    ],
    ['main/firestonePack.ts', ['firestoneRelatedOf', 'darkGiftIds', 'isDarkGiftId']],
    ['main/deckstring.ts', ['preferredDeckstringOrNull']],
    ['main/archetypes.ts', ['lookupCoreVan']],
  ];
  for (const [rel, names] of removed) {
    const src = fs.readFileSync(path.join(SRC, rel), 'utf8');
    for (const name of names) {
      assert.doesNotMatch(src, new RegExp(`export function ${name}\\b`), `${rel}:${name} 未删除`);
    }
  }
  // firestonePack 里 poolLooksLikeDarkGifts 的唯一实现在 CardsDb（生产调用点）
  const pack = fs.readFileSync(path.join(SRC, 'main/firestonePack.ts'), 'utf8');
  assert.doesNotMatch(pack, /export function poolLooksLikeDarkGifts/);
});

test('D-35 源码锁：refreshArchetypes 走 cloudSlices 白名单与端点覆盖', () => {
  const cli = fs.readFileSync(path.join(SRC, 'main/tools/refreshArchetypes.ts'), 'utf8');
  assert.match(cli, /parseConstructedRank/);
  assert.match(cli, /parseConstructedTime/);
  assert.match(cli, /loadCloudEndpointsConfig/);
  assert.match(cli, /parseMaybeGzJson/);
  assert.doesNotMatch(cli, /gunzipSync/, '不再是 fetchMaybeGzJson 的第三份拷贝');
  assert.doesNotMatch(cli, /DEFAULT_CLOUD_ENDPOINTS\.constructed/, '端点走用户覆盖后的配置');
});
