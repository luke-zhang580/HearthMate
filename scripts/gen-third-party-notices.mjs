/**
 * 生成随安装包分发的第三方声明 `THIRD-PARTY-NOTICES.txt`（E1-12）。
 *
 *   npm run notices:third-party          # 重新生成（需要 cargo-about，见下；会联网取 clarify.git 的许可证原文）
 *   node scripts/gen-third-party-notices.mjs --check   # 核对：Cargo.lock 哈希 + Windows 依赖闭包（跑 cargo metadata）
 *
 * 为什么要有它：安装包（msi / nsis）以二进制形式分发 hm-app 链接进来的约 300 个 crate，
 * MIT「shall be included in all copies」、BSD「Redistributions in binary form must reproduce」、
 * Apache-2.0 §4、MPL-2.0 §3.2 都要求随二进制附上许可证与版权声明。
 *
 * 做法：
 *   1. `cargo about generate`（配置 `scripts/licenses/about.toml`：msvc 目标、只取运行期依赖、
 *      不列本仓库自己的 crate；crate 包里缺许可证文件或多份许可证拼在一个文件里的，
 *      用 `[<crate>.clarify]` 指到真实原文）按模板 `scripts/licenses/third-party-notices.hbs`
 *      输出 crate 部分；
 *   2. 前面拼上固定的文件头（含 Cargo.lock 外部包清单的 SHA-256，见 {@link lockHash}）与不以
 *      crate 形式引入的组件署名（unityspy、静态链接的 WebView2 Loader，见 {@link nonCrateNotices}）；
 *   3. 写盘前用 {@link noticesProblems} 自检一遍（带上 `cargo metadata` 的依赖闭包）：
 *      cargo-about 回退到 SPDX 模板（clarify 的校验和对不上、离线取不到 clarify.git）或列出的
 *      crate 与 {@link runtimeClosure} 推出的闭包不一致，都拒绝写盘；
 *   4. 输出不含时间戳，同一份 Cargo.lock 重跑结果逐字节相同。
 *
 * 门禁有两层（IR-G3-05）：
 *   - `scripts/verify-production-build.mjs`（`npm run build` 末步）与 `src/test/licenseNotices.test.ts`
 *     不调 cargo（ci.yml 的 TS 作业没有 Rust 工具链），只核对记录的 Cargo.lock 哈希与模板占位；
 *   - `--check`（`.github/workflows/rust.yml` 的 linux 作业跑）再调一次
 *     `cargo metadata --filter-platform x86_64-pc-windows-msvc`，按特性与目标重推 hm-app 实际链进
 *     Windows 二进制的外部 crate 集合，与声明里列出的逐个比对——只改特性、Cargo.lock 一行不变
 *     （例如给 reqwest 加 http3、生产依赖打开原本只有 dev 依赖才开的特性）也会红。
 *
 * cargo-about 安装：`cargo install cargo-about --locked --features cli`（0.9 起命令行入口在
 * `cli` feature 后面，不加只装库；本机装好的二进制在 /data/build/cargo-about-install/release，
 * 也已在 ~/.cargo/bin）。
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

/** 声明覆盖的目标：安装包只出 Windows x64（msvc）。about.toml 的 `targets` 与此一致。 */
export const NOTICES_TARGET = 'x86_64-pc-windows-msvc';

const LOCK_LINE_PREFIX = 'Cargo.lock external packages SHA-256: ';

/**
 * cargo-about 在 crate 没带对应许可证文件时回退到 SPDX 模板正文，模板里的这几处占位
 * （MIT 的 `<year> <copyright holders>`、BSD 的 `<year> <owner>`、ISC 模板写死的版权行）
 * 不是真实版权人，不满足 MIT / BSD / ISC「附上上述版权声明」的要求（IR-G3-04）。
 */
const TEMPLATE_PLACEHOLDERS = [
  '<year>',
  '<copyright holders>',
  '<owner>',
  'Internet Systems Consortium',
];

