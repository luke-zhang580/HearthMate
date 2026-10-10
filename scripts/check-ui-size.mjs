/**
 * hm-ui 两个 wasm 包的体积门禁（R12-X1 / r11 NEW-02；`cargo xtask ui-size` 是同口径的 Rust 实现）。
 *
 * 读 `crates/hm-ui/size-budget.json`（**唯一**的阈值来源：编排者 ui-gate、CI、xtask 共读）与 `crates/hm-ui/dist`
 * （`npm run build:ui` 的 release 产物），逐包判定：
 *
 * - **产物断言**：dist 顶层匹配各包 `wasm` 正则的文件恰好 1 个（主窗包 `hm-ui-<hash>_bg.wasm`，不会误配悬浮层包
 *   `hm-ui-overlay_bg.wasm`），各包 `companions` 也各恰好 1 个（主窗胶水 JS；悬浮层页 `overlay.html`、悬浮层胶水 JS）。
 * - **量法**：GNU gzip `gzip -9 -n -c <文件>` 的输出字节数（= 门禁历来的 `gzip -9 -n -c <文件> | wc -c`）。不用 Node 的
 *   zlib：GNU gzip 用的是自己的 deflate 实现（不是 zlib），分块时机不同（GNU gzip 的字面量缓冲 0x8000 并带提前结束分块的
 *   启发式；zlib memLevel 8 是 16 K 且该启发式默认关闭），压出来的字节数一般差几十字节；Node 自带的是 Chromium 的 zlib
 *   分支，匹配查找的散列还可能随 CPU 指令集走 SIMD 路径。无法证明逐字节一致，所以照旧调系统的 GNU gzip，先核
 *   `gzip --version` 首行是 `gzip <版本>`（BusyBox / Apple / FreeBSD gzip 都不认）。Windows 在 Git Bash 里跑（自带 GNU gzip）。
 * - **路径未映射即不作数**：wasm 里搜到仓库根 / `$CARGO_HOME` / `$RUSTUP_HOME` 的绝对路径（`scripts/build-ui.mjs` 的
 *   `remapPrefixes`，即 release 档 `--remap-path-prefix` 的源路径）就红——说明产物没经 `npm run build:ui` 的 release 档构建，
 *   体积含随 worktree / 机器浮动的路径噪声。本机三前缀之外另扫**通用的构建机绝对路径特征**（R13-X7 余项）：`/home/`
 *   `/Users/` `/data/` `/root/` `/tmp/` 与盘符 `X:\` / `X:/`，防误报的判定规则见 {@link genericLeaks}（只认「路径起点」、
 *   特征后至少一段目录名再接分隔符；URL / URL 协议 / `file:///C:/` / MIME / crate 源码树里的同名子目录都不算）。
 * - **超上限**（gz > max）红；**余量（max − gz）< warnRatio × 该包 margin** 预警；比预算文件里登记的上次实测（`last`）
 *   涨了超过 `step` 也预警。预警按余量、不按「到上限的百分比」：棘轮把上限定在 `实测 + margin`，下调后天然在 99% 上下，
 *   旧口径（gz ≥ 90% × max）每次构建都报、等于没报（r14 后 CI 两包常驻「已到上限 98.8% / 99.2%」）。
 * - **棘轮（只降不升）**：max − gz > step 时提示可下调；`--update` 时自动下调到
 *   `floor((gz + margin) / roundTo) × roundTo`，并在 `history` 追加一条下调。预算文件要求 `roundTo ≤ margin ≤ step`：
 *   下调后的上限 ≥ 实测（margin ≥ roundTo），且 max − gz ≤ margin ≤ step，不会立刻再触发下调。
 *   还要求各包 `warnRatio ≤ 1 − roundTo / margin`（NEW-c13ci-03，按 `warnRatio × margin ≤ margin − roundTo` 判）：
 *   下调后余量 max − gz 最少只有 margin − roundTo + 1，warnRatio 再大，一下调就落进预警区、每次构建都报，判配置错误。
 * - **`--base <提交>`（R13-X7：除 last 与 history 追加外一字不许改）**：把预算文件与该提交（上一放行头）里的那份比——
 *   · `history` 只许追加（既有条目一字不改）、包不许删；上限变了的包必须有追加的 history 条目（上调的 reason +
 *     approvedBy 由上面的自检管），并列出上限的变化——改旧条目洗白上调也会红；
 *   · 其余字段（`step` / `margin` / `roundTo` / `warnRatio` / 各包正则 / `companions` / `method` / 说明文字 / 新增的包……）
 *     **一字不许改**，逐处报出改动路径。确需改规则时在顶层 `ruleChanges` 追加一条
 *     `{ date, path: 改动处路径（如 "packages.main.step"）, reason（至少 8 个字）, approvedBy }`：路径本身或其下的改动
 *     算已登记（列为信息行；一处一条，或写共同的上级路径）；`ruleChanges` 同样只许追加。`path` 用字符串而不是字符串数组：
 *     这份文件只用对象、对象数组与标量，`--update` 写回（JSON.stringify）才与 prettier 的排版逐字节一致。没有这一步时，
 *     `step` / `margin` / 正则这类放宽可以悄悄混进来。
 *   · 基线提交里还没有预算文件（r13 之前的提交）：明确报「基线无预算文件，跳过 --base 比较」并记一条预警，退出码不受影响；
 *     基线的预算文件形状不对（不是放行头该有的样子）判不通过。
 * - **静态校验（R13-X7）**：`max − last.gz > step`（上限比登记的上次实测高出一个步长以上——上调后还没实测、或实测后
 *   忘了 `--update`）记预警「应 --update 下调」，不判红。
 * - **噪声量级**：同一源码、同一映射的 release 构建，主窗包 gz 仍有约 ±0.7 KB 的浮动（r13 验收：三份构建 1 114 846 /
 *   1 115 444 / 1 114 771 B，raw 差在 code 段）。所以 `margin`（主窗 10 000）与 `step`（主窗 25 000）都远大于它：
 *   预警 / 下调的判据不会被噪声来回翻；但「涨了几百字节」不能当作代码变化的证据。
 * - **上调只能手改预算文件**：`max` 必须等于 `history` 里该包最后一条的 `to`，`history` 前后相接（每条的 `from` = 该包
 *   上一条的 `to`，第一条 `from` 为 null）；上调 / 初设的条目必须写 `reason`（至少 8 个字）与 `approvedBy`（谁批准的）。
 *   `--base <提交>` 再把预算文件与该提交里的那份比：`history` 只许追加（既有条目一字不改）、包不许删，并列出上限的变化
 *   ——补上「新旧上限比较」，改旧条目洗白上调也会红。
 * - **跟主窗开关走（R13-X1）**：`crates/hm-app/tauri.conf.json` 主窗 url 是 TS 主窗（回退）时 hm-ui 不出货、`build:ui` 也跳过
 *   （没有产物可量），校验完预算文件即打印跳过并退出 0，不量体积（`--base` / `--update` 也不生效）；`--force` 照量（同
 *   `build-ui.mjs --force`）。开关判定用 `scripts/lib/mainWindow.mjs` 的 `mainBuild`，所以回退只改那一行、CI 的体积步骤不用动。
 *
 * `--update`（编排者在门禁放行后跑一次并提交预算文件）：没有不通过项时，按上面的规则下调，并把每包的 `last` 改成本次实测
 * （gz / raw / 日期 / 提交）；写回前先自检一遍。写回格式 = `JSON.stringify(…, null, 2)` + 换行（与 prettier 对这份文件的
 * 排版一致：只用对象、对象数组与标量）。
 *
 * 用法：node scripts/check-ui-size.mjs [--dist <目录>] [--budget <文件>] [--base <提交>]
 *         [--update [--date YYYY-MM-DD] [--commit <短哈希>]] [--force]
 * 退出码：0 通过（可有预警 / 可下调提示），或主窗为 TS 时跳过；1 不通过（超上限、产物断言、路径未映射、预算文件不合法、
 *         新旧比较违规）；2 参数 / 环境（未知参数、缺值、找不到 GNU gzip、--base 不是提交）。
 */
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { remapPrefixes } from './build-ui.mjs';
import { MAIN_PAGES, TAURI_CONF, mainBuild } from './lib/mainWindow.mjs';

