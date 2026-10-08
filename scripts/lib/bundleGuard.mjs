/**
 * 「禁止进包」清单（IR2-H-16）：随包资源映射与前端产物里不得混进测试夹具、测试文件、测试目录、
 * sourcemap。体积闸（scripts/check-installer-size.mjs）只看总量——`fixtures/`（46 MB 日志文本，
 * LZMA 后约 5 MB）误进 resources 时安装包仍在上限以内，闸不会红，所以另按路径形状拦。
 *
 * 纯函数，verify-production-build（resources 映射）与 stage-tauri-frontend（dist/tauri 装配树）共用，
 * src/test/installerHardening.test.ts 直接锁它。
 */

/** 每条：路径（`/` 分隔、相对）命中 `re` 即禁止；`why` 进报错。 */
export const FORBIDDEN_BUNDLE_RULES = [
  { re: /(^|\/)fixtures(\/|$)/, why: '测试夹具（fixtures/）' },
  { re: /(^|\/)src\/test(\/|$)/, why: '测试目录（src/test）' },
  { re: /\.test\.[cm]?[jt]sx?$/i, why: '测试文件（*.test.*）' },
  { re: /\.map$/i, why: 'sourcemap（*.map）' },
  // r14-infra：Rust 生成的跨语言对拍期望值，只有测试读；运行时代码不 import（stage 的 SHARED_SKIP 也排除）
  { re: /(^|\/)contract\/vectors\.[cm]?[jt]s$/, why: '对拍向量（contract/vectors，仅测试用）' },
];

/**
 * 挑出命中禁止规则的路径，逐条附原因。
 * @param {Iterable<string>} paths 相对路径（`\` 会先规范成 `/`）
 * @returns {string[]} `路径（原因）`
 */
export function forbiddenBundlePaths(paths) {
  const out = [];
  for (const raw of paths) {
    const p = String(raw).replaceAll('\\', '/');
    const hit = FORBIDDEN_BUNDLE_RULES.find((rule) => rule.re.test(p));
    if (hit) out.push(`${p}（${hit.why}）`);
  }
  return out;
}