/**
 * Cargo.lock 里**外部包**（带 `source` 的 `[[package]]`：crates.io / git）的 `名字 版本 来源`
 * 排序后的 SHA-256。
 *
 * 只取外部包：工作区成员（本仓库的 hm-*，没有 `source`）之间的依赖连线改动——比如给某个 crate
 * 加一条 path 依赖或 dev 自依赖——不影响第三方声明，不该逼人重新生成；外部包的增删与升版
 * 一律算。按行解析，CRLF / LF 都认（Windows 检出的 core.autocrlf 不该让哈希变）。
 *
 * 这只是「Cargo.lock 里有没有这个包」：Cargo.lock 按全平台、全特性解析，只改特性（锁不变）
 * 看不出来。那一层由 {@link runtimeClosure}（`--check` / 生成时）负责，见文件头「门禁有两层」。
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
 * 许可证正文里像源码的行（IR2-B-10）：cargo-about 在 crate 包里认不出独立的许可证文件时（ring 的
 * ISC 部分、schemars_derive 拷来的 regex_syntax 片段），把**整个源文件**当成许可证正文抽出来——
 * 许可声明在文件头的注释里，后面跟着 C 头文件 / Rust 代码。这些模式在真正的许可证文本里不会出现。
 */
const SOURCE_CODE_LINE = [
  /^\s*#\s*(include|ifndef|ifdef|define|endif|pragma)\b/,
  /^\s*typedef\s+(struct|enum|union)\b/,
  /^\s*#!?\[[a-z_]+/,
  /^\s*(pub(\([a-z]+\))?\s+)?(fn|mod|struct|enum|trait|impl)\s+[A-Za-z_]\w*/,
  /^\s*(pub\s+)?use\s+[a-z_]\w*(::|;)/,
];

/** @param {string} line */
export function looksLikeSourceCode(line) {
  return SOURCE_CODE_LINE.some((re) => re.test(line));
}

/**
 * 「源文件头式」许可证正文只留许可声明（IR2-B-10）：正文里有像源码的行时，取第一段注释——`/* … *\/`
 * 取到第一个 `*\/`，`//` 取到第一行不是 `//` 的为止——其余（代码）截掉。没有代码行的正文原样返回。
 * @param {string} text 以换行结尾的正文
 */
