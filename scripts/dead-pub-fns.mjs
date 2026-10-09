/**
 * 生产不可达的 `pub fn` 棘轮（IR2-B-09）：扫 `hm-core` / `hm-data` / `hm-memory` / `hm-domain` 的生产代码里定义的
 * `pub fn` / `pub(crate) fn`，统计它的名字在**全工作区生产代码**里另有几处出现；0 处即「生产不可达」——
 * 再按测试代码里有没有出现分成「仅测试引用」与「零引用」。
 *
 * 为什么要这个：Rust 侧一直没有死代码工具（TS 有 `scripts/unused-exports.mjs`）。IR2 审阅数出 58 个
 * （11 个零引用、47 个仅测试引用），其中有与生产门禁同义的测试副本（`arena_draft_active` ↔
 * `policy::overlay_scene_flags`）、未带战棋过滤却仍被再导出的连胜函数——「单测护副本、生产不受保护」。
 * `pub fn` 不受 rustc 的 `dead_code` 管，所以靠这里按数量棘轮：只许减少（{@link DEAD_PUB_FN_MAX}）。
 *
 * 口径（与审阅脚本同构，词法级、只会少报）：
 *   - 生产代码 = 去掉注释 / 字符串（`maskRustSource`）、去掉 `#[cfg(test)]` / `#[cfg(all(test, …))]`
 *     修饰的条目后的源码；`tests/` 下的文件、`*_tests.rs`、`test_support.rs`、`hm-golden` 整个 crate 算测试；
 *   - 引用 = 名字作为小写标识符出现（一行记一次；定义那一行扣掉）；`new` / `default` / `fmt` / `from` 跳过；
 *   - serde 属性里按字符串写的函数路径（`serialize_with = "…"` 等）算生产引用——掩码会把它当字符串抹掉。
 *
 * 用法：node scripts/dead-pub-fns.mjs          逐条打印；超过上限 exit 1
 * 也可被 import（src/test/deadPubFns.test.ts）；模块加载本身不扫描。
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { listRustFiles, maskRustSource } from './rust-lint-attrs.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

/**
 * 生产不可达的 `pub fn` 上限（零引用 + 仅测试引用）。IR2 审阅在 4fe3aac 数出 58；r7-infra 删掉 11 个
 * （零引用的 replay_with_report / fetch_card_art_upstream / list_corrupt_backups / meta_stats_or_null /
 * demo_mode_enabled / to_vm_map，仅测试的 restore_user_data_files / allows_host / apply_bacon_subset_tag /
 * fetch_bg_leaderboard_region，另 match_streak_from），serde 字符串引用不再误报。只许下调：删掉 / 接上
 * 一个就把这里减一；确要新增一个只给测试用的 `pub fn`，先想想能不能改成 `#[cfg(test)]` 或私有。
 *
 * int/r7 实测（R7-X3 更正）：r7-infra 分支 48（含 `FixedClock::advance`）。其他包合入后 `all_records`（IR2-A-01
 * 删掉本地现算路径后只剩测试对拍；hm-data 集成测试与 hm-app 测试跨 crate 使用，保留 pub）与 rules/data.rs 四个
 * 宽容自由函数（IR2-I2-07 后只剩本模块单测）变成仅测试引用 → 53；四个宽容函数改 `#[cfg(test)]` → 49；
 * `FixedClock::advance` 只有本 crate 单测用，改 `#[cfg(test)]` → 48。另：wasm0b 合入后扫描曾把根工作区 `exclude`
 * 的 `crates/hm-ui`（WASM PoC，从不进门禁编译）当生产引用来源，它的私有 `fn advance` 让 `FixedClock::advance`
 * 看起来有生产引用（一度压出 47 / 48 的假数），现已排除（{@link isOutsideWorkspace}）。
 *
 * r8：w1-host 把 `arena_ref_klass` 接进生产（竞技场轮次行 refKlass）→ 47。
 */
export const DEAD_PUB_FN_MAX = 45;

/**
 * 定义方：这四个 crate 的生产 `pub fn`（hm-app 是二进制装配层，另有 rustc 的死代码告警兜着）。
 * hm-domain（WP-2C P0-2）：从 hm-app 下沉的 `pub fn` 一出 hm-app 就没有 rustc 死代码告警兜着，不登记就静默漏数。
 */
const DEF_CRATES = new Set(['hm-core', 'hm-data', 'hm-memory', 'hm-domain']);
const SKIP_NAMES = new Set(['new', 'default', 'fmt', 'from']);

/** 不在根工作区里的 crate（根 Cargo.toml `exclude`）：既不定义也不引用生产 `pub fn`。 */
export function isOutsideWorkspace(rel) {
  return rel.startsWith('crates/hm-ui/');
}

