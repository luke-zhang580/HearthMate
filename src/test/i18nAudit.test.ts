/**
 * scripts/i18n-audit.mjs 的盲区补丁（改进计划 C2-18）：
 *   ① Rust 注释与 #[cfg(test)] 里的键名不再算生产引用；hm-golden 整个 crate 算测试；
 *   ④ 动态键族可登记值域，值域漏译 / 族里孤儿都进门禁；
 *   ⑤ integrations 的 host.text("…") 也核对缺键；
 *   ⑥ 两种语言同键的 {占位符} 集合对拍。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

interface AuditModule {
  rustProductionText(text: string): string;
  placeholderMismatches(zh: Record<string, string>, en: Record<string, string>): string[];
  familyDomainProblems(prefix: string, domain: string[], keys: string[]): string[];
  analyzeI18n(): {
    families: { prefix: string; keys: string[] }[];
    unused: string[];
  };
  gateProblems(report: unknown): string[];
}

const load = (): Promise<AuditModule> =>
  import(
    pathToFileURL(path.resolve(__dirname, '../../scripts/i18n-audit.mjs')).href
  ) as Promise<AuditModule>;

test('i18n-audit ①：Rust 的注释与 #[cfg(test)] 条目从生产文本里剥掉', async () => {
  const { rustProductionText } = await load();
  const src = [
    'fn live() { host.t("status.live"); } // 注释里的 "status.comment"',
    '/* 块注释 "status.block" */',
    '#[cfg(test)]',
    'mod tests {',
    '    fn t() { assert_eq!(x.t("status.testonly"), 1); { nested(); } }',
    '}',
    'fn after() { host.t("status.after"); let url = "http://x"; }',
  ].join('\n');
  const prod = rustProductionText(src);
  assert.match(prod, /"status\.live"/);
  assert.match(prod, /"status\.after"/);
  assert.match(prod, /"http:\/\/x"/, '字符串里的 // 不是注释');
  for (const gone of ['status.comment', 'status.block', 'status.testonly'])
    assert.ok(!prod.includes(gone), `${gone} 不该留在生产文本里`);
});

test('i18n-audit ⑥：两种语言同键的占位符集合对拍', async () => {
  const { placeholderMismatches } = await load();
  assert.deepEqual(
    placeholderMismatches(
      { a: '{n} 张', b: '{w}-{l}', c: '无' },
      { a: '{n} cards', b: '{w} wins', c: 'none' },
    ),
    ['b：zh {l,w} ≠ en {w}'],
  );
});

test('i18n-audit ④：值域对拍——漏译与孤儿都报，复数变体按基键算', async () => {
  const { familyDomainProblems } = await load();
  assert.deepEqual(
    familyDomainProblems(
      'skin.issue.',
      ['a', 'b'],
      ['skin.issue.a', 'skin.issue.a.one', 'skin.issue.z'],
    ),
    ['skin.issue.: 值域里的 b 没有文案键', 'skin.issue.: skin.issue.z 不在值域里（孤儿）'],
  );
  assert.deepEqual(familyDomainProblems('rank.', [], []), [
    'rank.: 值域读不出来（登记的 domain 读法失效）',
  ]);
});

test('i18n-audit：本仓库门禁零问题，skin.issue. / rank. 两族按代码值域登记', async () => {
  const { analyzeI18n, gateProblems } = await load();
  const report = analyzeI18n();
  assert.deepEqual(gateProblems(report), []);
  const byPrefix = new Map(report.families.map((f) => [f.prefix, f.keys]));
  assert.ok((byPrefix.get('skin.issue.') ?? []).length >= 19, 'skin.issue. 族没登记上');
  assert.equal((byPrefix.get('rank.') ?? []).length, 5);
  assert.ok(!report.unused.some((k) => k.startsWith('skin.issue.') || k.startsWith('rank.')));
});
