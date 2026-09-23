/**
 * 导出消费统计（E-10 / O-03 的第二波输入）：按 src/**\/*.ts 的 import 图列出
 *   - 零 import 的导出（没有任何文件 import 这个名字）；
 *   - 只被测试 import 的导出（全部消费者都在 src/test/ 下）。
 * 只做统计不改代码。识别的消费形式：`import {a, b as c} from`、`import * as ns`（视为整文件全消费）、
 * `import x from`（default）、`import x = require()` / `require()` / `import()`（整文件全消费）、
 * `export {a} from` / `export * from`（再导出，消费归到原始定义文件）。
 *
 * 用法：node scripts/unused-exports.mjs [--json] [--by-file] [--include-tests]
 *   --json           输出机器可读 JSON（zero / testOnly 两张平表 + byFile / classificationCounts；
 *                    每项带 kind / classification / reason；另带 skipDirs）
 *   --by-file        文本输出改为「按文件分组」：一个文件一段，两类合并后按条数降序，
 *                    删导出时按段推进比在两张平表之间来回跳更省事
 *   --include-tests  也统计测试文件自身的导出（默认跳过 src/test/**）
 *
 * 也可被 import：analyzeExports() / groupByFile() / renderText() / SKIP_DIRS 都是导出的，
 * 模块加载本身不跑分析（CLI 只在直接执行时启动）。
 */
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

const require = createRequire(import.meta.url);
const ts = require('typescript');

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const srcRoot = path.join(projectRoot, 'src');
const ALL = Symbol('all');
const rel = (abs) => path.relative(projectRoot, abs).replaceAll('\\', '/');

/**
 * 扫描面之外的目录。`src/shared/generated/` 曾是 Rust 侧 `cargo test --features ts-export`
 * 写出契约对照件的位置（C3-14 起改写到 cargo 目标目录，旧检出里可能还残留）：不入版本库
 * （.gitignore）、前端不 import，eslint 与 prettier 都已排除。
 * 把它算进来会让本脚本的结论**取决于跑没跑过 cargo**——实测「零 import 的导出」会从 58 跳到 220，
 * 其中 162 条全是那一个文件里的类型别名。
 */
export const SKIP_DIRS = ['src/shared/generated'];

/**
 * 扫描面。`.d.ts` 也要进来（C2-15）：渲染层的全局声明 `src/renderer/src/types.d.ts` 用
 * `import('../../shared/contract/index.js').X` 引用契约类型（D-1 前是 `shared/types`），跳过它会把真在用的类型报成「零 import」，
 * 噪声盖住真死。`.d.ts` 只作消费方，不产出导出（它的声明是全局的，没有 import 方）。
 */
const walk = (dir, acc = []) => {
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) {
      if (!SKIP_DIRS.includes(rel(full))) walk(full, acc);
    } else if (name.endsWith('.ts')) acc.push(full);
  }
  return acc;
};
const isDts = (abs) => abs.endsWith('.d.ts');
/** 渲染层测试产物根：`importRenderer('x/y.js')` 的路径相对它，源码在 src/renderer/src/x/y.ts */
const rendererSrc = path.join(srcRoot, 'renderer', 'src');
const isTest = (abs) => rel(abs).startsWith('src/test/');

function resolveSpec(fromFile, spec) {
  if (!spec.startsWith('.')) return null;
  const base = path.normalize(path.join(path.dirname(fromFile), spec));
  const noJs = base.replace(/\.js$/, '');
  for (const c of [`${noJs}.ts`, noJs, path.join(noJs, 'index.ts')]) {
    if (existsSync(c) && statSync(c).isFile()) return c;
  }
  return null;
}

/** @typedef {'type' | 'runtime' | 'default' | 'reexport'} ExportKind */
/** @typedef {{ exports: Set<string>; exportKinds: Map<string, ExportKind>; reexportAll: string[]; reexportNamed: Map<string, {from: string; name: string}>; uses: {target: string; names: string[] | typeof ALL}[] }} FileInfo */

