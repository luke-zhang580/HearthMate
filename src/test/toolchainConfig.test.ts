/**
 * 第二波 W3「工程收口」的仓库配置锁：
 *   Q9  —— TypeScript 归一为单包（不再有 typescript6 / @typescript/native 双别名）；
 *   E-06 —— prefer-const / no-useless-assignment 已升回 error 且退出 lint 账本；
 *   E-09 —— 三个根 tsconfig（shared / renderer / test）开启 noUnusedLocals / noUnusedParameters，
 *           变体靠 extends 继承；
 *   R-01 —— typecheck:dts 门禁接入 npm run build、CI 与 pre-push。
 * 这些是构建/门禁形状，改坏了不会被普通用例发现，所以在这里单独上锁。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { createRequire } from 'node:module';
import { MATCH_ACTIVE_RECORDS_MAX } from '../shared/matches';
import { BG_PINS_MAX } from '../shared/overlay/bg';
import { TURN_CHIME_VOLUME_MIN, turnChimeVolume } from '../shared/overlay/panel';
import { MAX_SKIN_JSON_BYTES } from '../shared/skin';

const REPO_ROOT = path.join(__dirname, '..', '..');
/**
 * semver 已在 package-lock 根层（dev，7.8.x），但仓库没装 @types/semver，
 * 所以这里只声明本文件用到的三个入口，避免为一条门禁再加一个 devDependency。
 */
interface SemverLite {
  /** range a 的取值集合是否完全落在 range b 内 */
  subset(a: string, b: string): boolean;
  major(version: string): number;
  /** '26.8.1' / '>=26.8.1' → { version } */
  coerce(input: string): { version: string } | null;
  /** range → 满足它的最小版本 */
  minVersion(range: string): { version: string } | null;
}
const req = createRequire(__filename);
const semver = req('semver') as SemverLite;
const readText = (rel: string) => fs.readFileSync(path.join(REPO_ROOT, rel), 'utf8');
const readJson = <T>(rel: string): T => JSON.parse(readText(rel)) as T;

interface PkgJson {
  scripts: Record<string, string>;
  devDependencies: Record<string, string>;
}
interface TsConfig {
  extends?: string;
  compilerOptions?: Record<string, unknown>;
}

test('Q9：TypeScript 单包——devDependencies 无 npm: 别名', () => {
  const pkg = readJson<PkgJson>('package.json');
  assert.equal(
    Object.hasOwn(pkg.devDependencies, '@typescript/native'),
    false,
    '@typescript/native 别名应已删除',
  );
  for (const [name, spec] of Object.entries(pkg.devDependencies)) {
    assert.equal(spec.startsWith('npm:'), false, `${name} 仍是 npm: 别名：${spec}`);
  }
});

test('Q9：typescript 的声明范围必须整体落在 typescript-eslint 的 peer 上界内', () => {
  const pkg = readJson<PkgJson>('package.json');
  // 旧写法只查字符串前缀（/^\^6\.0\./），而 ^6.0.3 的上界是 <7.0.0，越过了 peer 的 <6.1.0：
  // npm 装到 6.1.x 就会让 typescript-eslint 在未支持的 TS API 上跑。这里直接按 semver 做范围包含。
  const peer = (
    req('@typescript-eslint/typescript-estree/package.json') as {
      peerDependencies: { typescript: string };
    }
  ).peerDependencies.typescript;
  const declared = pkg.devDependencies.typescript;
  assert.ok(
    semver.subset(declared, peer),
    `package.json 的 typescript "${declared}" 不是 typescript-eslint peer "${peer}" 的子集`,
  );
  // 断言不是空转：当前正被诟病的 ^6.0.3 必须判不通过
  assert.equal(semver.subset('^6.0.3', peer), false);
  // 锁文件里的根声明必须同步，否则 npm ci 与 package.json 不一致
  const lock = readJson<{ packages: Record<string, { devDependencies?: Record<string, string> }> }>(
    'package-lock.json',
  );
  assert.equal(lock.packages['']?.devDependencies?.typescript, declared);
});

