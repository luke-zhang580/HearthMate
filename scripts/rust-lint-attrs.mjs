/**
 * Rust 源码的 lint 级别属性守卫（IR-G2-04-r1）：扫 `crates/**\/*.rs` 与 `xtask/**\/*.rs`（r13-xtask ②），找出
 *   - `allow(…)`：外层 `#[allow]`、内层 `#![allow]`、`#[cfg_attr(…, allow(…))]` 一律不许；
 *   - 缺 `reason = "…"` 的 `expect(…)`；
 * 并数 `clippy::cognitive_complexity` 的 `#[expect]` 豁免站点（复杂度门禁基线，只降不升）。
 *
 * 工作区已开 clippy 的 `allow_attributes` / `allow_attributes_without_reason`（Cargo.toml
 * `[workspace.lints.clippy]`，门禁 `-D warnings`），这里再补一道，因为：
 *   1. clippy 只看得到本次编译目标上生效的 cfg 分支——门禁只跑 linux-gnu 与 windows-gnu 交叉两道，
 *      `cfg(target_os = "macos")` 一类分支里的 `#[allow]` 两道都看不见；
 *   2. `allow_attributes` 只管外层 `#[allow]`，内层 `#![allow(…, reason = …)]` 它不报；
 *   3. 有人把 Cargo.toml 里那两条 lint 删掉或改成 allow，clippy 就整体失声——
 *      `src/test/rustLintAttrs.test.ts` 同时锁住那两行与各成员 crate 的 `[lints] workspace = true`。
 *
 * 用法：node scripts/rust-lint-attrs.mjs   有违例 → 逐条打印并 exit 1。
 * 也可被 import（src/test/rustLintAttrs.test.ts）；模块加载本身不扫描。
 */
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const projectRoot = fileURLToPath(new URL('..', import.meta.url));

/**
 * 全工作区 `clippy::cognitive_complexity` 豁免站点的上限（`power.rs` 的 `handle_power` 与 `apply_tag`）。
 * 与 Cargo.toml 注释、`hm-core::log::power::tests::cognitive_complexity_expect_sites_do_not_grow_silently`
 * 的上限一起改。
 */
export const COGNITIVE_COMPLEXITY_SITE_CAP = 2;

/**
 * lint 属性守卫扫的目录（相对仓库根）。r13-xtask ②：`xtask/` 是工作区成员（根 Cargo.toml `members`），
 * 此前本守卫只扫 `crates/`，xtask 里其它平台 cfg 分支、内层 `#![allow]` 没人拦。
 * `listRustFiles` 的缺省仍只扫 `crates/`（dead-pub-fns 的口径不变）。
 * 与 `xtask/src/tasks/lint_attrs.rs` 的 `LINT_SCAN_DIRS` 同值（xtask 单测读本文件对拍）。
 */
export const LINT_SCAN_DIRS = ['crates', 'xtask'];

const isIdentChar = (ch) => ch !== undefined && /[\p{L}\p{N}_]/u.test(ch);

/** `i` 处是否是原始串（`r"…"`、`r#"…"#`、`br#"…"#`、`cr"…"`）的 `r`；是则返回起点、开引号下标与 `#` 数。 */
function rawStringAt(src, i) {
  if (src[i] !== 'r') return null;
  const start = src[i - 1] === 'b' || src[i - 1] === 'c' ? i - 1 : i;
  if (isIdentChar(src[start - 1])) return null;
  let j = i + 1;
  while (src[j] === '#') j += 1;
  if (src[j] !== '"') return null;
  return { start, quote: j, hashes: j - i - 1 };
}

/** `i` 处的 `'` 若开始一个字符字面量（`'x'`、`'\n'`、`'\''`、`'\u{…}'`），返回其后一位；生命周期 / 标签返回 null。 */
function charLiteralEnd(src, i) {
  if (src[i + 1] === '\\') {
    // 转义：跳过反斜杠与紧跟的一个字符，再找收尾的 `'`
    const j = src.indexOf("'", i + 3);
    return j === -1 ? null : j + 1;
  }
  const cp = src.codePointAt(i + 1);
  if (cp === undefined) return null;
  const width = cp > 0xffff ? 2 : 1;
  return src[i + 1 + width] === "'" ? i + 2 + width : null;
}

/**
 * 把注释、字符串与字符字面量换成空格（换行保留），长度与行号不变。
 * 覆盖 `//…`（含 `///`、`//!`）、可嵌套的块注释、`"…"` / `b"…"` / `c"…"`（含转义）、
 * `r#"…"#` 一类原始串、字符字面量；生命周期与标签（`'a`）原样保留。
 */
