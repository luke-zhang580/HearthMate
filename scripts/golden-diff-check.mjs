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
 *   - `kinds` 是 `added` / `removed` / `changed` / `reordered` 的 `+` 分隔子集，缺省 `added`
 *     （WP-3a 的「只允许新增」口径因此原样成立）；
 *   - `path` 里 `[*]` 匹配任意数组下标，命中该路径本身及其整棵子树（`reordered` 例外，见下）。
 *
 * 改口径（而不是加字段）的轮次要显式写出 `changed`：值本身变了，git 那边同样看不出
 * 变的是哪条路径。缺省值的键在 `vm.json` 里不出现，所以「新口径算出 0」表现为 `removed`
 * ——同一条规则要把 `changed+removed` 一起放行，否则半数变动会被误判成越界。
 *
 * `reordered`（r13-xtask ⑤）只放行「同一个数组换了顺序」：`path` **精确**指向数组本身，改前改后
 * 长度相同、元素的多重集合相同、只是排列不同时，该数组下标子树里逐下标比出来的变动一并放行；
 * 任何一个元素的内容变了就不算重排，照常交给别的规则判（见 `reorderedPaths`）。此前换序只能写
 * `added+removed+changed:<数组>`，等于整棵子树任意改都放行（r10b 的 `secrets.candidates`）。
 *
 * 用法：
 *   node scripts/golden-diff-check.mjs                 # 默认只允许 deck.hand 新增
 *   node scripts/golden-diff-check.mjs deck.hand opp.x # 自定义允许路径（可多个）
 *   node scripts/golden-diff-check.mjs --base <ref>    # 与别的基线比（默认 HEAD）
 *   # r13-xtask ⑤：奥秘候选只换序（元素集合不变）
 *   node scripts/golden-diff-check.mjs 'reordered:secrets.candidates'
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
 *   # EN-13c / A3-01：审计模式——<ref>..HEAD 里每个改了 fixtures/golden/** 的提交，都用**该提交
 *   # 自己的** BLESS.allow 核对**该提交自己的**改动（R7 每轮覆盖重写清单，不能拿最新一轮的清单审
 *   # 整段）；工作区里未提交的金标改动按「下一个提交」一并核对。规则写法见 BLESS.allow 头注释 / README
 *   node scripts/golden-diff-check.mjs --audit --base <ref>
 *   # CI（rust.yml 的 golden-audit）：由脚本按事件推基线，见 resolveAuditExcludes
 *   node scripts/golden-diff-check.mjs --audit --pr-base <sha> --push-before <sha> --branch <name>
 *   # IR2-B-01：全部历史（release.yml 发版前自己审一遍，与分支拓扑无关）
 *   node scripts/golden-diff-check.mjs --audit --full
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
/**
 * 越界提交的豁免清单（IR2-B-01，相对仓库根）。审计范围改成全部历史后，一个越界提交会让之后每次
 * 推送都红（这正是要的「粘滞」）；已推送的历史改不了，唯一的出路是在这里逐条登记它的完整提交号与
 * 理由（一行 `<sha> <理由>`），由评审者签字。读的是被审 head 那一侧的版本，见 parseAuditWaive。
 */
export const AUDIT_WAIVE_FILE = `${GOLDEN_ROOT}/AUDIT.waive`;
/** 不算「金标变动」的文件：允许清单、豁免清单本身与说明文档。 */
const AUDIT_EXEMPT = new Set([BLESS_ALLOW_FILE, AUDIT_WAIVE_FILE, `${GOLDEN_ROOT}/README.md`]);

/**
 * 指定仓库位置的环境变量。git 调钩子时会导出 GIT_DIR 等（scripts/pre-push.sh 里跑 npm test），
 * 带着它们跑 git，cwd 就不起作用了——单测在临时仓库里跑的 git 会落到真仓库上。一律去掉，
 * 让 git 按 cwd 找仓库（CLI 的 cwd 就是本仓库根，结果不变）。
 */
const GIT_LOCATION_ENV = [
  'GIT_DIR',
  'GIT_WORK_TREE',
  'GIT_INDEX_FILE',
  'GIT_COMMON_DIR',
  'GIT_OBJECT_DIRECTORY',
  'GIT_ALTERNATE_OBJECT_DIRECTORIES',
  'GIT_NAMESPACE',
  'GIT_PREFIX',
];
const gitEnv = Object.fromEntries(
  Object.entries(process.env).filter(([k]) => !GIT_LOCATION_ENV.includes(k)),
);

/** 在 cwd 里跑 git；stderr 收进异常而不是直接打到终端（`git show` 缺文件是常态）。 */
function gitIn(cwd, args, input) {
  return execFileSync('git', args, {
    cwd,
    env: gitEnv,
    encoding: 'utf8',
    maxBuffer: 1 << 30,
    input,
    stdio: [input === undefined ? 'ignore' : 'pipe', 'pipe', 'pipe'],
  });
}

function tryGit(cwd, args) {
  try {
    return gitIn(cwd, args);
  } catch {
    return null;
  }
}

