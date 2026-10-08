/**
 * `npm test` 的测试运行器 + 用例数下限守卫（E-13）。
 *
 * 为什么不直接 `node --test ".test-dist/test/**\/*.test.js"`：
 * glob 零命中时 node --test 打印 `tests 0 / pass 0 / fail 0` 并**退出 0**。整条门禁链
 * （.github/workflows/ci.yml 的 `npm test`、scripts/pre-push.sh）只看退出码，于是任何让
 * `.test-dist/test` 不出 .js 的改动——把 tsconfig.test.json 的 include / outDir 改歪、
 * 重命名 src/test 目录、tsbuildinfo 认为已产出而产物被外部删除——都会让整套回归保护
 * 静默归零而 CI 全绿。
 *
 * 本脚本因此做两层下限：
 *   1. 收集到的 .test.js 文件数 < MIN_TEST_FILES → 直接失败（连跑都不跑）；
 *   2. 实际执行的用例数 < MIN_TESTS → 失败（防「文件在但里面没用例了」）。
 * 下限是棘轮：真删了测试就把常量调低并在提交信息里说明，不要把守卫拆掉。
 *
 * 人类可读输出仍是 spec reporter；计数走并行的 tap reporter 落到临时文件后解析。
 */
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** 编译产物里测试树的根目录（相对仓库根） */
export const TEST_ROOT = '.test-dist/test';

/**
 * 下限。2026-09-22 归档 Electron 主进程后实测 42 个文件 / 349 个用例（此前 108 / 1394——
 * 那套数字里有 128 个只测 src/main 的用例文件，已随主进程移到 archive/electron-ts），当时下限
 * 定在 40 / 320。2026-09-23（C3-14）实测 54 / 421，收紧到 50 / 400；IR-G2-05（r5 起点 `3cb9208`）
 * 实测 91 / 约 613，收紧到 80 / 550。IR2-B-11：两轮修复之后又涨了 30%（int/r6 `b2bcb1aa` 门禁
 * 111 个文件 / 813 个用例），80 / 550 松到删掉约 240 条用例 / 29 个文件都不红——这是第三次手改
 * 常量跟不上实测。本轮起：
 *   - 下限 = 实测（`MEASURED`，取最近一次门禁日志）× `FLOOR_RATIO`（0.95），删 10% 即红；
 *   - 文件数另按源文件数兜底：`src/test/**\/*.test.ts` 每一份都必须编译出一个 .test.js
 *     （`sourceFileCount`，与常量无关，改歪 tsconfig 只少出一个文件也红）；
 *   - **下限落后实测 10% 以上本身即红**（`STALE_RATIO`）：用例涨了而常量没跟，门禁直接报出该调到
 *     多少，不再靠下一轮审阅发现。合并后超出时按报错把 `MEASURED` 与两个下限回写到新实测。
 * 调低必须是一次有意的、写进提交信息的决定。
 *
 * r15-prep-stack（r15-rebase-main 删 TS 主窗 + r15-del-ovl-ts 删 TS 悬浮层，叠在一起）：src/test 剩 44 个 *.test.ts，
 * 词法计数（顶层 test + 子用例）约 409，按 int/r13 实测 / 词法之比（1066 / 1038）估约 420 个用例。下面是**预期值，待编排者
 * 实测回写**（实测落在 399～443 之间时 IR2-B-11 两条都不红，超出就按报错回写）。整份脚本随 r15-de-npm 删除，「防零匹配
 * 假绿」由 `cargo xtask min-tests` 接替。
 */
export const MEASURED = Object.freeze({
  files: 44,
  tests: 420,
  at: 'r15-prep-stack 预期值（44 个文件 / 约 420 个用例，词法估算），待编排者实测回写',
});
export const FLOOR_RATIO = 0.95;
export const STALE_RATIO = 0.9;
export const MIN_TEST_FILES = 41;
export const MIN_TESTS = 399;

/**
 * 单个用例的超时上限（Q4）。node --test 的默认值是 Infinity：任一用例挂死（未 resolve 的
 * Promise、等不到的 watcher、忘了 close 的 server）都会把整条流水线拖到 CI 的 15 分钟硬上限
 * 才被杀，日志里还看不出是哪一条。30 s 的取法：本仓库最慢用例约 1.8 s（docs/12 Q6），
 * 留一个数量级余量，既不会误杀慢机器上的正常用例，又能让挂死在半分钟内红出来并指名道姓。
 */