/** 整份文件都算测试的路径（相对仓库根，`/` 分隔）。 */
export function isTestFile(rel) {
  return (
    rel.includes('/tests/') ||
    rel.endsWith('_tests.rs') ||
    rel.includes('/benches/') ||
    rel.endsWith('test_support.rs') ||
    rel.startsWith('crates/hm-golden/')
  );
}

/**
 * 逐行标出落在 `#[cfg(test)]` 条目里的行（`masked` 为 {@link maskRustSource} 的输出）。条目的终点：
 *   - 带花括号的（`mod tests { … }`、`fn f() { … }`、`if … { … }`）：配对的 `}`；
 *   - 不带花括号的（`use …;`、语句）：第一个 `;`；
 *   - 结构体字段 / 结构体字面量里的一项（`#[cfg(test)] flag: bool,`）：圆括号外的第一个 `,`，或所在
 *     花括号块的 `}`（最后一项没有逗号）——审阅脚本的原版没处理这一种，会一路扫进后面的生产代码。
 * @returns {boolean[]}
 */
export function cfgTestLineMask(masked) {
  const lineCount = masked.split('\n').length;
  const mask = new Array(lineCount).fill(false);
  const lineAt = (idx) => masked.slice(0, idx).split('\n').length - 1;
  for (const m of masked.matchAll(/#\[cfg\((test|all\(test[^\]]*)\)\]/g)) {
    let j = m.index + m[0].length;
    let depth = 0;
    let parens = 0;
    let started = false;
    while (j < masked.length) {
      const ch = masked[j];
      if (ch === '{') {
        depth += 1;
        started = true;
      } else if (ch === '}') {
        if (!started) break;
        depth -= 1;
        if (depth === 0) {
          j += 1;
          break;
        }
      } else if (!started && (ch === '(' || ch === '[')) {
        parens += 1;
      } else if (!started && (ch === ')' || ch === ']')) {
        parens -= 1;
      } else if (!started && ch === ';' && parens === 0) {
        j += 1;
        break;
      } else if (!started && ch === ',' && parens === 0) {
        j += 1;
        break;
      }
      j += 1;
    }
    for (let k = lineAt(m.index); k <= lineAt(Math.min(j, masked.length)); k += 1) mask[k] = true;
  }
  return mask;
}

/** serde 属性里按字符串写的函数路径 → 末段函数名（`serialize_with = "crate::cards::f"` → `f`）。 */
function serdeStringRefs(line) {
  const out = [];
  for (const m of line.matchAll(
    /\b(?:serialize_with|deserialize_with|with|default|skip_serializing_if)\s*=\s*"([A-Za-z_][\w:]*)"/g,
  )) {
    out.push(m[1].split('::').at(-1));
  }
  return out;
}

/**
 * 扫描工作区。
 * @param {string} [root] 仓库根
 * @returns {{ dead: { name: string; file: string; line: number }[]; testOnly: { name: string; file: string; line: number }[]; defs: number }}
 */
export function scanDeadPubFns(root = projectRoot) {
  const prodCount = new Map();
  const testCount = new Map();
  const bump = (map, word) => map.set(word, (map.get(word) ?? 0) + 1);
  const defs = [];
  for (const rel of listRustFiles(root)) {
    // hm-ui（WASM PoC）被根 Cargo.toml `exclude`，是独立工作区、不进门禁编译：它里面的同名标识符
    // （如私有 `fn advance`）不算本工作区的生产引用（R7-X3：曾把 FixedClock::advance 误判为有生产引用）
    if (isOutsideWorkspace(rel)) continue;
    const src = readFileSync(path.join(root, rel), 'utf8');
    const masked = maskRustSource(src);
    const mask = cfgTestLineMask(masked);
    const testFile = isTestFile(rel);
    const rawLines = src.split('\n');
    const lines = masked.split('\n');
    const crate = rel.split('/')[1];
    lines.forEach((line, i) => {
      const isTest = testFile || mask[i];
      const words = new Set(line.match(/\b[a-z_][a-z_0-9]*\b/g) ?? []);
      if (!isTest) for (const w of serdeStringRefs(rawLines[i] ?? '')) words.add(w);
      for (const w of words) bump(isTest ? testCount : prodCount, w);
      if (!isTest && DEF_CRATES.has(crate)) {
        const d = /^\s*pub(?:\(crate\))?\s+(?:const\s+)?fn\s+([a-z_0-9]+)/.exec(line);
        if (d) defs.push({ name: d[1], file: rel, line: i + 1 });
      }
    });
  }
  const dead = [];
  const testOnly = [];
  for (const d of defs) {
    if (SKIP_NAMES.has(d.name)) continue;
    if ((prodCount.get(d.name) ?? 0) - 1 > 0) continue;
    ((testCount.get(d.name) ?? 0) > 0 ? testOnly : dead).push(d);
  }
  return { dead, testOnly, defs: defs.length };
}

/**
 * `Result<_, String>`（字符串错误）的棘轮上限（IR2-B-04）：`hm-core` / `hm-data` / `hm-app` 的生产代码里
 * 按行统计（同一行写两次算两次；类型别名、形参类型都算）。审阅数出 41 个签名，按本口径（含形参 / 别名）
 * r7-infra 基线为 43。收口（按模块 thiserror 枚举、IPC 边界统一转错误码 + i18n 键）随 2C 业务下沉
 * 一次做；在那之前只许减少，新代码请直接用错误枚举。
 *
 * int/r7 实测 51：与棘轮同期并行开发的 r7-shell 新增 10 行（`hotkeys.rs` 热键注册 / 注销投主线程 8 行、
 * `app.rs` 启动期自启对账 2 行，IR2-J-01 / IR2-J-11 / IR2-J-06），其他包净减 2 行。按实数回填，这 10 行随 2C 错误枚举
 * 一并收口；此后仍只许减少。
 */
export const STRING_ERROR_RESULT_MAX = 51;
/** hm-domain（WP-2C P0-2）：hm-app 的 `Result<_, String>` 随模块下沉搬过去时仍计数；新 crate 起步计 0，上限不变。 */
const STRING_ERROR_CRATES = new Set(['hm-core', 'hm-data', 'hm-app', 'hm-domain']);

/**
 * 一行（已掩码）里 `Result<…>` 的最后一个顶层泛型参数恰为 `String` 的次数；`<` 没在本行闭合的不算。
 * @param {string} line
 */
export function stringErrorResultsIn(line) {
  let n = 0;
  for (const m of line.matchAll(/\bResult</g)) {
    let depth = 0;
    let from = m.index + m[0].length;
    const params = [];
    let closed = false;
    for (let k = from; k < line.length; k += 1) {
      const ch = line[k];
      if (ch === '-' && line[k + 1] === '>') {
        k += 1;
        continue;
      }
      if (ch === '<' || ch === '(' || ch === '[') depth += 1;
      else if (ch === ')' || ch === ']') depth -= 1;
      else if (ch === '>') {
        if (depth === 0) {
          params.push(line.slice(from, k));
          closed = true;
          break;
        }
        depth -= 1;
      } else if (ch === ',' && depth === 0) {
        params.push(line.slice(from, k));
        from = k + 1;
      }
    }
    if (closed && params.length >= 2 && params.at(-1).trim() === 'String') n += 1;
  }
  return n;
}

/**
 * 扫 `hm-core` / `hm-data` / `hm-app` 生产代码里的 `Result<_, String>`（去注释字符串、去 `#[cfg(test)]`
 * 条目，测试文件按路径认）。
 * @returns {{ file: string; line: number }[]}
 */
export function scanStringErrorResults(root = projectRoot) {
  const out = [];
  for (const rel of listRustFiles(root)) {
    if (!STRING_ERROR_CRATES.has(rel.split('/')[1]) || isTestFile(rel)) continue;
    const masked = maskRustSource(readFileSync(path.join(root, rel), 'utf8'));
    const mask = cfgTestLineMask(masked);
    masked.split('\n').forEach((line, i) => {
      if (mask[i]) return;
      for (let k = stringErrorResultsIn(line); k > 0; k -= 1) out.push({ file: rel, line: i + 1 });
    });
  }
  return out;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const { dead, testOnly, defs } = scanDeadPubFns();
  for (const d of dead) console.log(`零引用     ${d.file}:${d.line} ${d.name}`);
  for (const d of testOnly) console.log(`仅测试引用 ${d.file}:${d.line} ${d.name}`);
  const total = dead.length + testOnly.length;
  console.log(
    `dead-pub-fns：${defs} 个 pub fn，生产不可达 ${total}（零引用 ${dead.length}、仅测试 ${testOnly.length}），上限 ${DEAD_PUB_FN_MAX}`,
  );
  if (total > DEAD_PUB_FN_MAX) {
    console.error('dead-pub-fns：超过上限——删掉或接上新增的生产不可达 pub fn');
    process.exitCode = 1;
  }
  const stringErrors = scanStringErrorResults();
  for (const e of stringErrors) console.log(`Result<_, String> ${e.file}:${e.line}`);
  console.log(
    `string-error-results：${stringErrors.length} 处，上限 ${STRING_ERROR_RESULT_MAX}（IR2-B-04）`,
  );
  if (stringErrors.length > STRING_ERROR_RESULT_MAX) {
    console.error('string-error-results：超过上限——新代码请用错误枚举');
    process.exitCode = 1;
  }
}