/** `<rev>:<rel>` 的内容；rev 为 null 表示工作区。不存在返回 null。 */
function readAt(cwd, rev, rel) {
  if (rev == null) {
    const full = path.join(cwd, rel);
    return existsSync(full) ? readFileSync(full, 'utf8') : null;
  }
  return tryGit(cwd, ['show', `${rev}:${rel}`]);
}

/**
 * 逐路径求差；返回 `{ kind, path, detail? }[]`，kind ∈ added / removed / changed。
 *
 * 数组长度变了（IR2-B-08，缺省口径）：公共前缀逐下标照常比，多出来的下标记 `added <数组>[i]`、
 * 少掉的记 `removed <数组>[i]`——「末尾追加一行」的同一提交里顺手改了旧元素的值，照样看得见。
 *
 * `elementwise: false` 是 IR2-B-08 之前的旧口径（只给审计里该口径生效之前的历史提交用，见
 * `markerSinceCommit`）：长度一变就在数组自身路径上记一条 `changed`、长度写进 `detail`，不再逐元素比
 *（A1-04 把长度从 path 挪进了 detail，但比对粒度仍是整数组——bless 者被迫把规则写到数组或根这一级）。
 */
export function diffPaths(a, b, prefix, out, { elementwise = true } = {}) {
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
  const opts = { elementwise };
  if (Array.isArray(a)) {
    if (a.length !== b.length && !elementwise) {
      out.push({ kind: 'changed', path: prefix, detail: `长度 ${a.length}→${b.length}` });
      return out;
    }
    const common = Math.min(a.length, b.length);
    for (let i = 0; i < common; i++) diffPaths(a[i], b[i], `${prefix}[${i}]`, out, opts);
    for (let i = common; i < b.length; i++) out.push({ kind: 'added', path: `${prefix}[${i}]` });
    for (let i = common; i < a.length; i++) out.push({ kind: 'removed', path: `${prefix}[${i}]` });
    return out;
  }
  for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
    const p = prefix ? `${prefix}.${k}` : k;
    if (!(k in a)) out.push({ kind: 'added', path: p });
    else if (!(k in b)) out.push({ kind: 'removed', path: p });
    else diffPaths(a[k], b[k], p, out, opts);
  }
  return out;
}

/**
 * 规则里认的变动种类。`reordered`（r13-xtask ⑤）不是 diffPaths 产出的 kind，而是「整个数组只换了
 * 顺序」的放行开关，见 `reorderedPaths`。与 `xtask/src/tasks/golden_diff.rs` 的 `KINDS` 同值（xtask 单测对拍）。
 */
const KINDS = ['added', 'removed', 'changed', 'reordered'];

/** `[kinds:]path` → `{ kinds, pattern }`（kinds 缺省 `added`；冒号前不全是合法 kind 时整串当路径）。 */
function splitRule(text) {
  const colon = text.indexOf(':');
  if (colon > 0) {
    const parts = text.slice(0, colon).split('+');
    if (parts.length > 0 && parts.every((k) => KINDS.includes(k))) {
      return { kinds: parts, pattern: text.slice(colon + 1) };
    }
  }
  return { kinds: ['added'], pattern: text };
}

/**
 * 把一条 `[kinds:]path` 规则编译成 `{ kinds, text, re, exact }`。
 *
 * 路径里的 `[*]` 编译成 `\[\d+\]`；其余字符全部转义，故 `deck.hand` 只认 `deck.hand`，
 * 不认 `deckXhand`。`re` 的尾部允许 `.子键` 或 `[下标]…`，即命中整棵子树；`exact` 只认路径
 * 本身（`reordered` 用，见 `reorderedPaths`）。
 */