function bindingNames(name, acc) {
  if (ts.isIdentifier(name)) acc.push(name.text);
  else if (ts.isObjectBindingPattern(name) || ts.isArrayBindingPattern(name)) {
    for (const el of name.elements) if (ts.isBindingElement(el)) bindingNames(el.name, acc);
  }
  return acc;
}

/**
 * 扫描全仓导出与消费关系。
 * @param {{ includeTests?: boolean }} [opts] includeTests：是否也统计测试文件自身的导出
 * @returns {{ zero: {file: string; name: string; kind: ExportKind; classification: string; reason: string}[]; testOnly: {file: string; name: string; tests: string[]; kind: ExportKind; classification: string; reason: string}[]; totalExports: number }}
 */
export function analyzeExports({ includeTests = false } = {}) {
  /** @type {Map<string, FileInfo>} */
  const files = new Map();

  function analyze(file) {
    const text = readFileSync(file, 'utf8');
    const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
    /** @type {FileInfo} */
    const info = {
      exports: new Set(),
      exportKinds: new Map(),
      reexportAll: [],
      reexportNamed: new Map(),
      uses: [],
    };
    const addExport = (name, kind) => {
      info.exports.add(name);
      info.exportKinds.set(name, kind);
    };
    const hasExport = (node) => (ts.getCombinedModifierFlags(node) & ts.ModifierFlags.Export) !== 0;
    const isDefault = (node) =>
      (ts.getCombinedModifierFlags(node) & ts.ModifierFlags.Default) !== 0;
    const use = (spec, names) => {
      const target = resolveSpec(file, spec);
      if (target) info.uses.push({ target, names });
    };
    const visit = (node) => {
      if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) {
        const spec = node.moduleSpecifier.text;
        const clause = node.importClause;
        if (!clause) return; // 副作用 import
        const names = [];
        if (clause.name) names.push('default');
        if (clause.namedBindings) {
          if (ts.isNamespaceImport(clause.namedBindings)) {
            use(spec, ALL);
            return;
          }
          for (const el of clause.namedBindings.elements) {
            names.push((el.propertyName ?? el.name).text);
          }
        }
        use(spec, names);
        return;
      }
      if (
        ts.isImportEqualsDeclaration(node) &&
        ts.isExternalModuleReference(node.moduleReference) &&
        ts.isStringLiteral(node.moduleReference.expression)
      ) {
        use(node.moduleReference.expression.text, ALL);
        return;
      }
      if (ts.isCallExpression(node)) {
        const callee = node.expression;
        const arg = node.arguments[0];
        const isRequire = ts.isIdentifier(callee) && callee.text === 'require';
        const isDynImport = callee.kind === ts.SyntaxKind.ImportKeyword;
        if ((isRequire || isDynImport) && arg && ts.isStringLiteral(arg)) use(arg.text, ALL);
        // 渲染层 DOM 用例经 fixtures/dom.importRenderer('x/y.js') 动态加载真模块：整文件算测试消费，
        // 否则只被 DOM 用例用到的导出会被误报成「零 import」而不是「只被测试引用」
        if (
          ts.isIdentifier(callee) &&
          callee.text === 'importRenderer' &&
          arg &&
          ts.isStringLiteral(arg)
        ) {
          const target = path.join(rendererSrc, arg.text.replace(/\.js$/, '.ts'));
          if (existsSync(target)) info.uses.push({ target, names: ALL });
        }
      }
      // 类型位置的 `import('./x').Name`（.d.ts 里的主流写法）：只消费限定名的第一段
      if (ts.isImportTypeNode(node)) {
        const lit = node.argument;
        if (ts.isLiteralTypeNode(lit) && ts.isStringLiteral(lit.literal)) {
          let q = node.qualifier;
          while (q && ts.isQualifiedName(q)) q = q.left;
          use(lit.literal.text, q && ts.isIdentifier(q) ? [q.text] : ALL);
        }
      }
      if (ts.isExportDeclaration(node)) {
        const spec =
          node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier)
            ? node.moduleSpecifier.text
            : null;
        if (!node.exportClause) {
          // export * from './x'
          if (spec) {
            const target = resolveSpec(file, spec);
            if (target) {
              info.reexportAll.push(target);
              info.uses.push({ target, names: ALL });
            }
          }
        } else if (ts.isNamedExports(node.exportClause)) {
          for (const el of node.exportClause.elements) {
            const exported = el.name.text;
            const local = (el.propertyName ?? el.name).text;
            addExport(exported, 'reexport');
            if (spec) {
              const target = resolveSpec(file, spec);
              if (target) {
                info.reexportNamed.set(exported, { from: target, name: local });
                info.uses.push({ target, names: [local] });
              }
            }
          }
        }
        return;
      }
      if (ts.isExportAssignment(node)) {
        addExport('default', 'default');
        return;
      }
      if (
        (ts.isFunctionDeclaration(node) ||
          ts.isClassDeclaration(node) ||
          ts.isInterfaceDeclaration(node) ||
          ts.isTypeAliasDeclaration(node) ||
          ts.isEnumDeclaration(node) ||
          ts.isModuleDeclaration(node)) &&
        hasExport(node)
      ) {
        const kind =
          ts.isInterfaceDeclaration(node) || ts.isTypeAliasDeclaration(node) ? 'type' : 'runtime';
        if (isDefault(node)) addExport('default', 'default');
        else if (node.name) addExport(node.name.text, kind);
      } else if (ts.isVariableStatement(node) && hasExport(node)) {
        for (const d of node.declarationList.declarations) {
          for (const n of bindingNames(d.name, [])) addExport(n, 'runtime');
        }
      }
      ts.forEachChild(node, visit);
    };
    ts.forEachChild(sf, visit);
    files.set(file, info);
  }

  for (const f of walk(srcRoot)) analyze(f);

  /** 名字 name 在文件 file 里的原始定义处（跟随再导出） */
  function origin(file, name, seen = new Set()) {
    const key = `${file}::${name}`;
    if (seen.has(key)) return null;
    seen.add(key);
    const info = files.get(file);
    if (!info) return null;
    const named = info.reexportNamed.get(name);
    if (named) return origin(named.from, named.name, seen);
    if (info.exports.has(name)) return { file, name };
    for (const target of info.reexportAll) {
      const o = origin(target, name, seen);
      if (o) return o;
    }
    return null;
  }

  /** @type {Map<string, Set<string>>} key = file::name → 消费者文件集合 */
  const consumers = new Map();
  const addConsumer = (file, name, by) => {
    const key = `${file}::${name}`;
    if (!consumers.has(key)) consumers.set(key, new Set());
    consumers.get(key).add(by);
  };
  for (const [file, info] of files) {
    for (const { target, names } of info.uses) {
      const targetInfo = files.get(target);
      if (!targetInfo) continue;
      if (names === ALL) {
        for (const n of targetInfo.exports) {
          const o = origin(target, n);
          if (o) addConsumer(o.file, o.name, file);
        }
        for (const t of targetInfo.reexportAll) {
          for (const n of files.get(t)?.exports ?? []) {
            const o = origin(t, n);
            if (o) addConsumer(o.file, o.name, file);
          }
        }
      } else {
        for (const n of names) {
          const o = origin(target, n);
          if (o) addConsumer(o.file, o.name, file);
        }
      }
    }
  }

  const report = { zero: [], testOnly: [], totalExports: 0 };
  for (const [file, info] of [...files].sort((a, b) => a[0].localeCompare(b[0]))) {
    if (!includeTests && isTest(file)) continue;
    if (isDts(file)) continue; // 只作消费方（见 walk 的说明）
    for (const name of [...info.exports].sort()) {
      if (info.reexportNamed.has(name)) continue; // 再导出本身不是定义
      report.totalExports += 1;
      const by = consumers.get(`${file}::${name}`) ?? new Set();
      const nonTest = [...by].filter((f) => !isTest(f) && f !== file);
      const tests = [...by].filter((f) => isTest(f));
      const kind = info.exportKinds.get(name) ?? 'runtime';
      if (by.size === 0 || (nonTest.length === 0 && tests.length === 0)) {
        report.zero.push({
          file: rel(file),
          name,
          kind,
          classification: kind === 'type' ? 'unreferenced-type-contract' : 'unreferenced-export',
          reason:
            kind === 'type'
              ? '类型导出在仓库 import 图中无消费者；可能是声明/API 契约，不能据此删除实现'
              : '运行时导出在仓库 import 图中无消费者；只能作为人工核验候选',
        });
      } else if (nonTest.length === 0) {
        report.testOnly.push({
          file: rel(file),
          name,
          tests: tests.map(rel),
          kind,
          classification: 'test-seam',
          reason: '仅测试消费，通常是可测试性边界，不等于无用代码',
        });
      }
    }
  }
  return report;
}