export function maskRustSource(src) {
  const out = src.split('');
  const blank = (from, to) => {
    for (let k = from; k < to; k += 1) if (out[k] !== '\n') out[k] = ' ';
  };
  let i = 0;
  while (i < src.length) {
    const ch = src[i];
    const next = src[i + 1];
    if (ch === '/' && next === '/') {
      const nl = src.indexOf('\n', i);
      const end = nl === -1 ? src.length : nl;
      blank(i, end);
      i = end;
      continue;
    }
    if (ch === '/' && next === '*') {
      let depth = 1;
      let j = i + 2;
      while (j < src.length && depth > 0) {
        if (src[j] === '/' && src[j + 1] === '*') {
          depth += 1;
          j += 2;
        } else if (src[j] === '*' && src[j + 1] === '/') {
          depth -= 1;
          j += 2;
        } else {
          j += 1;
        }
      }
      blank(i, j);
      i = j;
      continue;
    }
    const raw = rawStringAt(src, i);
    if (raw) {
      const close = `"${'#'.repeat(raw.hashes)}`;
      const at = src.indexOf(close, raw.quote + 1);
      const end = at === -1 ? src.length : at + close.length;
      blank(raw.start, end);
      i = end;
      continue;
    }
    if (ch === '"') {
      let j = i + 1;
      while (j < src.length && src[j] !== '"') j += src[j] === '\\' ? 2 : 1;
      const end = Math.min(j + 1, src.length);
      blank(i, end);
      i = end;
      continue;
    }
    if (ch === "'") {
      const end = charLiteralEnd(src, i);
      if (end !== null) {
        blank(i, end);
        i = end;
        continue;
      }
    }
    i += 1;
  }
  return out.join('');
}

/** 从 `openIdx` 处的开括号找配对的闭括号下标；找不到返回 -1。 */
function matchClose(text, openIdx, open, close) {
  let depth = 0;
  for (let k = openIdx; k < text.length; k += 1) {
    if (text[k] === open) depth += 1;
    else if (text[k] === close) {
      depth -= 1;
      if (depth === 0) return k;
    }
  }
  return -1;
}

/** 按顶层逗号切分（括号内的逗号不切），去掉首尾空白与空段。 */
function splitTopLevel(text) {
  const parts = [];
  let depth = 0;
  let from = 0;
  for (let k = 0; k < text.length; k += 1) {
    const ch = text[k];
    if (ch === '(' || ch === '[' || ch === '{') depth += 1;
    else if (ch === ')' || ch === ']' || ch === '}') depth -= 1;
    else if (ch === ',' && depth === 0) {
      parts.push(text.slice(from, k));
      from = k + 1;
    }
  }
  parts.push(text.slice(from));
  return parts.map((p) => p.trim()).filter((p) => p !== '');
}

const REASON = /^reason\s*=/;

/**
 * 在已脱去注释 / 字符串的源码里找全部 lint 级别属性：`#[allow(…)]`、`#![expect(…)]`，以及嵌在
 * `#[cfg_attr(…)]` 里的 `allow(…)` / `expect(…)`。
 * @param {string} masked {@link maskRustSource} 的输出
 * @returns {{ index: number; kind: 'allow' | 'expect'; inner: boolean; lints: string[]; hasReason: boolean }[]}
 */
export function findLintAttrs(masked) {
  const found = [];
  const attrRe = /#(!?)\s*\[/g;
  let m;
  while ((m = attrRe.exec(masked)) !== null) {
    const open = m.index + m[0].length - 1;
    const close = matchClose(masked, open, '[', ']');
    if (close === -1) continue;
    const body = masked.slice(open + 1, close);
    const levelRe = /(^|[^\p{L}\p{N}_:.])(allow|expect)\s*\(/gu;
    let lm;
    while ((lm = levelRe.exec(body)) !== null) {
      const pOpen = lm.index + lm[0].length - 1;
      const pClose = matchClose(body, pOpen, '(', ')');
      if (pClose === -1) break;
      const args = splitTopLevel(body.slice(pOpen + 1, pClose));
      found.push({
        index: open + 1 + lm.index + lm[1].length,
        kind: lm[2],
        inner: m[1] === '!',
        lints: args.filter((a) => !REASON.test(a)),
        hasReason: args.some((a) => REASON.test(a)),
      });
      levelRe.lastIndex = pClose + 1;
    }
    attrRe.lastIndex = close + 1;
  }
  return found;
}

const lineOf = (text, index) => text.slice(0, index).split('\n').length;

/**
 * `dirs`（缺省只有 `crates`）下全部 `.rs`（跳过 `target`、`node_modules` 与点目录），相对仓库根、
 * `/` 分隔、按字典序。lint 属性守卫传 {@link LINT_SCAN_DIRS}；dead-pub-fns 用缺省（只看 crates）。
 */
export function listRustFiles(root = projectRoot, dirs = ['crates']) {
  const out = [];
  const walk = (dir) => {
    for (const ent of readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name === 'target' || ent.name === 'node_modules' || ent.name.startsWith('.')) {
          continue;
        }
        walk(abs);
      } else if (ent.isFile() && ent.name.endsWith('.rs')) {
        out.push(path.relative(root, abs).replaceAll('\\', '/'));
      }
    }
  };
  for (const dir of dirs) walk(path.join(root, dir));
  return out.sort();
}

