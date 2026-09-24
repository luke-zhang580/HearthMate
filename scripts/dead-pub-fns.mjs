/**
 * 生产不可达的 `pub fn` 棘轮（IR2-B-09）：扫 `hm-core` / `hm-data` / `hm-memory` 的生产代码里定义的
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
 */
export const DEAD_PUB_FN_MAX = 50;

/** 定义方：这三个 crate 的生产 `pub fn`（hm-app 是二进制装配层，另有 rustc 的死代码告警兜着）。 */
const DEF_CRATES = new Set(['hm-core', 'hm-data', 'hm-memory']);
const SKIP_NAMES = new Set(['new', 'default', 'fmt', 'from']);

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
 * 逐行标出落在 `#[cfg(test)]` 条目里的行（`masked` 为 {@link maskRustSource} 的输出）：属性之后到
 * 第一个顶层 `;`（无花括号的条目）或配对的 `}` 为止。
 * @returns {boolean[]}
 */
export function cfgTestLineMask(masked) {
  const lineCount = masked.split('\n').length;
  const mask = new Array(lineCount).fill(false);
  const lineAt = (idx) => masked.slice(0, idx).split('\n').length - 1;
  for (const m of masked.matchAll(/#\[cfg\((test|all\(test[^\]]*)\)\]/g)) {
    let j = m.index + m[0].length;
    let depth = 0;
    let started = false;
    while (j < masked.length) {
      const ch = masked[j];
      if (ch === '{') {
        depth += 1;
        started = true;
      } else if (ch === '}') {
        depth -= 1;
        if (started && depth === 0) {
          j += 1;
          break;
        }
      } else if (ch === ';' && !started) {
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
}