const projectRoot = path.resolve(fileURLToPath(new URL('..', import.meta.url)));

/** 预算文件与产物目录（相对仓库根）。 */
export const BUDGET_FILE = 'crates/hm-ui/size-budget.json';
export const DIST_DIR = 'crates/hm-ui/dist';
/** 唯一支持的量法（预算文件 `method.id`）。 */
export const METHOD_ID = 'gnu-gzip-9n';
/** 量法的 gzip 参数（其后接文件路径，读标准输出的字节数）。 */
export const GZIP_ARGS = ['-9', '-n', '-c'];
/** 上调 / 初设条目的 `reason` 最少字数（按码点数，去掉首尾空白）。 */
export const MIN_REASON_CHARS = 8;

const TAG = '[ui-size]';

const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const isPosInt = (v) => Number.isSafeInteger(v) && v > 0;
const isText = (v) => typeof v === 'string' && v.trim() !== '';
const isIsoDate = (v) => typeof v === 'string' && /^[0-9]{4}-[0-9]{2}-[0-9]{2}$/.test(v);

/** 以 `^` 开头、`$` 结尾且能编译的正则源码 → RegExp；否则 null。 */
function anchoredRegex(v) {
  if (typeof v !== 'string' || !v.startsWith('^') || !v.endsWith('$')) return null;
  try {
    return new RegExp(v);
  } catch {
    return null;
  }
}

/**
 * 一个包的字段自检。`warnRatio` 只在顶层合法（(0, 1] 之间的数）时传入，否则为 undefined、跳过与它相关的判定。
 */
function packageProblems(name, pkg, roundTo, warnRatio) {
  const at = `packages.${name}`;
  if (!isObject(pkg)) return [`${at} 应是对象`];
  const out = [];
  if (!isText(pkg.label)) out.push(`${at}.label 应是非空字符串`);
  if (!anchoredRegex(pkg.wasm)) out.push(`${at}.wasm 应是以 ^ 开头、以 $ 结尾的合法正则`);
  if (!Array.isArray(pkg.companions)) {
    out.push(`${at}.companions 应是数组`);
  } else {
    pkg.companions.forEach((c, i) => {
      if (!isObject(c) || !anchoredRegex(c.file))
        out.push(`${at}.companions[${i}].file 应是以 ^ 开头、以 $ 结尾的合法正则`);
      if (!isObject(c) || !isText(c.why)) out.push(`${at}.companions[${i}].why 应是非空字符串`);
    });
  }
  for (const key of ['max', 'step', 'margin']) {
    if (!isPosInt(pkg[key])) out.push(`${at}.${key} 应是正整数`);
  }
  if (
    isPosInt(pkg.step) &&
    isPosInt(pkg.margin) &&
    isPosInt(roundTo) &&
    (pkg.margin < roundTo || pkg.margin > pkg.step)
  ) {
    out.push(
      `${at}.margin 应满足 roundTo ≤ margin ≤ step（下调后的上限不低于实测，也不会立刻再触发下调）`,
    );
  }
  // NEW-c13ci-03：下调后余量最少 margin − roundTo + 1；预警线 warnRatio × margin 高过 margin − roundTo 就天生预警。
  // 按乘积比（与 evaluate 的预警判据同一个表达式 warnRatio × margin），不算 1 − roundTo / margin 的小数。
  if (
    warnRatio !== undefined &&
    isPosInt(pkg.margin) &&
    isPosInt(roundTo) &&
    pkg.margin >= roundTo &&
    warnRatio * pkg.margin > pkg.margin - roundTo
  ) {
    out.push(
      `${at}.margin 与 warnRatio、roundTo 不相容：应满足 warnRatio ≤ 1 − roundTo / margin` +
        `（现为 ${warnRatio} > 1 − ${roundTo} / ${pkg.margin}）——--update 下调后余量可低到 margin − roundTo，` +
        `落进预警区（余量 < warnRatio × margin），每次下调完都会预警（配置错误）`,
    );
  }
  if (pkg.last !== undefined) {
    if (!isObject(pkg.last)) {
      out.push(`${at}.last 应是对象`);
    } else {
      for (const key of ['gz', 'raw']) {
        if (!isPosInt(pkg.last[key])) out.push(`${at}.last.${key} 应是正整数`);
      }
      if (!isIsoDate(pkg.last.date)) out.push(`${at}.last.date 应是 YYYY-MM-DD`);
      if (!isText(pkg.last.commit)) out.push(`${at}.last.commit 应是非空字符串`);
    }
  }
  return out;
}