/**
 * 扫全部 Rust 源码（{@link LINT_SCAN_DIRS}）的 lint 级别属性。
 * @returns {{ files: string[]; attrs: { file: string; line: number; index: number; kind: 'allow' | 'expect'; inner: boolean; lints: string[]; hasReason: boolean }[] }}
 */
export function scanRustLintAttrs(root = projectRoot) {
  const files = listRustFiles(root, LINT_SCAN_DIRS);
  const attrs = [];
  for (const file of files) {
    const masked = maskRustSource(readFileSync(path.join(root, file), 'utf8'));
    for (const a of findLintAttrs(masked))
      attrs.push({ file, line: lineOf(masked, a.index), ...a });
  }
  return { files, attrs };
}

/** 违例清单：任何 `allow`；缺 `reason` 的 `expect`。 */
export function lintAttrViolations(attrs) {
  const out = [];
  for (const a of attrs) {
    const where = `${a.file ?? '<src>'}:${a.line ?? '?'}`;
    const spell = `${a.inner ? '#![' : '#['}${a.kind}(${a.lints.join(', ')})]`;
    if (a.kind === 'allow') {
      out.push(
        `${where} ${spell}：改 #[expect(…, reason = "…")]；平台占位的写法见 Cargo.toml [workspace.lints.clippy] 的注释`,
      );
    } else if (!a.hasReason) {
      out.push(`${where} ${spell}：缺 reason = "…"`);
    }
  }
  return out;
}

/** `clippy::cognitive_complexity` 的 `expect` 豁免站点。 */
export function cognitiveComplexitySites(attrs) {
  return attrs.filter(
    (a) => a.kind === 'expect' && a.lints.includes('clippy::cognitive_complexity'),
  );
}

/** 某个 TOML 表头（如 `[workspace.lints.clippy]`）下、到下一个表头为止的各行。 */
function tomlTableLines(toml, header) {
  const lines = toml.split(/\r?\n/);
  const start = lines.findIndex((l) => l.trim() === header);
  if (start === -1) return [];
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((l) => /^\s*\[/.test(l));
  return (end === -1 ? rest : rest.slice(0, end)).filter((l) => !/^\s*(#|$)/.test(l));
}

/** 解析 Cargo.toml 的 `[workspace.lints.clippy]` → Map<lint, level>（`x = "warn"` 与 `x = { level = "warn", … }` 两种写法）。 */
export function workspaceClippyLints(cargoToml) {
  const lints = new Map();
  for (const line of tomlTableLines(cargoToml, '[workspace.lints.clippy]')) {
    const m =
      /^\s*([\w-]+)\s*=\s*"(\w+)"/.exec(line) ??
      /^\s*([\w-]+)\s*=\s*\{[^}]*\blevel\s*=\s*"(\w+)"/.exec(line);
    if (m) lints.set(m[1], m[2]);
  }
  return lints;
}

/** 成员 crate 的 Cargo.toml 是否有 `[lints]` 表且 `workspace = true`（继承工作区 lint）。 */
export function inheritsWorkspaceLints(crateCargoToml) {
  return tomlTableLines(crateCargoToml, '[lints]').some((l) =>
    /^\s*workspace\s*=\s*true\b/.test(l),
  );
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const { files, attrs } = scanRustLintAttrs();
  const violations = lintAttrViolations(attrs);
  const cc = cognitiveComplexitySites(attrs);
  console.log(
    `rust-lint-attrs: ${files.length} 个 .rs，${attrs.length} 个 lint 级别属性，` +
      `cognitive_complexity 豁免 ${cc.length} 处（上限 ${COGNITIVE_COMPLEXITY_SITE_CAP}）`,
  );
  for (const v of violations) console.error(`FAIL: ${v}`);
  if (cc.length > COGNITIVE_COMPLEXITY_SITE_CAP) {
    console.error(
      `FAIL: cognitive_complexity 豁免站点 ${cc.length} > ${COGNITIVE_COMPLEXITY_SITE_CAP}：` +
        cc.map((a) => `${a.file}:${a.line}`).join('、'),
    );
  }
  if (violations.length > 0 || cc.length > COGNITIVE_COMPLEXITY_SITE_CAP) process.exit(1);
  console.log('rust lint attrs ok');
}