test('Q9：@types/node 主版本必须与 .nvmrc / engines / CI 的 Node 主版本一致', () => {
  const pkg = readJson<PkgJson & { engines: { node: string } }>('package.json');
  // 类型面比运行期新，就会出现「tsc 全绿、装机即崩」：运行时没有的 API 照样编译通过。
  // 本条只锁「@types/node 主版本 = .nvmrc / engines 主版本」（当前均为 26；.nvmrc 与 CI 同为 26.8.1，
  // npm 11.19.0 随附），保证开发 / CI 的 Node 与类型面一致。
  //
  // 2026-09-12 裁决里记的那条风险（Electron 43 内置 Node 24.18.1 比 @types/node 26 旧）
  // 随主进程归档到 archive/electron-ts 一并消失：现在吃 node: API 的只有 scripts/ 与
  // src/test，两者都跑在工具链 Node 上；宿主侧是 Rust，不经 Node。
  const nvmrcMajor = semver.major(semver.coerce(readText('.nvmrc').trim())!.version);
  const enginesMajor = semver.major(semver.coerce(pkg.engines.node)!.version);
  const typesMajor = semver.major(semver.minVersion(pkg.devDependencies['@types/node'])!.version);
  assert.equal(enginesMajor, nvmrcMajor, 'engines.node 与 .nvmrc 主版本不一致');
  assert.equal(
    typesMajor,
    nvmrcMajor,
    `@types/node 是 ${typesMajor}.x，而 .nvmrc / engines 是 Node ${nvmrcMajor}.x`,
  );
  // CI 用 node-version-file 指向 .nvmrc，别改成写死版本号
  assert.match(readText('.github/workflows/ci.yml'), /node-version-file:\s*\.nvmrc/);
});

test('Q9：eslint.config.mjs 头注释描述的是单包布局，且写明升 TS 7 的条件', () => {
  const cfg = readText('eslint.config.mjs');
  assert.equal(cfg.includes('双版本布局'), false, '头注释仍在描述已撤销的双版本布局');
  assert.equal(cfg.includes('@typescript/typescript6'), false);
  assert.match(cfg, /单包布局/);
  // 升级条件必须留在注释里，否则下一个人不知道什么时候能动
  assert.match(cfg, /typescript-eslint/);
  assert.match(cfg, /<6\.1\.0/);
});

test('E-06：prefer-const / no-useless-assignment 已升回 error 且退出账本', () => {
  const cfg = readText('eslint.config.mjs');
  assert.match(cfg, /'no-useless-assignment': 'error'/);
  assert.match(cfg, /'prefer-const': 'error'/);
  const ledger = /LINT_BASELINE_BEGIN[\s\S]*?LINT_BASELINE_END/.exec(cfg);
  assert.ok(ledger, '账本块缺失');
  assert.equal(ledger[0].includes('prefer-const'), false, 'error 级规则不该出现在 warn 账本里');
  assert.equal(ledger[0].includes('no-useless-assignment'), false);
});

test('E-06：no-misused-promises / no-unused-expressions / switch-exhaustiveness-check 已升 error 且退出账本', () => {
  const cfg = readText('eslint.config.mjs');
  assert.match(cfg, /'@typescript-eslint\/no-misused-promises': 'error'/);
  assert.match(cfg, /'@typescript-eslint\/no-unused-expressions': 'error'/);
  assert.match(cfg, /'@typescript-eslint\/switch-exhaustiveness-check': 'error'/);
  const ledger = /LINT_BASELINE_BEGIN[\s\S]*?LINT_BASELINE_END/.exec(cfg);
  assert.ok(ledger, '账本块缺失');
  for (const rule of [
    'no-misused-promises',
    'no-unused-expressions',
    'switch-exhaustiveness-check',
  ]) {
    assert.equal(ledger[0].includes(rule), false, `${rule} 已是 error，不该留在 warn 账本里`);
  }
});

