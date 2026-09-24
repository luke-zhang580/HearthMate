/**
 * i18n 残留（改进计划 UI-16）：悬浮层英文写死的 aria-label、全角冒号拼接、`⚔` 字符当图标、
 * 复数未处理、英文副标题超预算。全部在 happy-dom 里跑真模块断言真输出。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const load = (lang: string): Record<string, string> =>
  JSON.parse(fs.readFileSync(path.join(ROOT, `locales/${lang}.json`), 'utf8')) as Record<
    string,
    string
  >;
const ZH = load('zh-CN');
const EN = load('en-US');

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface I18nModule {
  applyI18nAttrs(root?: unknown): void;
  fmtPlural(key: string, n: number, vars?: Record<string, string | number>): string;
}

test('fmtPlural：英文 n=1 取 .one、其余取基键；中文只有 other 一档', async () => {
  await withDom('<div></div>', async () => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const { fmtPlural } = await importRenderer<I18nModule>('shared/i18n.js');
    let st = { lang: 'en-US', i18n: EN };
    ctx.initSharedState(() => st);
    assert.equal(fmtPlural('deck.cards', 1), '1 card');
    assert.equal(fmtPlural('deck.cards', 2), '2 cards');
    assert.equal(fmtPlural('deck.cards', 0), '0 cards');
    assert.equal(fmtPlural('overlay.oppHandAged', 1), 'Held 1 turn');
    assert.equal(fmtPlural('status.hero.warn', 1), '1 item needs attention');
    st = { lang: 'zh-CN', i18n: ZH };
    assert.equal(fmtPlural('deck.cards', 1), ZH['deck.cards']!.replace('{n}', '1'));
    // 缺 .one 变体时退回基键，不显示键名
    st = { lang: 'en-US', i18n: { ...EN, 'deck.cards.one': undefined } as never };
    assert.equal(fmtPlural('deck.cards', 1), '1 cards');
  });
});

test('每个 .one 变体都有基键，且两种语言成对（复数变体不是孤儿键）', () => {
  const ones = Object.keys(EN).filter((k) => k.endsWith('.one'));
  assert.ok(ones.length >= 6, `只扫到 ${ones.length} 个 .one 变体，扫描不作数`);
  for (const k of ones) {
    const base = k.slice(0, -'.one'.length);
    assert.ok(base in EN && base in ZH, `${k} 没有基键 ${base}`);
    assert.ok(k in ZH, `zh-CN 缺 ${k}`);
  }
});

test('悬浮层：工具条按钮与三枚拖柄的 aria-label 全部来自 locale，切语言跟着变', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const { applyI18nAttrs } = await importRenderer<I18nModule>('shared/i18n.js');
    let st = { lang: 'zh-CN', i18n: ZH };
    ctx.initSharedState(() => st);
    const labelled = [...doc.querySelectorAll('[data-i18n-aria]')] as unknown as HTMLElement[];
    assert.ok(labelled.length >= 16, `只扫到 ${labelled.length} 个 data-i18n-aria，扫描不作数`);
    // HTML 里不再有写死的 aria-label（运行期由 TS 写的除外，那不在 HTML 源里）
    assert.equal(
      doc.querySelectorAll('[aria-label]').length,
      0,
      'overlay.html 仍有写死的 aria-label',
    );

    applyI18nAttrs(doc);
    const zhLabels = labelled.map((el) => el.getAttribute('aria-label'));
    for (const [i, el] of labelled.entries()) {
      const key = el.dataset.i18nAria!;
      assert.ok(key in ZH && key in EN, `${key} 不在 locale 里`);
      assert.equal(zhLabels[i], ZH[key]);
    }
    st = { lang: 'en-US', i18n: EN };
    applyI18nAttrs(doc);
    const enLabels = labelled.map((el) => el.getAttribute('aria-label'));
    assert.notDeepEqual(enLabels, zhLabels, '切到英文后读屏名没变');
    assert.equal(
      doc.getElementById('deck-tool-lock')!.getAttribute('aria-label'),
      EN['tools.lock'],
    );
  });
});

test('副标题 chip：图标走 <svg><use>，不再拿 ⚔ 之类字符当图标；locale 里也不留字符图标', async () => {
  await withDom('<div id="sub"></div>', async ({ byId }) => {
    const ui = await importRenderer<{
      renderSubChips(
        host: HTMLElement,
        chips: { text: string; prio: number; icon?: string }[],
      ): void;
    }>('overlayConstructed/ui.js');
    const host = byId('sub');
    ui.renderSubChips(host, [
      { text: '法师', prio: 1 },
      { text: '3W-2L', prio: 3, icon: 'i-sword' },
    ]);
    const chips = [...host.querySelectorAll('.sub-chip')] as unknown as HTMLElement[];
    assert.equal(chips.length, 2);
    assert.equal(chips[1]!.querySelector('use')?.getAttribute('href'), '#i-sword');
    assert.equal(chips[1]!.textContent, '3W-2L');
  });
  for (const [lang, dict] of [
    ['zh-CN', ZH],
    ['en-US', EN],
  ] as const) {
    const bad = Object.entries(dict).filter(([, v]) => /[⚔⚡★☆✓✔✎✋]/u.test(v));
    assert.deepEqual(bad, [], `${lang} 里还有字符图标`);
  }
  // 英文短版：chip 里的历史交手战绩不超过 8 个字符（「vs you 3W-2L」在 280px 面板放不下）
  assert.ok(EN['overlay.rematchShort']!.replace('{w}', '9').replace('{l}', '9').length <= 8);
});

test('战绩明细：「标签：值」走 locale 模板，英文是半角冒号 + 空格', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const st = { lang: 'en-US', i18n: EN, settings: {} };
    ctx.initSharedState(() => st);
    const state = await importRenderer<{ setHost(h: Record<string, unknown>): void }>(
      'appMatches/state.js',
    );
    state.setHost({ $: (sel: string) => doc.querySelector(sel) });
    const detail = await importRenderer<{ renderMatchDetailRow(m: unknown): HTMLElement }>(
      'appMatches/detail.js',
    );
    const row = detail.renderMatchDetailRow({
      ts: 1,
      result: 'WON',
      gameType: 'GT_RANKED',
      formatType: 'FT_STANDARD',
      coinPlay: 'coin',
      myClass: 'MAGE',
      oppClass: 'HUNTER',
      turns: 5,
    });
    const lines = [...row.querySelectorAll('.match-format-line')].map((el) => el.textContent);
    assert.equal(lines.length, 2);
    assert.equal(lines[0], `${EN['matches.format']}: ${EN['ft.FT_STANDARD']}`);
    assert.equal(lines[1], `${EN['matches.coinPlay']}: ${EN['matches.filter.coin']}`);
    assert.ok(!lines.some((l) => l?.includes('：')), '英文界面出现了全角冒号');
  });
});

/* ───────────── D1-10：UI-16 修漏——复数与全角标点 ───────────── */

