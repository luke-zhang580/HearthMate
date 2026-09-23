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
 *   # EN-13c：CI 审计模式——读 fixtures/golden/BLESS.allow，把 fixtures/golden/** 相对
 *   # <ref> 的全部变动按子目录分组逐一核对（规则写法见 BLESS.allow 头注释 / README）
 *   node scripts/golden-diff-check.mjs --audit --base <ref>
 *
 * 退出码：0 = 全部变动都在允许范围内（审计模式下「无变动」也是 0）；1 = 有越界变动（逐条打印路径）。
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const GOLDEN_ROOT = 'fixtures/golden';
const POWER_DIR = `${GOLDEN_ROOT}/power`;
/** 审计模式读的允许清单（相对仓库根）。 */
export const BLESS_ALLOW_FILE = `${GOLDEN_ROOT}/BLESS.allow`;
/** 不算「金标变动」的文件：允许清单本身与说明文档。 */
const AUDIT_EXEMPT = new Set([BLESS_ALLOW_FILE, `${GOLDEN_ROOT}/README.md`]);

function git(args) {
  return execFileSync('git', args, { cwd: projectRoot, encoding: 'utf8', maxBuffer: 1 << 30 });
}

/** base 版本的文件内容（文件在 base 不存在时返回 null）。 */
function readBase(base, rel) {
  try {
    return git(['show', `${base}:${rel}`]);
  } catch {
    return null;
  }
}

/**
 * 逐路径求差；返回 `{ kind, path, detail? }[]`，kind ∈ added / removed / changed。
 *
 * 数组长度变了记成数组自身路径上的一条 `changed`，长度写进 `detail`（A1-04：原先把长度拼进
 * path，成了 `x[] 长度 1→0`，`changed:x` 这类精确规则一律匹配不上，只能放开整个父子树）。
 */