export function compileRule(text) {
  const { kinds, pattern } = splitRule(text);
  const body = pattern
    .split('[*]')
    .map((seg) => seg.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
    .join('\\[\\d+\\]');
  return {
    kinds,
    text,
    re: new RegExp(`^${body}(\\..+|\\[\\d+\\].*)?$`),
    exact: new RegExp(`^${body}$`),
  };
}

/**
 * 允许：某条规则同时命中这次变动的 kind 与路径；或变动落在 `reordered`（`reorderedPaths` 的结果）
 * 认定只换了序的某个数组的下标子树里。
 */
export function isAllowed(rules, entry, reordered = []) {
  return (
    rules.some((r) => r.kinds.includes(entry.kind) && r.re.test(entry.path)) ||
    reordered.some((p) => entry.path.startsWith(`${p}[`))
  );
}

/** 两个 JSON 值相同：与 diffPaths 同口径（对象键序无关、`0` 与 `-0` 相同）。 */
function sameJson(a, b) {
  return diffPaths(a, b, '', []).length === 0;
}

/**
 * `b` 是 `a` 的一个**非恒等**重排：长度相同、元素的多重集合相同（逐元素按 sameJson 判等，
 * 贪心配对——判等是等价关系，贪心即正确），且至少一个下标上的元素不同。
 */
export function isReordering(a, b) {
  if (a.length !== b.length || a.every((x, i) => sameJson(x, b[i]))) return false;
  const used = new Array(b.length).fill(false);
  for (const x of a) {
    const j = b.findIndex((y, k) => !used[k] && sameJson(x, y));
    if (j === -1) return false;
    used[j] = true;
  }
  return true;
}

/**
 * `reordered:` 规则（r13-xtask ⑤）命中的数组路径（与 diffPaths 同写法）。
 *
 * 同时遍历改前 / 改后两份 JSON（对象只走两边都有的键，按改前一侧的 `Object.keys` 序；数组只走公共
 * 下标），遇到两边都是数组、路径**精确**命中某条 `reordered` 规则（`exact`，不命中子树：写在父对象上
 * 的 `reordered:secrets` 不放行其下数组的重排）、且 `isReordering` 成立的，记下该路径、不再往下走；
 * 否则继续往下找（嵌套数组可以各自命中 `reordered:a[*].b` 一类规则）。
 *
 * 只认纯重排：元素内容有任何变化（加字段、改值、长度变化）都不算，那些变动照常交给别的规则判——
 * 同一轮既加字段又换序时，要么拆成两次 bless，要么照旧显式写 `changed` 等规则。
 */
export function reorderedPaths(before, after, rules) {
  const exact = rules.filter((r) => r.kinds.includes('reordered')).map((r) => r.exact);
  const out = [];
  if (exact.length === 0) return out;
  const walk = (a, b, prefix) => {
    if (!a || !b || typeof a !== 'object' || typeof b !== 'object') return;
    if (Array.isArray(a) !== Array.isArray(b)) return;
    if (Array.isArray(a)) {
      if (exact.some((re) => re.test(prefix)) && isReordering(a, b)) {
        out.push(prefix);
        return;
      }
      const common = Math.min(a.length, b.length);
      for (let i = 0; i < common; i++) walk(a[i], b[i], `${prefix}[${i}]`);
      return;
    }
    for (const k of Object.keys(a)) {
      if (Object.hasOwn(b, k)) walk(a[k], b[k], prefix ? `${prefix}.${k}` : k);
    }
  };
  walk(before, after, '');
  return out;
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
 *   **不**放行「修改」（status `M`）过的 `vm.json` / `records.json` 等可比对 JSON——那种改动
 *   `planAudit` 管得到，写 `raw` 等于整个绕开字段级审计（IR-G-01；`planAudit` 的 `strict` 选项，
 *   只对新提交生效，见 `markerSinceCommit`（RAW_STRICT_MARKER））。
 *
 * `strict`（缺省 true，IR2-B-08）：路径为空的规则（`cloud changed:`、`changed:`）判语法错误——
 * 空路径编译出来命中根与根数组的全部下标子树，等于整份文件放行（c60d77f 的 `cloud changed:` 就是
 * 这样放行了两份 JSON）。`strict:false` 只给该口径生效之前的历史提交用（见 `markerSinceCommit`）。
 *
 * 返回 `{ rules: Map<子目录, string[]>, raw: { text, re }[], errors: string[] }`。
 */
export function parseBlessAllow(text, { strict = true } = {}) {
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
    if (strict && splitRule(rule).pattern === '') {
      errors.push(
        `第 ${i + 1} 行：规则 ${rule} 的路径为空（会放行整份文件）；写到具体路径——数组长度变化现在逐下标记 added / removed`,
      );
      return;
    }
    if (!rules.has(dir)) rules.set(dir, []);
    rules.get(dir).push(rule);
  });
  return { rules, raw, errors };
}

/**
 * 解析 `AUDIT.waive`（IR2-B-01）：每行 `<完整提交号> <理由>`，空行与 `#` 起头的行忽略。
 * 提交号必须是 40 / 64 位小写十六进制（不认简写：简写会随仓库变大而歧义）；理由不能为空。
 * 返回 `{ waived: Map<sha, 理由>, errors: string[] }`；有错误时审计直接判失败（写错的豁免不能静默生效）。
 */
export function parseAuditWaive(text) {
  const waived = new Map();
  const errors = [];
  text.split(/\r?\n/).forEach((line, i) => {
    const body = line.trim();
    if (!body || body.startsWith('#')) return;
    const m = /^([0-9a-f]{40}|[0-9a-f]{64})\s+(\S.*)$/.exec(body);
    if (!m) {
      errors.push(`第 ${i + 1} 行：应为「<完整提交号> <理由>」，实际「${body}」`);
      return;
    }
    waived.set(m[1], m[2].trim());
  });
  return { waived, errors };
}

/**
 * 审计计划（纯函数，便于单测）：把一份改动（`git diff --name-status` 的 `{ status, path }`）
 * 按允许清单分成「逐路径比对」「raw 放行」「越界」三类。
 *
 * - 无金标变动 → `{ skip: true }`；
 * - 有变动但 `BLESS.allow` 不在本次变动里 → 越界（上一轮的清单不能自动放行这一轮）；
 * - 可比对的文件：`power/<case>/vm.json` 与 `power/<case>/records.json`，或其它子目录下的
 *   `.json`，且未被删除；对应子目录在清单里没有规则 → 越界（不会退回「只允许 deck.hand」的缺省）。
 *
 * `strict`（缺省 true，IR-G-01 / IR-G2-01）：raw 不放行**修改**（`status === 'M'`）过的可比对
 * JSON——那种改动 JSON 比对管得到，字段级审计不该被 raw 整个绕过；raw 仍然放行 JSON 比对管不到
 * 的文件（`input.log` / `events.jsonl` / `meta.json` / `Arena.log`）与新增 / 删除整份 case
 * （status 为 `A` / `D`，没有「改之前」可比）。`strict:false` 复原改口径之前的旧行为（raw 命中
 * 即放行，且 `records.json` 不算可比对文件），只给 `auditHistory` 判定清单引入之后、这条新口径
 * 生效之前的历史提交用（那些提交当时就是靠这个更宽松的口径过审的，追溯性判它们越界既改不了
 * 历史又没有意义）——只对新提交生效，见 `markerSinceCommit`（RAW_STRICT_MARKER）。
 */
