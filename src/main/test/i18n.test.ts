import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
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

function walkTs(dir: string, acc: string[] = []): string[] {
  for (const name of fs.readdirSync(dir)) {
    const full = path.join(dir, name);
    if (fs.statSync(full).isDirectory()) {
      if (name === 'test' || name === 'node_modules') continue;
      walkTs(full, acc);
    } else if (name.endsWith('.ts') || name.endsWith('.html')) acc.push(full);
  }
  return acc;
}

test('源码静态 i18n key 都在语言包里', () => {
  const root = path.resolve(__dirname, '../../..');
  const zh = JSON.parse(
    fs.readFileSync(path.join(root, 'locales', 'zh-CN.json'), 'utf8'),
  ) as Record<string, string>;
  const re = /\b(?:t|fmt|tOr|fmtOr|i18n\.t)\(\s*['"]([a-zA-Z][a-zA-Z0-9.]*)['"]/g;
  const dataRe = /data-i18n(?:-placeholder)?="([a-zA-Z][a-zA-Z0-9.]*)"/g;
  const missing: string[] = [];
  for (const file of [
    ...walkTs(path.join(root, 'src', 'main')),
    ...walkTs(path.join(root, 'src', 'renderer')),
  ]) {
    const text = fs.readFileSync(file, 'utf8');
    for (const m of text.matchAll(re)) {
      if (!(m[1] in zh)) missing.push(`${path.relative(root, file)}:${m[1]}`);
    }
    for (const m of text.matchAll(dataRe)) {
      if (!(m[1] in zh)) missing.push(`${path.relative(root, file)}:data-i18n:${m[1]}`);
    }
  }
  assert.deepEqual(missing, [], `缺失语言包 key：${missing.join(', ')}`);
});

test('动态拼接的 i18n key 全部在语言包里：counter.* / counterTip.* / secretTrig.*', () => {
  const root = path.resolve(__dirname, '../../..');
  const read = (lang: string): Record<string, string> =>
    JSON.parse(fs.readFileSync(path.join(root, 'locales', `${lang}.json`), 'utf8')) as Record<
      string,
      string
    >;
  const zh = read('zh-CN');
  const en = read('en-US');
  // 渲染层用 t(`counter.${id}`) / tOr(`counterTip.${id}`) / tOr(`secretTrig.${trigger}`)，静态扫描看不见
  const { SPECIAL_COUNTER_IDS } = require('../hs/specialCounters') as {
    SPECIAL_COUNTER_IDS: readonly string[];
  };
  const { SECRET_TRIGGERS } = require('../hs/secrets') as {
    SECRET_TRIGGERS: Record<string, string[]>;
  };
  const missing: string[] = [];
  const need = (key: string) => {
    if (!(key in zh)) missing.push(`zh-CN:${key}`);
    if (!(key in en)) missing.push(`en-US:${key}`);
  };
  for (const id of SPECIAL_COUNTER_IDS) {
    need(`counter.${id}`);
    need(`counterTip.${id}`);
  }
  const triggers = new Set<string>();
  for (const list of Object.values(SECRET_TRIGGERS)) for (const tr of list) triggers.add(tr);
  assert.ok(triggers.size >= 10, '触发类型表不应为空');
  for (const tr of triggers) need(`secretTrig.${tr}`);
  assert.deepEqual(missing, [], `动态 key 缺失：${missing.join(', ')}`);
});

test('A07：广播语言取 i18n.lang（实际字典），不是 settings 偏好', () => {
  const mainSrc = fs.readFileSync(path.resolve(__dirname, '../../../src/main/main.ts'), 'utf8');
  assert.match(mainSrc, /lang:\s*appCtx\.i18n\.lang/);
  assert.doesNotMatch(mainSrc, /lang:\s*appCtx\.settings\.all\.lang/);
});
