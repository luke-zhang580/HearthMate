/**
 * electron-builder `build.files` 的构建期断言（E-02）。
 *
 * 用项目自带的 app-builder-lib（electron-builder 的核心）FileMatcher 复现打包时的文件过滤：
 * - 应用目录：`files` 的模式 + electron-builder 自动追加的默认排除（node_modules、buildResources、
 *   输出目录、`.d.ts` / lockfile 等，见 app-builder-lib/out/fileMatcher.js getMainFileMatchers）；
 * - node_modules：只取 `files` 里的 `!` 模式并前置 `**\/*`（getNodeModuleFileMatcher）。
 *
 * minimatch-all 语义：正向模式只在尚未命中时测试，`!` 模式只在已命中时测试——所以 `!` 必须排在
 * 它要否定的正向模式之后，否则被静默忽略（`cce267f` 之前 `data/archetypes.draft.json` 就是这样漏进安装包的）。
 */
import { createRequire } from 'node:module';
import path from 'node:path';

const require = createRequire(import.meta.url);
const { FileMatcher, excludedExts, excludedNames } = require('app-builder-lib/out/fileMatcher');

const identity = (s) => s;
const FILE_STAT = { isDirectory: () => false };
const DIR_STAT = { isDirectory: () => true };
/** 假想的应用根：过滤器只看相对路径，绝对前缀无关紧要 */
const APP_ROOT = path.resolve(path.sep, 'hm-app');

/**
 * 复现 getMainFileMatchers 对 `files` 的加工（appDir === projectDir 的情形）。
 * @param {string[]} files package.json build.files
 * @param {{ buildResources?: string; output?: string }} [dirs] package.json build.directories
 */
export function createAppFilter(files, dirs = {}) {
  const matcher = new FileMatcher(APP_ROOT, APP_ROOT, identity, files);
  const patterns = matcher.patterns;
  const customFirst = [];
  if (!matcher.isSpecifiedAsEmptyArray && (matcher.isEmpty() || matcher.containsOnlyIgnore())) {
    customFirst.push('**/*');
  } else if (!patterns.includes('package.json')) {
    patterns.push('package.json');
  }
  customFirst.push('!**/node_modules/**');
  customFirst.push(`!${dirs.buildResources ?? 'build'}{,/**/*}`);
  customFirst.push(`!${dirs.output ?? 'dist'}{,/**/*}`);
  let insertIndex = 0;
  for (let i = patterns.length - 1; i >= 0; i--) {
    if (patterns[i].startsWith('**/')) {
      insertIndex = i + 1;
      break;
    }
  }
  patterns.splice(insertIndex, 0, ...customFirst);
  patterns.push(`!**/*.{${excludedExts},pdb}`);
  patterns.push('!**/._*');
  patterns.push('!**/electron-builder.{yaml,yml,json,json5,toml,ts}');
  patterns.push(`!**/{${excludedNames}}`);
  patterns.push('!.yarn{,/**/*}');
  patterns.push('!.editorconfig');
  patterns.push('!.yarnrc.yml');
  return matcher.createFilter();
}

/** 复现 getNodeModuleFileMatcher：只取 `!` 模式，前置 `**\/*` */
export function createNodeModulesFilter(files) {
  const matcher = new FileMatcher(APP_ROOT, APP_ROOT, identity);
  for (const pattern of files) {
    if (typeof pattern === 'string' && pattern.startsWith('!')) matcher.addPattern(pattern);
  }
  if (!matcher.isEmpty()) matcher.prependPattern('**/*');
  return matcher.createFilter();
}

/**
 * 某个相对路径的文件是否会进入安装包：electron-builder 的 walk 会先用过滤器剪掉目录，
 * 所以文件本身与它的每一级祖先目录都必须通过。
 */
export function packageIncludes(filter, relativeFile) {
  const parts = relativeFile.split('/');
  for (let i = 1; i < parts.length; i++) {
    const dir = path.join(APP_ROOT, ...parts.slice(0, i));
    if (!filter(dir, DIR_STAT)) return false;
  }
  return filter(path.join(APP_ROOT, ...parts), FILE_STAT);
}

/**
 * node_modules 内文件是否入包：NodeModuleCopyHelper 从依赖包目录起 walk，过滤器拿到的是
 * `node_modules/<pkg>/...` 形式的相对路径，但不会对 node_modules 根与包目录本身调用过滤器。
 */