export function planAudit(changes, allow, { strict = true } = {}) {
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
    const dir = inner.split('/')[0];
    const comparable =
      c.status !== 'D' &&
      inner.includes('/') &&
      (dir === 'power'
        ? inner.endsWith('/vm.json') || (strict && inner.endsWith('/records.json'))
        : inner.endsWith('.json'));
    // strict 下，raw 不能放行「修改」过的可比对 JSON——只能放行比对管不到的文件，或新增 /
    // 删除整份 case（status 不是 M）。
    const rawEligible = !strict || !comparable || c.status !== 'M';
    const hit = rawEligible && allow.raw.find((r) => r.re.test(inner));
    if (hit) {
      raw.push({ ...c, glob: hit.text });
      continue;
    }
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

/** 提交号 / 工作区的简写（打印用）。 */
function short(rev) {
  return rev == null ? '工作区' : /^[0-9a-f]{40,64}$/.test(rev) ? rev.slice(0, 7) : rev;
}

/** 汇总用的「kind + 归一路径」键：下标归一成 `[*]`，根路径写作 `<根>`。 */
function perPathKey(e) {
  return `${e.kind} ${e.path.replace(/\[\d+\]/g, '[*]') || '<根>'}${e.detail ? '（长度变化）' : ''}`;
}

/**
 * 逐文件比对：from 版本 vs to 版本（to 为 null = 工作区），返回越界说明（空 = 全部放行）。
 * `perPath` 累积「kind + 归一路径」的出现次数，供汇总打印（`reordered` 规则命中的数组另记一条
 * `reordered <数组>`，排在该文件的逐路径变动之后）。`elementwise` 见 `diffPaths`。
 */
function checkFiles(cwd, from, to, files, rules, perPath, { elementwise = true } = {}) {
  const offenders = [];
  for (const rel of files) {
    const beforeText = readAt(cwd, from, rel);
    if (beforeText == null) {
      offenders.push(
        `${rel}：${short(from)} 里没有这个文件（金标不该新增 case；确要新增在清单写 raw 行）`,
      );
      continue;
    }
    let before;
    let after;
    try {
      before = JSON.parse(beforeText);
      after = JSON.parse(readAt(cwd, to, rel) ?? 'null');
    } catch (err) {
      offenders.push(`${rel}：不是合法 JSON（${err instanceof Error ? err.message : err}）`);
      continue;
    }
    const entries = diffPaths(before, after, '', [], { elementwise });
    const reordered = reorderedPaths(before, after, rules);
    const bad = entries.filter((e) => !isAllowed(rules, e, reordered));
    for (const e of [...entries, ...reordered.map((p) => ({ kind: 'reordered', path: p }))]) {
      const key = perPathKey(e);
      perPath.set(key, (perPath.get(key) ?? 0) + 1);
    }
    if (bad.length) {
      offenders.push(
        [
          `${rel}：${bad.length} 处越界变动`,
          ...bad.slice(0, 10).map((e) => `    ${formatEntry(e)}`),
          ...(bad.length > 10 ? [`    …另有 ${bad.length - 10} 处`] : []),
        ].join('\n'),
      );
    }
  }
  return offenders;
}

function summaryLines(label, rules, perPath) {
  const lines = [
    `${label} 允许规则：${rules.map((r) => `${r.kinds.join('+')} @ ${r.text.slice(r.text.indexOf(':') + 1)}`).join(' / ')}`,
  ];
  const summary = [...perPath.entries()].sort((x, y) => y[1] - x[1]);
  for (const [key, n] of summary.slice(0, 20))
    lines.push(`    ${n.toString().padStart(4)} × ${key}`);
  if (summary.length > 20) lines.push(`    …另有 ${summary.length - 20} 类路径`);
  return lines;
}

/** 手工模式（bless 之后本地核对）：只看一个目录、规则来自命令行。 */
function runManual(base, goldenDir, allowed) {
  if (allowed.length === 0) allowed.push('deck.hand');
  /** power 目录只比 vm.json（events / meta 不是 bless 产物）；其它目录比全部 .json。 */
  const suffix = goldenDir === POWER_DIR ? '/vm.json' : '.json';
  const rules = allowed.map(compileRule);
  // 工作区里相对 base 有改动的金标文件（未跟踪的新文件不在此列——金标不新增 case）
  const files = gitIn(projectRoot, ['diff', '--name-only', base, '--', goldenDir])
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.endsWith(suffix));
  if (files.length === 0) {
    console.log(`[golden-diff-check] ${goldenDir} 相对 ${base} 无变动`);
    return 0;
  }
  const perPath = new Map();
  const offenders = checkFiles(projectRoot, base, null, files, rules, perPath);
  for (const o of offenders) console.error(`[golden-diff-check] ${o}`);
  console.log(`[golden-diff-check] 基线 ${base}，变动文件 ${files.length} 份`);
  for (const line of summaryLines(`[golden-diff-check] ${goldenDir}`, rules, perPath))
    console.log(line);
  if (offenders.length) {
    console.error(`[golden-diff-check] 失败：${offenders.length} 份文件有允许范围外的变动`);
    return 1;
  }
  console.log('[golden-diff-check] 通过：全部变动都落在允许规则内');
  return 0;
}

