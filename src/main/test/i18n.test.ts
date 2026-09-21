import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { spawnSync } from 'node:child_process';
import { DEFAULT_LANG, I18n, normalizeLang } from '../i18n';

/** root/locales 结构：目录外放"诱饵"文件，穿越成功才会读到 */
function makeLocales(): { root: string; localesDir: string } {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-i18n-'));
  const localesDir = path.join(root, 'locales');
  fs.mkdirSync(localesDir);
  fs.writeFileSync(path.join(localesDir, 'zh-CN.json'), JSON.stringify({ hello: '你好' }));
  fs.writeFileSync(path.join(localesDir, 'en-US.json'), JSON.stringify({ hello: 'Hello' }));
  fs.writeFileSync(path.join(root, 'evil.json'), JSON.stringify({ hello: 'pwned' }));
  return { root, localesDir };
}

test('normalizeLang：白名单内原样返回，其余回退默认语言', () => {
  assert.equal(normalizeLang('zh-CN'), 'zh-CN');
  assert.equal(normalizeLang('en-US'), 'en-US');
  assert.equal(normalizeLang('../evil'), DEFAULT_LANG);
  assert.equal(normalizeLang('..\\..\\Windows\\win'), DEFAULT_LANG);
  assert.equal(normalizeLang('zh-cn'), DEFAULT_LANG);
  assert.equal(normalizeLang(''), DEFAULT_LANG);
  assert.equal(normalizeLang(null), DEFAULT_LANG);
  assert.equal(normalizeLang(42), DEFAULT_LANG);
});

test('I18n.load：路径穿越串被白名单拦截，读到的是默认语言而非目录外文件', () => {
  const { localesDir } = makeLocales();
  const i18n = new I18n(localesDir);
  i18n.load('../evil');
  assert.equal(i18n.lang, DEFAULT_LANG);
  assert.equal(i18n.t('hello'), '你好');
  assert.notEqual(i18n.t('hello'), 'pwned');
});

test('I18n.load：合法语言正常加载并切换', () => {
  const { localesDir } = makeLocales();
  const i18n = new I18n(localesDir);
  i18n.load('en-US');
  assert.equal(i18n.lang, 'en-US');
  assert.equal(i18n.t('hello'), 'Hello');
  i18n.load('zh-CN');
  assert.equal(i18n.lang, 'zh-CN');
  assert.equal(i18n.t('hello'), '你好');
});

test('I18n.load：语言文件缺失回退默认语言且不抛异常', () => {
  const { localesDir } = makeLocales();
  fs.rmSync(path.join(localesDir, 'en-US.json'));
  const i18n = new I18n(localesDir);
  assert.doesNotThrow(() => i18n.load('en-US'));
  assert.equal(i18n.lang, DEFAULT_LANG);
  assert.equal(i18n.t('hello'), '你好');
});

test('I18n.load：locales 目录整体缺失也不抛异常，保留现有字典', () => {
  const i18n = new I18n(path.join(os.tmpdir(), 'hm-i18n-not-exist', 'locales'));
  assert.doesNotThrow(() => i18n.load('zh-CN'));
  assert.doesNotThrow(() => i18n.load('../evil'));
  assert.equal(i18n.t('hello'), 'hello'); // 空字典回退 key
});

test('I18n.t：缺失 key 依次回退 fallback、key 本身', () => {
  const { localesDir } = makeLocales();
  const i18n = new I18n(localesDir);
  i18n.load('zh-CN');
  assert.equal(i18n.t('hello', 'fallback'), '你好');
  assert.equal(i18n.t('missing.key', '兜底文案'), '兜底文案');
  assert.equal(i18n.t('missing.key'), 'missing.key');
});

test('内置语言包：中英文键集合一致且无空文案', () => {
  const localesDir = path.resolve(__dirname, '../../../locales');
  const read = (lang: string): Record<string, unknown> =>
    JSON.parse(fs.readFileSync(path.join(localesDir, `${lang}.json`), 'utf8')) as Record<
      string,
      unknown
    >;
  const zh = read('zh-CN');
  const en = read('en-US');
  const zhKeys = Object.keys(zh).sort();
  const enKeys = Object.keys(en).sort();

  assert.deepEqual(zhKeys, enKeys, 'zh-CN / en-US 的 key 必须同步增删');
  assert.ok(zhKeys.length > 0, '内置语言包不得为空');
  for (const key of zhKeys) {
    assert.equal(typeof zh[key], 'string', `zh-CN ${key} 必须是字符串`);
    assert.equal(typeof en[key], 'string', `en-US ${key} 必须是字符串`);
    assert.ok((zh[key] as string).trim().length > 0, `zh-CN ${key} 不得为空`);
    assert.ok((en[key] as string).trim().length > 0, `en-US ${key} 不得为空`);
  }
});

test('i18n 审计：src/crates 静态引用完整，动态前缀均显式登记', () => {
  const root = path.resolve(__dirname, '../../..');
  const result = spawnSync(
    process.execPath,
    [path.join(root, 'scripts/i18n-audit.mjs'), '--json', '--check'],
    {
      cwd: root,
      encoding: 'utf8',
    },
  );
  assert.equal(result.status, 0, result.stderr || result.stdout);
  const report = JSON.parse(result.stdout) as {
    totalKeys: number;
    localeMismatch: { onlyZh: string[]; onlyEn: string[] };
    missingStatic: unknown[];
    unregisteredDynamic: unknown[];
    invalidFamilies: string[];
    families: { prefix: string; source: string; keys: string[] }[];
    unused: string[];
  };
  assert.ok(report.totalKeys > 1_000, '语言包扫描面异常偏小');
  assert.deepEqual(report.localeMismatch, { onlyZh: [], onlyEn: [] });
  assert.deepEqual(report.missingStatic, []);
  assert.deepEqual(report.unregisteredDynamic, []);
  assert.deepEqual(report.invalidFamilies, []);
  const prefixes = new Set(report.families.map((family) => family.prefix));
  for (const prefix of [
    'counter.',
    'counterTip.',
    'secretTrig.',
    'bg.simUnsupported.',
    'marker.',
  ]) {
    assert.ok(prefixes.has(prefix), `动态键族未登记：${prefix}`);
  }
  const dynamicKeys = new Set(report.families.flatMap((family) => family.keys));
  assert.equal(
    report.unused.some((key) => dynamicKeys.has(key)),
    false,
    '动态族成员不得误报为未引用',
  );
});

test('A07：广播语言取 i18n.lang（实际字典），不是 settings 偏好', () => {
  const mainSrc = fs.readFileSync(path.resolve(__dirname, '../../../src/main/main.ts'), 'utf8');
  assert.match(mainSrc, /lang:\s*appCtx\.i18n\.lang/);
  assert.doesNotMatch(mainSrc, /lang:\s*appCtx\.settings\.all\.lang/);
});
