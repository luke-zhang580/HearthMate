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
  rustPluralCallKeys(text: string): string[];
  placeholderMismatches(zh: Record<string, string>, en: Record<string, string>): string[];
  familyDomainProblems(prefix: string, domain: string[], keys: string[]): string[];
  isTestFile(file: string): boolean;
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

test('r15b NEW-ci-02：行注释 / 字符串 / 字符字面量里的 `/*` 不开块注释，块注释可嵌套，raw 串原样保留', async () => {
  const { rustProductionText } = await load();
  const src = [
    '/// 同步到 cloud/* 的数据（文档注释里的 /*）',
    'fn toggles() { host.t("onboard.privacy.cloud"); }',
    '//! 模块注释 /* 也不算',
    'fn glob() { let g = "**/*.rs"; host.t("status.glob"); }',
    "fn quote() { let q = '\"'; let e = '\\''; host.t(\"status.quote\"); }",
    'fn raw() { let r = r#"say "/*" here"#; host.t("status.raw"); }',
    "fn life<'a>(x: &'a str) -> &'a str { host.t(\"status.life\"); x }",
    '/* 外层 /* 内层 "status.inner" */ 仍在注释 "status.outer" */',
    'fn tail() { host.t("status.tail"); } // 行尾 */',
    '*/ fn after() { host.t("status.end"); }',
  ].join('\n');
  const prod = rustProductionText(src);
  for (const kept of [
    'onboard.privacy.cloud',
    'status.glob',
    'status.quote',
    'status.raw',
    'status.life',
    'status.tail',
    'status.end',
  ])
    assert.ok(prod.includes(`"${kept}"`), `${kept} 应留在生产文本里`);
  assert.ok(prod.includes('"**/*.rs"'), '字符串里的 /* 原样保留');
  assert.ok(prod.includes('r#"say "/*" here"#'), 'raw 串原样保留');
  for (const gone of ['cloud/*', '模块注释', 'status.inner', 'status.outer', '行尾'])
    assert.ok(!prod.includes(gone), `${gone} 不该留在生产文本里`);
});

test('r15-ext-i18n-plural：Rust 的 fmt_plural / UiText::plural / format_plural 取第一个实参的字面键（换行也算），fmt_plural_num 取第二个，变量键与同后缀名不算', async () => {
  const { rustPluralCallKeys } = await load();
  const src = [
    'let a = tr.fmt_plural("deck.cards", n, &[]);',
    'let b = tr.fmt_plural(',
    '    "settings.streamer.twitchConnectWaiting",',
    '    minutes_left(d, now_ms),',
    '    &vars,',
    ');',
    'let c = hm_contract::UiText::plural("status.loopRestarts", r, no_vars());',
    'let d = tr.fmt_plural(key, n, &[]);',
    'let e = fmt_plural_num(tr, "x.num", 1.0, &[]);',
    'let f = plural("x.local", 1);',
    'let g = my_fmt_plural("x.prefixed", 1);',
    'let h = dict.format_plural("x.dict", n, &[]);',
    'let i = fmt_plural_num(env.app.tr, "x.path", 2.5, &[]);',
    'fn fmt_plural_num(tr: Tr, key: &str, n: f64) {}',
    'let j = my_format_plural("x.mine", 1);',
  ].join('\n');
  assert.deepEqual(rustPluralCallKeys(src), [
    'deck.cards',
    'settings.streamer.twitchConnectWaiting',
    'status.loopRestarts',
    'x.num',
    'x.dict',
    'x.path',
  ]);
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

test('i18n-audit：本仓库门禁零问题，skin.issue. / rank. / marker. / bg.poolRemainingDoubt. 按代码值域登记', async () => {
  const { analyzeI18n, gateProblems } = await load();
  const report = analyzeI18n();
  assert.deepEqual(gateProblems(report), []);
  const byPrefix = new Map(report.families.map((f) => [f.prefix, f.keys]));
  assert.ok((byPrefix.get('skin.issue.') ?? []).length >= 19, 'skin.issue. 族没登记上');
  assert.equal((byPrefix.get('rank.') ?? []).length, 5);
  // IR-G1c-12：marker. 此前 source 登记指向一个从不构造这个前缀的文件，且没有 domain；
  // bg.poolRemainingDoubt. 此前完全没有 domain，族前缀本身遮蔽了孤儿判定
  assert.equal((byPrefix.get('marker.') ?? []).length, 18, 'marker. 族值域应等于 18 个机制');
  assert.equal((byPrefix.get('bg.poolRemainingDoubt.') ?? []).length, 1);
  assert.ok(
    !report.unused.some(
      (k) =>
        k.startsWith('skin.issue.') ||
        k.startsWith('rank.') ||
        k.startsWith('marker.') ||
        k.startsWith('bg.poolRemainingDoubt.'),
    ),
  );
});

test('IR2-D-15：本仓库没有生产与测试都不引用的文案键（C2-18 残留 26 键已删；注入的 plural(…) 按 fmtPlural 认复数变体）', async () => {
  const { analyzeI18n } = await load();
  const report = analyzeI18n();
  assert.deepEqual(
    report.unused,
    [],
    '这些键没有任何引用：删掉它们，或补上引用点（动态拼接的键登记进 DYNAMIC_I18N_FAMILIES）',
  );
});

test('r15b NEW-ci-04：生产与测试都不引用的键也进门禁（接替上面的 IR2-D-15，xtask gate_problems 同序同措辞）', async () => {
  const { gateProblems } = await load();
  assert.deepEqual(
    gateProblems({
      localeMismatch: { onlyZh: ['a.zhOnly'], onlyEn: [] },
      missingStatic: [],
      unregisteredDynamic: [],
      invalidFamilies: [],
      placeholderMismatch: [],
      unused: ['a.orphan'],
    }),
    ['en-US 缺键 a.zhOnly', '未引用键 a.orphan'],
  );
});

test('IR-G1c-12：#[path="…_tests.rs"] 挂进来的整份测试文件与外部 cfg(test-support) 登记的文件都判定为测试文件', async () => {
  const { isTestFile } = await load();
  const abs = (rel: string) => path.resolve(__dirname, '../..', rel);
  for (const testFile of [
    'crates/hm-app/src/stores_lock_tests.rs',
    'crates/hm-app/src/wiring_tests.rs',
    'crates/hm-app/src/app_drain_tests.rs',
    'crates/hm-data/src/matches/store_archetype_tests.rs',
    'crates/hm-core/src/test_support.rs',
  ]) {
    assert.ok(isTestFile(abs(testFile)), `${testFile} 应判定为测试文件`);
  }
  // 反证：真正的生产文件不能被这条新规则误伤
  assert.equal(isTestFile(abs('crates/hm-app/src/stores.rs')), false);
  assert.equal(isTestFile(abs('crates/hm-core/src/markers.rs')), false);
});