/**
 * 两类结果按文件归并（H2 按文件删导出时用）：一个文件一条，按「该文件上的死导出条数」降序，
 * 条数相同的按路径升序，保证输出稳定可 diff。
 * @param {{ zero: {file: string; name: string}[]; testOnly: {file: string; name: string; tests: string[]}[] }} report
 * @returns {{ file: string; zero: string[]; testOnly: string[]; total: number }[]}
 */
export function groupByFile(report) {
  /** @type {Map<string, { file: string; zero: string[]; testOnly: string[]; total: number }>} */
  const byFile = new Map();
  const slot = (file) => {
    if (!byFile.has(file)) byFile.set(file, { file, zero: [], testOnly: [], total: 0 });
    return byFile.get(file);
  };
  for (const it of report.zero) {
    const s = slot(it.file);
    s.zero.push(it.name);
    s.total += 1;
  }
  for (const it of report.testOnly) {
    const s = slot(it.file);
    s.testOnly.push(it.name);
    s.total += 1;
  }
  return [...byFile.values()].sort((a, b) => b.total - a.total || a.file.localeCompare(b.file));
}

/**
 * 人读输出。
 * @param {{ zero: {file: string; name: string}[]; testOnly: {file: string; name: string; tests: string[]}[]; totalExports: number }} report
 * @param {{ byFile?: boolean }} [opts] byFile：按文件分组而不是按类别分组
 */