test('docs/12 §5：no-unused-vars / no-floating-promises / await-thenable 已升 error 且退出账本', () => {
  const cfg = readText('eslint.config.mjs');
  // 三条在 2026-09-19 实测均为 0 命中；warn 级的规则只会让新债务悄悄堆起来
  assert.match(cfg, /'@typescript-eslint\/no-unused-vars': \[\s*'error',/);
  assert.match(cfg, /'@typescript-eslint\/no-floating-promises': 'error'/);
  assert.match(cfg, /'@typescript-eslint\/await-thenable': 'error'/);
  // 豁免写法（前缀 _）必须保留，否则「有意不用的参数」无处安放
  assert.match(cfg, /argsIgnorePattern: '\^_'/);
  // node:test 的顶层 test() 返回 Promise 是框架惯用写法：测试目录仍关掉 no-floating-promises，
  // 否则这条规则一升 error 就会把整棵测试树变红
  assert.match(
    cfg,
    /files: \['src\/test\/\*\*\/\*\.ts'\],\s*rules: \{\s*'@typescript-eslint\/no-floating-promises': 'off',/,
  );
  const ledger = /LINT_BASELINE_BEGIN[\s\S]*?LINT_BASELINE_END/.exec(cfg);
  assert.ok(ledger, '账本块缺失');
  for (const rule of ['no-unused-vars', 'no-floating-promises', 'await-thenable']) {
    assert.equal(ledger[0].includes(rule), false, `${rule} 已是 error，不该留在 warn 账本里`);
  }
});

test('E-09：三个根 tsconfig（shared / renderer / test）开启 noUnusedLocals / noUnusedParameters', () => {
  for (const rel of ['tsconfig.shared.json', 'tsconfig.renderer.json', 'tsconfig.test.json']) {
    const co = readJson<TsConfig>(rel).compilerOptions ?? {};
    assert.equal(co.noUnusedLocals, true, `${rel} 缺 noUnusedLocals`);
    assert.equal(co.noUnusedParameters, true, `${rel} 缺 noUnusedParameters`);
  }
});

test('E-09：test 变体靠 extends 继承根配置，不得自行关掉这两项', () => {
  const variants: Record<string, string> = {
    'tsconfig.shared.test.json': './tsconfig.shared.json',
    'tsconfig.renderer.test.json': './tsconfig.renderer.json',
  };
  for (const [rel, parent] of Object.entries(variants)) {
    const cfg = readJson<TsConfig>(rel);
    assert.equal(cfg.extends, parent, `${rel} 的 extends 变了`);
    const co = cfg.compilerOptions ?? {};
    assert.equal(Object.hasOwn(co, 'noUnusedLocals'), false, `${rel} 覆盖了 noUnusedLocals`);
    assert.equal(
      Object.hasOwn(co, 'noUnusedParameters'),
      false,
      `${rel} 覆盖了 noUnusedParameters`,
    );
  }
});

test('Q1：pre-push 与 CI 的门禁口径逐条一致（format:check 不得只在 CI 跑）', () => {
  const ci = readText('.github/workflows/ci.yml');
  const prePush = readText('scripts/pre-push.sh');
  // CI 里跑到的每个 npm 脚本，本地钩子必须也跑——否则「推上去才发现红」（docs/12 Q1：
  // 作者连续三次提交前未跑 format:check）。build 与 build:test 是 CI 专属的兜底/前置步骤；
  // build:ui（r13 主窗切 WASM 起出 hm-ui 产物给 stage 装配）与 build 同类，是构建前置、不是门禁检查。
  const ciOnly = new Set(['build', 'build:ui', 'build:test']);
  const scripts = new Set<string>();
  for (const m of ci.matchAll(/npm run ([\w:-]+)/g)) scripts.add(m[1]!);
  if (/^\s*-\s*(run:\s*)?npm test\b/m.test(ci)) scripts.add('test');
  assert.ok(scripts.has('format:check'), 'ci.yml 自己都不跑 format:check 了？');
  for (const name of scripts) {
    if (ciOnly.has(name)) continue;
    const cmd = name === 'test' ? 'npm test' : `npm run ${name}`;
    assert.ok(prePush.includes(cmd), `pre-push.sh 缺少 CI 有的门禁步骤：${cmd}`);
  }
});

test('Q1：CI 在所有分支的 push 上触发，且 push 与 PR 归并到同一 concurrency 组', () => {
  const ci = readText('.github/workflows/ci.yml');
  // 只在 master push / PR 上跑意味着 feature 分支推送零 CI（docs/12 §5 Q1）
  assert.match(ci, /on:\s*\n\s*push:\s*\n\s*branches:\s*\['\*\*'\]/);
  assert.match(ci, /\n\s*pull_request:/);
  // PR 运行的 github.ref 是 refs/pull/N/merge，不用 head_ref 兜底就会与分支 push 各跑一次；
  // IR-G2-03：兜底目标必须是 github.ref_name（裸分支名），不能是 github.ref（push 时带
  // refs/heads/ 前缀，与 PR 的裸 head_ref 对不上，两套各跑一遍）。
  assert.match(
    ci,
    /group:\s*ci-\$\{\{ github\.workflow \}\}-\$\{\{ github\.head_ref \|\| github\.ref_name \}\}/,
  );
  assert.match(ci, /cancel-in-progress:\s*true/);
});

test('IR-G2-03：rust.yml 的 concurrency 组同样用 github.ref_name 兜底，push 与 PR 归并', () => {
  const rust = readText('.github/workflows/rust.yml');
  assert.match(
    rust,
    /group:\s*rust-\$\{\{ github\.workflow \}\}-\$\{\{ github\.head_ref \|\| github\.ref_name \}\}/,
  );
  assert.match(rust, /cancel-in-progress:\s*true/);
});

test('Q2：CI 与仓库里不再有任何 Electron 面（归档到 archive/electron-ts 之后）', () => {
  const ci = readText('.github/workflows/ci.yml');
  // electron-node 作业曾用 Electron 43 内置的 Node 24.18.1 复跑一遍单测。运行时换成
  // Tauri 的 WebView + Rust 宿主之后，那个 Node 版本不再是任何生产口径，作业随之删除。
  assert.doesNotMatch(ci, /electron-node:/);
  assert.doesNotMatch(ci, /ELECTRON_RUN_AS_NODE/);
  assert.doesNotMatch(ci, /node_modules\/electron/);
  // check 作业仍然 --ignore-scripts（省额度，也是供应链习惯）
  assert.match(ci, /run: npm ci --ignore-scripts/);
  // 依赖面：electron / electron-builder 不得再出现在 package.json
  const pkg = readJson<{
    main?: string;
    build?: unknown;
    devDependencies?: Record<string, string>;
    dependencies?: Record<string, string>;
  }>('package.json');
  assert.equal(pkg.main, undefined, 'package.json 不该再有 Electron 入口 main 字段');
  assert.equal(pkg.build, undefined, 'package.json 不该再有 electron-builder 配置块');
  for (const dep of ['electron', 'electron-builder']) {
    assert.equal(pkg.devDependencies?.[dep], undefined, `devDependencies 仍有 ${dep}`);
    assert.equal(pkg.dependencies?.[dep], undefined, `dependencies 仍有 ${dep}`);
  }
  // lockfile 同步（npm ci 会按 lockfile 装，忘了同步就会把 electron 又拉回来）
  assert.doesNotMatch(readText('package-lock.json'), /"node_modules\/electron"/);
});

test('docs/12 §6-E：.prettierignore 只按目录划线，不再逐文件点名', () => {
  const lines = readText('.prettierignore')
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('#'));
  for (const line of lines) {
    // 允许两种形态：目录规则（以 / 结尾）与仓库根上的单文件（如 package-lock.json）。
    // 点名某个子目录里的具体文件 = 隐形特权名单，加一份文档就得改一次名单。
    const isDir = line.endsWith('/');
    const isRootFile = !line.includes('/');
    assert.ok(isDir || isRootFile, `.prettierignore 逐文件点名了子目录内容：${line}`);
  }
  // 目录级豁免必须真的存在，避免留下指向已删目录的死规则
  for (const line of lines.filter((l) => l.endsWith('/') && !l.includes('*'))) {
    // 构建产物 / 本地缓存：干净检出上可以不存在
    const artifacts = ['node_modules/', 'dist/', '.test-dist/', 'build/', 'coverage/', '.cache/'];
    if (artifacts.includes(line)) continue;
    assert.ok(
      fs.existsSync(path.join(REPO_ROOT, line)),
      `.prettierignore 指向不存在的目录：${line}`,
    );
  }
});

test('WP-H：.nvmrc / engines / README 的 Node 与 npm 版本同源，.gitignore 覆盖三类产物', () => {
  const nvmrc = readText('.nvmrc').trim();
  const pkg = readJson<PkgJson & { engines: { node: string }; packageManager: string }>(
    'package.json',
  );
  // engines 只放宽下界，不改版本本身
  assert.equal(pkg.engines.node, `>=${nvmrc}`);
  const npmVersion = /^npm@(.+)$/.exec(pkg.packageManager)?.[1];
  assert.ok(npmVersion, `packageManager 写法异常：${pkg.packageManager}`);
  // README 中英两段各写一次版本；升 Node 时忘了同步文档，这里会红
  const readme = readText('README.md');
  const nodeHits = [...readme.matchAll(/Node\.js `([\d.]+)`/g)].map((m) => m[1]);
  assert.ok(nodeHits.length >= 2, 'README 中英两段都应写明 Node 版本');
  for (const v of nodeHits) assert.equal(v, nvmrc, 'README 的 Node 版本与 .nvmrc 不一致');
  const npmHits = [...readme.matchAll(/npm `([\d.]+)`/g)].map((m) => m[1]);
  assert.ok(npmHits.length >= 2);
  for (const v of npmHits) assert.equal(v, npmVersion);
  assert.ok(readme.includes(`>=${nvmrc}`), 'README 未同步 engines 的下界写法');
  // 构建 / 测试 / Rust 工作区三类产物都不得进版本库
  const rules = readText('.gitignore')
    .split('\n')
    .map((l) => l.trim());
  for (const rule of ['dist/', 'build/', '.test-dist/', 'coverage/', '/target']) {
    assert.ok(rules.includes(rule), `.gitignore 缺 ${rule}`);
  }
});

test('R-01：typecheck:dts 门禁接入 build / CI / pre-push', () => {
  const pkg = readJson<PkgJson>('package.json');
  assert.match(pkg.scripts['typecheck:dts'], /tsconfig\.dts\.json/);
  assert.match(pkg.scripts.build, /typecheck:dts/, 'npm run build 未跑 .d.ts 门禁');
  assert.match(readText('.github/workflows/ci.yml'), /npm run typecheck:dts/);
  assert.match(readText('scripts/pre-push.sh'), /npm run typecheck:dts/);
});

test('R-01：tsconfig.dts.json 保持 skipLibCheck=false 且只覆盖项目自己的 .d.ts', () => {
  const cfg = readJson<TsConfig>('tsconfig.dts.json');
  const co = cfg.compilerOptions ?? {};
  assert.equal(co.skipLibCheck, false, '关掉 skipLibCheck 就是本门禁的全部意义');
  assert.equal(co.noEmit, true);
  assert.deepEqual((cfg as { include?: string[] }).include, ['src/**/*.d.ts']);
});

/**
 * crates/hm-app/src 与 crates/hm-domain/src 下全部 .rs（递归）。WP-2C W1 / P1-1：
 * `OVERLAY_PEEK_CHANNEL` / `OVERLAY_HOTKEY_CHANNEL` 随 policy 下沉到 hm-domain。
 */
const hmAppSources = (): string[] => {
  const out: string[] = [];
  const walk = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) walk(full);
      else if (ent.name.endsWith('.rs')) out.push(fs.readFileSync(full, 'utf8'));
    }
  };
  walk(path.join(REPO_ROOT, 'crates', 'hm-app', 'src'));
  walk(path.join(REPO_ROOT, 'crates', 'hm-domain', 'src'));
  return out;
};