/**
 * 英文模板里「计数 + 可数名词复数」的写法（`{n} games`）必须有 `.one` 变体，且所有调用点走
 * fmtPlural——否则英文界面出现「Tracking threads restarted 1 times」「Cleared 1 matches」。
 * 计数恒远大于 1 的（卡库张数、模拟局数、token 数、上限值）列白名单并写明理由。
 */
const PLURAL_EXEMPT: Readonly<Record<string, string>> = {
  'cards.ready': '卡库张数恒为上万',
  'cards.readyWithError':
    '同 cards.ready：ready 态的同一个 db.count（卡库张数恒为上万），只多挂失败原因',
  'builder.count': '{cap} 是 30 / 40 上限',
  'builder.full': '{cap} 是 30 / 40 上限',
  'matches.cacheFull': '本地列表上限（数千）',
  'overlay.bgPoolLeft': '「yours」不是复数名词（误报）',
  'status.storeIssue.corruptElements': '「{dropped}/{total} entries」是分数读法，名词随分母',
  'stats.activeScope': '{n} 是活跃窗口上限常量（数千）',
  'skin.issue.hueGuard': '「{name} status」不是复数名词（误报）',
  'arena.packageScored': '「{m} of {n} cards」是分数读法，名词随分母；{n} 是传说组张数（恒 ≥ 2）',
  'metaDecks.stats': '环境卡组按 META_DECKS_MIN_GAMES（100）过滤，局数恒 ≥ 100',
  'metaDecks.note': '环境卡组按 META_DECKS_MIN_GAMES（100）过滤，局数恒 ≥ 100',
  'matrix.thinTip': '{min} 是样本阈值常量 MATRIX_SAMPLE_MIN（5）',
  'matrix.draft.source': '「{source} public stats」的 stats 不是计数名词（误报）',
  'matrix.draft.addedItem': '云端按局数取前 REFRESH_TOP_N（24）个原型，局数恒为数百以上',
  'matrix.draft.skippedItem': '云端按局数取前 REFRESH_TOP_N（24）个原型，局数恒为数百以上',
};

