/**
 * 构建内存侧车（Rust，crates/hm-memory/）并发布不可变产物。
 *
 * 跨平台：Linux/macOS 交叉编译 x86_64-pc-windows-gnu（本仓库开发机已装 mingw-w64）；
 * Windows 优先 msvc 目标，工具链缺失时回落 gnu。产物落
 *   <outDir>/HmReader.<binaryHash 前 16 位>.exe + current.json
 * 清单字段 file / sourceHash / buildHash / binaryHash；file 恒匹配 ^HmReader\.[a-f0-9]{16}\.exe$
 * 且前 16 位等于 binaryHash 前 16 位。
 *
 * 现状（REVIEW §3.1）：应用本体已改用进程内内存读取（`hm-app::memory`），不再 spawn HmReader，
 * 安装包也不带它；`current.json` 在仓库内没有消费者（原消费者 `memoryReader.resolveSidecarManifest` /
 * `tryBuildSidecar` 已归档到 `archive/electron-ts:src/main/memoryReader.ts`）。本脚本保留给
 * 外部工具与 windows-verify 的真机证据产物：清单格式不变，便于按哈希核对拿到的是哪一版。
 *
 * 用法：node scripts/build-sidecar.mjs [--out-dir build/sidecar-dist] [--target <triple>]
 * 环境变量 HEARTHMATE_CARGO_JOBS=<n> 可限制 cargo 并行度（低配开发机用）。
 */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const crateDir = path.join(projectRoot, 'crates', 'hm-memory');
const ARTIFACT_RE = /^HmReader\.[a-f0-9]{16}\.exe$/;