// ── 审计模式（EN-13c；A3-01 改为逐提交） ─────────────────────────────────────────────

/** `git diff --name-status` 的 `{ status, path }[]`（-z：路径原样不转义）；to 为 null 时比工作区。 */
function nameStatus(cwd, from, to) {
  const args = ['diff', '--name-status', '--no-renames', '-z', from];
  if (to != null) args.push(to);
  args.push('--', GOLDEN_ROOT);
  const parts = gitIn(cwd, args).split('\0');
  const out = [];
  for (let i = 0; i + 1 < parts.length; i += 2)
    out.push({ status: parts[i][0], path: parts[i + 1] });
  return out;
}

/** 工作区里未跟踪的金标文件（本地跑时新 case 也要被看见；CI 的检出里没有）。 */
function untrackedGolden(cwd) {
  return gitIn(cwd, ['ls-files', '--others', '--exclude-standard', '-z', '--', GOLDEN_ROOT])
    .split('\0')
    .filter(Boolean)
    .map((file) => ({ status: 'A', path: file }));
}

const isGolden = (c) => !AUDIT_EXEMPT.has(c.path);

/**
 * 最早引入 BLESS.allow 的提交（head 的历史里）；从未引入返回 null。
 * 树里没有清单、且是它祖先的提交，属于「清单引入之前的历史 bless」（R7 那时还没有同提交写清单
 * 这条规矩），审计跳过并打印。取「最早」而不是「任一」：删掉清单再加回来，中间那段提交不是
 * 最早引入点的祖先，照样越界。
 */
function manifestIntroCommit(cwd, head) {
  const adds = gitIn(cwd, [
    'log',
    '--format=%H',
    '--diff-filter=A',
    '--topo-order',
    head,
    '--',
    BLESS_ALLOW_FILE,
  ])
    .split('\n')
    .filter(Boolean);
  return adds.at(-1) ?? null;
}

/**
 * IR-G-01 / IR-G2-01：raw 不再放行「修改」过的可比对 JSON（`planAudit` 的 `strict` 口径）这一条
 * 新规矩，只对**引入它之后**的提交生效——引入之前，好几轮真实 bless（027c7f2 等）已经靠旧口径
 * 的 raw 整目录放行过 real-bg-* 的改动并且通过了当时的 CI，追溯性判它们越界既改不了历史又没有
 * 意义（同 `manifestIntroCommit` 的「只对新提交生效」思路）。取法也一样：找脚本自己源码里最早
 * 引入这个标记字符串的提交（`-S` pickaxe，只会新增一次、不会再变化）。标记不存在时（本仓库还没
 * 合入这个新口径）返回 null，调用方一律按旧口径判。
 */
const RAW_STRICT_MARKER = 'IR-G-01:raw-strict-since';
/**
 * IR2-B-08：数组长度变化逐下标求差（`diffPaths` 的 `elementwise`）与「空路径规则判语法错误」
 * （`parseBlessAllow` 的 `strict`）同样只对引入它们之后的提交生效——c60d77f 的 `cloud changed:`、
 * 8a96815 的 `changed:bg.hpCurve`（血线变长）都是按旧粒度写的清单、当时合规，追溯性判越界没有意义。
 * 分界取法同上。
 */
const DIFF_STRICT_MARKER = 'IR2-B-08:diff-strict-since';

/** 脚本自己源码里最早引入 `marker` 的提交（`-S` pickaxe）；没有返回 null（调用方按旧口径判）。 */
function markerSinceCommit(cwd, head, marker) {
  const hits = gitIn(cwd, [
    'log',
    '--format=%H',
    '-S',
    marker,
    '--topo-order',
    head,
    '--',
    'scripts/golden-diff-check.mjs',
  ])
    .split('\n')
    .filter(Boolean);
  return hits.at(-1) ?? null;
}

function isAncestor(cwd, a, b) {
  return tryGit(cwd, ['merge-base', '--is-ancestor', a, b]) != null;
}

/** 提交时间（committer time，Unix 秒）；rebase / cherry-pick 会刷新它。 */
function commitTime(cwd, rev) {
  return Number(gitIn(cwd, ['show', '-s', '--format=%ct', rev]).trim());
}