export function nodeModulesIncludes(filter, relativeFile) {
  const parts = relativeFile.split('/');
  if (parts[0] !== 'node_modules') return packageIncludes(filter, relativeFile);
  const moduleDepth = parts[1]?.startsWith('@') ? 3 : 2;
  for (let i = moduleDepth + 1; i < parts.length; i++) {
    const dir = path.join(APP_ROOT, ...parts.slice(0, i));
    if (!filter(dir, DIR_STAT)) return false;
  }
  return filter(path.join(APP_ROOT, ...parts), FILE_STAT);
}

/** 打包清单的硬性期望：左列必须入包，右列必须被排除（路径是假想的，不要求本机存在） */
export const PACKAGE_FILE_EXPECTATIONS = Object.freeze({
  appIncluded: [
    'package.json',
    'dist/main/main.js',
    'dist/main/preload.js',
    'dist/main/preload-overlay.js',
    'dist/main/bgSimPro.worker.js',
    'dist/main/hs/powerLog.js',
    'dist/main/mainBoot/bootStores.js',
    'dist/shared/format.js',
    'dist/shared/package.json',
    'dist/renderer/index.html',
    'dist/renderer/overlay.html',
    'dist/renderer/js/app.js',
    'dist/renderer/js/shared/cardPop.js',
    'dist/renderer/styles/main.css',
    'locales/en-US.json',
    'locales/zh-CN.json',
    'data/archetypes.json',
    'data/related-cards.json',
    'data/meta-stats.json',
    'data/firestone-pack.json',
  ],
  appExcluded: [
    'data/archetypes.draft.json',
    'dist/main/tools/replay.js',
    'dist/main/tools/replayCards.js',
    'dist/main/tools/fetchRelated.js',
    'dist/main/test/tracker.test.js',
    'dist/main/test/fixtures/powerLog.js',
    'dist/main/main.js.map',
    'dist/shared/format.js.map',
    'dist/renderer/js/app.js.map',
    'data/related-cards.json.map',
    'locales/zh-CN.json.map',
    'dist/shared/types.d.ts',
    'src/main/main.ts',
    'src/shared/types.ts',
    'package-lock.json',
    'README.md',
    'scripts/build-genpool.mjs',
    'build/sidecar-dist/HmReader.exe',
    'release/win-unpacked/HearthMate.exe',
    '.github/workflows/ci.yml',
    'tsconfig.json',
    'eslint.config.mjs',
    'node_modules/rxjs/dist/cjs/index.js',
  ],
  nodeModulesIncluded: [
    'node_modules/rxjs/dist/cjs/index.js',
    'node_modules/@firestone-hs/simulate-bgs-battle/dist/simulate-bgs-battle/index.js',
    'node_modules/@firestone-hs/reference-data/dist/index.js',
    'node_modules/zone.js/bundles/zone.umd.js',
  ],
  nodeModulesExcluded: [
    'node_modules/rxjs/src/Observable.ts',
    'node_modules/rxjs/dist/cjs/index.js.map',
    'node_modules/zone.js/bundles/zone.umd.js.map',
  ],
});

/**
 * 逐条核对期望，返回违例描述（空数组 = 通过）。
 * @param {{ files: string[]; directories?: { buildResources?: string; output?: string } }} build package.json build
 */
export function verifyPackageFiles(build) {
  const files = Array.isArray(build?.files) ? build.files : [];
  const app = createAppFilter(files, build?.directories ?? {});
  const nm = createNodeModulesFilter(files);
  const violations = [];
  const e = PACKAGE_FILE_EXPECTATIONS;
  for (const rel of e.appIncluded) {
    if (!packageIncludes(app, rel)) violations.push(`应入包却被排除: ${rel}`);
  }
  for (const rel of e.appExcluded) {
    if (packageIncludes(app, rel)) violations.push(`不得入包却被打进: ${rel}`);
  }
  for (const rel of e.nodeModulesIncluded) {
    if (!nodeModulesIncludes(nm, rel)) violations.push(`依赖文件应入包却被排除: ${rel}`);
  }
  for (const rel of e.nodeModulesExcluded) {
    if (nodeModulesIncludes(nm, rel)) violations.push(`依赖文件不得入包却被打进: ${rel}`);
  }
  // 结构约束：所有 `!` 模式必须排在所有正向模式之后，否则被 minimatch-all 静默忽略
  const firstNegative = files.findIndex((p) => p.startsWith('!'));
  const lastPositive = files.reduce((acc, p, i) => (p.startsWith('!') ? acc : i), -1);
  if (firstNegative !== -1 && lastPositive > firstNegative) {
    violations.push(
      `build.files 的 "!" 模式必须全部排在正向模式之后（首个 "!" 在 #${firstNegative}，末个正向在 #${lastPositive}）`,
    );
  }
  return violations;
}
