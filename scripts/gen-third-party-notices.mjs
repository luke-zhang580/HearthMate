/**
 * 生成随安装包分发的第三方声明 `THIRD-PARTY-NOTICES.txt`（E1-12）。
 *
 *   npm run notices:third-party          # 重新生成（需要 cargo-about，见下）
 *   node scripts/gen-third-party-notices.mjs --check   # 只核对与 Cargo.lock 是否同步
 *
 * 为什么要有它：安装包（msi / nsis）以二进制形式分发 hm-app 链接进来的约 300 个 crate，
 * MIT「shall be included in all copies」、BSD「Redistributions in binary form must reproduce」、
 * Apache-2.0 §4、MPL-2.0 §3.2 都要求随二进制附上许可证与版权声明。
 *
 * 做法：
 *   1. `cargo about generate`（配置 `scripts/licenses/about.toml`：msvc 目标、只取运行期依赖、
 *      不列本仓库自己的 crate）按模板 `scripts/licenses/third-party-notices.hbs` 输出 crate 部分；
 *   2. 前面拼上固定的文件头（含 Cargo.lock 外部包清单的 SHA-256，见 {@link lockHash}）与不以
 *      crate 形式引入的组件署名
 *      （unityspy 等，见 NON_CRATE_NOTICES）；
 *   3. 输出不含时间戳，同一份 Cargo.lock 重跑结果逐字节相同。
 *
 * `scripts/verify-production-build.mjs`（`npm run build` 末步）用 {@link noticesProblems}
 * 断言文件存在、记录的哈希与当前 Cargo.lock 一致——外部依赖变了而没重新生成，构建即红。
 *
 * cargo-about 安装：`cargo install cargo-about --locked --features cli`（0.9 起命令行入口在
 * `cli` feature 后面，不加只装库）。
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

/** 仓库根下的声明文件名（也是安装包资源目录里的文件名）。 */
export const THIRD_PARTY_NOTICES = 'THIRD-PARTY-NOTICES.txt';

const LOCK_LINE_PREFIX = 'Cargo.lock external packages SHA-256: ';

/**
 * Cargo.lock 里**外部包**（带 `source` 的 `[[package]]`：crates.io / git）的 `名字 版本 来源`
 * 排序后的 SHA-256。
 *
 * 只取外部包：工作区成员（本仓库的 hm-*，没有 `source`）之间的依赖连线改动——比如给某个 crate
 * 加一条 path 依赖或 dev 自依赖——不影响第三方声明，不该逼人重新生成；外部包的增删与升版
 * 一律算。按行解析，CRLF / LF 都认（Windows 检出的 core.autocrlf 不该让哈希变）。
 *
 * IR-G3-05（已知盲区，未做）：这只是「Cargo.lock 里有没有这个包」，不是「Windows msvc 目标下
 * hm-app 实际会链进二进制的依赖闭包」。`cargo metadata` 按全平台、全特性解析 Cargo.lock，
 * 现有约 38 个已锁但按特性 / 平台裁剪掉的 crate（`image` 的 tiff 支持、`reqwest` 的 http3/quinn、
 * `ts-rs` 的 dev 特性等）不在声明里也不会被这个哈希盯上——只要谁给某个依赖加一个特性（不新增
 * / 删除 Cargo.lock 条目），这些 crate 就可能被链进 Windows 二进制，而这里的哈希不变、
 * `noticesProblems` 照样判「同步」。正确的口径应该是 `cargo metadata --filter-platform
 * x86_64-pc-windows-msvc` 算出的 hm-app normal 依赖闭包（或 CI 里 windows 作业直接跑
 * `cargo about generate` 与仓库文件 diff）。本轮没做：这需要在脚本里现场跑 `cargo metadata`，
 * 而这一轮改动的环境只允许只读脚本、不允许跑 cargo 子命令，写了也验证不了结果对不对，
 * 留给下一轮或专门跑得了 cargo 的环境处理。
 * @param {string} text
 */
