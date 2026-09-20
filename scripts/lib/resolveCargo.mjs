/**
 * 解析 rustup 默认布局下的 cargo，并把其 bin 目录补进 PATH。
 *
 * Cursor / VS Code 终端经常在 rustup 写入用户 PATH 之前就启动，或启动后未重开，
 * spawn('cargo') 会得到 ENOENT，sidecar-dev 因而误报「未找到 Rust 工具链」。
 * 显式覆盖：HEARTHMATE_CARGO 或 CARGO（必须是已存在的可执行文件）。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

function cargoFileName() {
  return process.platform === 'win32' ? 'cargo.exe' : 'cargo';
}

function isFile(p) {
  try {
    return fs.statSync(p).isFile();
  } catch {
    return false;
  }
}

function cargoHome(env = process.env) {
  return env.CARGO_HOME || path.join(os.homedir(), '.cargo');
}

/** rustup 默认 cargo 路径，以及 HEARTHMATE_CARGO / CARGO 显式覆盖。找不到返回 null。 */
export function resolveCargo(env = process.env) {
  const name = cargoFileName();
  for (const p of [env.HEARTHMATE_CARGO, env.CARGO]) {
    if (p && isFile(p)) return p;
  }
  const fromHome = path.join(cargoHome(env), 'bin', name);
  if (isFile(fromHome)) return fromHome;
  const pathDirs = String(env.PATH || env.Path || '').split(path.delimiter);
  for (const dir of pathDirs) {
    if (!dir) continue;
    const candidate = path.join(dir, name);
    if (isFile(candidate)) return candidate;
  }
  return null;
}

/**
 * 把 rustup 的 cargo bin 插到 PATH 最前，给子进程（build-sidecar / cargo）用。
 * 不覆盖调用方已经剥离过的 env（例如 ELECTRON_RUN_AS_NODE）。
 */
export function withCargoPath(env = process.env) {
  const next = { ...env };
  const bin = path.join(cargoHome(next), 'bin');
  const current = String(next.PATH || next.Path || '');
  const parts = current.split(path.delimiter).filter(Boolean);
  if (!parts.some((p) => path.resolve(p) === path.resolve(bin))) {
    next.PATH = [bin, ...parts].join(path.delimiter);
    if (process.platform === 'win32') next.Path = next.PATH;
  }
  return next;
}

export function readCargoVersion(env = process.env) {
  const cargo = resolveCargo(env);
  if (!cargo) return null;
  const res = spawnSync(cargo, ['--version'], { encoding: 'utf8', env: withCargoPath(env) });
  if (res.error || res.status !== 0) return null;
  return { path: cargo, version: String(res.stdout || '').trim() };
}

/** rustup target list --installed；查不到时返回 null，调用方回落默认优先级。 */
export function installedRustTargets(env = process.env) {
  const cargo = resolveCargo(env);
  if (!cargo) return null;
  const rustupName = process.platform === 'win32' ? 'rustup.exe' : 'rustup';
  const rustup = path.join(path.dirname(cargo), rustupName);
  if (!isFile(rustup)) return null;
  const res = spawnSync(rustup, ['target', 'list', '--installed'], {
    encoding: 'utf8',
    env: withCargoPath(env),
  });
  if (res.error || res.status !== 0) return null;
  const lines = String(res.stdout || '')
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
  return lines.length ? lines : null;
}

/**
 * 侧车目标优先级：显式 --target > Windows 上已安装的 msvc→gnu > 默认 msvc→gnu。
 * 本机没有 MSVC 时只装了 windows-gnu，不应先空跑一遍 msvc 再回落。
 */
export function selectSidecarTargets(explicit, platform, installed) {
  if (explicit) return [explicit];
  const preferred =
    platform === 'win32'
      ? ['x86_64-pc-windows-msvc', 'x86_64-pc-windows-gnu']
      : ['x86_64-pc-windows-gnu'];
  if (!installed?.length) return preferred;
  const hit = preferred.filter((t) => installed.includes(t));
  return hit.length ? hit : preferred;
}

/**
 * cargo 产物根。Cursor 代理终端会注入 CARGO_TARGET_DIR 指到沙箱缓存，
 * 若构建脚本仍写死 crate/target，就会出现「编译成功但找不到 HmReader.exe」。
 */
export function cargoTargetDir(env, crateDir) {
  const fromEnv = env?.CARGO_TARGET_DIR;
  if (typeof fromEnv === 'string' && fromEnv.trim()) return path.resolve(fromEnv);
  return path.join(crateDir, 'target');
}

/** `--target <triple>` 时产物在 target/<triple>/release/；与 host 相同时偶尔也落 target/release/。 */
export function resolveSidecarExe(targetDir, target) {
  const names = ['HmReader.exe', 'HmReader'];
  const dirs = [path.join(targetDir, target, 'release'), path.join(targetDir, 'release')];
  for (const dir of dirs) {
    for (const name of names) {
      const p = path.join(dir, name);
      if (isFile(p)) return p;
    }
  }
  return null;
}