test('D1-10：英文「{计数} 名词s」都有 .one 变体，调用点一律 fmtPlural', () => {
  const nounAfterCount = /\{(\w+)\}\s+(?:\w+\s+)?([a-z]+s)\b/i;
  const need: string[] = [];
  for (const [k, v] of Object.entries(EN)) {
    if (k.endsWith('.one') || `${k}.one` in EN) continue;
    const m = nounAfterCount.exec(v);
    if (!m) continue;
    if (/^(is|was|has|its|this|plus|vs|as|us)$/i.test(m[2]!)) continue;
    if (k in PLURAL_EXEMPT) continue;
    need.push(`${k}：${v}`);
  }
  assert.deepEqual(need, [], '这些键英文 n = 1 时读作「1 games」：');

  // 调用点：有 .one 变体的键不得再用 fmt / fmtOr 直接格式化
  const srcFiles: string[] = [];
  const walk = (dir: string): void => {
    for (const f of fs.readdirSync(dir)) {
      const p = path.join(dir, f);
      if (fs.statSync(p).isDirectory()) walk(p);
      else if (p.endsWith('.ts') && !p.endsWith('.d.ts')) srcFiles.push(p);
    }
  };
  walk(path.join(ROOT, 'src/renderer/src'));
  assert.ok(srcFiles.length > 40, `只扫到 ${srcFiles.length} 个源文件`);
  const pluralKeys = Object.keys(EN)
    .filter((k) => k.endsWith('.one'))
    .map((k) => k.slice(0, -'.one'.length));
  const misuse: string[] = [];
  for (const file of srcFiles) {
    const text = fs.readFileSync(file, 'utf8');
    for (const key of pluralKeys) {
      const esc = key.replace(/\./g, '\\.');
      if (new RegExp(`\\b(?:fmt|fmtOr|i18n\\.fmt)\\(\\s*'${esc}'`).test(text))
        misuse.push(`${path.relative(ROOT, file)}：${key}`);
    }
  }
  assert.deepEqual(misuse, [], '有 .one 变体的键仍用 fmt 格式化：');
});

test('D1-10：渲染层界面字符串不写死全角标点（、；（）拼接进 locale 模板），日志 / 异常除外', async () => {
  const ts = await import('typescript');
  const files: string[] = [];
  const walk = (dir: string): void => {
    for (const f of fs.readdirSync(dir)) {
      const p = path.join(dir, f);
      if (fs.statSync(p).isDirectory()) walk(p);
      else if (p.endsWith('.ts') && !p.endsWith('.d.ts')) files.push(p);
    }
  };
  walk(path.join(ROOT, 'src/renderer/src'));
  const hits: string[] = [];
  let scanned = 0;
  for (const file of files) {
    const sf = ts.createSourceFile(
      file,
      fs.readFileSync(file, 'utf8'),
      ts.ScriptTarget.Latest,
      true,
    );
    const devOnly = (n: import('typescript').Node): boolean => {
      for (let p = n.parent; p; p = p.parent) {
        if (ts.isCallExpression(p) && /^console\./.test(p.expression.getText(sf))) return true;
        if (ts.isNewExpression(p) && /Error$/.test(p.expression.getText(sf))) return true;
      }
      return false;
    };
    const visit = (n: import('typescript').Node): void => {
      if (
        ts.isStringLiteral(n) ||
        ts.isNoSubstitutionTemplateLiteral(n) ||
        ts.isTemplateHead(n) ||
        ts.isTemplateMiddle(n) ||
        ts.isTemplateTail(n)
      ) {
        scanned += 1;
        if (/[、；（）]/.test(n.text) && !devOnly(n)) {
          const { line } = sf.getLineAndCharacterOfPosition(n.getStart(sf));
          hits.push(`${path.relative(ROOT, file)}:${line + 1} ${JSON.stringify(n.text)}`);
        }
      }
      ts.forEachChild(n, visit);
    };
    visit(sf);
  }
  assert.ok(scanned > 2000, `只扫到 ${scanned} 个字符串字面量，扫描不作数`);
  assert.deepEqual(hits, [], '英文界面会出现中文标点：');
});

test('D2-10 / D1-20：段位文案按 locale 拼（英文不再出现「标准段5★3」），状态页只用结构化 rankDetail', async () => {
  await withDom('<div></div>', async () => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    let st = { lang: 'en-US', i18n: EN };
    ctx.initSharedState(() => st);
    const mod = await importRenderer<{
      rankText(rank?: { league?: number; stars?: number; legend?: number }): string;
      rankDetailText(detail?: Record<string, unknown>): string;
    }>('ui/rankText.js');
    assert.equal(mod.rankText({ stars: 46 }), 'Diamond 5');
    assert.equal(mod.rankText({ stars: 51, legend: 1234 }), 'Legend #1234');
    assert.equal(
      mod.rankDetailText({ standard: { league: 5, stars: 3 }, wild: { legend: 1234 } }),
      'Standard Bronze 8 / Wild Legend #1234',
    );
    assert.equal(mod.rankDetailText({}), '');
    st = { lang: 'zh-CN', i18n: ZH };
    assert.equal(mod.rankText({ stars: 46 }), '钻石 5');
  });
  // app.ts 仍进不了 happy-dom（D1-14）：锁「内存侧车行不再直接拼宿主中文段位串」
  const app = fs.readFileSync(path.join(ROOT, 'src/renderer/src/app.ts'), 'utf8');
  assert.doesNotMatch(app, /bits\.push\(mr\.rank\)/, '状态页仍把宿主的中文段位串原样上屏');
  assert.match(app, /rankDetailText\(mr\.rankDetail\)/);
});
