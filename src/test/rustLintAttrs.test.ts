import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO_ROOT = path.join(__dirname, '..', '..');

interface LintAttr {
  file?: string;
  line?: number;
  index: number;
  kind: 'allow' | 'expect';
  inner: boolean;
  lints: string[];
  hasReason: boolean;
}
interface RustLintAttrsLib {
  COGNITIVE_COMPLEXITY_SITE_CAP: number;
  LINT_SCAN_DIRS: string[];
  listRustFiles(root?: string, dirs?: string[]): string[];
  maskRustSource(src: string): string;
  findLintAttrs(masked: string): LintAttr[];
  scanRustLintAttrs(root?: string): { files: string[]; attrs: LintAttr[] };
  lintAttrViolations(attrs: LintAttr[]): string[];
  cognitiveComplexitySites(attrs: LintAttr[]): LintAttr[];
  workspaceClippyLints(cargoToml: string): Map<string, string>;
  inheritsWorkspaceLints(crateCargoToml: string): boolean;
}
const load = () =>
  import(
    pathToFileURL(path.join(REPO_ROOT, 'scripts', 'rust-lint-attrs.mjs')).href
  ) as Promise<RustLintAttrsLib>;

test('IR-G2-04-r1：工作区开着 allow_attributes / allow_attributes_without_reason，成员 crate 全部继承', async () => {
  const lib = await load();
  const lints = lib.workspaceClippyLints(
    fs.readFileSync(path.join(REPO_ROOT, 'Cargo.toml'), 'utf8'),
  );
  // 解析器自检：既有的 unwrap_used = "deny" 必须读得到，否则下面的断言可能是假绿
  assert.equal(lints.get('unwrap_used'), 'deny');
  for (const name of ['allow_attributes', 'allow_attributes_without_reason']) {
    const level = lints.get(name);
    assert.ok(
      level === 'warn' || level === 'deny' || level === 'forbid',
      `[workspace.lints.clippy] ${name} = ${level ?? '（缺）'}：删掉或改成 allow 会让 #[allow] 回流无人拦`,
    );
  }
  const crates = fs
    .readdirSync(path.join(REPO_ROOT, 'crates'), { withFileTypes: true })
    .filter(
      (d) => d.isDirectory() && fs.existsSync(path.join(REPO_ROOT, 'crates', d.name, 'Cargo.toml')),
    )
    .map((d) => d.name);
  assert.ok(crates.length >= 5, `crates/ 下只找到 ${crates.join('、')}`);
  for (const name of crates) {
    const toml = fs.readFileSync(path.join(REPO_ROOT, 'crates', name, 'Cargo.toml'), 'utf8');
    assert.ok(
      lib.inheritsWorkspaceLints(toml),
      `crates/${name}/Cargo.toml 缺 [lints] workspace = true`,
    );
  }
  // r13-xtask ②：xtask 也是工作区成员，同样继承工作区 lint
  assert.ok(
    lib.inheritsWorkspaceLints(
      fs.readFileSync(path.join(REPO_ROOT, 'xtask', 'Cargo.toml'), 'utf8'),
    ),
    'xtask/Cargo.toml 缺 [lints] workspace = true',
  );
});

test('r13-xtask ②：lint 属性守卫扫 crates/ 与 xtask/，listRustFiles 缺省仍只看 crates/（dead-pub-fns 口径）', async () => {
  const lib = await load();
  assert.deepEqual(lib.LINT_SCAN_DIRS, ['crates', 'xtask']);
  const { files } = lib.scanRustLintAttrs(REPO_ROOT);
  assert.ok(files.includes('xtask/src/main.rs'), '没扫到 xtask/src/main.rs');
  assert.ok(files.includes('xtask/src/tasks/lint_attrs.rs'));
  assert.ok(files.every((f) => f.startsWith('crates/') || f.startsWith('xtask/')));
  const cratesOnly = lib.listRustFiles(REPO_ROOT);
  assert.ok(cratesOnly.length > 0 && cratesOnly.every((f) => f.startsWith('crates/')));
  assert.equal(
    cratesOnly.length + files.filter((f) => f.startsWith('xtask/')).length,
    files.length,
  );
});