export function diffPaths(a, b, prefix, out) {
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
      out.push({ kind: 'changed', path: prefix, detail: `长度 ${a.length}→${b.length}` });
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
export function compileRule(text) {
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

/** 允许：某条规则同时命中这次变动的 kind 与路径。 */
export function isAllowed(rules, entry) {
  return rules.some((r) => r.kinds.includes(entry.kind) && r.re.test(entry.path));
}

/** 打印用：`changed counters.myTribes（长度 1→0）`；根路径写作 `<根>`。 */
function formatEntry(e) {
  return `${e.kind} ${e.path || '<根>'}${e.detail ? `（${e.detail}）` : ''}`;
}

/** `raw` 行的 glob（只认 `*`，不跨 `/`；`**` 跨目录）→ 正则。 */
function compileGlob(glob) {
  const body = glob
    .split('**')
    .map((part) =>
      part
        .split('*')
        .map((seg) => seg.replace(/[.+?^${}()|[\]\\]/g, '\\$&'))
        .join('[^/]*'),
    )
    .join('.*');
  return new RegExp(`^${body}$`);
}

/**
 * 解析 `BLESS.allow`（EN-13c）。
 *
 * - 空行与 `#` 起头的行忽略；行尾 `#` 之后是注释；
 * - `<规则>`：作用于 `power/<case>/vm.json`（与不带 `--dir` 的旧用法同口径）；
 * - `<子目录> <规则>`：作用于 `fixtures/golden/<子目录>/**` 下的 `.json`，如
 *   `deckstring changed:vectors[*].reencoded`；
 * - `raw <glob>`：放行 JSON 比对管不到的文件（`input.log` / `events.jsonl` / `meta.json` /
 *   `Arena.log`、新增或删除的 case），glob 相对 `fixtures/golden/`，`*` 不跨目录、`**` 跨。
 *
 * 返回 `{ rules: Map<子目录, string[]>, raw: { text, re }[], errors: string[] }`。
 */
export function parseBlessAllow(text) {
  const rules = new Map();
  const raw = [];
  const errors = [];
  text.split(/\r?\n/).forEach((line, i) => {
    const body = line.replace(/#.*$/, '').trim();
    if (!body) return;
    const parts = body.split(/\s+/);
    if (parts.length > 2) {
      errors.push(`第 ${i + 1} 行：最多两段（[子目录] 规则），实际 ${parts.length} 段`);
      return;
    }
    if (parts.length === 2 && parts[0] === 'raw') {
      raw.push({ text: parts[1], re: compileGlob(parts[1]) });
      return;
    }
    const [dir, rule] = parts.length === 2 ? parts : ['power', parts[0]];
    if (!/^[A-Za-z0-9_-]+$/.test(dir)) {
      errors.push(`第 ${i + 1} 行：子目录 ${dir} 不合法`);
      return;
    }
    if (!rules.has(dir)) rules.set(dir, []);
    rules.get(dir).push(rule);
  });
  return { rules, raw, errors };
}

/**
 * 审计计划（纯函数，便于单测）：把相对 base 的变动文件（`git diff --name-status` 的
 * `{ status, path }`）按允许清单分成「逐路径比对」「raw 放行」「越界」三类。
 *
 * - 无金标变动 → `{ skip: true }`；
 * - 有变动但 `BLESS.allow` 不在本次变动里 → 越界（上一轮的清单不能自动放行这一轮）；
 * - 可比对的文件：`power/<case>/vm.json`，或其它子目录下的 `.json`，且未被删除；
 *   对应子目录在清单里没有规则 → 越界（不会退回「只允许 deck.hand」的缺省）。
 */
export function planAudit(changes, allow) {
  const golden = changes.filter((c) => !AUDIT_EXEMPT.has(c.path));
  if (golden.length === 0) return { skip: true, compare: new Map(), raw: [], offenders: [] };
  const offenders = [];
  if (!changes.some((c) => c.path === BLESS_ALLOW_FILE)) {
    offenders.push(`${BLESS_ALLOW_FILE} 未随本次金标变动一起提交`);
  }
  for (const e of allow.errors) offenders.push(`${BLESS_ALLOW_FILE} ${e}`);
  const compare = new Map();
  const raw = [];
  for (const c of golden) {
    const inner = c.path.slice(GOLDEN_ROOT.length + 1);
    const hit = allow.raw.find((r) => r.re.test(inner));
    if (hit) {
      raw.push({ ...c, glob: hit.text });
      continue;
    }
    const dir = inner.split('/')[0];
    const comparable =
      c.status !== 'D' &&
      inner.includes('/') &&
      (dir === 'power' ? inner.endsWith('/vm.json') : inner.endsWith('.json'));
    if (!comparable) {
      offenders.push(`${c.path}（${c.status}）：JSON 比对管不到，需在 BLESS.allow 写 raw 行`);
      continue;
    }
    if (!allow.rules.has(dir)) {
      offenders.push(`${c.path}：BLESS.allow 没有 ${dir} 的规则`);
      continue;
    }
    if (!compare.has(dir)) compare.set(dir, []);
    compare.get(dir).push(c.path);
  }
  return { skip: false, compare, raw, offenders };
}

/**
 * 逐文件比对（base 版本 vs 工作区版本），返回越界文件数。
 * `perPath` 累积「kind + 归一路径」的出现次数，供汇总打印。
 */
function checkFiles(base, files, rules, perPath) {
  let bad = 0;
  for (const rel of files) {
    const beforeText = readBase(base, rel);
    if (beforeText == null) {
      console.error(`[golden-diff-check] ${rel}: ${base} 里没有这个文件（金标不该新增 case）`);
      bad++;
      continue;
    }
    const before = JSON.parse(beforeText);
    const after = JSON.parse(readFileSync(path.join(projectRoot, rel), 'utf8'));
    const entries = diffPaths(before, after, '', []);
    const offenders = entries.filter((e) => !isAllowed(rules, e));
    for (const e of entries) {
      const key = `${e.kind} ${e.path.replace(/\[\d+\]/g, '[*]') || '<根>'}${e.detail ? '（长度变化）' : ''}`;
      perPath.set(key, (perPath.get(key) ?? 0) + 1);
    }
    if (offenders.length) {
      bad++;
      console.error(`[golden-diff-check] ${rel}: ${offenders.length} 处越界变动`);
      for (const e of offenders.slice(0, 10)) console.error(`    ${formatEntry(e)}`);
    }
  }
  return bad;
}

function printSummary(label, rules, perPath) {
  console.log(
    `[golden-diff-check] ${label} 允许规则：${rules.map((r) => `${r.kinds.join('+')} @ ${r.text.slice(r.text.indexOf(':') + 1)}`).join(' / ')}`,
  );
  const summary = [...perPath.entries()].sort((x, y) => y[1] - x[1]);
  for (const [key, n] of summary.slice(0, 20))
    console.log(`    ${n.toString().padStart(4)} × ${key}`);
  if (summary.length > 20) console.log(`    …另有 ${summary.length - 20} 类路径`);
}

/** 手工模式（bless 之后本地核对）：只看一个目录、规则来自命令行。 */
function runManual(base, goldenDir, allowed) {
  if (allowed.length === 0) allowed.push('deck.hand');
  /** power 目录只比 vm.json（events / meta 不是 bless 产物）；其它目录比全部 .json。 */
  const suffix = goldenDir === POWER_DIR ? '/vm.json' : '.json';
  const rules = allowed.map(compileRule);
  // 工作区里相对 base 有改动的金标文件（未跟踪的新文件不在此列——金标不新增 case）
  const files = git(['diff', '--name-only', base, '--', goldenDir])
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.endsWith(suffix));
  if (files.length === 0) {
    console.log(`[golden-diff-check] ${goldenDir} 相对 ${base} 无变动`);
    return 0;
  }
  const perPath = new Map();
  const bad = checkFiles(base, files, rules, perPath);
  console.log(`[golden-diff-check] 基线 ${base}，变动文件 ${files.length} 份`);
  printSummary(goldenDir, rules, perPath);
  if (bad) {
    console.error(`[golden-diff-check] 失败：${bad} 份文件有允许范围外的变动`);
    return 1;
  }
  console.log('[golden-diff-check] 通过：全部变动都落在允许规则内');
  return 0;
}

/** 审计模式（CI）：`fixtures/golden/**` 相对 base 的全部变动都要被 BLESS.allow 覆盖。 */
function runAudit(base) {
  // 含未跟踪文件（CI 的检出里没有；本地跑时新 case 也要被看见）
  const tracked = git(['diff', '--name-status', '--no-renames', base, '--', GOLDEN_ROOT])
    .split('\n')
    .filter(Boolean)
    .map((l) => {
      const [status, file] = l.split('\t');
      return { status: status[0], path: file };
    });
  const untracked = git(['ls-files', '--others', '--exclude-standard', '--', GOLDEN_ROOT])
    .split('\n')
    .filter(Boolean)
    .map((file) => ({ status: 'A', path: file }));
  const changes = [...tracked, ...untracked];
  const allowPath = path.join(projectRoot, BLESS_ALLOW_FILE);
  const allow = parseBlessAllow(existsSync(allowPath) ? readFileSync(allowPath, 'utf8') : '');
  const plan = planAudit(changes, allow);
  if (plan.skip) {
    console.log(`[golden-diff-check] ${GOLDEN_ROOT} 相对 ${base} 无金标变动，跳过`);
    return 0;
  }
  console.log(`[golden-diff-check] 审计：基线 ${base}，金标变动 ${changes.length} 份（含清单）`);
  for (const r of plan.raw) console.log(`    raw 放行 ${r.status} ${r.path}（${r.glob}）`);
  let bad = plan.offenders.length;
  for (const o of plan.offenders) console.error(`[golden-diff-check] 越界：${o}`);
  for (const [dir, files] of plan.compare) {
    const rules = allow.rules.get(dir).map(compileRule);
    const perPath = new Map();
    bad += checkFiles(base, files, rules, perPath);
    printSummary(`${GOLDEN_ROOT}/${dir}（${files.length} 份）`, rules, perPath);
  }
  if (bad) {
    console.error(
      `[golden-diff-check] 审计失败：${bad} 处越界（流程见 fixtures/golden/README.md）`,
    );
    return 1;
  }
  console.log('[golden-diff-check] 审计通过：全部金标变动都落在 BLESS.allow 内');
  return 0;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const argv = process.argv.slice(2);
  let base = 'HEAD';
  let goldenDir = POWER_DIR;
  let audit = false;
  const allowed = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--base') {
      base = argv[++i];
      continue;
    }
    if (argv[i] === '--dir') {
      goldenDir = argv[++i].replace(/\/+$/, '');
      continue;
    }
    if (argv[i] === '--audit') {
      audit = true;
      continue;
    }
    allowed.push(argv[i]);
  }
  process.exitCode = audit ? runAudit(base) : runManual(base, goldenDir, allowed);
}