export const TEST_TIMEOUT_MS = 30_000;

/** `npm test -- --coverage` 的默认落点（相对仓库根）；CI 把它当 artifact 传上去 */
export const COVERAGE_LCOV = 'coverage/lcov.info';

/**
 * 组装 node --test 的参数（纯函数，便于用例直接锁住 --test-timeout / 覆盖率确实传下去了）。
 * @param {string[]} files 测试文件
 * @param {{ tapPath: string; timeoutMs?: number; lcovPath?: string }} opts
 *   tapPath 为 tap 汇总落盘路径；lcovPath 非空则同时打开实验性覆盖率并写出 lcov。
 */
export function nodeTestArgs(files, { tapPath, timeoutMs = TEST_TIMEOUT_MS, lcovPath }) {
  return [
    '--test',
    `--test-timeout=${timeoutMs}`,
    '--test-reporter=spec',
    '--test-reporter-destination=stdout',
    '--test-reporter=tap',
    `--test-reporter-destination=${tapPath}`,
    // 覆盖率不设阈值（不作为门禁），只产出 lcov 供人看趋势——阈值在渲染层零测的现状下
    // 只会逼出为达标而写的测试（docs/12 §5 Q3）。
    ...(lcovPath
      ? [
          '--experimental-test-coverage',
          '--test-reporter=lcov',
          `--test-reporter-destination=${lcovPath}`,
        ]
      : []),
    ...files,
  ];
}

/**
 * 递归收集 *.test.js。
 * 原先不用 fs.glob 是因为 Node 22.12 上它仍是 experimental、会往门禁日志里打警告；fs.glob 已在
 * Node 24.0.0 / 22.17.0 标为 stable，仓库固定 Node 升到 26.8.1 后试跑也无 ExperimentalWarning。这里仍保留手写递归：
 * 结果按目录名排序、行为与 Node 版本无关，且没有必要为一处调用引入 glob 语义（隐藏文件、符号链接等差异）。
 */
export function collectTestFiles(root) {
  const out = [];
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const name of readdirSync(dir).sort()) {
      const full = path.join(dir, name);
      if (statSync(full).isDirectory()) walk(full);
      else if (name.endsWith('.test.js')) out.push(full);
    }
  };
  walk(root);
  return out;
}

/** 源测试文件数：`src/test` 下递归的 *.test.ts（IR2-B-11：编译产物不得少于它）。 */
export function countSourceTestFiles(root) {
  let n = 0;
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const name of readdirSync(dir)) {
      const full = path.join(dir, name);
      if (statSync(full).isDirectory()) walk(full);
      else if (name.endsWith('.test.ts')) n++;
    }
  };
  walk(root);
  return n;
}

/**
 * 解析 tap reporter 结尾的汇总行（顶层汇总不缩进；子测试的同名行有缩进，不会误命中）。
 * @returns {{ tests: number | null; pass: number | null; fail: number | null }}
 */
export function parseTapCounts(tap) {
  const num = (key) => {
    const m = new RegExp(String.raw`^# ${key} (\d+)\s*$`, 'm').exec(tap.replaceAll('\r', ''));
    return m ? Number(m[1]) : null;
  };
  return { tests: num('tests'), pass: num('pass'), fail: num('fail') };
}

/**
 * 下限判定（纯函数，便于用例直接锁住「零匹配必须失败」）。
 * @param {{
 *   fileCount: number;
 *   sourceFileCount?: number;
 *   counts?: { tests: number | null; fail: number | null };
 * }} input sourceFileCount 为 src/test 下的 *.test.ts 数（缺省不查）
 * @returns {string[]} 违例说明；空数组 = 通过
 */