function historyProblems(history, packages) {
  if (!Array.isArray(history)) return ['history 应是数组'];
  const out = [];
  /** 包名 → 该包最近一条的 `to`（那条的 `to` 不合法时为 null）。 */
  const lastTo = new Map();
  let prevDate = '';
  history.forEach((h, i) => {
    const at = `history[${i}]`;
    if (!isObject(h)) {
      out.push(`${at} 应是对象`);
      return;
    }
    if (!isIsoDate(h.date)) {
      out.push(`${at}.date 应是 YYYY-MM-DD`);
    } else {
      if (h.date < prevDate) out.push(`${at}.date 早于上一条（history 只许按时间顺序追加）`);
      prevDate = h.date;
    }
    const name = h.package;
    if (typeof name !== 'string' || !Object.hasOwn(packages, name)) {
      out.push(`${at}.package 不是 packages 里的包`);
      return;
    }
    const toOk = isPosInt(h.to);
    if (!toOk) out.push(`${at}.to 应是正整数`);
    if (!lastTo.has(name)) {
      if (h.from !== null) out.push(`${at}.from 应为 null（${name} 的第一条是初设）`);
    } else {
      const prev = lastTo.get(name);
      if (prev !== null && h.from !== prev)
        out.push(`${at}.from 应等于 ${name} 上一条的 to（${prev}）`);
    }
    const fromOk = isPosInt(h.from);
    if (h.from === null || (fromOk && toOk && h.to > h.from)) {
      if (!(typeof h.reason === 'string' && [...h.reason.trim()].length >= MIN_REASON_CHARS))
        out.push(`${at} 是上调 / 初设：reason 至少 ${MIN_REASON_CHARS} 个字（写清为什么必须放宽）`);
      if (!isText(h.approvedBy)) out.push(`${at} 是上调 / 初设：approvedBy 不能为空（写谁批准的）`);
    } else if (fromOk && toOk && h.to === h.from) {
      out.push(`${at} 的 from 与 to 相同（不是改动）`);
    } else if (fromOk && toOk && !isText(h.reason)) {
      out.push(`${at}.reason 不能为空`);
    }
    lastTo.set(name, toOk ? h.to : null);
  });
  for (const [name, pkg] of Object.entries(packages)) {
    if (!isObject(pkg) || !isPosInt(pkg.max)) continue;
    if (!lastTo.has(name)) {
      out.push(`packages.${name}.max 没有来历：history 里没有 ${name} 的条目`);
    } else if (lastTo.get(name) !== null && lastTo.get(name) !== pkg.max) {
      out.push(
        `packages.${name}.max（${pkg.max}）与 history 里 ${name} 最后一条的 to（${lastTo.get(name)}）不一致：` +
          '改上限只能追加 history 条目，上调写 reason + approvedBy',
      );
    }
  }
  return out;
}

/** 预算文件（已 JSON.parse）的问题清单，空 = 合法。 */
export function validateBudget(raw) {
  if (!isObject(raw)) return ['预算文件顶层不是对象'];
  const out = [];
  if (!isObject(raw.method) || raw.method.id !== METHOD_ID)
    out.push(`method.id 不是 "${METHOD_ID}"（只支持这一种量法：GNU gzip -9 -n 的输出字节数）`);
  const ratioOk = typeof raw.warnRatio === 'number' && raw.warnRatio > 0 && raw.warnRatio <= 1;
  if (!ratioOk) out.push('warnRatio 应是 (0, 1] 之间的数');
  if (!isPosInt(raw.roundTo)) out.push('roundTo 应是正整数');
  const packages = raw.packages;
  if (!isObject(packages) || Object.keys(packages).length === 0) {
    out.push('packages 应是非空对象');
    return out;
  }
  for (const [name, pkg] of Object.entries(packages))
    out.push(...packageProblems(name, pkg, raw.roundTo, ratioOk ? raw.warnRatio : undefined));
  out.push(...historyProblems(raw.history, packages));
  out.push(...ruleChangesProblems(raw.ruleChanges));
  return out;
}

/**
 * R13-X7：`ruleChanges`（可选）——除 `last` / `max` / `history` 外的字段改动的登记簿，`--base` 比较时只认相对基线**追加**的
 * 条目。每条 `{ date, path, reason, approvedBy }`：`path` 是改动处的路径（`packages.main.step`、
 * `packages.overlay.companions[0].why`、`warnRatio`……，覆盖该路径本身及其下的改动），`reason` 至少 8 个字、`approvedBy` 必填。
 */