/**
 * 这个已提交的 sha 是否按分界提交 `since`（提交时间 `sinceTime`）之后的新口径判：IR-G-01 的
 * 「raw 不放行 M 状态可比对 JSON」（strictSince）与 IR2-B-08 的「逐下标求差 + 空路径规则判错」
 * （diffSince）共用这一条判定。
 *
 * IR2-B-01：原先只看「是不是分界提交的后代」——从分界之前的旧基线分出的分支上、之后才写的
 * bless 仍按旧口径判，`raw power/<case>/**` 照样能整份放行改过的 vm.json。现在后代**或**提交
 * 时间晚于分界提交的提交都走新口径：「只对新提交生效」的「新」按时间算，不按拓扑算（rebase /
 * cherry-pick 过的历史提交提交时间也会刷新，按新口径判正合适）。
 */
function isStrictCommit(cwd, since, sinceTime, sha) {
  if (since == null) return false;
  if (isAncestor(cwd, since, sha)) return true;
  return commitTime(cwd, sha) > sinceTime;
}

/** 空树：根提交没有父提交时拿它当「之前」。 */
function emptyTree(cwd) {
  return gitIn(cwd, ['hash-object', '-t', 'tree', '--stdin'], '').trim();
}

/**
 * 核对一份改动：from → to（to 为 null = 工作区），清单取 to 那一侧的 BLESS.allow。
 * 不打印，返回 `{ verdict, offenders, raw, summaries }`，verdict 取
 *   no-golden（只动了清单 / README）/ historical（清单引入之前）/ pass / fail。
 * ctx = `{ intro, strictSince, strictSinceTime, diffSince, diffSinceTime }`（见 auditHistory）。
 */
function judge(cwd, ctx, { sha, from, to, changes }) {
  const { intro } = ctx;
  const result = (verdict, offenders = [], extra = {}) => ({
    verdict,
    offenders,
    raw: [],
    summaries: [],
    ...extra,
  });
  const allowText = readAt(cwd, to, BLESS_ALLOW_FILE);
  if (allowText == null && readAt(cwd, from, BLESS_ALLOW_FILE) != null) {
    return result('fail', [`删除了 ${BLESS_ALLOW_FILE}（清单只能覆盖重写，不能删）`]);
  }
  if (!changes.some(isGolden)) return result('no-golden');
  if (allowText == null) {
    if (sha != null && (intro == null || isAncestor(cwd, sha, intro))) return result('historical');
    return result('fail', [
      `树里没有 ${BLESS_ALLOW_FILE}：清单自 ${intro ? short(intro) : '?'} 引入，此后的金标改动必须同提交写清单`,
    ]);
  }
  // 工作区（sha == null）永远是最新的、走严格口径；已提交的历史按是否在分界提交之后判断
  // （IR-G-01：raw 不放行 M 状态的可比对 JSON；IR2-B-08：逐下标求差 + 空路径规则判错——
  // 两条新规矩都只对新提交生效；IR2-B-01：「之后」按后代或提交时间算，见 isStrictCommit）。
  const strict = sha == null || isStrictCommit(cwd, ctx.strictSince, ctx.strictSinceTime, sha);
  const diffStrict = sha == null || isStrictCommit(cwd, ctx.diffSince, ctx.diffSinceTime, sha);
  const allow = parseBlessAllow(allowText, { strict: diffStrict });
  const plan = planAudit(changes, allow, { strict });
  const offenders = [...plan.offenders];
  const summaries = [];
  for (const [dir, files] of plan.compare) {
    const rules = allow.rules.get(dir).map(compileRule);
    const perPath = new Map();
    offenders.push(
      ...checkFiles(cwd, from, to, files, rules, perPath, { elementwise: diffStrict }),
    );
    summaries.push(...summaryLines(`${GOLDEN_ROOT}/${dir}（${files.length} 份）`, rules, perPath));
  }
  return result(offenders.length ? 'fail' : 'pass', offenders, { raw: plan.raw, summaries });
}

/**
 * 合并提交：它带进来的改动由原提交审计（原提交也在范围里，或早在推送基线时审过），这里只看
 * **合并自己产生的**改动——与每个父提交都不同的金标文件（解决冲突、重新 bless、夹带）。
 * 其余文件都等于某个父提交的版本，已经有人审过。
 *
 * 有自己的改动时，要求合并提交里的清单能放行「相对**某一个**父提交」的这些改动（且清单相对该
 * 父提交改过，同普通提交的「清单须同提交改」）：那个父提交的内容审过了，再加上被清单放行的
 * 差异，合并结果就是可追溯的。两边都 bless 过同一份单行 JSON 时，常见做法是合并后重新 bless，
 * 清单写两边规则的并集。
 */
function judgeMerge(cwd, ctx, sha, parents) {
  const perParent = parents.map((p) => nameStatus(cwd, p, sha));
  let own = null;
  for (const list of perParent) {
    const paths = new Set(list.filter(isGolden).map((c) => c.path));
    own = own == null ? paths : new Set([...own].filter((p) => paths.has(p)));
  }
  if (own == null || own.size === 0) {
    return { verdict: 'merge-inherited', offenders: [], raw: [], summaries: [] };
  }
  const attempts = parents.map((parent, i) => ({
    parent,
    ...judge(cwd, ctx, {
      sha,
      from: parent,
      to: sha,
      changes: perParent[i].filter((c) => own.has(c.path) || c.path === BLESS_ALLOW_FILE),
    }),
  }));
  const ok = attempts.find((a) => a.verdict === 'pass' || a.verdict === 'historical');
  if (ok) {
    const { parent, ...rest } = ok;
    return { ...rest, verdict: rest.verdict === 'pass' ? 'merge-pass' : rest.verdict, via: parent };
  }
  return {
    verdict: 'merge-fail',
    offenders: [
      `合并自己产生的金标改动（与每个父提交都不同）：${[...own].join('、')}`,
      ...attempts.flatMap((a) => [
        `相对父提交 ${short(a.parent)} 放行不了：`,
        ...a.offenders.map((o) => `  ${o.replace(/\n/g, '\n  ')}`),
      ]),
    ],
    raw: [],
    summaries: [],
  };
}