export function lockHash(text) {
  const lines = [];
  for (const block of text
    .replaceAll('\r\n', '\n')
    .split(/^\[\[package\]\]$/m)
    .slice(1)) {
    const field = (key) => new RegExp(`^${key} = "([^"]*)"$`, 'm').exec(block)?.[1];
    const source = field('source');
    if (source) lines.push(`${field('name')} ${field('version')} ${source}`);
  }
  lines.sort();
  return createHash('sha256').update(lines.join('\n'), 'utf8').digest('hex');
}

/**
 * 从声明文件里取出生成时记录的 Cargo.lock 哈希；没有这一行返回 null。
 * @param {string} notices
 */
export function recordedLockHash(notices) {
  for (const line of notices.split(/\r?\n/)) {
    if (line.startsWith(LOCK_LINE_PREFIX)) return line.slice(LOCK_LINE_PREFIX.length).trim();
  }
  return null;
}

/**
 * 核对声明文件（纯函数，verify-production-build 与单测共用）。
 * @param {{ notices: string | null; cargoLock: string }} input notices 为 null 表示文件不存在
 * @returns {string[]} 问题清单，空数组即通过
 */
export function noticesProblems({ notices, cargoLock }) {
  const regen =
    '重新生成：npm run notices:third-party（需 cargo install cargo-about --locked --features cli）';
  if (notices === null)
    return [`缺 ${THIRD_PARTY_NOTICES}（安装包必须附第三方许可证声明，E1-12）；${regen}`];
  const problems = [];
  const recorded = recordedLockHash(notices);
  if (!recorded)
    problems.push(`${THIRD_PARTY_NOTICES} 缺「${LOCK_LINE_PREFIX.trim()}」一行；${regen}`);
  else if (recorded !== lockHash(cargoLock)) {
    problems.push(`${THIRD_PARTY_NOTICES} 与当前 Cargo.lock 不同步（外部依赖变过）；${regen}`);
  }
  // 最低限度的内容检查：真的列了 crate 与许可证正文，而不是空壳
  if (!/^\s+- \S+ \d+\.\d+/m.test(notices))
    problems.push(`${THIRD_PARTY_NOTICES} 里没有任何 crate 条目`);
  if (!notices.includes('Permission is hereby granted')) {
    problems.push(`${THIRD_PARTY_NOTICES} 里没有 MIT 许可证正文`);
  }
  return problems;
}

/** 不以 crate 形式进依赖图、但代码或算法来自第三方的组件。 */
const NON_CRATE_NOTICES = `================================================================================
Components not pulled in as crates / 非 crate 形式引入的组件
================================================================================

1. unityspy — https://github.com/hackf5/unityspy
   crates/hm-memory 的 Mono 运行时结构读取（AssemblyImageFactory / MonoLibraryOffsets 的算法与
   偏移常量）按 unityspy 移植为 Rust。 The Mono structure walking in crates/hm-memory is a Rust
   port of unityspy's AssemblyImageFactory / MonoLibraryOffsets.

   MIT License

   Copyright (c) 2019 brian t

   Permission is hereby granted, free of charge, to any person obtaining a copy
   of this software and associated documentation files (the "Software"), to deal
   in the Software without restriction, including without limitation the rights
   to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
   copies of the Software, and to permit persons to whom the Software is
   furnished to do so, subject to the following conditions:

   The above copyright notice and this permission notice shall be included in all
   copies or substantial portions of the Software.

   THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
   IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
   FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
   AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
   LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
   OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
   SOFTWARE.

2. unity-spy-.net4.5 (Zero to Heroes / Firestone) — https://github.com/Zero-to-Heroes/unity-spy-.net4.5
   MIT License（仓库 LICENSE 未写版权人行 / the repository's LICENSE has no copyright line）。
   crates/hm-memory 读取竞技场三选一与牌集时参考了其 HearthstoneLib 的 ArenaInfoReader 所用的
   游戏对象字段路径（如 DraftDisplay.m_choices、DraftManager.m_draftDeck.m_slots）与偏移表数值；
   代码为独立的 Rust 实现，未逐行移植。 Field paths and offset values were consulted; the code is an
   independent Rust implementation.

   Firestone 应用本体（https://github.com/Zero-to-Heroes/firestone）没有开源许可证，本程序未包含其
   代码。随包数据与在线统计的授权状态见 NOTICE。 No code from the Firestone application itself is
   included; see NOTICE for the status of bundled data and online statistics.

3. Microsoft Edge WebView2 Runtime Loader (WebView2LoaderStatic.lib) — https://aka.ms/webview2
   随 crate webview2-com-sys（Cargo.lock 记录的 crate 本身是 MIT）附带的预编译静态库，来自
   Microsoft.Web.WebView2 NuGet 包，静态链接进 hearthmate.exe（tauri-runtime-wry 的
   Windows 后端依赖），不是以源码 crate 形式引入。 A precompiled static library shipped inside
   the webview2-com-sys crate (the crate itself is MIT), sourced from the Microsoft.Web.WebView2
   NuGet package and statically linked into hearthmate.exe; not itself a source-form crate.

   IR-G3-04：本仓库离线环境未接入网络，无法核对 NuGet 包 LICENSE.txt 的当前原文，这里不代填
   猜测的许可证文本（避免声明一份没有核对过的法律文件）。发行前必须人工从
   https://developer.microsoft.com/microsoft-edge/webview2/license/（或对应版本的 NuGet 包
   LICENSE.txt）取得原文替换本段，并把版权行按原文逐字抄录。
   This entry is a placeholder: the exact WebView2 SDK license text has not been verified against
   the NuGet package (no network access in this environment). Before any public release, replace
   this section with the verbatim license text and copyright notice from the source above.

`;