function ruleChangesProblems(list) {
  if (list === undefined) return [];
  if (!Array.isArray(list)) return ['ruleChanges 应是数组'];
  const out = [];
  let prevDate = '';
  list.forEach((r, i) => {
    const at = `ruleChanges[${i}]`;
    if (!isObject(r)) {
      out.push(`${at} 应是对象`);
      return;
    }
    if (!isIsoDate(r.date)) {
      out.push(`${at}.date 应是 YYYY-MM-DD`);
    } else {
      if (r.date < prevDate) out.push(`${at}.date 早于上一条（ruleChanges 只许按时间顺序追加）`);
      prevDate = r.date;
    }
    if (!isText(r.path))
      out.push(`${at}.path 应是非空字符串（改动处的路径，如 packages.main.step）`);
    if (!(typeof r.reason === 'string' && [...r.reason.trim()].length >= MIN_REASON_CHARS))
      out.push(`${at}：reason 至少 ${MIN_REASON_CHARS} 个字（写清为什么改规则）`);
    if (!isText(r.approvedBy)) out.push(`${at}：approvedBy 不能为空（写谁批准的）`);
  });
  return out;
}

/**
 * R13-X7 静态校验（只看预算文件）：`max − last.gz > step` 的包——上限比登记的上次实测高出一个步长以上（上调后还没实测，
 * 或实测后忘了 `--update`）。返回预警行（不带 `[ui-size]` 前缀），不判红。只对合法预算调用。
 */
export function staleMaxWarnings(budget) {
  const out = [];
  for (const pkg of Object.values(budget.packages)) {
    if (!isObject(pkg.last) || pkg.max - pkg.last.gz <= pkg.step) continue;
    const to = lowerTarget(pkg.last.gz, pkg.margin, budget.roundTo);
    out.push(
      `预警：${pkg.label} 上限 ${pkg.max} B 比登记的上次实测（${pkg.last.commit}，${pkg.last.date}，gz ${pkg.last.gz} B）` +
        `高 ${pkg.max - pkg.last.gz} B，超过步长 ${pkg.step} B：应 --update 下调（按上次实测算是 ${to} B）`,
    );
  }
  return out;
}

/**
 * dist 顶层文件名（已排序）→ 各包的 wasm 文件名与产物断言问题。`files[包名]` 在没有恰好一个匹配时为 null。
 * 只对合法预算调用（{@link validateBudget} 为空）。
 */
export function findArtifacts(names, budget) {
  const files = {};
  const problems = [];
  for (const [name, pkg] of Object.entries(budget.packages)) {
    const pick = (pattern, what) => {
      const re = new RegExp(pattern);
      const hits = names.filter((n) => re.test(n));
      if (hits.length !== 1) {
        problems.push(
          `${pkg.label}：匹配 ${pattern} 的文件应恰好 1 个（${what}），实得 ${hits.length} 个` +
            (hits.length ? `：${hits.join('、')}` : ''),
        );
        return null;
      }
      return hits[0];
    };
    files[name] = pick(pkg.wasm, 'wasm');
    for (const c of pkg.companions) pick(c.file, c.why);
  }
  return { files, problems };
}

/** `needle` 在 `bytes` 里不重叠出现的次数。 */
export function countOccurrences(bytes, needle) {
  let n = 0;
  let i = bytes.indexOf(needle);
  while (i !== -1) {
    n += 1;
    i = bytes.indexOf(needle, i + needle.length);
  }
  return n;
}

/** 通用构建机绝对路径特征的 POSIX 部分（{@link genericLeaks}；xtask `ui_size.rs` 同名常量对拍）。 */
export const POSIX_BUILD_ROOTS = ['/home/', '/Users/', '/data/', '/root/', '/tmp/'];

const isAlpha = (b) => (b >= 0x41 && b <= 0x5a) || (b >= 0x61 && b <= 0x7a);
const isAlnum = (b) => isAlpha(b) || (b >= 0x30 && b <= 0x39);
/** 路径 / URL 字符（「路径起点」判定）：ASCII 字母数字，加上这些（xtask 同名常量对拍）。 */
const PATH_PUNCT_CHARS = '-._~%+@$:/\\';
/** 目录名字符：ASCII 字母数字，加上这些（xtask 同名常量对拍）。 */
const SEGMENT_PUNCT_CHARS = '._~$+@-';
const codes = (chars) => new Set([...chars].map((c) => c.charCodeAt(0)));
const PATH_PUNCT = codes(PATH_PUNCT_CHARS);
const SEGMENT_PUNCT = codes(SEGMENT_PUNCT_CHARS);
const SLASH = 0x2f;
const BACKSLASH = 0x5c;

/** `bytes` 在 `at` 处是否以 ASCII 串 `text` 开头。 */
function startsAt(bytes, at, text) {
  if (at + text.length > bytes.length) return false;
  for (let k = 0; k < text.length; k += 1) if (bytes[at + k] !== text.charCodeAt(k)) return false;
  return true;
}

/** `at` 处的通用特征（不判起点）：命中返回聚合键（特征 + 第一段目录名 + 分隔符）的结束位置，否则 -1。 */
function genericRootEnd(bytes, at) {
  let i;
  let seps;
  const root = POSIX_BUILD_ROOTS.find((r) => startsAt(bytes, at, r));
  if (root) {
    i = at + root.length;
    seps = [SLASH];
  } else if (
    isAlpha(bytes[at]) &&
    bytes[at + 1] === 0x3a &&
    (bytes[at + 2] === BACKSLASH || bytes[at + 2] === SLASH)
  ) {
    i = at + 3;
    seps = [BACKSLASH, SLASH];
  } else {
    return -1;
  }
  const start = i;
  while (i < bytes.length && (isAlnum(bytes[i]) || SEGMENT_PUNCT.has(bytes[i]))) i += 1;
  if (i === start || i >= bytes.length || !seps.includes(bytes[i])) return -1;
  return i + 1;
}