const VERDICT_TEXT = {
  'no-golden': '无金标变动（只动了清单 / README）',
  historical: '清单引入之前的历史 bless，跳过',
  pass: '通过',
  fail: '越界',
  'merge-inherited': '合并：金标改动都来自父提交，由原提交审计',
  'merge-pass': '合并：解决冲突产生的改动被本提交清单放行',
  'merge-fail': '合并：解决冲突产生的改动越界',
  waived: '越界，但已在 AUDIT.waive 登记豁免',
};

/**
 * 逐提交审计（A3-01）。
 *
 * 核对范围：`head --not <excludes…>` 里改了 fixtures/golden 的提交（旧 → 新；--full-history
 * 不做历史简化，侧枝上的提交照样列出）。每个提交 C 用 `C:BLESS.allow` 核对 `C^..C`；合并提交见
 * judgeMerge。worktree 为真且 head 是 HEAD 时，工作区里未提交的金标改动当作下一个提交一并核对。
 *
 * IR2-B-01：越界（fail / merge-fail）的提交若在 head 那一侧的 `AUDIT.waive` 里按完整提交号登记了
 * 理由，判 `waived`、照样打印越界明细，但不计入 bad；豁免清单写错（`parseAuditWaive` 报错）本身
 * 计一次 bad。工作区条目没有提交号，不能豁免。
 *
 * 返回 `{ bad, commits, worktree, intro, waiveErrors }`，bad = 越界的提交数（含工作区）。
 */
export function auditHistory({
  cwd = projectRoot,
  excludes = [],
  head = 'HEAD',
  worktree = true,
  log = console.log,
} = {}) {
  const intro = manifestIntroCommit(cwd, head);
  const strictSince = markerSinceCommit(cwd, head, RAW_STRICT_MARKER);
  const diffSince = markerSinceCommit(cwd, head, DIFF_STRICT_MARKER);
  const ctx = {
    intro,
    strictSince,
    strictSinceTime: strictSince == null ? Infinity : commitTime(cwd, strictSince),
    diffSince,
    diffSinceTime: diffSince == null ? Infinity : commitTime(cwd, diffSince),
  };
  const useWorktree = worktree && head === 'HEAD';
  const waive = parseAuditWaive(readAt(cwd, useWorktree ? null : head, AUDIT_WAIVE_FILE) ?? '');
  const args = ['rev-list', '--reverse', '--topo-order', '--full-history', head];
  if (excludes.length) args.push('--not', ...excludes);
  args.push('--', GOLDEN_ROOT);
  const shas = gitIn(cwd, args).split('\n').filter(Boolean);
  const report = (entry) => {
    const tag = entry.sha == null ? '工作区（未提交）' : `${short(entry.sha)} ${entry.subject}`;
    const via = entry.via ? `（相对父提交 ${short(entry.via)}）` : '';
    log(`  [${VERDICT_TEXT[entry.verdict]}${via}] ${tag}`);
    for (const r of entry.raw) log(`      raw 放行 ${r.status} ${r.path}（${r.glob}）`);
    for (const line of entry.summaries) log(`      ${line}`);
    for (const o of entry.offenders) log(`      越界：${o.replace(/\n/g, '\n      ')}`);
  };
  const commits = [];
  let bad = 0;
  for (const e of waive.errors) log(`  [豁免清单有误] ${AUDIT_WAIVE_FILE} ${e}`);
  if (waive.errors.length) bad++;
  for (const sha of shas) {
    const parents = gitIn(cwd, ['rev-list', '--parents', '-n', '1', sha])
      .trim()
      .split(/\s+/)
      .slice(1);
    const subject = gitIn(cwd, ['show', '-s', '--format=%s', sha]).trim();
    let r;
    if (parents.length > 1) {
      r = judgeMerge(cwd, ctx, sha, parents);
    } else {
      const from = parents[0] ?? emptyTree(cwd);
      r = judge(cwd, ctx, {
        sha,
        from,
        to: sha,
        changes: nameStatus(cwd, from, sha),
      });
    }
    const failed = r.verdict === 'fail' || r.verdict === 'merge-fail';
    const waiver = failed ? waive.waived.get(sha) : undefined;
    const entry =
      waiver === undefined
        ? { sha, subject, ...r }
        : { sha, subject, ...r, verdict: 'waived', waiver, waivedVerdict: r.verdict };
    commits.push(entry);
    report(entry);
    if (waiver !== undefined) log(`      豁免理由：${waiver}`);
    else if (failed) bad++;
  }
  let wt = null;
  if (useWorktree) {
    const changes = [...nameStatus(cwd, 'HEAD', null), ...untrackedGolden(cwd)];
    if (changes.length) {
      wt = {
        sha: null,
        subject: '工作区（未提交）',
        ...judge(cwd, ctx, { sha: null, from: 'HEAD', to: null, changes }),
      };
      if (wt.verdict !== 'no-golden') report(wt);
      if (wt.verdict === 'fail') bad++;
    }
  }
  return { bad, commits, worktree: wt, intro, waiveErrors: waive.errors };
}