test('IR2-A-09：docs/rust 的命令数 = IPC_COMMANDS 长度，事件清单 = 宿主实际发射的全部通道', () => {
  const commands = readText('crates/hm-app/src/ipc/commands.rs');
  const declared = Number(/IPC_COMMANDS:\s*\[&str;\s*(\d+)\]/.exec(commands)?.[1]);
  const listed = commands.slice(commands.indexOf('IPC_COMMANDS')).match(/^\s*"[a-z_]+",/gm) ?? [];
  assert.equal(listed.length, declared, 'IPC_COMMANDS 的声明长度与条目数不一致');
  assert.ok(declared >= 60, `只数到 ${declared} 条命令，解析口径可能坏了`);

  // docs/rust/02 §2：标题条数 = 表格各模块条数之和 = IPC_COMMANDS 长度
  const assembly = readText('docs/rust/02-装配现状与出包.md');
  assert.equal(Number(/^## 2\. (\d+) 条命令的落地状态$/m.exec(assembly)?.[1]), declared);
  const section = assembly.slice(assembly.indexOf('## 2. '), assembly.indexOf('## 3. '));
  const rows = [...section.matchAll(/^\| `ipc\/[a-z_]+\.rs`\s*\|\s*(\d+) \|/gm)];
  assert.ok(rows.length >= 9, `§2 表格只解析出 ${rows.length} 行`);
  assert.equal(
    rows.reduce((n, m) => n + Number(m[1]), 0),
    declared,
    'docs/rust/02 §2 表格各模块条数之和应等于 IPC_COMMANDS 长度',
  );
  assert.match(section, new RegExp(`合计 ${declared} 条`));

  // docs/rust/00 §2.2：主进程 → 渲染层事件清单覆盖宿主实际发射的每个通道
  //
  // 通道名字符类要带数字：`I18N_CHANNEL = "i18n"`（state.rs）此前是靠字面量 emit_to_window(…, "i18n", …)
  // 抽到的；r7-perf 把 state / state-shard / i18n 都收进 FrameHub 的批量分发（`Emit { channel, .. }`），
  // i18n 不再有字面量调用点、只剩 `pub const I18N_CHANNEL: &str = "i18n"` 这一处——原 `[a-z-]+` 抽不出
  // 带数字的通道名，把 i18n 从 `emitted` 里漏掉，emitted.size 从 8 跌到 7，而不是 docs 缺项
  // （docs/rust/00 §2.2 本就列着 i18n，共 8 条）。
  const emitted = new Set<string>();
  for (const src of hmAppSources()) {
    for (const m of src.matchAll(/pub const \w+_CHANNEL: &str = "([a-z0-9-]+)";/g))
      emitted.add(m[1]!);
    for (const m of src.matchAll(/emit_to_window\([^;]*?"([a-z0-9-]+)"/g)) emitted.add(m[1]!);
  }
  assert.ok(emitted.has('overlay-peek') && emitted.size >= 8, [...emitted].join(', '));
  const arch = readText('docs/rust/00-架构与阶段.md');
  const eventsLine = arch.split('\n').find((l) => l.startsWith('- 主进程→渲染层事件：')) ?? '';
  for (const ch of emitted)
    assert.ok(eventsLine.includes(`\`${ch}\``), `docs/rust/00 §2.2 缺事件 ${ch}`);
  assert.match(eventsLine, new RegExp(`共 ${emitted.size} 条`));
});

test('IR2-D-06 / D-07 / D-09：README 与设置提示的功能声明跟实现同口径（计数器数、跟窗不依赖内存读取、独立窗不贴奥秘）', () => {
  const readme = readText('README.md');
  // D-07：计数器数 = SPECIAL_COUNTER_IDS 长度（中英两段各写一次）；09-15 已删的费用段徽章 / 法力曲线不再宣称
  const counters = readText('src/shared/counters.ts');
  const ids = counters.slice(
    counters.indexOf('export const SPECIAL_COUNTER_IDS = ['),
    counters.indexOf('] as const satisfies readonly SpecialCounterId[]'),
  );
  const n = (ids.match(/^\s*'[A-Za-z]+',$/gm) ?? []).length;
  assert.ok(n >= 50, `SPECIAL_COUNTER_IDS 只解析出 ${n} 项`);
  assert.match(readme, new RegExp(`\\*\\*机制计数器\\*\\*（${n} 项；`));
  assert.match(readme, new RegExp(`\\b${n} mechanic counters\\b`));
  assert.doesNotMatch(readme, /top-deck 概率徽章|法力曲线迷你图|draw odds and mana curve/);
  // D-06：跟窗 / 失焦隐藏走 Win32 窗口 API，与内存读取开关无关（D-19）
  assert.doesNotMatch(
    readme,
    /失焦隐藏随之失效|宿主据此实现真跟窗|memory-reader window rect drives/,
  );
  // D-09：独立面板窗只在专家模式可开，专家模式不画贴屏奥秘浮窗——提示不能说奥秘照常贴在游戏上
  for (const lang of ['zh-CN', 'en-US']) {
    const hint =
      readJson<Record<string, string>>(`locales/${lang}.json`)['settings.extraWindowsHint'] ?? '';
    assert.ok(hint.length > 0, `${lang} 缺 settings.extraWindowsHint`);
    assert.doesNotMatch(hint, /奥秘提示|secret hints stay/, `${lang}：${hint}`);
  }
  assert.doesNotMatch(readme, /对手手牌标记与奥秘提示照常贴在游戏上/);
});

/** crates/ 下全部 .rs（递归，含 tests/）→ [相对路径, 内容]。 */
const allRustSources = (): [string, string][] => {
  const out: [string, string][] = [];
  const walk = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) walk(full);
      else if (ent.name.endsWith('.rs'))
        out.push([path.relative(REPO_ROOT, full), fs.readFileSync(full, 'utf8')]);
    }
  };
  walk(path.join(REPO_ROOT, 'crates'));
  return out;
};

