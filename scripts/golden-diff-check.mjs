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
 * 允许清单的一条规则写成 `[kinds:]path`：
 *   - `kinds` 是 `added` / `removed` / `changed` 的 `+` 分隔子集，缺省 `added`
 *     （WP-3a 的「只允许新增」口径因此原样成立）；
 *   - `path` 里 `[*]` 匹配任意数组下标，命中该路径本身及其整棵子树。
 *
 * 改口径（而不是加字段）的轮次要显式写出 `changed`：值本身变了，git 那边同样看不出
 * 变的是哪条路径。缺省值的键在 `vm.json` 里不出现，所以「新口径算出 0」表现为 `removed`
 * ——同一条规则要把 `changed+removed` 一起放行，否则半数变动会被误判成越界。
 *
 * 用法：
 *   node scripts/golden-diff-check.mjs                 # 默认只允许 deck.hand 新增
 *   node scripts/golden-diff-check.mjs deck.hand opp.x # 自定义允许路径（可多个）
 *   node scripts/golden-diff-check.mjs --base <ref>    # 与别的基线比（默认 HEAD）
 *   # 其它金标目录（CR-36：deckstring 编码补尾部 0x00）：--dir 下所有变动的 .json 都参与比对
 *   node scripts/golden-diff-check.mjs --dir fixtures/golden/deckstring \
 *     'changed:vectors[*].reencoded' 'changed:cases[*].code'
 *   # WP-4a：turnsInHand 改按游戏回合计 + grave.oppPools / deck.hand[].stolen 新增
 *   node scripts/golden-diff-check.mjs \
 *     'changed+removed:opp.hand[*].turnsInHand' \
 *     'changed+removed:deck.hand[*].turnsInHand' \
 *     'added:deck.hand[*].stolen' \
 *     added:grave.oppPools
 *
 * 退出码：0 = 全部变动都在允许范围内；1 = 有越界变动（逐条打印路径）。
 */
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const POWER_DIR = 'fixtures/golden/power';

const argv = process.argv.slice(2);
let base = 'HEAD';
let GOLDEN_DIR = POWER_DIR;
const allowed = [];
for (let i = 0; i < argv.length; i++) {
  if (argv[i] === '--base') {
    base = argv[++i];
    continue;
  }
  if (argv[i] === '--dir') {
    GOLDEN_DIR = argv[++i].replace(/\/+$/, '');
    continue;
  }
  allowed.push(argv[i]);
}
/** power 目录只比 vm.json（events / meta 不是 bless 产物）；其它目录比全部 .json。 */
const FILE_SUFFIX = GOLDEN_DIR === POWER_DIR ? '/vm.json' : '.json';
if (allowed.length === 0) allowed.push('deck.hand');

function git(args) {
  return execFileSync('git', args, { cwd: projectRoot, encoding: 'utf8', maxBuffer: 1 << 30 });
}

/** 工作区里相对 base 有改动的金标文件（含未跟踪的新文件不在此列——金标不新增 case）。 */
function changedVmFiles() {
  const out = git(['diff', '--name-only', base, '--', GOLDEN_DIR]);
  return out
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.endsWith(FILE_SUFFIX));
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

const KINDS = ['added', 'removed', 'changed'];

/**
 * 把一条 `[kinds:]path` 规则编译成 `{ kinds, text, re }`。
 *
 * 路径里的 `[*]` 编译成 `\[\d+\]`；其余字符全部转义，故 `deck.hand` 只认 `deck.hand`，
 * 不认 `deckXhand`。尾部允许 `.子键` 或 `[下标]…`，即命中整棵子树。
 */
function compileRule(text) {
  const colon = text.indexOf(':');
  let kinds = ['added'];
  let pattern = text;
  if (colon > 0) {
    const head = text.slice(0, colon);
    const parts = head.split('+');
    if (parts.length > 0 && parts.every((k) => KINDS.includes(k))) {
      kinds = parts;
      pattern = text.slice(colon + 1);
    }
  }
  const body = pattern
    .split('[*]')
    .map((seg) => seg.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
    .join('\\[\\d+\\]');
  return { kinds, text, re: new RegExp(`^${body}(\\..+|\\[\\d+\\].*)?$`) };
}

const rules = allowed.map(compileRule);

/** 允许：某条规则同时命中这次变动的 kind 与路径。 */
function isAllowed(entry) {
  return rules.some((r) => r.kinds.includes(entry.kind) && r.re.test(entry.path));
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
    const key = `${e.kind} ${e.path.replace(/\[\d+\]/g, '[*]')}`;
    perPath.set(key, (perPath.get(key) ?? 0) + 1);
  }
  if (offenders.length) {
    bad++;
    console.error(`[golden-diff-check] ${rel}: ${offenders.length} 处越界变动`);
    for (const e of offenders.slice(0, 10)) console.error(`    ${e.kind} ${e.path}`);
  }
}

console.log(`[golden-diff-check] 基线 ${base}，变动文件 ${files.length} 份`);
console.log(
  `[golden-diff-check] 允许规则：${rules.map((r) => `${r.kinds.join('+')} @ ${r.text.slice(r.text.indexOf(':') + 1)}`).join(' / ')}`,
);
const summary = [...perPath.entries()].sort((x, y) => y[1] - x[1]);
for (const [key, n] of summary.slice(0, 20))
  console.log(`    ${n.toString().padStart(4)} × ${key}`);
if (summary.length > 20) console.log(`    …另有 ${summary.length - 20} 类路径`);

if (bad) {
  console.error(`[golden-diff-check] 失败：${bad} 份文件有允许范围外的变动`);
  process.exit(1);
}
console.log('[golden-diff-check] 通过：全部变动都落在允许规则内');