function fail(message) {
  console.error(`[build-sidecar] ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  const out = { outDir: path.join('build', 'sidecar-dist'), target: '' };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--out-dir' || arg === '--out') {
      const value = argv[++i];
      if (!value) fail(`${arg} 需要一个目录参数`);
      out.outDir = value;
    } else if (arg === '--target') {
      const value = argv[++i];
      if (!value) fail('--target 需要一个 triple 参数');
      out.target = value;
    } else {
      fail(`未知参数：${arg}`);
    }
  }
  return out;
}

/** 输出参数若是 .exe 路径，只取其目录。 */
function resolveOutDir(raw) {
  const abs = path.isAbsolute(raw) ? raw : path.join(projectRoot, raw);
  return path.extname(abs).toLowerCase() === '.exe' ? path.dirname(abs) : abs;
}

function sha256(buf) {
  return createHash('sha256').update(buf).digest('hex');
}

/**
 * 源码指纹：crate 的全部输入（Cargo.toml/lock、src/**、offsets/**）按路径排序后串联。
 * 旧清单里这一项是 HmReader.cs 的 sha256，语义相同——用于判断产物是否需要重编。
 */
function sourceHash() {
  const files = [];
  const walk = (dir) => {
    for (const entry of fs
      .readdirSync(dir, { withFileTypes: true })
      .sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === 'target') continue;
        walk(full);
      } else if (entry.isFile()) {
        files.push(full);
      }
    }
  };
  for (const rel of ['Cargo.toml', 'Cargo.lock']) {
    const full = path.join(crateDir, rel);
    if (fs.existsSync(full)) files.push(full);
  }
  for (const rel of ['src', 'offsets']) {
    const full = path.join(crateDir, rel);
    if (fs.existsSync(full)) walk(full);
  }
  const hash = createHash('sha256');
  for (const file of files.sort()) {
    hash.update(path.relative(crateDir, file).replace(/\\/g, '/'));
    hash.update('\0');
    hash.update(fs.readFileSync(file));
    hash.update('\0');
  }
  return hash.digest('hex');
}

/**
 * 产物所在的目标目录。crate 自 2026-09-19 起是 Cargo 工作区成员，产物不再落
 * `<crate>/target/`，而是工作区根的 `target/`——且 `CARGO_TARGET_DIR` 可以把它挪到
 * 仓库外（本仓库的开发机就这么用，多个 worktree 共用依赖产物）。
 * 与其在这里重猜规则，不如直接问 cargo。
 */
function targetDir() {
  const res = spawnSync(
    'cargo',
    [
      'metadata',
      '--format-version',
      '1',
      '--no-deps',
      '--manifest-path',
      path.join(crateDir, 'Cargo.toml'),
    ],
    { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 },
  );
  if (res.error || res.status !== 0) return null;
  try {
    const meta = JSON.parse(String(res.stdout || '{}'));
    return typeof meta.target_directory === 'string' ? meta.target_directory : null;
  } catch {
    return null;
  }
}

function cargoVersion() {
  const res = spawnSync('cargo', ['--version'], { encoding: 'utf8' });
  if (res.error || res.status !== 0) return null;
  return String(res.stdout || '').trim();
}

function runCargo(target) {
  const args = [
    'build',
    '--release',
    // 只构建侧车这一个成员：工作区里的 hm-app 需要 dist/renderer 才能编译，
    // 而 `npm run build:sidecar` 不该被它牵连。
    '-p',
    'hm-memory',
    '--bin',
    'HmReader',
    '--target',
    target,
    '--manifest-path',
    path.join(crateDir, 'Cargo.toml'),
  ];
  const jobs = process.env.HEARTHMATE_CARGO_JOBS;
  if (jobs && /^\d+$/.test(jobs)) args.push('-j', jobs);
  // 编辑器终端注入的 ELECTRON_RUN_AS_NODE 对 cargo 无害，但保持与其它脚本同口径剥离
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  const res = spawnSync('cargo', args, { cwd: crateDir, stdio: 'inherit', env });
  if (res.error) return { ok: false, reason: res.error.message };
  if (res.status !== 0) return { ok: false, reason: `cargo exit ${res.status}` };
  return { ok: true };
}

/** 目标优先级：显式 --target > Windows 上 msvc→gnu > 其它平台交叉编译 gnu。 */
function targetCandidates(explicit) {
  if (explicit) return [explicit];
  return process.platform === 'win32'
    ? ['x86_64-pc-windows-msvc', 'x86_64-pc-windows-gnu']
    : ['x86_64-pc-windows-gnu'];
}

function publish(outDir, exePath, hashes) {
  fs.mkdirSync(outDir, { recursive: true });
  const bytes = fs.readFileSync(exePath);
  const binaryHash = sha256(bytes);
  const name = `HmReader.${binaryHash.slice(0, 16)}.exe`;
  // 产物名必须同时被打包 glob（HmReader.*.exe）与主进程 manifest 校验接受
  if (!ARTIFACT_RE.test(name)) fail(`unexpected sidecar artifact name: ${name}`);
  const artifact = path.join(outDir, name);
  if (fs.existsSync(artifact)) {
    if (sha256(fs.readFileSync(artifact)) !== binaryHash) {
      fail(`sidecar artifact hash-prefix collision: ${artifact}`);
    }
  } else {
    const tmp = path.join(outDir, `.HmReader.${process.pid}.${Date.now().toString(16)}.tmp.exe`);
    fs.writeFileSync(tmp, bytes);
    fs.renameSync(tmp, artifact);
  }

  const manifest = {
    file: name,
    sourceHash: hashes.sourceHash,
    buildHash: hashes.buildHash,
    binaryHash,
  };
  const manifestTmp = path.join(outDir, `.current.${process.pid}.${Date.now().toString(16)}.tmp`);
  fs.writeFileSync(manifestTmp, JSON.stringify(manifest), 'utf8');
  fs.renameSync(manifestTmp, path.join(outDir, 'current.json'));

  // 旧不可变产物可在未被进程占用时清理；被占用（侧车正在运行）不影响新版本发布
  for (const entry of fs.readdirSync(outDir)) {
    if (entry === name || !ARTIFACT_RE.test(entry)) continue;
    try {
      fs.rmSync(path.join(outDir, entry), { force: true });
    } catch {
      /* 被占用就留着，下次再清 */
    }
  }
  return { artifact, binaryHash };
}

const args = parseArgs(process.argv.slice(2));
const outDir = resolveOutDir(args.outDir);
const cargo = cargoVersion();
if (!cargo) {
  fail('未找到 cargo，无法构建 Rust 侧车（安装 rustup 后重试：https://rustup.rs）');
}

const src = sourceHash();
let built = null;
const failures = [];
for (const target of targetCandidates(args.target)) {
  const res = runCargo(target);
  if (res.ok) {
    built = target;
    break;
  }
  failures.push(`${target}: ${res.reason}`);
  console.warn(`[build-sidecar] ${target} 构建失败（${res.reason}），尝试下一个目标`);
}
if (!built) fail(`cargo 构建失败：${failures.join('；')}`);

const target = targetDir();
if (!target) fail('cargo metadata 读不出 target_directory，无法定位产物');
const exePath = path.join(target, built, 'release', 'HmReader.exe');
if (!fs.existsSync(exePath)) fail(`cargo 未产出预期文件：${exePath}`);

// 构建配方指纹：源码 + 工具链 + 目标 + profile，任一变化都应重新发布
// 配方指纹的前缀保持 `sidecar-rs-v1`：crate 只是换了目录，构建配方没变，
// 改前缀会让所有已发布产物一次性判成过期而重编。
const buildHash = sha256(Buffer.from(`sidecar-rs-v1|${src}|${cargo}|${built}|release`, 'utf8'));
const { artifact, binaryHash } = publish(outDir, exePath, { sourceHash: src, buildHash });
console.log(`[build-sidecar] ${built} → ${artifact}`);
console.log(`[build-sidecar] sha256 ${binaryHash}`);