/** @param {string} crateSection cargo-about 的输出 */
function compose(crateSection, cargoLock) {
  const header = `HearthMate — Third-party notices / 第三方声明
================================================================================

HearthMate 自身的代码以 MIT 许可证发布（见 LICENSE）；卡牌数据、卡图与在线数据的
版权与授权状态见 NOTICE。本文件列出安装包内二进制链接的第三方 Rust crate（Windows
x86_64-pc-windows-msvc 目标的运行期依赖）及其许可证全文，以及不以 crate 形式引入的组件。

HearthMate's own code is MIT-licensed (see LICENSE). Copyright and licensing status of
card data, card images and online data are described in NOTICE. This file lists the
third-party Rust crates linked into the installed binary (runtime dependencies for the
x86_64-pc-windows-msvc target) with their full license texts, plus components that are
not pulled in as crates.

Generated by scripts/gen-third-party-notices.mjs (cargo-about); do not edit by hand.
${LOCK_LINE_PREFIX}${lockHash(cargoLock)}

`;
  const body = crateSection.replaceAll('\r\n', '\n').replace(/^\n+/, '').trimEnd();
  return `${header}${NON_CRATE_NOTICES}================================================================================
Rust crates
${body}
`;
}

function generate() {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'hm-notices-'));
  try {
    const out = path.join(tmp, 'crates.txt');
    execFileSync(
      'cargo',
      [
        'about',
        'generate',
        '--locked',
        '--fail',
        '-m',
        path.join(projectRoot, 'crates', 'hm-app', 'Cargo.toml'),
        '-c',
        path.join(projectRoot, 'scripts', 'licenses', 'about.toml'),
        '-o',
        out,
        path.join(projectRoot, 'scripts', 'licenses', 'third-party-notices.hbs'),
      ],
      { cwd: projectRoot, stdio: ['ignore', 'inherit', 'inherit'] },
    );
    const cargoLock = readFileSync(path.join(projectRoot, 'Cargo.lock'), 'utf8');
    const text = compose(readFileSync(out, 'utf8'), cargoLock);
    writeFileSync(path.join(projectRoot, THIRD_PARTY_NOTICES), text, 'utf8');
    console.log(`wrote ${THIRD_PARTY_NOTICES} (${text.length} bytes)`);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

function check() {
  const file = path.join(projectRoot, THIRD_PARTY_NOTICES);
  const problems = noticesProblems({
    notices: existsSync(file) ? readFileSync(file, 'utf8') : null,
    cargoLock: readFileSync(path.join(projectRoot, 'Cargo.lock'), 'utf8'),
  });
  if (problems.length) {
    for (const p of problems) console.error(p);
    process.exit(1);
  }
  console.log(`${THIRD_PARTY_NOTICES} is in sync with Cargo.lock`);
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  if (process.argv.includes('--check')) check();
  else generate();
}