/**
 * wasm 里**通用的**构建机绝对路径特征（R13-X7 余项；本机映射表只认本机三个前缀，别的机器的家目录、没映射的
 * CARGO_TARGET_DIR / OUT_DIR 之类会漏过去）。返回 `[[聚合键, 次数], …]`，按首次出现的位置排列。
 *
 * - 特征：POSIX 的 {@link POSIX_BUILD_ROOTS}，或盘符 `X:\` / `X:/`（X 为 ASCII 字母）；
 * - **只认「路径起点」**：在缓冲区开头，或前一个字节不是路径 / URL 字符（ASCII 字母数字与 `-._~%+@$:/\`）。rustc 把 panic
 *   位置的文件名以 NUL 结尾逐个排进数据段，真泄漏的路径前一个字节是 NUL。于是 URL 里的路径段（`https://x/v1/data/a/`，
 *   前一个字节是 `1`）、URL 协议（`https:` 的 `s` 前是字母）、`file:///C:/`（盘符前是 `/`）、crate 源码树里恰好叫
 *   data / tmp 的子目录（`…/src/data/x/`，前一个字节是路径字符）都不算；
 * - **特征之后至少一段目录名再接分隔符**：目录名是 ASCII 字母数字与 `._~$+@-`（至少 1 个），分隔符 POSIX 只认 `/`、
 *   盘符认 `\` 或 `/`，如 `/data/work/`、`C:\Users\`。单独一个 `/tmp/`、`https://` 的 `s:/`（之后还是 `/`）不算；MIME
 *   （`image/png`）与 `data:` URI 不含这些段；
 * - 起点处正好是本机映射表的前缀（`from + sep`）的跳过：本机那条已经报过，不重复报；
 * - 命中后从聚合键末尾接着扫（不重叠）。
 */
export function genericLeaks({ bytes, prefixes, sep }) {
  const local = prefixes.map(({ from }) => Buffer.from(`${from}${sep}`, 'utf8'));
  const found = new Map();
  let at = 0;
  while (at < bytes.length) {
    const start = at === 0 || !(isAlnum(bytes[at - 1]) || PATH_PUNCT.has(bytes[at - 1]));
    const end = start ? genericRootEnd(bytes, at) : -1;
    if (end < 0) {
      at += 1;
      continue;
    }
    if (!local.some((needle) => bytes.subarray(at, at + needle.length).equals(needle))) {
      const key = bytes.subarray(at, end).toString('latin1');
      found.set(key, (found.get(key) ?? 0) + 1);
    }
    at = end;
  }
  return [...found];
}

/**
 * wasm 里残留的构建机绝对路径：先按本机映射表（`prefixes` 来自 build-ui 的 remapPrefixes，搜「源路径 + 分隔符」），
 * 再按通用特征（{@link genericLeaks}）。
 */
export function leakProblems({ label, file, bytes, prefixes, sep }) {
  const out = [];
  for (const { from } of prefixes) {
    const needle = `${from}${sep}`;
    const n = countOccurrences(bytes, Buffer.from(needle, 'utf8'));
    if (n > 0) {
      out.push(
        `${label} ${file} 内嵌了构建机绝对路径「${needle}」${n} 处：不是经 scripts/build-ui.mjs` +
          '（release 档 --remap-path-prefix）构建的产物，体积含路径噪声，不作数',
      );
    }
  }
  for (const [root, n] of genericLeaks({ bytes, prefixes, sep })) {
    out.push(
      `${label} ${file} 内嵌了构建机绝对路径「${root}」${n} 处（通用特征，不在本机映射表里）：不是经 scripts/build-ui.mjs` +
        '（release 档 --remap-path-prefix）构建的产物，或有没映射的构建目录，体积含路径噪声，不作数',
    );
  }
  return out;
}

/** 下调后的上限：实测 + 余量，按 roundTo 向下取整。 */
export function lowerTarget(gz, margin, roundTo) {
  return Math.floor((gz + margin) / roundTo) * roundTo;
}

const pct = (part, whole) => ((part / whole) * 100).toFixed(1);

/**
 * 判定（合法预算 + 各包实测 `{ [包名]: { file, gz, raw } }`）→ 按包顺序的输出行 `{ level: 'info'|'warn'|'error', text }`
 * 与下调提案 `{ name, from, to }`。没有实测的包（产物断言已报）跳过。
 */
export function evaluate(budget, measured) {
  const lines = [];
  const proposals = [];
  const ratioPct = Math.round(budget.warnRatio * 1000) / 10;
  for (const [name, pkg] of Object.entries(budget.packages)) {
    const m = measured[name];
    if (!m) continue;
    const { file, gz, raw } = m;
    lines.push({
      level: 'info',
      text: `${pkg.label} ${file}：gz ${gz} B / 上限 ${pkg.max} B（${pct(gz, pkg.max)}%；raw ${raw} B）`,
    });
    if (gz > pkg.max) {
      lines.push({
        level: 'error',
        text:
          `超上限：${pkg.label} gz ${gz} B > 上限 ${pkg.max} B（超出 ${gz - pkg.max} B）。上限只降不升：先削减；` +
          `确需放宽，在 ${BUDGET_FILE} 的 history 追加一条上调（reason + approvedBy）并改 max`,
      });
    } else if (pkg.max - gz < budget.warnRatio * pkg.margin) {
      lines.push({
        level: 'warn',
        text:
          `预警：${pkg.label} 余量 ${pkg.max - gz} B，已不足余量基准 ${pkg.margin} B 的 ${ratioPct}%` +
          `（已到上限的 ${pct(gz, pkg.max)}%）`,
      });
    }
    if (isObject(pkg.last) && gz - pkg.last.gz > pkg.step) {
      lines.push({
        level: 'warn',
        text:
          `预警：${pkg.label} 比登记的上次实测（${pkg.last.commit}，${pkg.last.date}，gz ${pkg.last.gz} B）` +
          `增长 ${gz - pkg.last.gz} B，超过步长 ${pkg.step} B`,
      });
    }
    if (pkg.max - gz > pkg.step) {
      const to = lowerTarget(gz, pkg.margin, budget.roundTo);
      proposals.push({ name, from: pkg.max, to });
      lines.push({
        level: 'info',
        text:
          `可下调：${pkg.label} 比上限低 ${pkg.max - gz} B（> 步长 ${pkg.step} B）；--update 把上限下调到 ${to} B` +
          `（实测 + 余量 ${pkg.margin} B，按 ${budget.roundTo} B 向下取整）`,
      });
    }
  }
  return { lines, proposals };
}