export function trimSourceHeaderLicense(text) {
  const lines = text.split('\n');
  if (!lines.some(looksLikeSourceCode)) return text;
  const start = lines.findIndex((l) => /^\s*(\/\/|\/\*)/.test(l));
  if (start < 0) return text;
  const kept = [];
  if (/^\s*\/\*/.test(lines[start])) {
    for (let i = start; i < lines.length; i += 1) {
      kept.push(lines[i]);
      if (lines[i].includes('*/')) break;
    }
  } else {
    for (let i = start; i < lines.length && /^\s*\/\//.test(lines[i]); i += 1) kept.push(lines[i]);
  }
  return `${kept.join('\n')}\n`;
}

const NOTICE_SEPARATOR = '='.repeat(80);

/**
 * 对 cargo-about 输出的每个许可证组套 {@link trimSourceHeaderLicense}（组头「名称 / Used by: 列表」与组尾
 * 空行原样保留）。
 * @param {string} section 模板渲染出的 crate 部分
 */
export function trimSourceHeaderLicenses(section) {
  return section
    .split(`${NOTICE_SEPARATOR}\n`)
    .map((block) => {
      const m = /^([^\n]*\n\nUsed by:\n(?: {2}- [^\n]*\n)+\n)([\s\S]*)$/.exec(block);
      if (!m) return block;
      const text = m[2];
      const trailing = /\n*$/.exec(text)[0];
      const core = text.slice(0, text.length - trailing.length);
      const trimmed = trimSourceHeaderLicense(`${core}\n`);
      return trimmed === `${core}\n` ? block : `${m[1]}${trimmed.replace(/\n$/, '')}${trailing}`;
    })
    .join(`${NOTICE_SEPARATOR}\n`);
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
 * x86_64-pc-windows-msvc 的 cfg 取值。与 cargo-about 所用的 krates（cfg-expr 内置目标表）同口径：
 * 只认目标类谓词；`target_feature`、`feature = "..."`、`test`、自定义 `--cfg` 在选依赖时一律不成立。
 */
const TARGET_CFG = {
  target_arch: ['x86_64'],
  target_os: ['windows'],
  target_env: ['msvc'],
  target_family: ['windows'],
  target_vendor: ['pc'],
  target_pointer_width: ['64'],
  target_endian: ['little'],
  target_has_atomic: ['8', '16', '32', '64', 'ptr'],
  panic: ['unwind'],
};

/**
 * 依赖声明的 `target`（null / 目标三元组 / `cfg(...)` 表达式）在 {@link NOTICES_TARGET} 上是否成立。
 * @param {string | null} target
 * @returns {boolean}
 */
export function targetCfgMatches(target) {
  if (target === null) return true;
  if (!target.startsWith('cfg(')) return target === NOTICES_TARGET;
  const tokens = target.slice(4, -1).match(/"[^"]*"|[A-Za-z_][A-Za-z0-9_]*|[(),=]/g) ?? [];
  let i = 0;
  const expr = () => {
    const id = tokens[i++];
    if ((id === 'all' || id === 'any' || id === 'not') && tokens[i] === '(') {
      i++;
      const args = [];
      while (i < tokens.length && tokens[i] !== ')') {
        args.push(expr());
        if (tokens[i] === ',') i++;
      }
      i++;
      if (id === 'all') return args.every(Boolean);
      if (id === 'any') return args.some(Boolean);
      return !args[0];
    }
    if (tokens[i] === '=') {
      i++;
      const value = (tokens[i++] ?? '').slice(1, -1);
      return (Object.hasOwn(TARGET_CFG, id) ? TARGET_CFG[id] : []).includes(value);
    }
    // 裸标识符：`windows` / `unix` 是 target_family 的简写；其余（test、debug_assertions、
    // docsrs、tracing_unstable 等编译期 cfg）在依赖选择时不成立
    return TARGET_CFG.target_family.includes(id);
  };
  return expr();
}

/**
 * @typedef {{ name: string; kind: null | 'dev' | 'build'; rename: string | null; optional: boolean;
 *   uses_default_features: boolean; features: string[]; target: string | null }} MetaDep
 * @typedef {{ id: string; name: string; version: string; source: string | null;
 *   dependencies: MetaDep[]; features: Record<string, string[]> }} MetaPkg
 * @typedef {{ id: string; features: string[]; deps: { name: string; pkg: string;
 *   dep_kinds: { kind: null | 'dev' | 'build'; target: string | null }[] }[] }} MetaNode
 * @typedef {{ packages: MetaPkg[]; resolve: { root: string; nodes: MetaNode[] } }} CargoMetadata
 */

/**
 * 展开一个包在给定请求特性下启用的全部特性：返回被强引用启用的可选依赖（按 Cargo.toml 里的
 * 名字，即 rename ?? name）与传给各依赖的特性（`x/feat`、`x?/feat`）。
 * @param {MetaPkg} pkg
 * @param {Iterable<string>} requested
 */
function expandFeatures(pkg, requested) {
  const enabled = new Set();
  const enabledDeps = new Set();
  /** @type {Map<string, Set<string>>} */
  const depFeatures = new Map();
  const optional = new Set(
    pkg.dependencies.filter((d) => d.optional).map((d) => d.rename ?? d.name),
  );
  const stack = [...requested];
  while (stack.length) {
    const feature = stack.pop();
    if (enabled.has(feature)) continue;
    enabled.add(feature);
    const items = pkg.features[feature];
    if (!items) {
      // 老式隐式特性（与可选依赖同名、元数据没展开时）
      if (optional.has(feature)) enabledDeps.add(feature);
      continue;
    }
    for (const item of items) {
      if (item.startsWith('dep:')) {
        enabledDeps.add(item.slice(4));
        continue;
      }
      const slash = item.indexOf('/');
      if (slash < 0) {
        stack.push(item);
        continue;
      }
      // `x?/feat`：x 另外被启用时才给它加 feat，本身不启用 x；`x/feat`：启用可选依赖 x（与 cargo
      // 相同，同名特性若存在也一并打开）并给它加 feat
      const weak = item[slash - 1] === '?';
      const depName = item.slice(0, weak ? slash - 1 : slash);
      if (!weak && optional.has(depName)) {
        enabledDeps.add(depName);
        if (pkg.features[depName]) stack.push(depName);
      }
      let set = depFeatures.get(depName);
      if (!set) depFeatures.set(depName, (set = new Set()));
      set.add(item.slice(slash + 1));
    }
  }
  return { enabledDeps, depFeatures };
}

/**
 * hm-app 在 {@link NOTICES_TARGET} 上实际链进二进制的外部 crate（`名字 版本`，排序）。IR-G3-05。
 *
 * 输入是 `cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc` 的输出。
 * 它的 resolve 图只是上界：可选依赖不论特性开没开都连着边（reqwest→quinn 在 http3 没开时也在），
 * dev 依赖打开的特性被统一进来，`dep_kinds` 里还留着别的平台的条目（arboard→image 的 macOS 那条
 * 带 tiff）。所以这里从根（hm-app 及其 resolve 特性）出发，只走 normal 边、按每条依赖声明的
 * `target` 求值、按特性决定可选依赖开不开，把特性传播到定点——与 cargo-about（krates）列 crate
 * 的口径一致（生成时两者必须逐个相等，见 generate()）。构建依赖与 dev 依赖不进二进制，不走。
 * @param {CargoMetadata} metadata
 * @returns {string[]}
 */
export function runtimeClosure(metadata) {
  const pkgs = new Map(metadata.packages.map((p) => [p.id, p]));
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  const root = metadata.resolve.root;
  /** @type {Map<string, Set<string>>} */
  const requested = new Map();
  const queue = [];
  const request = (id, features) => {
    let set = requested.get(id);
    let grew = false;
    if (!set) {
      requested.set(id, (set = new Set()));
      grew = true;
    }
    for (const f of features) {
      if (!set.has(f)) {
        set.add(f);
        grew = true;
      }
    }
    if (grew) queue.push(id);
  };
  request(root, nodes.get(root)?.features ?? ['default']);
  while (queue.length) {
    const id = queue.pop();
    const pkg = pkgs.get(id);
    const node = nodes.get(id);
    if (!pkg || !node) continue;
    const { enabledDeps, depFeatures } = expandFeatures(pkg, requested.get(id));
    for (const edge of node.deps) {
      const target = pkgs.get(edge.pkg);
      if (!target) continue;
      for (const decl of pkg.dependencies) {
        if (decl.kind !== null || decl.name !== target.name) continue;
        if (decl.rename && decl.rename.replaceAll('-', '_') !== edge.name) continue;
        // 同名依赖在不同平台段声明了多次时，按 dep_kinds 对上是哪一条
        if (!edge.dep_kinds.some((k) => k.kind === null && k.target === decl.target)) continue;
        if (!targetCfgMatches(decl.target)) continue;
        const key = decl.rename ?? decl.name;
        if (decl.optional && !enabledDeps.has(key)) continue;
        request(edge.pkg, [
          ...decl.features,
          ...(decl.uses_default_features ? ['default'] : []),
          ...(depFeatures.get(key) ?? []),
        ]);
      }
    }
  }
  return [...requested.keys()]
    .map((id) => pkgs.get(id))
    .filter((p) => p && p.source)
    .map((p) => `${p.name} ${p.version}`)
    .sort();
}

/**
 * 声明文件里 cargo-about 列出的 crate：每个许可证组「Used by:」下面紧跟的 `  - 名字 版本` 行，去重。
 * 只认「Used by:」段——许可证正文里也有同样缩进的列表（aws-lc-sys 的 LICENSE 开头就有
 * `  - Brian Smith (Copyright 2016)`），不能按行首格式全文匹配。
 * @param {string} notices
 */
function listedCrates(notices) {
  const listed = new Set();
  let inUsedBy = false;
  for (const line of notices.replaceAll('\r\n', '\n').split('\n')) {
    if (line === 'Used by:') {
      inUsedBy = true;
      continue;
    }
    if (!inUsedBy) continue;
    const m = /^ {2}- (\S+) (\S+)/.exec(line);
    if (m) listed.add(`${m[1]} ${m[2]}`);
    else inUsedBy = false;
  }
  return listed;
}

/**
 * 核对声明文件（纯函数，verify-production-build、`--check`、生成自检与单测共用）。
 * @param {{ notices: string | null; cargoLock: string; metadata?: CargoMetadata }} input
 *   notices 为 null 表示文件不存在；metadata 是 `cargo metadata --filter-platform` 的输出，
 *   给了才核对 Windows 依赖闭包（IR-G3-05）
 * @returns {string[]} 问题清单，空数组即通过
 */
export function noticesProblems({ notices, cargoLock, metadata }) {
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
  const codeLines = notices.split(/\r?\n/).filter(looksLikeSourceCode);
  if (codeLines.length) {
    problems.push(
      `${THIRD_PARTY_NOTICES} 的许可证正文里夹着源码（${codeLines.length} 行，如「${codeLines[0].trim()}」）：` +
        'cargo-about 把整个源文件当成了许可证正文（IR2-B-10）；生成脚本的 trimSourceHeaderLicenses 应已截掉，' +
        `仍有残留说明注释形态没认出来；${regen}`,
    );
  }
  const placeholders = TEMPLATE_PLACEHOLDERS.filter((p) => notices.includes(p));
  if (placeholders.length) {
    problems.push(
      `${THIRD_PARTY_NOTICES} 里有 SPDX 模板占位（${placeholders.join('、')}）：cargo-about 没找到 crate 的` +
        '许可证原文、回退成了模板（IR-G3-04）；在 scripts/licenses/about.toml 给该 crate 写 ' +
        '[<crate>.clarify] 指向真实原文后重新生成',
    );
  }
  if (metadata) {
    const closure = runtimeClosure(metadata);
    const listed = listedCrates(notices);
    const missing = closure.filter((c) => !listed.has(c));
    const closureSet = new Set(closure);
    const stale = [...listed].filter((c) => !closureSet.has(c)).sort();
    if (missing.length) {
      problems.push(
        `${THIRD_PARTY_NOTICES} 缺 ${missing.length} 个会链进 Windows（${NOTICES_TARGET}）二进制的 crate` +
          `（依赖、特性或平台条件变过，Cargo.lock 不一定变）：${missing.join(', ')}；${regen}`,
      );
    }
    if (stale.length) {
      problems.push(
        `${THIRD_PARTY_NOTICES} 列了 ${stale.length} 个已不在 Windows 依赖闭包里的 crate：${stale.join(', ')}；${regen}`,
      );
    }
  }
  return problems;
}

/**
 * WebView2 Loader 的许可证原文：Microsoft.Web.WebView2 NuGet 包 1.0.3650.58 的 LICENSE.txt，逐字节
 * 存在 scripts/licenses 下（IR-G3-04）。webview2-com-sys 0.38.2（Cargo.lock）的 CHANGELOG 写明
 * 「update WebView2 SDK to 1.0.3650.58」，crate 里的 x64/WebView2LoaderStatic.lib 与该 NuGet 包
 * build/native/x64/WebView2LoaderStatic.lib 的 SHA-256 相同（0659b741…55ee）。升级 webview2-com-sys
 * 时按它 CHANGELOG 的 SDK 版本换这份文件与下面的版本号 / 校验和。
 */
const WEBVIEW2_SDK_VERSION = '1.0.3650.58';
const WEBVIEW2_LICENSE_FILE = `Microsoft.Web.WebView2-${WEBVIEW2_SDK_VERSION}-LICENSE.txt`;
const WEBVIEW2_LICENSE_SHA256 = '0af8f1b807512aae39c2ac1aa4d0cae65cabecb6fd554b8439a5162a0d6eca55';

/** 按声明文件的排版给多行文本加三格缩进（空行保持为空）。 */
const indent = (text) =>
  text
    .replaceAll('\r\n', '\n')
    .trimEnd()
    .split('\n')
    .map((line) => (line ? `   ${line}` : ''))
    .join('\n');

/** 不以 crate 形式进依赖图、但代码或算法来自第三方、或以预编译二进制静态链接的组件。 */
function nonCrateNotices() {
  const licensePath = path.join(projectRoot, 'scripts', 'licenses', WEBVIEW2_LICENSE_FILE);
  const webview2License = readFileSync(licensePath, 'utf8').replaceAll('\r\n', '\n');
  const digest = createHash('sha256').update(webview2License, 'utf8').digest('hex');
  if (digest !== WEBVIEW2_LICENSE_SHA256) {
    throw new Error(
      `${WEBVIEW2_LICENSE_FILE} 的 SHA-256 是 ${digest}，不是 NuGet 包原文的 ${WEBVIEW2_LICENSE_SHA256}` +
        '（许可证原文不得手改；换版本时连同常量一起换）',
    );
  }
  return `================================================================================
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

3. Microsoft Edge WebView2 Loader (WebView2LoaderStatic.lib) — https://aka.ms/webview2
   Microsoft.Web.WebView2 NuGet package ${WEBVIEW2_SDK_VERSION}
   (https://www.nuget.org/packages/Microsoft.Web.WebView2/${WEBVIEW2_SDK_VERSION})
   随 crate webview2-com-sys 附带的预编译静态库（与上述 NuGet 包 build/native/x64 下的同名文件
   逐字节相同），在 msvc 目标下经 #[link(name = "WebView2LoaderStatic", kind = "static")] 静态链接进
   hearthmate.exe（tauri-runtime-wry 的 Windows 后端依赖），不以源码 crate 形式引入；crate 本身的
   MIT 许可见下方 Rust crates 部分。以下为该 NuGet 包 LICENSE.txt 原文。
   A precompiled static library shipped inside the webview2-com-sys crate (byte-identical to the
   file of the same name under build/native/x64 in the NuGet package above) and statically linked
   into hearthmate.exe on the msvc target; the crate's own MIT license is listed under "Rust
   crates" below. The verbatim LICENSE.txt of that NuGet package follows.

${indent(webview2License)}

`;
}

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
  // IR2-B-10：源文件头式的许可证正文只留许可声明，截掉夹带的代码
  const body = trimSourceHeaderLicenses(crateSection.replaceAll('\r\n', '\n'))
    .replace(/^\n+/, '')
    .trimEnd();
  return `${header}${nonCrateNotices()}================================================================================
Rust crates
${body}
`;
}

/**
 * `cargo metadata --filter-platform <msvc>`（不编译，只读 Cargo.toml / Cargo.lock 与已下载的
 * crate 清单；CI 冷缓存时会按锁下载 crate 源码包）。
 * @returns {CargoMetadata}
 */
function cargoMetadata() {
  const out = execFileSync(
    'cargo',
    [
      'metadata',
      '--format-version',
      '1',
      '--locked',
      '--filter-platform',
      NOTICES_TARGET,
      '--manifest-path',
      path.join(projectRoot, 'crates', 'hm-app', 'Cargo.toml'),
    ],
    {
      cwd: projectRoot,
      encoding: 'utf8',
      maxBuffer: 256 * 1024 * 1024,
      stdio: ['ignore', 'pipe', 'inherit'],
    },
  );
  return JSON.parse(out);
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
    // 写盘前自检：模板占位（clarify 没生效会静默回退）与 cargo-about 列出的 crate 必须等于
    // runtimeClosure 推出的闭包——两边口径一旦分叉，`--check` 就会误报或漏报，这里先拦住
    const problems = noticesProblems({ notices: text, cargoLock, metadata: cargoMetadata() });
    if (problems.length) {
      for (const p of problems) console.error(p);
      console.error(`${THIRD_PARTY_NOTICES} 未写入（上面的问题先解决）`);
      process.exit(1);
    }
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
    metadata: cargoMetadata(),
  });
  if (problems.length) {
    for (const p of problems) console.error(p);
    process.exit(1);
  }
  console.log(
    `${THIRD_PARTY_NOTICES} is in sync with Cargo.lock and the ${NOTICES_TARGET} runtime dependency closure`,
  );
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  if (process.argv.includes('--check')) check();
  else generate();
}