/**
 * CI 的审计范围（A3-01；IR-G2-02 起 push 改为恒定口径；IR2-B-01 起 push 审全部历史），返回
 * `{ excludes, reason }`，交给 `auditHistory` 的 `head --not excludes`：
 *
 * - PR：排除 base 分支的提交（检出的是 refs/pull/N/merge，差集正好是本 PR 的改动）——只为给 PR
 *   快速反馈；合并后目标分支的 push 事件会把全部历史再审一遍（下一条），PR 这里放过的不算数；
 * - push（含首推）：**全部历史**（excludes 为空）。清单引入之前的提交按历史 bless 跳过，合并提交
 *   只审自己产生的改动，所以不会把整段重构历史当成越界（本仓库实测 91 个改金标的提交 4 秒左右）。
 *
 *   IR2-B-01：IR-G2-02 之后 push 恒定排除「远端其它所有分支已有的提交」，只堵了按 `before` 取范围
 *   那一半——越界提交先推到分支 X（红），再合进分支 Y 推送，Y 的审计范围把 `origin/X` 已有的提交
 *   全部排除，合并提交的金标又等于父提交（merge-inherited），Y 由此变绿；快进合并、或任何一条别的
 *   远端分支也含这个提交时同样洗绿。发版的 ci-gate 只看 tag 提交上最新一次检查，洗绿的越界 bless
 *   就成了发版基线。审全部历史之后，越界提交在任何分支、任何一次推送里都会被审到（粘滞）；已推送
 *   的越界提交只能在 `AUDIT.waive` 里登记豁免（见 parseAuditWaive）。`pushBefore` / `branch` 只进
 *   `reason` 的日志文本，不参与取范围。
 *
 * 依赖完整历史（actions/checkout 的 fetch-depth: 0）。
 */
export function resolveAuditExcludes({ prBase = '', pushBefore = '', branch = '' } = {}) {
  if (prBase) return { excludes: [prBase], reason: `PR base ${short(prBase)}` };
  // push（含首推）：IR2-B-01——全部历史，不排除任何分支。before 与分支名只进日志，方便排查
  // 「这次 CI 是哪次推送触发的」。
  const notes = [
    branch ? `分支 ${branch}` : '',
    pushBefore && !/^0+$/.test(pushBefore) ? `before ${short(pushBefore)}` : '',
  ].filter(Boolean);
  return {
    excludes: [],
    reason: `push：审全部历史（不按 before、不排除其它分支，IR2-B-01）${notes.length ? `（${notes.join('，')} 仅供参考）` : ''}`,
  };
}

/** CLI 审计入口：打印逐提交结论，返回退出码。 */
function runAudit(excludes, reason) {
  let result;
  try {
    console.log(`[golden-diff-check] 审计范围：${reason}`);
    result = auditHistory({ excludes });
  } catch (err) {
    console.error(
      `[golden-diff-check] 审计出错：${err instanceof Error ? (err.stderr || err.message).toString().trim() : err}`,
    );
    return 1;
  }
  const n = result.commits.length;
  const intro = result.intro ? `；清单引入于 ${short(result.intro)}` : '；历史里还没有清单';
  if (n === 0 && result.worktree == null) {
    console.log(`[golden-diff-check] 范围内没有改动 ${GOLDEN_ROOT} 的提交，跳过${intro}`);
    return 0;
  }
  if (result.bad) {
    console.error(
      `[golden-diff-check] 审计失败：${result.bad} 个提交有越界改动${intro}（流程见 ${GOLDEN_ROOT}/README.md）`,
    );
    return 1;
  }
  console.log(`[golden-diff-check] 审计通过：核对 ${n} 个提交${intro}`);
  return 0;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const argv = process.argv.slice(2);
  let base = 'HEAD';
  let goldenDir = POWER_DIR;
  let audit = false;
  let full = false;
  let ciMode = false;
  const ci = { prBase: '', pushBefore: '', branch: '' };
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
    if (argv[i] === '--full') {
      full = true;
      continue;
    }
    const ciFlag = { '--pr-base': 'prBase', '--push-before': 'pushBefore', '--branch': 'branch' }[
      argv[i]
    ];
    if (ciFlag) {
      ci[ciFlag] = argv[++i] ?? '';
      ciMode = true;
      continue;
    }
    allowed.push(argv[i]);
  }
  if (audit) {
    const { excludes, reason } = full
      ? { excludes: [], reason: '全部历史 + 工作区（--full，IR2-B-01）' }
      : ciMode
        ? resolveAuditExcludes(ci)
        : { excludes: [base], reason: `${base}..HEAD 的提交 + 工作区` };
    process.exitCode = runAudit(excludes, reason);
  } else {
    process.exitCode = runManual(base, goldenDir, allowed);
  }
}