/** `--update`：按棘轮下调、追加 history、改写 `last`；返回新预算（不改入参）与改动说明。 */
export function applyUpdate(budget, measured, { date, commit }) {
  const next = JSON.parse(JSON.stringify(budget));
  const changes = [];
  for (const [name, pkg] of Object.entries(next.packages)) {
    const m = measured[name];
    if (!m) continue;
    if (pkg.max - m.gz > pkg.step) {
      const to = lowerTarget(m.gz, pkg.margin, next.roundTo);
      next.history.push({
        date,
        package: name,
        from: pkg.max,
        to,
        reason: `棘轮下调：实测 ${m.gz} B + 余量 ${pkg.margin} B，按 ${next.roundTo} B 向下取整`,
        commit,
      });
      changes.push(`已下调：${pkg.label} 上限 ${pkg.max} → ${to} B`);
      pkg.max = to;
    }
    pkg.last = { gz: m.gz, raw: m.raw, date, commit };
  }
  return { budget: next, changes };
}

/** 写回格式（与 prettier 对这份文件的排版一致）。 */
export function serializeBudget(budget) {
  return `${JSON.stringify(budget, null, 2)}\n`;
}

/** JSON 值相等（对象不看键序）。 */
export function jsonEqual(a, b) {
  if (Array.isArray(a) || Array.isArray(b)) {
    return (
      Array.isArray(a) &&
      Array.isArray(b) &&
      a.length === b.length &&
      a.every((x, i) => jsonEqual(x, b[i]))
    );
  }
  if (isObject(a) || isObject(b)) {
    if (!isObject(a) || !isObject(b)) return false;
    const keys = Object.keys(a);
    if (keys.length !== Object.keys(b).length) return false;
    return keys.every((k) => Object.hasOwn(b, k) && jsonEqual(a[k], b[k]));
  }
  return a === b;
}

/**
 * `--base` 比较的字段差异（R13-X7）：`a` 是基线、`b` 是当前，跳过 `skip` 里的路径；对象按 `a` 的键序逐键比、再补 `b` 新增的键，
 * 数组等长时逐项比、不等长整体算一处。返回 `[{ path, kind: 'changed' | 'added' | 'removed', from?, to? }]`。
 */
function changedPaths(a, b, at, skip, out) {
  const child = (k) => (at === '' ? k : `${at}.${k}`);
  if (isObject(a) && isObject(b)) {
    for (const k of Object.keys(a)) {
      const p = child(k);
      if (skip.has(p)) continue;
      if (!Object.hasOwn(b, k)) out.push({ path: p, kind: 'removed' });
      else changedPaths(a[k], b[k], p, skip, out);
    }
    for (const k of Object.keys(b)) {
      const p = child(k);
      if (!Object.hasOwn(a, k) && !skip.has(p)) out.push({ path: p, kind: 'added' });
    }
  } else if (Array.isArray(a) && Array.isArray(b) && a.length === b.length) {
    a.forEach((x, i) => changedPaths(x, b[i], `${at}[${i}]`, skip, out));
  } else if (!jsonEqual(a, b)) {
    out.push({ path: at, kind: 'changed', from: a, to: b });
  }
  return out;
}

/** 改动说明后缀：新增 / 删除；两边都是数时写出新旧值。 */
function changeNote(c) {
  if (c.kind === 'added') return '（新增）';
  if (c.kind === 'removed') return '（删除）';
  if (typeof c.from === 'number' && typeof c.to === 'number') return `（${c.from} → ${c.to}）`;
  return '';
}

/** `ruleChanges` 里的路径 `p` 是否覆盖改动处 `path`（路径本身或其下）。 */
export function ruleCovers(p, path) {
  return path === p || path.startsWith(`${p}.`) || path.startsWith(`${p}[`);
}

/**
 * 只许追加的列表（`history` / `ruleChanges`）：基线的条目须原样排在前面。违规写进 `errors`；返回当前多出来的条目，
 * 前缀不完整时返回 null。
 */
function appendedEntries(baseList, curList, key, rev, errors) {
  if (curList.length < baseList.length) {
    errors.push(`相对 ${rev}：${key} 少了 ${baseList.length - curList.length} 条（只许追加）`);
    return null;
  }
  let intact = true;
  baseList.forEach((h, i) => {
    if (!jsonEqual(h, curList[i])) {
      errors.push(`相对 ${rev}：${key}[${i}] 被改动（只许追加）`);
      intact = false;
    }
  });
  return intact ? curList.slice(baseList.length) : null;
}

/**
 * 新旧比较：`base` 是 `--base` 提交里的预算（JSON.parse 结果，可能形状不对），`cur` 是已校验的当前预算。
 * 返回 `{ errors, infos }`（不带 `[ui-size]` 前缀）。R13-X7：除各包 `last`、`history` / `ruleChanges` 追加与随 history 改动的
 * `max` 外一字不许改；其余改动须由相对基线追加的 `ruleChanges` 条目覆盖（覆盖的列为信息行）。
 */