test('IR2-B-02：「生产走 A、单测护副本 B」的副本已删，计数器模式清洗只剩 hm-core 一份（金标对拍的就是生产那份）', () => {
  const sources = allRustSources();
  assert.ok(sources.length >= 150, `只扫到 ${sources.length} 个 .rs`);
  const defs = (re: RegExp) => sources.filter(([, src]) => re.test(src)).map(([rel]) => rel);
  assert.deepEqual(defs(/\bfn sanitize_counter_modes\b/), [
    'crates/hm-core/src/counters.rs'.replace(/\//g, path.sep),
  ]);
  // C2-12 ② / ③ / ⑤ / ⑥：生产零调用、只被单测调用的副本
  for (const re of [
    /\bstruct HandEnchantState\b/,
    /\bfn restore_user_data_files\b/,
    /\bfn apply_bacon_subset_tag\b/,
    /\bfn allows_host\b/,
  ]) {
    assert.deepEqual(defs(re), [], `${re} 又出现了`);
  }
  // hm-app 的设置净化调 hm-core 那份
  // WP-2C W2：设置净化规则下沉到 hm-domain settings_rules.rs
  const settings = fs.readFileSync(
    path.join(REPO_ROOT, 'crates/hm-domain/src/settings_rules.rs'),
    'utf8',
  );
  assert.match(settings, /hm_core::counters::sanitize_counter_modes\(Some\(value\)\)/);
  assert.match(settings, /SettingKind::CounterModes => counter_modes_setting_value\(value\)/);
});

/**
 * IR2-A-04 / IR2-C-05：命令回包类型化的棘轮。仍返回 `Result<Value, ()>`（手拼 JSON、形状只在渲染层手写）的
 * 命令只许减少；已改为具名回包类型（`IpcReply<T>` / `ArchetypeRefreshReply` 等，`hm_core::ipc`）的不许回退。
 * 其余命令随 WASM 批 0（`hm-contract`）逐条类型化，每收一条就把下面的上限减一、名单加一。
 */
// WASM 批 0 ①（r8 w0-typed-a / b）：64 条命令已全部类型化——上限归零，新命令一律具名回包类型
const UNTYPED_COMMANDS_MAX = 0;
const TYPED_COMMANDS = [
  'get_archetype_matrix',
  'get_deck_stats',
  'refresh_archetypes',
  // IR2-C-06（fix7-matches）：新命令直接回契约类型 IpcResult
  'deck_lib_next',
  // WASM 批 0 ①（w0-typed-a）：ipc/{data,deck,cards,replay}.rs 其余命令（archetypes.rs 已全部类型化）
  'analyze_deck',
  'backup_data',
  'clear_deck',
  'clear_matches',
  'clear_opp_deck',
  'decode_deck',
  'deck_lib_delete',
  'deck_lib_list',
  'deck_lib_save',
  'deck_lib_save_current',
  'deck_lib_update',
  'encode_deck',
  'export_diagnostics',
  'export_match_replay',
  'export_matches_csv',
  'get_arena_runs',
  'get_archive_summary',
  'get_card_details',
  'get_match_page',
  'get_match_replay',
  'get_match_summary',
  'get_meta_decks',
  'hero_dbf_for_class',
  'import_deck',
  'import_opp_deck',
  'import_opp_from_match',
  'refresh_cards',
  'restore_data',
  'save_share_image',
  'search_cards',
  'set_arena_mode',
  'set_match_note',
  'toggle_secret',
  // WASM 批 0 ①（w0-typed-b）：ipc/{core,bridge,renderer_log,shell}.rs 的 26 条
  'get_state',
  'renderer_ready',
  'set_lang',
  'set_setting',
  'focus_main',
  'overlay_hint_shown',
  'overlay_notify',
  'renderer_log',
  'overlay_set_ignore',
  'open_logs_dir',
  'open_backups_dir',
  'recheck_log_config',
  'pick_hs_install_dir',
  'get_about_info',
  'open_app_dir',
  'get_http_overlay_url',
  'rotate_http_overlay_token',
  'skin_pick_image',
  'skin_remove_image',
  'skin_export',
  'skin_import',
  'skin_preset_list',
  'skin_preset_save',
  'skin_preset_rename',
  'skin_preset_select',
  'skin_preset_delete',
  // w0-channel（WASM 批 0 ②）：状态流订阅命令直接回契约类型 IpcReply<StateStreamSubscribed>
  'subscribe_state_stream',
  // w2-host-status（WASM 批 2，M-02）：新命令直接回契约类型 IpcReply<SetUiModeReply>
  'set_ui_mode',
  // w3-host-counters（WASM 批 3，M-08 ③）：新命令直接回契约类型 IpcReply<RestorePrevSettingsReply>
  'restore_prev_settings',
  // w3-host-schema（WASM 批 3，M-08）：新命令直接回契约类型 IpcReply<SettingsUiSchema>
  'get_settings_ui_schema',
  // w5-host-bg（WASM 批 5，O-05）：新命令直接回契约类型 IpcReply<BgPinReply>
  'bg_pin',
  // r15 外部审阅 U6：Twitch Device Code 授权，直接回契约类型 IpcReply<TwitchAuthReply>
  'twitch_auth',
];

test('IR2-A-04：命令回包类型化棘轮——`Result<Value, ()>` 只减不增，已类型化的命令不回退', () => {
  const declared = Number(
    /IPC_COMMANDS:\s*\[&str;\s*(\d+)\]/.exec(readText('crates/hm-app/src/ipc/commands.rs'))?.[1],
  );
  const dir = path.join(REPO_ROOT, 'crates', 'hm-app', 'src', 'ipc');
  const untyped: string[] = [];
  const typed: string[] = [];
  for (const file of fs.readdirSync(dir).filter((f) => f.endsWith('.rs'))) {
    const src = fs.readFileSync(path.join(dir, file), 'utf8');
    for (const m of src.matchAll(
      /#\[tauri::command\]\s*pub async fn (\w+)\(([^)]*)\)\s*->\s*([^{]+?)\s*\{/g,
    )) {
      (m[3]!.replace(/\s+/g, '') === 'Result<Value,()>' ? untyped : typed).push(m[1]!);
    }
  }
  assert.equal(untyped.length + typed.length, declared, '扫到的命令数与 IPC_COMMANDS 不一致');
  for (const name of TYPED_COMMANDS) {
    assert.ok(typed.includes(name), `${name} 的回包已类型化，不能退回 Result<Value, ()>`);
  }
  assert.ok(
    untyped.length <= UNTYPED_COMMANDS_MAX,
    `仍返回 Result<Value, ()> 的命令 ${untyped.length} 条，超过上限 ${UNTYPED_COMMANDS_MAX}：新命令请直接用具名回包类型`,
  );
  // renderer 的 types.d.ts 只手写宿主桥两张接口，IPC 载荷一律来自生成物（IR2-A-04 验收 ②）
  const dts = readText('src/renderer/src/types.d.ts');
  assert.deepEqual(
    [...dts.matchAll(/^interface (\w+)/gm)].map((m) => m[1]),
    ['MainApi', 'OverlayApi'],
  );
});

test('IR2-A-11：渲染层抄的上限 / 范围常量与宿主同值（TS 在前先拦、Rust 在后净化，两边不同值就有一边是死分支）', () => {
  const settings = readText('crates/hm-domain/src/settings_rules.rs');
  // 回合提示音量：宿主 SETTING_NUM_RANGES 的 turnSoundVolume 下沿 / 上沿
  const vol = /\("turnSoundVolume",\s*([\d.]+),\s*([\d.]+),/.exec(settings);
  assert.ok(vol, 'settings_rules.rs 里找不到 turnSoundVolume 的范围');
  assert.equal(TURN_CHIME_VOLUME_MIN, Number(vol[1]));
  assert.equal(turnChimeVolume(0), Number(vol[1]), '低于下沿夹到宿主下沿（原先 0.05 是死分支）');
  assert.equal(turnChimeVolume(5), Number(vol[2]));
  // 置顶名单上限 = 宿主 id 列表键的上限
  assert.equal(
    BG_PINS_MAX,
    Number(/pub const MAX_SETTING_ID_LIST: usize = (\d+);/.exec(settings)?.[1]),
  );
  // 活动集上限
  assert.equal(
    MATCH_ACTIVE_RECORDS_MAX,
    Number(
      /pub const MATCH_ACTIVE_RECORDS_MAX: usize = (\d+);/.exec(
        readText('crates/hm-data/src/matches/record.rs'),
      )?.[1],
    ),
  );
  // JSON 文本键体积上限：skinAdvancedJson 64 KB、其余（prevSettingsSnapshot）16 KB
  const body = /fn setting_json_max_bytes\(key: &str\) -> usize \{([\s\S]*?)\n\}/.exec(
    settings,
  )?.[1];
  assert.ok(body, 'settings_rules.rs 里找不到 setting_json_max_bytes');
  const kb = (re: RegExp) => {
    const m = re.exec(body);
    assert.ok(m, `setting_json_max_bytes 里找不到 ${re}`);
    return Number(m[1]) * Number(m[2]);
  };
  assert.equal(MAX_SKIN_JSON_BYTES, kb(/"skinAdvancedJson" => (\d+) \* (\d+),/));
  // prevSettingsSnapshot 的 16 KB：TS 抄的常量随 settingsMeta.ts 在 r15 删除；hm-ui 用契约上限，契约上限 = 宿主净化上限
  // 由 hm-app ipc/core.rs 的用例锁（w3-test-port §2.7：json_setting_limit_counts_utf8_bytes 等）
});