export function renderText(report, { byFile = false } = {}) {
  const out = [`导出总数 ${report.totalExports}（不含测试文件自身的导出）`];
  const classifications = classificationCounts(report);
  out.push(
    `分类：${Object.entries(classifications)
      .map(([name, count]) => `${name} ${count}`)
      .join(' / ')}`,
  );
  if (byFile) {
    const groups = groupByFile(report);
    out.push(
      `\n有死导出的文件：${groups.length}（零 import ${report.zero.length} / 仅测试 import ${report.testOnly.length}）`,
    );
    for (const g of groups) {
      out.push(`\n${g.file}  [${g.total}]`);
      if (g.zero.length) out.push(`  零 import：${g.zero.join(', ')}`);
      if (g.testOnly.length) out.push(`  仅测试 import：${g.testOnly.join(', ')}`);
    }
    return out.join('\n');
  }
  const group = (items) => {
    const perFile = new Map();
    for (const it of items) {
      if (!perFile.has(it.file)) perFile.set(it.file, []);
      perFile.get(it.file).push(it.name);
    }
    for (const [file, names] of perFile) out.push(`  ${file}: ${names.join(', ')}`);
  };
  out.push(`\n零 import 的导出：${report.zero.length}`);
  group(report.zero);
  out.push(`\n只被测试 import 的导出：${report.testOnly.length}`);
  group(report.testOnly);
  return out.join('\n');
}

/** 报告分类计数：明确区分删除候选、类型契约与测试缝，避免把“零 import”机械等同于死代码。 */
export function classificationCounts(report) {
  const counts = {};
  for (const item of [...report.zero, ...report.testOnly]) {
    counts[item.classification] = (counts[item.classification] ?? 0) + 1;
  }
  return counts;
}

function main() {
  const args = new Set(process.argv.slice(2));
  const report = analyzeExports({ includeTests: args.has('--include-tests') });
  if (args.has('--json')) {
    // byFile 与两张平表同源，消费方按自己顺手的形状取
    console.log(
      JSON.stringify(
        {
          ...report,
          byFile: groupByFile(report),
          classificationCounts: classificationCounts(report),
          skipDirs: SKIP_DIRS,
        },
        null,
        2,
      ),
    );
  } else {
    console.log(renderText(report, { byFile: args.has('--by-file') }));
  }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) main();