export function compareWithBase(base, cur, rev) {
  const errors = [];
  const infos = [];
  if (
    !isObject(base) ||
    !isObject(base.packages) ||
    !Array.isArray(base.history) ||
    (base.ruleChanges !== undefined && !Array.isArray(base.ruleChanges))
  ) {
    errors.push(`基线 ${rev} 的预算文件形状不对，没法做新旧比较（放行头上的预算文件应当合法）`);
    return { errors, infos };
  }
  const removed = Object.keys(base.packages).filter((name) => !Object.hasOwn(cur.packages, name));
  for (const name of removed) errors.push(`相对 ${rev}：删掉了包 ${name}`);
  const baseRules = base.ruleChanges ?? [];
  const curRules = cur.ruleChanges ?? [];
  const newHistory = appendedEntries(base.history, cur.history, 'history', rev, errors);
  const newRules = appendedEntries(baseRules, curRules, 'ruleChanges', rev, errors) ?? [];
  for (const [name, b] of Object.entries(base.packages)) {
    const c = cur.packages[name];
    if (!isObject(b) || !isPosInt(b.max) || !Object.hasOwn(cur.packages, name)) continue;
    if (c.max === b.max) continue;
    infos.push(
      `相对 ${rev}：${c.label} 上限 ${b.max} → ${c.max} B（${c.max > b.max ? '上调' : '下调'}）`,
    );
    if (newHistory !== null && !newHistory.some((h) => isObject(h) && h.package === name)) {
      errors.push(
        `相对 ${rev}：${c.label} 上限变了，但 history 没有追加 ${name} 的条目` +
          '（上限只能经 history 追加条目改动，上调须 reason + approvedBy）',
      );
    }
  }
  const skip = new Set(['history', 'ruleChanges']);
  for (const name of [...Object.keys(base.packages), ...Object.keys(cur.packages)]) {
    skip.add(`packages.${name}.last`);
    skip.add(`packages.${name}.max`);
  }
  for (const name of removed) skip.add(`packages.${name}`);
  for (const c of changedPaths(base, cur, '', skip, [])) {
    const i = newRules.findIndex((r) => ruleCovers(r.path, c.path));
    if (i >= 0) {
      infos.push(
        `相对 ${rev}：${c.path} 被改动${changeNote(c)}，已登记于 ruleChanges[${baseRules.length + i}]` +
          `（批准人：${newRules[i].approvedBy}）`,
      );
    } else {
      errors.push(
        `相对 ${rev}：${c.path} 被改动${changeNote(c)}——预算文件除 last、history 追加与随 history 改动的 max 外` +
          '一字不许改；确需改规则，在 ruleChanges 追加一条（path 写改动处或其上级，带 reason + approvedBy）',
      );
    }
  }
  const added = cur.history.length - base.history.length;
  if (added > 0) infos.push(`相对 ${rev}：history 追加 ${added} 条`);
  if (curRules.length > baseRules.length)
    infos.push(`相对 ${rev}：ruleChanges 追加 ${curRules.length - baseRules.length} 条`);
  return { errors, infos };
}

/**
 * `--base` 指向的提交里还没有预算文件（r13 之前）：明确说跳过，并记一条预警（这次「只许追加」没生效）。
 * 返回输出行 `{ level: 'info' | 'warn', text }`（不带 `[ui-size]` 前缀）。
 */
export function baseMissingLines(rev) {
  return [
    { level: 'info', text: `基线 ${rev} 无预算文件（${BUDGET_FILE}），跳过 --base 比较` },
    {
      level: 'warn',
      text:
        `预警：--base ${rev} 没有生效——本次没核「除 last、history 追加外一字不许改」；` +
        '--base 应指向已带预算文件的放行头',
    },
  ];
}

/** 命令行 → `{ opts }` 或 `{ error }`。 */
export function parseCli(argv) {
  const valued = new Map([
    ['--dist', 'dist'],
    ['--budget', 'budget'],
    ['--base', 'base'],
    ['--date', 'date'],
    ['--commit', 'commit'],
  ]);
  const opts = {
    dist: null,
    budget: null,
    base: null,
    update: false,
    date: null,
    commit: null,
    force: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag === '--update') {
      opts.update = true;
      continue;
    }
    if (flag === '--force') {
      opts.force = true;
      continue;
    }
    const key = valued.get(flag);
    if (!key) return { error: `未知参数 ${flag}` };
    if (i + 1 >= argv.length) return { error: `${flag} 缺值` };
    i += 1;
    opts[key] = argv[i];
  }
  if (opts.date !== null && !isIsoDate(opts.date)) return { error: '--date 应是 YYYY-MM-DD' };
  return { opts };
}

/**
 * R13-X1：主窗开关（`mainBuild` 的 `'wasm'` / `'ts'`）→ 要不要量。主窗是 TS（回退）且没带 `--force` 时返回跳过说明（一行，
 * 不带 `[ui-size]` 前缀）；否则 null（照常量）。跨语言向量 `ui-size-vectors.json` 的 `mainWindow` 组锁文案与判定。
 */
export function mainWindowSkip(build, { force = false } = {}) {
  if (build === 'wasm' || force) return null;
  return (
    `主窗是 TS（${TAURI_CONF} 主窗 url = ${MAIN_PAGES.ts}）：hm-ui 不出货、build:ui 也跳过，` +
    '体积门禁跳过（预算文件已校验；--base / --update 不生效，--force 照量）'
  );
}

