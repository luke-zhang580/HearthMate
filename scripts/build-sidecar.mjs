/**
 * 构建内存侧车（Rust，sidecar-rs/）并发布不可变产物。
 *
 * 跨平台：Linux/macOS 交叉编译 x86_64-pc-windows-gnu（本仓库开发机已装 mingw-w64）；
 * Windows 优先 msvc 目标，工具链缺失时回落 gnu。产物落
 *   <outDir>/HmReader.<binaryHash 前 16 位>.exe + current.json
 * 清单字段与旧 build-sidecar.ps1 完全一致（file / sourceHash / buildHash / binaryHash），
 * 主进程 memoryReader.resolveSidecarManifest 的校验逻辑不需要改动：
 *   file 必须匹配 ^HmReader\.[a-f0-9]{16}\.exe$ 且前 16 位等于 binaryHash 前 16 位。
 *
 * 用法：node scripts/build-sidecar.mjs [--out-dir build/sidecar-dist] [--target <triple>]
 * 环境变量 HEARTHMATE_CARGO_JOBS=<n> 可限制 cargo 并行度（低配开发机用）。
 */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  cargoTargetDir,
  installedRustTargets,
  readCargoVersion,
  resolveCargo,
  resolveSidecarExe,
  selectSidecarTargets,
  withCargoPath,
} from './lib/resolveCargo.mjs';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const crateDir = path.join(projectRoot, 'sidecar-rs');
const ARTIFACT_RE = /^HmReader\.[a-f0-9]{16}\.exe$/;

function fail(message) {
  console.error(`[build-sidecar] ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  const out = { outDir: path.join('build', 'sidecar-dist'), target: '' };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    // 兼容旧 PowerShell 调用风格（-OutputPath build\sidecar-dist）
    if (arg === '--out-dir' || arg === '--out' || arg === '-OutputPath') {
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

/** 旧脚本允许把 .exe 路径当输出参数传，这里同样只取其目录。 */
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

function cargoEnv() {
  const env = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  return withCargoPath(env);
}

function cargoVersion() {
  const found = readCargoVersion(cargoEnv());
  return found?.version ?? null;
}

function runCargo(target) {
  const cargo = resolveCargo(cargoEnv());
  if (!cargo) return { ok: false, reason: 'cargo not found' };
  const args = [
    'build',
    '--release',
    '--target',
    target,
    '--manifest-path',
    path.join(crateDir, 'Cargo.toml'),
  ];
  const jobs = process.env.HEARTHMATE_CARGO_JOBS;
  if (jobs && /^\d+$/.test(jobs)) args.push('-j', jobs);
  const res = spawnSync(cargo, args, { cwd: crateDir, stdio: 'inherit', env: cargoEnv() });
  if (res.error) return { ok: false, reason: res.error.message };
  if (res.status !== 0) return { ok: false, reason: `cargo exit ${res.status}` };
  return { ok: true };
}

/** 目标优先级：显式 --target > 本机已装目标 > Windows 上 msvc→gnu > 其它平台 gnu。 */
function targetCandidates(explicit) {
  return selectSidecarTargets(explicit, process.platform, installedRustTargets(cargoEnv()));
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

  // 旧不可变产物可在未被进程占用时清理；被占用（侧车正在运行）不影响新版本发布，
  // 但必须打出来，否则单实例下的旧 HmReader 会一直占着这个残缺 exe。
  for (const entry of fs.readdirSync(outDir)) {
    if (entry === name || !ARTIFACT_RE.test(entry)) continue;
    const stale = path.join(outDir, entry);
    try {
      fs.rmSync(stale, { force: true });
    } catch (err) {
      console.warn(
        `[build-sidecar] 无法删除旧产物 ${entry}（${err instanceof Error ? err.message : err}）；若应用已在运行，请在状态页点「重试」或退出后重开`,
      );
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

const targetDir = cargoTargetDir(cargoEnv(), crateDir);
const exePath = resolveSidecarExe(targetDir, built);
if (!exePath) {
  fail(`cargo 未产出预期文件：${path.join(targetDir, built, 'release', 'HmReader.exe')}`);
}

// 构建配方指纹：源码 + 工具链 + 目标 + profile，任一变化都应重新发布
const buildHash = sha256(Buffer.from(`sidecar-rs-v1|${src}|${cargo}|${built}|release`, 'utf8'));
const { artifact, binaryHash } = publish(outDir, exePath, { sourceHash: src, buildHash });
console.log(`[build-sidecar] ${built} → ${artifact}`);
console.log(`[build-sidecar] sha256 ${binaryHash}`);
