/**
 * 版本号三方一致（EN-11）：package.json == Cargo 工作区（`[workspace.package] version`）
 * == crates/hm-app/tauri.conf.json；发版时再加一条 tag == 三者。
 *
 * 三处各写一份是历史形态（TS 时代 package.json 是唯一来源，Rust 重构后 Cargo 与 Tauri 各有
 * 一份）。选「保留三份 + 锁死一致」而不是删掉 tauri.conf 的 version 让它回落 Cargo：改动最小，
 * 且安装包文件名 / 安装器里显示的版本（Tauri 读 tauri.conf）与 `env!("CARGO_PKG_VERSION")`
 *（启动日志、更新检查的当前版本）不会因为回落规则的细节而分叉。
 *
 * 另锁 Cargo.lock 里工作区成员 crate 的版本：它们都 `version.workspace = true`，
 * lock 没重算时 `cargo build --locked` 才会报错，这里提前给出可读原因。
 *
 * E1-03：版本号本身还要是 MSI（WiX）收的形状（x.y.z 或 x.y.z-N，见 msiVersionProblem）——
 * `1.0.0-rc.1` 这类字母预发行原先能过断言，要到 windows 出包的 msi 步骤才报错。
 *
 * 用法：
 *   node scripts/check-versions.mjs              # 三方一致（verify-production-build 也会调）
 *   node scripts/check-versions.mjs --tag v0.9.0 # 发版：tag 去掉前缀 v 后也必须相等
 *
 * 退出码：0 = 一致；1 = 有不一致（逐条打印）。
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

/** Cargo.toml 的 `[workspace.package]` 段里的 `version = "x"`；读不到返回 null。 */
export function cargoWorkspaceVersion(cargoToml) {
  const lines = cargoToml.split(/\r?\n/);
  let inSection = false;
  for (const line of lines) {
    const header = line.match(/^\s*\[([^\]]+)\]\s*(#.*)?$/);
    if (header) {
      inSection = header[1].trim() === 'workspace.package';
      continue;
    }
    if (!inSection) continue;
    const m = line.match(/^\s*version\s*=\s*"([^"]+)"/);
    if (m) return m[1];
  }
  return null;
}

/** Cargo.lock 里名字以 `hm-` 起头的包（工作区成员）→ 版本。 */
export function cargoLockMemberVersions(cargoLock) {
  const out = new Map();
  // Windows 检出可能是 CRLF（autocrlf），先归一再切块
  for (const block of cargoLock.replace(/\r\n/g, '\n').split(/\n\[\[package\]\]\n/)) {
    const name = block.match(/^name = "([^"]+)"/m)?.[1];
    const version = block.match(/^version = "([^"]+)"/m)?.[1];
    // 工作区成员没有 source 行（来自注册表 / git 的依赖才有）
    if (name?.startsWith('hm-') && version && !/^source = /m.test(block)) out.set(name, version);
  }
  return out;
}

/**
 * MSI（WiX）收不收这个版本号（E1-03）：与 tauri-bundler `bundle/windows/msi/mod.rs` 的
 * `convert_version` + `validate_wix_version` 同口径——semver（不收前导零），major / minor ≤ 255、
 * patch ≤ 65535，预发行段只能是**一段纯数字**且 ≤ 65535（`1.2.3-4` 转成 `1.2.3.4`）。构建元数据
 * （`+…`）bundler 虽收纯数字，NSIS 那边会静默丢弃（VIProductVersion 回落 .0），这里一并不收。
 *
 * 返回 null = 可用；否则返回原因（含「MSI」字样）。
 */
export function msiVersionProblem(version) {
  const m = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(0|[1-9]\d*))?$/.exec(version);
  if (!m) {
    return 'MSI（WiX）只收 x.y.z 或 x.y.z-N（N 为不带前导零的纯数字），不收 rc / beta 等字母预发行与 +构建元数据';
  }
  const [major, minor, patch] = m.slice(1, 4).map(Number);
  const pre = m[4] === undefined ? null : Number(m[4]);
  if (major > 255) return `MSI（WiX）要求主版本 ≤ 255，实为 ${major}`;
  if (minor > 255) return `MSI（WiX）要求次版本 ≤ 255，实为 ${minor}`;
  if (patch > 65535) return `MSI（WiX）要求修订号 ≤ 65535，实为 ${patch}`;
  if (pre !== null && pre > 65535) return `MSI（WiX）要求预发行号 ≤ 65535，实为 ${pre}`;
  return null;
}