/** `gzip --version` 首行（GNU gzip 才有 `gzip <版本>`）；不是 GNU gzip / 起不来返回 null。 */
function gnuGzipVersion() {
  const r = spawnSync('gzip', ['--version'], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  if (r.error || r.status !== 0) return null;
  const first = r.stdout.split('\n')[0].trim();
  return /^gzip [0-9]/.test(first) ? first : null;
}

/** 量法：`gzip -9 -n -c <文件>` 的输出字节数。 */
function gzipBytes(file) {
  const r = spawnSync('gzip', [...GZIP_ARGS, file], {
    stdio: ['ignore', 'pipe', 'pipe'],
    maxBuffer: 1 << 30,
  });
  if (r.error || r.status !== 0) throw new Error(`gzip -9 -n -c ${file} 失败`);
  return r.stdout.length;
}

function git(args) {
  return execFileSync('git', args, {
    cwd: projectRoot,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

/** `--base` 提交里的预算：`{ error }`（不是提交）/ `{ missing: true }`（那时还没有预算文件）/ `{ budget }`。 */
function readBaseBudget(rev) {
  try {
    git(['rev-parse', '--verify', '--quiet', `${rev}^{commit}`]);
  } catch {
    return { error: `--base ${rev} 不是可用的提交` };
  }
  let text;
  try {
    text = git(['show', `${rev}:${BUDGET_FILE}`]);
  } catch {
    return { missing: true };
  }
  try {
    return { budget: JSON.parse(text) };
  } catch {
    return { budget: null };
  }
}

function headCommit() {
  try {
    return git(['rev-parse', '--short', 'HEAD']).trim() || 'unknown';
  } catch {
    return 'unknown';
  }
}

function main(argv) {
  const cli = parseCli(argv);
  if (cli.error) {
    console.error(`${TAG} ${cli.error}`);
    return 2;
  }
  const { opts } = cli;
  const budgetShown = opts.budget ?? BUDGET_FILE;
  const budgetPath = opts.budget ? path.resolve(opts.budget) : path.join(projectRoot, BUDGET_FILE);
  const distShown = opts.dist ?? DIST_DIR;
  const distPath = opts.dist ? path.resolve(opts.dist) : path.join(projectRoot, DIST_DIR);

  let text;
  try {
    text = fs.readFileSync(budgetPath, 'utf8');
  } catch {
    console.error(`${TAG} 读不到预算文件 ${budgetShown}`);
    return 1;
  }
  let budget;
  try {
    budget = JSON.parse(text);
  } catch {
    console.error(`${TAG} 预算文件不是合法 JSON：${budgetShown}`);
    return 1;
  }
  const invalid = validateBudget(budget);
  if (invalid.length > 0) {
    for (const p of invalid) console.error(`${TAG} 预算文件 ${budgetShown}：${p}`);
    console.error(`${TAG} 不通过：预算文件有 ${invalid.length} 处问题`);
    return 1;
  }

  // R13-X1：跟主窗开关走（同 build-ui.mjs）——回退到 TS 主窗时 build:ui 跳过、没有产物，这里也跳过且不红
  const skip = mainWindowSkip(mainBuild(projectRoot), opts);
  if (skip !== null) {
    console.log(`${TAG} ${skip}`);
    return 0;
  }

  const gzipVersion = gnuGzipVersion();
  if (!gzipVersion) {
    console.error(
      `${TAG} 找不到 GNU gzip（量法是 gzip -9 -n 的输出字节数；Windows 上在 Git Bash 里跑）`,
    );
    return 2;
  }
  console.log(
    `${TAG} 量法 ${gzipVersion}：gzip -9 -n 的输出字节数；预算 ${budgetShown}；产物 ${distShown}`,
  );

  let errors = 0;
  let warnings = 0;
  if (opts.base !== null) {
    const base = readBaseBudget(opts.base);
    if (base.error) {
      console.error(`${TAG} ${base.error}`);
      return 2;
    }
    if (base.missing) {
      // R13-X7：不再静默跳过——明说跳过并记一条预警（退出码不受影响）
      for (const line of baseMissingLines(opts.base)) {
        console.log(`${TAG} ${line.text}`);
        if (line.level === 'warn') warnings += 1;
      }
    } else {
      const cmp = compareWithBase(base.budget, budget, opts.base);
      for (const line of cmp.infos) console.log(`${TAG} ${line}`);
      for (const line of cmp.errors) console.error(`${TAG} ${line}`);
      errors += cmp.errors.length;
    }
  }
  // R13-X7 静态校验：上限比登记的上次实测高出一个步长以上 → 预警「应 --update 下调」（不判红）
  for (const text of staleMaxWarnings(budget)) {
    console.log(`${TAG} ${text}`);
    warnings += 1;
  }

  if (!fs.existsSync(distPath) || !fs.statSync(distPath).isDirectory()) {
    console.error(`${TAG} 产物目录不存在：${distShown}（先 cargo xtask build-ui）`);
    console.error(`${TAG} 不通过：${errors + 1} 项`);
    return 1;
  }
  const names = fs
    .readdirSync(distPath)
    .filter((n) => fs.statSync(path.join(distPath, n)).isFile())
    .sort();
  const found = findArtifacts(names, budget);
  for (const p of found.problems) console.error(`${TAG} ${p}`);
  errors += found.problems.length;

  const prefixes = remapPrefixes({ root: projectRoot });
  const measured = {};
  for (const [name, pkg] of Object.entries(budget.packages)) {
    const file = found.files[name];
    if (!file) continue;
    const full = path.join(distPath, file);
    const bytes = fs.readFileSync(full);
    const leaks = leakProblems({ label: pkg.label, file, bytes, prefixes, sep: path.sep });
    for (const p of leaks) console.error(`${TAG} ${p}`);
    errors += leaks.length;
    measured[name] = { file, gz: gzipBytes(full), raw: bytes.length };
  }
  for (const line of evaluate(budget, measured).lines) {
    if (line.level === 'error') {
      console.error(`${TAG} ${line.text}`);
      errors += 1;
    } else {
      console.log(`${TAG} ${line.text}`);
      if (line.level === 'warn') warnings += 1;
    }
  }

  if (opts.update) {
    if (errors > 0) {
      console.error(`${TAG} 有不通过项，不写回 ${budgetShown}`);
    } else {
      const date = opts.date ?? new Date().toISOString().slice(0, 10);
      const commit = opts.commit ?? headCommit();
      const { budget: next, changes } = applyUpdate(budget, measured, { date, commit });
      const bad = validateBudget(next);
      if (bad.length > 0) {
        for (const p of bad) console.error(`${TAG} 写回后的预算文件：${p}`);
        errors += bad.length;
      } else {
        fs.writeFileSync(budgetPath, serializeBudget(next));
        for (const c of changes) console.log(`${TAG} ${c}`);
        console.log(`${TAG} 已写回 ${budgetShown}（last 记为 ${commit} @ ${date}）`);
      }
    }
  }

  if (errors > 0) {
    console.error(`${TAG} 不通过：${errors} 项`);
    return 1;
  }
  console.log(`${TAG} 通过${warnings > 0 ? `（${warnings} 条预警）` : ''}`);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