export function guardViolations({ fileCount, sourceFileCount, counts }) {
  const problems = [];
  if (fileCount < MIN_TEST_FILES) {
    problems.push(
      `${TEST_ROOT} 下只收集到 ${fileCount} 个 *.test.js，低于下限 ${MIN_TEST_FILES}——` +
        `多半是 build:test 没产出测试（检查 tsconfig.test.json 的 extends / outDir 与 test 目录名），` +
        `而不是真的没有测试。`,
    );
  }
  if (sourceFileCount != null) {
    if (fileCount < sourceFileCount) {
      problems.push(
        `${TEST_ROOT} 下只收集到 ${fileCount} 个 *.test.js，少于 src/test 的 ${sourceFileCount} 个 *.test.ts——` +
          `有测试源文件没编译出产物。`,
      );
    }
    if (MIN_TEST_FILES < Math.floor(sourceFileCount * STALE_RATIO)) {
      problems.push(
        `文件数下限过时：src/test 已有 ${sourceFileCount} 个测试文件，MIN_TEST_FILES=${MIN_TEST_FILES} ` +
          `落后 ${Math.round((1 - STALE_RATIO) * 100)}% 以上——把 MEASURED.files 回写为 ${sourceFileCount}、` +
          `MIN_TEST_FILES 调到 ${Math.floor(sourceFileCount * FLOOR_RATIO)}（IR2-B-11）。`,
      );
    }
  }
  if (counts) {
    if (counts.tests === null) {
      problems.push('无法从 tap 汇总里解析出用例数（reporter 输出格式变了？）');
    } else if (counts.tests < MIN_TESTS) {
      problems.push(`实际执行 ${counts.tests} 个用例，低于下限 ${MIN_TESTS}`);
    } else if (MIN_TESTS < Math.floor(counts.tests * STALE_RATIO)) {
      problems.push(
        `用例数下限过时：实际执行 ${counts.tests} 个用例，MIN_TESTS=${MIN_TESTS} 落后 ` +
          `${Math.round((1 - STALE_RATIO) * 100)}% 以上——把 MEASURED.tests 回写为 ${counts.tests}、` +
          `MIN_TESTS 调到 ${Math.floor(counts.tests * FLOOR_RATIO)}（IR2-B-11）。`,
      );
    }
  }
  return problems;
}

function main() {
  const projectRoot = fileURLToPath(new URL('..', import.meta.url));
  const root = path.join(projectRoot, TEST_ROOT);
  const files = collectTestFiles(root);
  // `npm test -- --coverage[=<路径>]`：npm 把多余参数追加到脚本末尾，正好落到本脚本上
  const coverageArg = process.argv
    .slice(2)
    .find((a) => a === '--coverage' || a.startsWith('--coverage='));
  const lcovPath = coverageArg
    ? path.resolve(projectRoot, coverageArg.split('=')[1] || COVERAGE_LCOV)
    : undefined;
  if (lcovPath) mkdirSync(path.dirname(lcovPath), { recursive: true });

  const sourceFileCount = countSourceTestFiles(path.join(projectRoot, 'src', 'test'));
  const preflight = guardViolations({ fileCount: files.length, sourceFileCount });
  if (preflight.length) {
    for (const p of preflight) console.error(`用例数下限守卫失败：${p}`);
    process.exit(1);
  }

  const tmpDir = mkdtempSync(path.join(os.tmpdir(), 'hm-test-'));
  const tapPath = path.join(tmpDir, 'run.tap');
  try {
    const result = spawnSync(process.execPath, nodeTestArgs(files, { tapPath, lcovPath }), {
      cwd: projectRoot,
      stdio: 'inherit',
    });
    if (result.error) throw result.error;

    const counts = parseTapCounts(existsSync(tapPath) ? readFileSync(tapPath, 'utf8') : '');
    const violations = guardViolations({ fileCount: files.length, sourceFileCount, counts });
    if (violations.length) {
      for (const v of violations) console.error(`用例数下限守卫失败：${v}`);
      process.exit(1);
    }
    if (result.status !== 0) process.exit(result.status ?? 1);
    console.log(`用例数下限守卫通过：${files.length} 个测试文件 / ${counts.tests} 个用例`);
    if (lcovPath) console.log(`覆盖率已写入 ${path.relative(projectRoot, lcovPath)}`);
  } finally {
    rmSync(tmpDir, { recursive: true, force: true });
  }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) main();
