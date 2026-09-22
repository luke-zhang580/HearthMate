/**
 * 金标 bless 之后的 diff 核对（WP-3a）。
 *
 * `HM_GOLDEN_BLESS=1 cargo test -p hm-golden --test tracker_vm` 会把当前 Rust 产出
 * 写回 `fixtures/golden/power/<case>/vm.json`。写回是整文件重写，`git diff` 只能
 * 告诉你"这一行变了"（每份 vm.json 都是一行），看不出**变的是哪条路径**——
 * 而"只新增了 deck.hand"和"顺手改坏了 counters"在 git 那里长得一模一样。
 *
 * 本脚本把每份变动文件的 HEAD 版本与工作区版本都解析成 JSON，逐路径求差，
 * 再拿允许清单卡一遍：只允许"在允许路径上新增子树"，其余任何增 / 删 / 改都算失败。
 *
 * 用法：
 *   node scripts/golden-diff-check.mjs                 # 默认只允许 deck.hand 新增
 *   node scripts/golden-diff-check.mjs deck.hand opp.x # 自定义允许路径（可多个）
 *   node scripts/golden-diff-check.mjs --base <ref>    # 与别的基线比（默认 HEAD）
 *
 * 退出码：0 = 全部变动都在允许范围内；1 = 有越界变动（逐条打印路径）。
 */
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const GOLDEN_DIR = 'fixtures/golden/power';

const argv = process.argv.slice(2);
let base = 'HEAD';
const allowed = [];
for (let i = 0; i < argv.length; i++) {
  if (argv[i] === '--base') {
    base = argv[++i];
    continue;
  }
  allowed.push(argv[i]);
}
if (allowed.length === 0) allowed.push('deck.hand');

function git(args) {
  return execFileSync('git', args, { cwd: projectRoot, encoding: 'utf8', maxBuffer: 1 << 30 });
}

/** 工作区里相对 base 有改动的 vm.json（含未跟踪的新文件不在此列——金标不新增 case）。 */
function changedVmFiles() {
  const out = git(['diff', '--name-only', base, '--', GOLDEN_DIR]);
  return out
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.endsWith('/vm.json'));
}

/** base 版本的文件内容（文件在 base 不存在时返回 null）。 */
function readBase(rel) {
  try {
    return git(['show', `${base}:${rel}`]);
  } catch {
    return null;
  }
}

/** 逐路径求差；返回 `{ kind, path }[]`，kind ∈ added / removed / changed。 */
function diffPaths(a, b, prefix, out) {
  if (Object.is(a, b)) return out;
  const bothObjects =
    a &&
    b &&
    typeof a === 'object' &&
    typeof b === 'object' &&
    !Array.isArray(a) === !Array.isArray(b);
  if (!bothObjects) {
    if (JSON.stringify(a) !== JSON.stringify(b)) out.push({ kind: 'changed', path: prefix });
    return out;
  }
  if (Array.isArray(a)) {
    if (a.length !== b.length) {
      out.push({ kind: 'changed', path: `${prefix}[] 长度 ${a.length}→${b.length}` });
      return out;
    }
    for (let i = 0; i < a.length; i++) diffPaths(a[i], b[i], `${prefix}[${i}]`, out);
    return out;
  }
  for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
    const p = prefix ? `${prefix}.${k}` : k;
    if (!(k in a)) out.push({ kind: 'added', path: p });
    else if (!(k in b)) out.push({ kind: 'removed', path: p });
    else diffPaths(a[k], b[k], p, out);
  }
  return out;
}

/** 允许：在允许路径上**新增**子树（`deck.hand` 允许 `deck.hand` 本身，不允许 `deck.cards`）。 */
function isAllowed(entry) {
  return (
    entry.kind === 'added' &&
    allowed.some((a) => entry.path === a || entry.path.startsWith(`${a}.`))
  );
}

const files = changedVmFiles();
if (files.length === 0) {
  console.log(`[golden-diff-check] ${GOLDEN_DIR} 相对 ${base} 无变动`);
  process.exit(0);
}

let bad = 0;
const perPath = new Map();
for (const rel of files) {
  const beforeText = readBase(rel);
  if (beforeText == null) {
    console.error(`[golden-diff-check] ${rel}: ${base} 里没有这个文件（金标不该新增 case）`);
    bad++;
    continue;
  }
  const before = JSON.parse(beforeText);
  const after = JSON.parse(readFileSync(path.join(projectRoot, rel), 'utf8'));
  const entries = diffPaths(before, after, '', []);
  const offenders = entries.filter((e) => !isAllowed(e));
  for (const e of entries) {
    const key = `${e.kind} ${e.path}`;
    perPath.set(key, (perPath.get(key) ?? 0) + 1);
  }
  if (offenders.length) {
    bad++;
    console.error(`[golden-diff-check] ${rel}: ${offenders.length} 处越界变动`);
    for (const e of offenders.slice(0, 10)) console.error(`    ${e.kind} ${e.path}`);
  }
}

console.log(`[golden-diff-check] 基线 ${base}，变动文件 ${files.length} 份`);
console.log(`[golden-diff-check] 允许路径：${allowed.join(' / ')}（只允许「新增」）`);
const summary = [...perPath.entries()].sort((x, y) => y[1] - x[1]);
for (const [key, n] of summary.slice(0, 20))
  console.log(`    ${n.toString().padStart(4)} × ${key}`);
if (summary.length > 20) console.log(`    …另有 ${summary.length - 20} 类路径`);

if (bad) {
  console.error(`[golden-diff-check] 失败：${bad} 份文件有允许范围外的变动`);
  process.exit(1);
}
console.log('[golden-diff-check] 通过：全部变动都只是允许路径上的新增');
