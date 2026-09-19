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
    // D1 内置卡库快照：漏包即首装离线整屏原始 cardId
    'data/cards-snapshot-zhCN.json.gz',
    'data/cards-snapshot-enUS.json.gz',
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

/* ---------------------------------------------------------------------------
 * 打包布局（E-14）：files 之外的真实打包面——asar、extraResources（侧车）、输出目录、
 * win/nsis 目标——此前完全没有自动验证，只能靠 Windows 真机 `npm run dist` 才发现。
 * 下面这些常量是运行期代码 / 侧车构建脚本已经写死的契约，任意一侧漂移都会让打包版
 * 找不到侧车或整包为空，而 CI 与 npm run build 全绿。
 * ------------------------------------------------------------------------- */

/** 侧车的打包契约：三处（PS1 产物名 / package.json extraResources / memoryReader 解析）必须一致 */
export const SIDECAR_LAYOUT = Object.freeze({
  /** memoryReader.sidecarDirs()：path.join(process.resourcesPath, 'sidecar')；即 extraResources.to */
  resourcesDir: 'sidecar',
  /** scripts/build-sidecar.ps1 的 -OutputPath（npm run build:sidecar 传的值）；即 extraResources.from */
  buildDir: 'build/sidecar-dist',
  /** build-sidecar.ps1 的不可变产物名；resolveSidecarManifest 只收 ^HmReader\.[a-f0-9]{16}\.exe$ */
  mustShip: ['HmReader.0123456789abcdef.exe', 'current.json'],
  /** 同目录里必须被 filter 挡住的东西：源码、调试符号、崩溃残留的临时文件、旧命名 */
  mustNotShip: [
    'HmReader.cs',
    'HmReader.pdb',
    'HmReader.exe',
    '.HmReader.4242.0123456789abcdef0123456789abcdef.tmp.exe',
    'notes.txt',
  ],
});

/** 复现 electron-builder 对 extraResources 条目 filter 的匹配（同一个 FileMatcher / minimatch-all） */
export function createExtraResourceFilter(fromDir, patterns) {
  const from = path.resolve(path.sep, 'hm-extra', fromDir);
  const matcher = new FileMatcher(from, path.resolve(path.sep, 'hm-out'), identity, patterns);
  const filter = matcher.createFilter();
  return (relativeFile) => filter(path.join(from, ...relativeFile.split('/')), FILE_STAT);
}

/**
 * files 之外的打包面断言，返回违例描述（空数组 = 通过）。
 * @param {Record<string, unknown>} build package.json build
 * @param {Record<string, string>} scripts package.json scripts（用于交叉核对 build:sidecar 的输出目录）
 */
export function verifyPackageLayout(build, scripts = {}) {
  const violations = [];
  const L = SIDECAR_LAYOUT;

  // --- 输出目录：默认值是 'dist'，而本项目的 tsc 产物就在 dist/。一旦 directories.output
  // 缺省或被改成 dist，electron-builder 会往 files 前面插 `!dist{,/**/*}`，整包变空。
  const output = build?.directories?.output;
  if (typeof output !== 'string' || !output) {
    violations.push(
      'build.directories.output 必须显式设置（缺省是 dist，会把 tsc 产物整个排除出包）',
    );
  } else if (output === 'dist' || output.startsWith('dist/')) {
    violations.push(
      `build.directories.output 不得落在 dist（当前 ${output}）：产物目录会被自身的默认排除吃掉`,
    );
  }

  // --- asar：运行期 memoryReader.trustedRoots() 会剔除 .asar 虚拟路径、只留 process.resourcesPath，
  // bgSimPro.worker.js 也是按「在 asar 内」的前提验证过的。显式关掉 asar 等于换一套磁盘布局。
  if (build?.asar === false) {
    violations.push(
      'build.asar 被显式关闭：打包布局与 memoryReader.trustedRoots / worker 加载的既有前提不一致',
    );
  }
  if (build?.asarUnpack !== undefined) {
    violations.push(
      'build.asarUnpack 新增了解包规则：会把文件搬出 asar，需同步复核 worker 与侧车路径',
    );
  }

  // --- extraResources：侧车唯一的入包通道（build/ 是 buildResources，已被 files 默认排除）
  const extra = build?.extraResources;
  if (!Array.isArray(extra) || extra.length !== 1) {
    violations.push('build.extraResources 必须恰好一条（侧车）');
    return violations;
  }
  const entry = extra[0];
  if (entry?.from !== L.buildDir) {
    violations.push(
      `extraResources.from 必须是 ${L.buildDir}（build-sidecar.ps1 的输出目录），当前 ${String(entry?.from)}`,
    );
  }
  if (entry?.to !== L.resourcesDir) {
    violations.push(
      `extraResources.to 必须是 ${L.resourcesDir}（memoryReader 按 path.join(process.resourcesPath, '${L.resourcesDir}') 找侧车），当前 ${String(entry?.to)}`,
    );
  }
  if (
    typeof scripts['build:sidecar'] === 'string' &&
    !scripts['build:sidecar'].includes(L.buildDir)
  ) {
    violations.push(
      `npm run build:sidecar 的 -OutputPath 与 extraResources.from（${L.buildDir}）不一致`,
    );
  }

  const patterns = entry?.filter;
  if (!Array.isArray(patterns) || patterns.length === 0) {
    violations.push('extraResources.filter 缺失：侧车源码 / pdb / 临时文件会一起进安装包');
    return violations;
  }
  const matches = createExtraResourceFilter(L.buildDir, patterns);
  for (const name of L.mustShip) {
    if (!matches(name)) violations.push(`侧车必需文件被 extraResources.filter 挡住: ${name}`);
  }
  for (const name of L.mustNotShip) {
    if (matches(name)) violations.push(`不该进安装包的侧车目录文件被 filter 放行: ${name}`);
  }

  // --- Windows 目标：nsis 的这两项决定安装体验，portable 是免安装分发口径
  const targets = build?.win?.target;
  for (const t of ['nsis', 'portable']) {
    if (!Array.isArray(targets) || !targets.includes(t)) {
      violations.push(`build.win.target 缺少 ${t}`);
    }
  }
  if (build?.nsis?.oneClick !== false) {
    violations.push('build.nsis.oneClick 必须为 false（否则无安装向导、也不能选安装目录）');
  }
  if (build?.nsis?.allowToChangeInstallationDirectory !== true) {
    violations.push('build.nsis.allowToChangeInstallationDirectory 必须为 true');
  }
  return violations;
}