/**
 * 纯函数：给定各文件文本（与可选 tag），返回不一致清单（空 = 一致）。
 * 版本号本身还要过 MSI 口径（msiVersionProblem）：tauri.conf 与 package.json 一致，rust.yml package 作业出 msi
 * 时用的就是它——不收的版本在这里（npm run build 末步 / 发版第一步）先红，而不是编译 20 多分钟后。
 *
 * @param {{ packageJson: string, cargoToml: string, cargoLock: string, tauriConf: string, tag?: string }} src
 */
export function versionMismatches(src) {
  const problems = [];
  const pkg = JSON.parse(src.packageJson).version;
  const cargo = cargoWorkspaceVersion(src.cargoToml);
  const tauri = JSON.parse(src.tauriConf).version;
  if (!pkg) problems.push('package.json 没有 version');
  if (!cargo) problems.push('Cargo.toml 的 [workspace.package] 没有 version');
  if (!tauri) problems.push('crates/hm-app/tauri.conf.json 没有 version');
  if (pkg && cargo && pkg !== cargo) {
    problems.push(`package.json ${pkg} ≠ Cargo.toml [workspace.package] ${cargo}`);
  }
  if (pkg && tauri && pkg !== tauri) {
    problems.push(`package.json ${pkg} ≠ crates/hm-app/tauri.conf.json ${tauri}`);
  }
  const pkgMsi = pkg ? msiVersionProblem(pkg) : null;
  if (pkgMsi) problems.push(`package.json ${pkg}：${pkgMsi}`);
  const members = cargoLockMemberVersions(src.cargoLock);
  if (members.size === 0) problems.push('Cargo.lock 里找不到任何 hm-* 工作区成员');
  for (const [name, v] of members) {
    if (cargo && v !== cargo) {
      problems.push(`Cargo.lock 的 ${name} ${v} ≠ 工作区 ${cargo}（改版本后要重算 lock）`);
    }
  }
  if (src.tag !== undefined) {
    const tagVersion = src.tag.replace(/^refs\/tags\//, '').replace(/^v/, '');
    if (!/^\d+\.\d+\.\d+([-+].+)?$/.test(tagVersion)) {
      problems.push(`tag ${src.tag} 不是 v<semver>`);
    } else if (msiVersionProblem(tagVersion)) {
      problems.push(`tag ${src.tag}：${msiVersionProblem(tagVersion)}`);
    } else if (pkg && tagVersion !== pkg) {
      problems.push(`tag ${src.tag} ≠ package.json ${pkg}`);
    }
  }
  return problems;
}

/** 从仓库读四份文件。 */
export function readVersionSources(root = projectRoot) {
  const read = (rel) => readFileSync(path.join(root, rel), 'utf8');
  return {
    packageJson: read('package.json'),
    cargoToml: read('Cargo.toml'),
    cargoLock: read('Cargo.lock'),
    tauriConf: read('crates/hm-app/tauri.conf.json'),
  };
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const argv = process.argv.slice(2);
  const tagAt = argv.indexOf('--tag');
  const tag = tagAt >= 0 ? argv[tagAt + 1] : undefined;
  if (tagAt >= 0 && !tag) {
    console.error('[check-versions] --tag 缺参数');
    process.exit(1);
  }
  const problems = versionMismatches({ ...readVersionSources(), tag });
  if (problems.length) {
    for (const p of problems) console.error(`[check-versions] ${p}`);
    process.exit(1);
  }
  const version = JSON.parse(readVersionSources().packageJson).version;
  console.log(
    `[check-versions] 一致：${version}（package.json / Cargo 工作区 / tauri.conf${tag ? ` / tag ${tag}` : ''}）`,
  );
}