test('IR-G2-04-r1：crates 下没有 allow 属性（含 cfg_attr 与内层 #![allow]），expect 都写了 reason', async () => {
  const lib = await load();
  const { files, attrs } = lib.scanRustLintAttrs(REPO_ROOT);
  // 防扫描器静默归零：文件与既有的 #[expect] 站点都得扫到
  assert.ok(files.length >= 150, `只扫到 ${files.length} 个 .rs`);
  assert.ok(
    attrs.filter((a) => a.kind === 'expect').length >= 5,
    '一个 #[expect] 都没扫到，扫描器坏了',
  );
  assert.deepEqual(lib.lintAttrViolations(attrs), []);
});

test('IR-G2-04-r1：全工作区 clippy::cognitive_complexity 豁免站点不超过基线', async () => {
  const lib = await load();
  const sites = lib.cognitiveComplexitySites(lib.scanRustLintAttrs(REPO_ROOT).attrs);
  assert.ok(
    sites.length <= lib.COGNITIVE_COMPLEXITY_SITE_CAP,
    `豁免站点 ${sites.length} 处（上限 ${lib.COGNITIVE_COMPLEXITY_SITE_CAP}）：` +
      `${sites.map((s) => `${s.file}:${s.line}`).join('、')}——要加就同时改 Cargo.toml 注释、` +
      'scripts/rust-lint-attrs.mjs 的上限与 power.rs 的棘轮用例',
  );
});

test('IR-G2-04-r1：扫描器自检——注释与字符串里的字样不算，cfg_attr / 内层 / 缺 reason 都抓得到', async () => {
  const lib = await load();
  const scan = (src: string) => lib.findLintAttrs(lib.maskRustSource(src));
  const bad = [
    '#[allow(dead_code)]\nfn a() {}',
    '#![allow(clippy::too_many_lines)]',
    '#[cfg_attr(not(windows), allow(dead_code))]\nconst X: u8 = 1;',
    '#[ allow ( unused ) ]\nfn a() {}',
    '#[expect(dead_code)]\nfn b() {}',
    // 字符字面量里的双引号不能被当成字符串开头，把后面的属性吞掉
    "fn f<'a>(s: &'a str) -> char { let _ = s; '\"' }\n#[allow(unused)]\nfn g() {}",
    "const C: char = '\\'';\n#[allow(unused)]\nfn h() {}",
  ];
  for (const src of bad) {
    assert.equal(lib.lintAttrViolations(scan(src)).length, 1, src);
  }
  const good = [
    '#[expect(dead_code, reason = "占位")]\nfn a() {}',
    '#![expect(\n    clippy::result_unit_err,\n    reason = "IPC 约定"\n)]',
    '#[cfg_attr(test, expect(clippy::unwrap_used, reason = "测试"))]\nfn a() {}',
    '// #[allow(dead_code)]\n/// 例：`#[allow(x)]`\nfn a() {}',
    '/* 外层 /* 嵌套 #[allow(x)] */ 仍在注释里 */\nfn a() {}',
    'const S: &str = "#[allow(dead_code)] \\" 转义引号";',
    'const R: &str = r#"#[allow(dead_code)] "quoted" "#;',
    'fn a() { limiter.allow(now); rl.allow(0); }',
    '#[serde(rename = "allow")]\nstruct S;',
  ];
  for (const src of good) {
    assert.deepEqual(lib.lintAttrViolations(scan(src)), [], src);
  }
  // lint 名与 reason 分开记，cognitive_complexity 站点按 lint 名数（注释里的字样不算）
  const attrs = scan(
    '/// 例：#[expect(clippy::cognitive_complexity)]\n' +
      '#[expect(\n    clippy::cognitive_complexity,\n    reason = "基线"\n)]\nfn f() {}',
  );
  assert.equal(attrs.length, 1);
  assert.deepEqual(attrs[0]!.lints, ['clippy::cognitive_complexity']);
  assert.equal(attrs[0]!.hasReason, true);
  assert.equal(lib.cognitiveComplexitySites(attrs).length, 1);
});
