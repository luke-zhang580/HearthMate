/**
 * i18n 使用审计：
 * - 对拍 locales/zh-CN.json 与 en-US.json；
 * - 扫描 src/、crates/ 中的静态引用；
 * - 用显式登记表覆盖模板串 / enum helper / Rust format! 产生的动态键族；
 * - 区分生产引用、仅测试引用与真正未引用，不自动删除任何键。
 *
 * 用法：node scripts/i18n-audit.mjs [--json] [--check]
 */
import { createRequire } from 'node:module';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const require = createRequire(import.meta.url);
const ts = require('typescript');
const projectRoot = fileURLToPath(new URL('..', import.meta.url));
const rel = (file) => path.relative(projectRoot, file).replaceAll('\\', '/');

/**
 * 动态键必须在这里显式登记。prefix 是稳定的字面前缀；keys 仅用于前缀过宽、但动态值域
 * 已被 IPC / 枚举收窄的情况。source 是生产代码证据，门禁会验证文件仍存在。
 *
 * r15-xtask-finish（去 npm 铺路）：source 一律写成「TS 渲染层文件在前、Rust 文件在后」的列表，
 * 任一存在即可；另要求 **Rust 证据至少有一份在**（hm-ui 为主，键在宿主 / 契约里拼的指到那里）——
 * 删掉 TS 之后门禁不会因证据全失而红，Rust 证据改名 / 挪走在删 TS 之前就先红。
 * xtask 版（`xtask/src/tasks/i18n_audit.rs` 的 FAMILIES）逐条相同，由它的 constants_match_js 锁住。
 *
 * domain（可选，C2-18）：值域可枚举的族给出「代码里的值域」读法，门禁对拍两件事——值域里的
 * 每个值都有键（漏译即红），族里的每个键都在值域里（`.one` 等复数变体按基键算；多出来的是孤儿）。
 * 此前只要求「locales 里至少有一个同前缀的键」，值域漏一个也看不出来。本脚本读 TS 一侧的值域；
 * xtask 版读 hm-contract 的 serde 枚举，TS 还在时两边取并集并对拍。
 */
export const DYNAMIC_I18N_FAMILIES = [
  {
    prefix: 'arena.synergy.',
    source: ['src/shared/overlay/panel.ts', 'crates/hm-ui/src/pages/arena.rs'],
  },
  {
    prefix: 'bg.poolRemainingDoubt.',
    source: ['src/renderer/src/overlayBg/pool.ts', 'crates/hm-ui/src/overlay/bg/pool.rs'],
    domain: bgPoolRemainingDoubtDomain,
  },
  {
    prefix: 'class.',
    source: ['src/renderer/src/appBuilder.ts', 'crates/hm-ui/src/pages/builder.rs'],
  },
  // r5-ui 把计数器表从 app.ts 搬到了 settingsCounters.ts；两边并行开发期间用「任一存在
  // 即可」的候选列表（见下面 source 校验逻辑），不用卡着搬迁提交同步这一行。
  {
    prefix: 'counter.',
    source: [
      'src/renderer/src/app.ts',
      'src/renderer/src/settingsCounters.ts',
      'crates/hm-ui/src/overlay/badges.rs',
      'crates/hm-contract/src/counters_ui.rs',
    ],
  },
  {
    prefix: 'counterTip.',
    source: ['src/renderer/src/overlayHud.ts', 'crates/hm-core/src/counters/badges.rs'],
  },
  { prefix: 'ft.', source: ['src/renderer/src/appDeck.ts', 'crates/hm-ui/src/pages/deck.rs'] },
  {
    prefix: 'grave.pool.',
    source: ['src/renderer/src/overlayHud.ts', 'crates/hm-ui/src/overlay/hud/grave.rs'],
  },
  {
    prefix: 'gt.',
    source: ['src/renderer/src/appMatches.ts', 'crates/hm-ui/src/pages/matches/table.rs'],
  },
  {
    // IR-G1c-12：此前 source 登记的是 crates/hm-core/src/markers.rs——那是 TrackedMechanic
    // 枚举定义在 Rust 单源的说明文件，里面从来没有 `marker.` 字面量构造，门禁只查「source
    // 文件存在」，从不检查它是否真的构造过这个前缀，这条登记一直是错的也没被发现过。
    // 真正构造 `marker.${TrackedMechanic}` 字典的是 shared/cardMarkers.ts 的 MARKER_I18N；
    // hm-ui 按 `format!("marker.{}", m.as_str())` 拼（overlay/opp/hand.rs）。
    prefix: 'marker.',
    source: ['src/shared/cardMarkers.ts', 'crates/hm-ui/src/overlay/opp/hand.rs'],
    domain: markerDomain,
  },
  {
    prefix: 'modal.',
    source: ['src/renderer/src/ui/modal.ts', 'crates/hm-ui/src/pages/settings/actions.rs'],
  },
  {
    prefix: 'onboard.uiMode.',
    source: ['src/renderer/src/app.ts', 'crates/hm-ui/src/pages/onboarding.rs'],
  },
  {
    prefix: 'overlay.unsupported.',
    source: ['src/renderer/src/overlayConstructed/deck.ts', 'crates/hm-core/src/deck_panel.rs'],
  },
  {
    prefix: 'pool.',
    source: ['src/renderer/src/overlayConstructed/opp.ts', 'crates/hm-ui/src/overlay/opp/hand.rs'],
  },
  {
    prefix: 'pop.pool_',
    source: ['src/renderer/src/shared/cardPop.ts', 'crates/hm-ui/src/components/card_zoom.rs'],
  },
  {
    prefix: 'quality.',
    source: ['src/renderer/src/shared/cardRow.ts', 'crates/hm-ui/src/components/card_row.rs'],
  },
  {
    prefix: 'race.',
    source: ['src/renderer/src/overlayBg/pool.ts', 'crates/hm-ui/src/pages/arena.rs'],
  },
  {
    prefix: 'result.',
    source: ['src/renderer/src/appMatches.ts', 'crates/hm-ui/src/pages/matches/table.rs'],
  },
  {
    prefix: 'scene.',
    source: ['src/shared/overlay/panel.ts', 'crates/hm-ui/src/overlay/deck/waiting.rs'],
  },
  {
    prefix: 'school.',
    source: ['src/renderer/src/overlayHud.ts', 'crates/hm-core/src/counters/badges.rs'],
  },
  {
    prefix: 'secretTrig.',
    source: ['src/renderer/src/overlayHud.ts', 'crates/hm-ui/src/overlay/hud/secrets.rs'],
  },
  {
    prefix: 'settings.counter.',
    source: [
      'src/renderer/src/app.ts',
      'src/renderer/src/settingsCounters.ts',
      'crates/hm-ui/src/pages/settings/counters.rs',
      'crates/hm-contract/src/counters_ui.rs',
    ],
  },
  // 「正在生效的专家设置」说明按条数取复数，键经设置界面契约的 summaryKey 传到 hm-ui（rows.rs 的
  // `tr.fmt_plural(key, …)`），Rust 侧没有字面键的复数调用点，变体键登记成族（r15b NEW-ci-03）
  {
    prefix: 'settings.expertActive.hint.',
    source: [
      'src/renderer/src/appSettings.ts',
      'crates/hm-ui/src/pages/settings/rows.rs',
      'crates/hm-domain/src/settings_ui_schema.rs',
    ],
  },
  {
    prefix: 'settings.hsPath.reject.',
    source: ['src/renderer/src/appSettings.ts', 'crates/hm-ui/src/pages/settings/actions.rs'],
  },
  {
    prefix: 'rank.',
    source: ['src/renderer/src/ui/rankText.ts', 'crates/hm-ui/src/pages/matches/trend.rs'],
    domain: rankTierDomain,
  },
  {
    prefix: 'skin.',
    keys: ['skin.badExt', 'skin.empty', 'skin.tooBig'],
    source: ['src/renderer/src/appSettings.ts', 'crates/hm-ui/src/pages/settings/actions.rs'],
  },
  {
    prefix: 'skin.issue.',
    source: ['src/renderer/src/appSettings.ts', 'crates/hm-ui/src/pages/settings/skin.rs'],
    domain: skinIssueDomain,
  },
  {
    prefix: 'skin.preset.',
    source: ['src/renderer/src/appSettings.ts', 'crates/hm-ui/src/pages/settings/skin/gallery.rs'],
  },
  // TS 卡组库按字面量引用；hm-ui 卡组库按 `format!("slice.{value}")` 拼（r13 起 hm-ui 计入引用来源）
  { prefix: 'slice.', source: ['crates/hm-ui/src/pages/decklib/model.rs'] },
  {
    prefix: 'status.catchup.',
    source: ['src/renderer/src/app.ts', 'crates/hm-domain/src/status_page.rs'],
  },
  {
    prefix: 'status.store.',
    source: ['src/renderer/src/app.ts', 'crates/hm-domain/src/status_page.rs'],
  },
  {
    prefix: 'tools.',
    source: ['src/renderer/src/overlay.ts', 'crates/hm-ui/src/overlay/tools.rs'],
  },
];

/** 从一段源码里取 `NAME = [ 'a', 'b' ] as const` 的字符串字面量（值域读法的公共部分） */
function constStringArray(file, name) {
  const text = readFileSync(path.join(projectRoot, file), 'utf8');
  const m = new RegExp(`${name}\\s*=\\s*\\[([\\s\\S]*?)\\]`).exec(text);
  if (!m) return [];
  return [...m[1].matchAll(/'([^']+)'/g)].map((x) => x[1]);
}
/** rank.<tier>：shared/matches.RANK_TIERS */
function rankTierDomain() {
  return constStringArray('src/shared/matches.ts', 'RANK_TIERS');
}

/**
 * Rust `enum <name> { #[serde(rename = "a")] A, ... }` 的 rename 值域（IR-G1c-12：给
 * `bg.poolRemainingDoubt.` 补 domain，此前这族没有登记 domain，族前缀本身就能遮蔽孤儿——
 * 键在不在实际值域里都被当「已使用」放过）。按枚举定义读，而不是按运行期是否会产出：
 * `Duo` 这个变体当前没有任何代码路径会产出（D-16 核对后两种模式份数表相同），但契约里
 * 仍保留它（R2 兼容），键理应留着，不该被判成孤儿——domain 的意义是「值域声明」而不是
 * 「运行期覆盖率」。
 */
function bgPoolRemainingDoubtDomain() {
  // 契约类型 2026-09-24 迁到 hm-contract（WASM 重写批 0；hm_core::types 只是重导出）
  const text = readFileSync(path.join(projectRoot, 'crates/hm-contract/src/types.rs'), 'utf8');
  const body = /enum BgPoolRemainingDoubt \{([\s\S]*?)\n\}/.exec(text)?.[1] ?? '';
  return [...body.matchAll(/rename\s*=\s*"([^"]+)"/g)].map((m) => m[1]);
}
/** skin.issue.<code>：shared/skin.SKIN_ISSUE_CODES */
function skinIssueDomain() {
  return constStringArray('src/shared/skin.ts', 'SKIN_ISSUE_CODES');
}
/** marker.<mechanic>：shared/cardMarkers.TRACKED_MECHANICS（IR-G1c-12） */
function markerDomain() {
  return constStringArray('src/shared/cardMarkers.ts', 'TRACKED_MECHANICS');
}

/**
 * 整份文件都是测试代码、但靠 `#[cfg(any(test, feature = "test-support"))]` 挡住生产构建的
 * 模块（IR-G1c-12②）——这条 cfg 写在 `lib.rs` 的 `pub mod x;` 声明上，不在文件自己头部，
 * 门禁按文件名或文件自身内容都识别不到，只能像 `DYNAMIC_I18N_FAMILIES` 那样显式登记
 * （与本文件「用显式登记表覆盖」的一贯做法一致）。
 */
const TEST_SUPPORT_GATED_FILES = ['crates/hm-core/src/test_support.rs'];

/** 导出供 src/test/i18nAudit.test.ts 直接单测（IR-G1c-12），而不是只能靠整仓扫描间接验证。 */
export const isTestFile = (file) => {
  const name = rel(file);
  if (
    /(^|\/)(test|tests)\//.test(name) ||
    /\.test\.[cm]?[jt]s$/.test(name) ||
    // 金标 harness 整个 crate 都是测试基建（C2-18：此前算作生产引用）
    name.startsWith('crates/hm-golden/') ||
    TEST_SUPPORT_GATED_FILES.includes(name)
  ) {
    return true;
  }
  // IR-G1c-12①：`#[path = "foo_tests.rs"]` 从生产模块挂进来的整份测试文件（.rs 专属命名
  // 惯例，如 stores_lock_tests.rs、wiring_tests.rs、app_drain_tests.rs、
  // store_archetype_tests.rs），文件名不落在 test/tests/ 目录、也不是 `.test.` 后缀
  // （那条规则是给 TS 用的）；按后缀识别，不用逐个列名字，以后新增同类文件自动覆盖。
  return /_tests\.rs$/.test(name);
};

const isRustIdentChar = (ch) => ch !== undefined && /[A-Za-z0-9_]/.test(ch);

/**
 * Rust 源码去注释（r15b NEW-ci-02）：最小词法，按「代码 / 行注释 / 块注释 / 字符串」走一遍。此前是两条
 * 正则，`///` 文档注释里的 `/*`（如 hm-domain onboarding.rs 的「cloud/*」）会被当成块注释开头，一直吞到
 * 后面的块注释结尾，中间的生产代码对审计不可见。规则（xtask 版 `strip_rust_comments` 逐条相同）：
 * - 代码里的 `//`（含 `///`、`//!`）起行注释，删到行尾、换行保留；行注释里的 `/*` 不起块注释；
 * - 代码里的 `/*` 起块注释，按 Rust 语义可嵌套，整段换成一个空格；
 * - `"…"`（含 `b"…"`）按 `\` 转义走到配对引号；raw 串 `r"…"` / `r#"…"#` / `br#"…"#`（`r` 前不是标识符
 *   字符，或是独立的 `b`）走到同样个数的 `#`；串里的 `//`、`/*` 都不是注释，原样保留；
 * - `'"'`、`'\''` 这类字符字面量原样保留，不开字符串；其余 `'`（生命周期 `'a`、标签）只当普通字符。
 */
export function stripRustComments(text) {
  let out = '';
  let i = 0;
  const n = text.length;
  while (i < n) {
    const ch = text[i];
    const next = text[i + 1];
    if (ch === '/' && next === '/') {
      const end = text.indexOf('\n', i);
      i = end === -1 ? n : end;
    } else if (ch === '/' && next === '*') {
      let depth = 1;
      i += 2;
      while (i < n && depth > 0) {
        if (text[i] === '/' && text[i + 1] === '*') {
          depth += 1;
          i += 2;
        } else if (text[i] === '*' && text[i + 1] === '/') {
          depth -= 1;
          i += 2;
        } else i += 1;
      }
      out += ' ';
    } else if (ch === '"') {
      let j = i + 1;
      while (j < n && text[j] !== '"') j += text[j] === '\\' ? 2 : 1;
      out += text.slice(i, j + 1);
      i = j + 1;
    } else if (
      ch === 'r' &&
      (!isRustIdentChar(text[i - 1]) || (text[i - 1] === 'b' && !isRustIdentChar(text[i - 2])))
    ) {
      let j = i + 1;
      while (text[j] === '#') j += 1;
      if (text[j] === '"') {
        const close = `"${'#'.repeat(j - i - 1)}`;
        const end = text.indexOf(close, j + 1);
        const stop = end === -1 ? n : end + close.length;
        out += text.slice(i, stop);
        i = stop;
      } else {
        out += ch;
        i += 1;
      }
    } else if (ch === "'") {
      let stop = -1;
      if (next === '\\') {
        const end = text.indexOf("'", i + 3);
        if (end !== -1) stop = end + 1;
      } else if (next !== undefined && next !== "'") {
        const width = text.codePointAt(i + 1) > 0xffff ? 2 : 1;
        if (text[i + 1 + width] === "'") stop = i + 2 + width;
      }
      if (stop === -1) {
        out += ch;
        i += 1;
      } else {
        out += text.slice(i, stop);
        i = stop;
      }
    } else {
      out += ch;
      i += 1;
    }
  }
  return out;
}

/**
 * Rust 源码里只保留生产部分（C2-18）：去掉注释（此前连注释里提到的键名都算引用），
 * 去掉 `#[cfg(test)]` 标注的条目（通常是 `mod tests { … }`，此前被当成生产引用）。
 */
export function rustProductionText(text) {
  const noComments = stripRustComments(text);
  let out = '';
  let i = 0;
  const marker = /#\[cfg\(test\)\]/g;
  let m;
  while ((m = marker.exec(noComments))) {
    out += noComments.slice(i, m.index);
    // 跳过紧随其后的条目：到第一个 `{` 的配对 `}`，或到分号（`use …;`）
    let j = m.index + m[0].length;
    let depth = 0;
    for (; j < noComments.length; j += 1) {
      const ch = noComments[j];
      if (ch === ';' && depth === 0) break;
      if (ch === '{') depth += 1;
      else if (ch === '}') {
        depth -= 1;
        if (depth === 0) break;
      }
    }
    i = j + 1;
    marker.lastIndex = i;
  }
  return out + noComments.slice(i);
}

/**
 * Rust 的复数调用——hm-ui 的 `tr.fmt_plural("<key>", n, …)`、`I18n` 字典的 `.format_plural("<key>", n, …)`、
 * 辅助函数 `fmt_plural_num(tr, "<key>", x, …)`（首参是取词句柄，键在第二个实参），以及 hm-app / hm-core /
 * hm-contract 的 `UiText::plural("<key>", …)`——键是字面量时取出（r15-ext-i18n-plural；format_plural /
 * fmt_plural_num 是 r15b NEW-ci-03 补的）。键是变量（`tr.fmt_plural(key, …)`）的不算：这种调用点改成每个
 * 分支各写字面键，经契约数据传键的登记进 DYNAMIC_I18N_FAMILIES。调用点按 `<key>.<类别>` 隐式引用复数
 * 变体键，与 TS 的 fmtPlural 同口径；生产代码里的这些键也核对缺键。xtask 版（`rust_plural_call_keys`）同一正则。
 */
const RUST_PLURAL_CALL_RE =
  /\b(?:(?:fmt_plural|format_plural|UiText::plural)\(|fmt_plural_num\(\s*[A-Za-z_][A-Za-z0-9_.]*\s*,)\s*"([a-zA-Z][a-zA-Z0-9_.-]*)"/g;

export function rustPluralCallKeys(text) {
  return [...text.matchAll(RUST_PLURAL_CALL_RE)].map((m) => m[1]);
}

/** 占位符对拍（C2-18）：同一键两种语言的 `{name}` 集合必须一致 */
export function placeholderMismatches(zh, en) {
  const names = (s) =>
    [...String(s).matchAll(/\{(\w+)\}/g)]
      .map((m) => m[1])
      .sort()
      .join(',');
  const out = [];
  for (const key of Object.keys(zh)) {
    if (!(key in en)) continue;
    if (names(zh[key]) !== names(en[key]))
      out.push(`${key}：zh {${names(zh[key])}} ≠ en {${names(en[key])}}`);
  }
  return out;
}

/** 值域对拍（C2-18）：domain 里的值都要有键；族里的键（去掉复数后缀）都要在 domain 里 */
export function familyDomainProblems(prefix, domain, keys) {
  const problems = [];
  if (!domain.length) return [`${prefix}: 值域读不出来（登记的 domain 读法失效）`];
  const set = new Set(keys);
  for (const value of domain)
    if (!set.has(`${prefix}${value}`)) problems.push(`${prefix}: 值域里的 ${value} 没有文案键`);
  const plural = new RegExp(`\\.(${PLURAL_CATEGORIES.join('|')})$`);
  const allowed = new Set(domain);
  for (const key of keys) {
    const base = key.slice(prefix.length).replace(plural, '');
    if (!allowed.has(base)) problems.push(`${prefix}: ${key} 不在值域里（孤儿）`);
  }
  return problems;
}

function walk(dir, extensions, out = []) {
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    const full = path.join(dir, name);
    if (statSync(full).isDirectory()) {
      if (!['node_modules', 'generated'].includes(name)) walk(full, extensions, out);
    } else if (extensions.some((ext) => name.endsWith(ext))) {
      out.push(full);
    }
  }
  return out;
}

function addUse(map, key, file) {
  if (!map.has(key)) map.set(key, new Set());
  map.get(key).add(rel(file));
}

function familyKeys(family, localeKeys) {
  const allow = family.keys ? new Set(family.keys) : null;
  return localeKeys.filter((key) => key.startsWith(family.prefix) && (!allow || allow.has(key)));
}

function staticCallKey(node) {
  if (!ts.isCallExpression(node)) return null;
  const callee = node.expression;
  const name = ts.isIdentifier(callee)
    ? callee.text
    : ts.isPropertyAccessExpression(callee)
      ? callee.name.text
      : '';
  const recognizedReceiver =
    ts.isIdentifier(callee) ||
    (ts.isPropertyAccessExpression(callee) &&
      ts.isIdentifier(callee.expression) &&
      /i18n/i.test(callee.expression.text));
  if (!recognizedReceiver) return null;
  // `plural` 是按参数注入的 fmtPlural（ui/cardsStatus.ts 的 `plural: PluralInterpolate`，IR2-D-15）
  if (!['t', 'fmt', 'tOr', 'fmtOr', 'fmtPlural', 'plural'].includes(name)) return null;
  const first = node.arguments[0];
  return first && (ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first))
    ? first.text
    : null;
}

/** Intl.PluralRules 的非 other 类别：fmtPlural(key, n) 会按类别查 `<key>.<类别>` */
const PLURAL_CATEGORIES = ['zero', 'one', 'two', 'few', 'many'];

/** fmtPlural('<key>', …) / 注入的 plural('<key>', …) 的字面键；其余调用返回 null */
function pluralCallKey(node) {
  if (!ts.isCallExpression(node)) return null;
  const callee = node.expression;
  const name = ts.isIdentifier(callee)
    ? callee.text
    : ts.isPropertyAccessExpression(callee)
      ? callee.name.text
      : '';
  if (name !== 'fmtPlural' && name !== 'plural') return null;
  const first = node.arguments[0];
  return first && (ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first))
    ? first.text
    : null;
}

function dynamicPrefix(node) {
  if (!ts.isCallExpression(node)) return null;
  const callee = node.expression;
  const name = ts.isIdentifier(callee)
    ? callee.text
    : ts.isPropertyAccessExpression(callee)
      ? callee.name.text
      : '';
  const first = node.arguments[0];
  if (['t', 'fmt', 'tOr', 'fmtOr'].includes(name) && first && ts.isTemplateExpression(first)) {
    return first.head.text;
  }
  if (
    ['tEnum', 'tEnumOr'].includes(name) &&
    first &&
    (ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first))
  ) {
    return `${first.text}.`;
  }
  return null;
}

/**
 * @returns {{
 * totalKeys: number;
 * localeMismatch: {onlyZh: string[]; onlyEn: string[]};
 * missingStatic: {file: string; key: string}[];
 * unregisteredDynamic: {file: string; prefix: string}[];
 * invalidFamilies: string[];
 * families: {prefix: string; source: string; keys: string[]}[];
 * usedProduction: {key: string; files: string[]}[];
 * testOnly: {key: string; files: string[]}[];
 * unused: string[];
 * }}
 */
export function analyzeI18n() {
  const zh = JSON.parse(readFileSync(path.join(projectRoot, 'locales/zh-CN.json'), 'utf8'));
  const en = JSON.parse(readFileSync(path.join(projectRoot, 'locales/en-US.json'), 'utf8'));
  const zhKeys = Object.keys(zh).sort();
  const enKeys = Object.keys(en).sort();
  const localeKeySet = new Set([...zhKeys, ...enKeys]);
  const uses = new Map();
  const missingStatic = [];
  const dynamicCandidates = [];

  const sourceFiles = [
    ...walk(path.join(projectRoot, 'src'), ['.ts', '.html']),
    // hm-ui 自 r13 主窗切到 WASM 起是出货代码，算引用来源（R7-X3 时它还是不进构建的 PoC，曾整目录排除）
    ...walk(path.join(projectRoot, 'crates'), ['.rs']),
  ];
  for (const file of sourceFiles) {
    const text = readFileSync(file, 'utf8');
    if (file.endsWith('.ts')) {
      const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
      const visit = (node) => {
        if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) {
          if (localeKeySet.has(node.text)) addUse(uses, node.text, file);
        }
        // fmtPlural 的复数变体键（`<key>.one` 等）由调用点隐式引用
        const pluralKey = pluralCallKey(node);
        if (pluralKey) {
          for (const cat of PLURAL_CATEGORIES) {
            const variant = `${pluralKey}.${cat}`;
            if (localeKeySet.has(variant)) addUse(uses, variant, file);
          }
        }
        const callKey = staticCallKey(node);
        if (callKey?.includes('.') && !isTestFile(file) && !localeKeySet.has(callKey)) {
          missingStatic.push({ file: rel(file), key: callKey });
        }
        const prefix = dynamicPrefix(node);
        if (prefix && zhKeys.some((key) => key.startsWith(prefix))) {
          dynamicCandidates.push({ file: rel(file), prefix });
        }
        ts.forEachChild(node, visit);
      };
      visit(sf);
    } else if (file.endsWith('.html')) {
      for (const match of text.matchAll(/\bdata-i18n(?:-placeholder|-aria|-tip)?="([^"]+)"/g)) {
        const key = match[1];
        if (localeKeySet.has(key)) addUse(uses, key, file);
        else missingStatic.push({ file: rel(file), key });
      }
    } else {
      const prod = rustProductionText(text);
      for (const match of text.matchAll(/"([a-zA-Z][a-zA-Z0-9_.-]*\.[a-zA-Z0-9_.-]+)"/g)) {
        if (!localeKeySet.has(match[1])) continue;
        // 生产引用只数去掉注释与 #[cfg(test)] 之后还在的；其余记作测试引用
        const inProd = !isTestFile(file) && prod.includes(`"${match[1]}"`);
        addUse(uses, match[1], inProd ? file : path.join(projectRoot, 'crates/test', rel(file)));
      }
      // fmt_plural / UiText::plural 的复数变体键（`<key>.one` 等）由调用点隐式引用；调用在去掉注释与
      // #[cfg(test)] 之后还在的算生产引用，其余记作测试引用
      const prodPlural = new Set(rustPluralCallKeys(prod));
      for (const key of rustPluralCallKeys(text)) {
        const inProd = !isTestFile(file) && prodPlural.has(key);
        for (const cat of PLURAL_CATEGORIES) {
          const variant = `${key}.${cat}`;
          if (localeKeySet.has(variant))
            addUse(uses, variant, inProd ? file : path.join(projectRoot, 'crates/test', rel(file)));
        }
      }
      // 复数调用的字面键也核对缺键（r15b NEW-ci-03：此前打错键门禁仍是绿的）；与 TS 静态调用同口径，只核对带点的
      for (const key of prodPlural) {
        if (key.includes('.') && !isTestFile(file) && !localeKeySet.has(key)) {
          missingStatic.push({ file: rel(file), key });
        }
      }
      for (const match of prod.matchAll(/\.t\(\s*"([a-zA-Z][a-zA-Z0-9_.-]*)"/g)) {
        if (!isTestFile(file) && !localeKeySet.has(match[1])) {
          missingStatic.push({ file: rel(file), key: match[1] });
        }
      }
      // integrations 的 host.text("…") 也取文案（C2-18：此前只查 .t("…")）；设置取值同名方法
      // 的键不带点（lang / proxyMode），只核对带点的
      for (const match of prod.matchAll(
        /\.text\(\s*"([a-zA-Z][a-zA-Z0-9_-]*\.[a-zA-Z0-9_.-]+)"/g,
      )) {
        if (!isTestFile(file) && !localeKeySet.has(match[1])) {
          missingStatic.push({ file: rel(file), key: match[1] });
        }
      }
      for (const match of text.matchAll(/format!\(\s*"([a-zA-Z][a-zA-Z0-9_.-]*\.)\{/g)) {
        if (zhKeys.some((key) => key.startsWith(match[1]))) {
          dynamicCandidates.push({ file: rel(file), prefix: match[1] });
        }
      }
    }
  }

  const invalidFamilies = [];
  const familyReport = DYNAMIC_I18N_FAMILIES.map((family) => {
    // `source` 可以是一个路径，也可以是「任一存在即可」的一组候选路径——多个渲染层文件
    // 分工重排时（如某族的构造代码从一个文件搬到新文件），改成数组能让门禁在新旧两种
    // 布局下都不红，不用卡着某一次具体的搬迁提交才能同步。
    const sources = Array.isArray(family.source) ? family.source : [family.source];
    const rustSources = sources.filter((s) => !s.endsWith('.ts'));
    const keys = familyKeys(family, zhKeys);
    if (!sources.some((s) => existsSync(path.join(projectRoot, s))))
      invalidFamilies.push(`${family.prefix}: source 都不存在 ${sources.join(' / ')}`);
    // r15-xtask-finish：去 npm 之后只剩 Rust 证据，现在就要求它在
    else if (!rustSources.some((s) => existsSync(path.join(projectRoot, s))))
      invalidFamilies.push(`${family.prefix}: Rust 证据都不存在 ${rustSources.join(' / ')}`);
    if (keys.length === 0) invalidFamilies.push(`${family.prefix}: locales 中没有匹配键`);
    if (family.keys) {
      const missing = family.keys.filter((key) => !localeKeySet.has(key));
      if (missing.length)
        invalidFamilies.push(`${family.prefix}: 登记键不存在 ${missing.join(', ')}`);
    }
    if (family.domain) {
      // 子族（skin.issue. 挂在 skin. 之下）的键不算父族的
      invalidFamilies.push(...familyDomainProblems(family.prefix, family.domain(), keys));
    }
    return { prefix: family.prefix, source: family.source, keys };
  });
  const dynamicKeys = new Set(familyReport.flatMap((family) => family.keys));
  const unregisteredDynamic = dynamicCandidates
    .filter(
      (candidate) =>
        !DYNAMIC_I18N_FAMILIES.some((family) => candidate.prefix.startsWith(family.prefix)),
    )
    .filter(
      (candidate, index, all) =>
        all.findIndex((it) => it.file === candidate.file && it.prefix === candidate.prefix) ===
        index,
    );

  const usedProduction = [];
  const testOnly = [];
  const unused = [];
  for (const key of zhKeys) {
    if (dynamicKeys.has(key)) continue;
    const files = [...(uses.get(key) ?? [])].sort();
    const production = files.filter((file) => !isTestFile(path.join(projectRoot, file)));
    if (production.length) usedProduction.push({ key, files: production });
    else if (files.length) testOnly.push({ key, files });
    else unused.push(key);
  }

  return {
    totalKeys: zhKeys.length,
    placeholderMismatch: placeholderMismatches(zh, en),
    localeMismatch: {
      onlyZh: zhKeys.filter((key) => !(key in en)),
      onlyEn: enKeys.filter((key) => !(key in zh)),
    },
    missingStatic: missingStatic.filter(
      (item, index, all) =>
        all.findIndex((it) => it.file === item.file && it.key === item.key) === index,
    ),
    unregisteredDynamic,
    invalidFamilies,
    families: familyReport,
    usedProduction,
    testOnly,
    unused,
  };
}

/**
 * 门禁问题（`--check` 有任一条即退出码 1）。r15b NEW-ci-04 起「生产与测试都不引用的键」也算：这条锁此前只在
 * npm 用例 IR2-D-15（src/test/i18nAudit.test.ts），去 npm 后要靠 `cargo xtask i18n-audit --check`
 *（pre-push 与 CI 都跑）接住；处理办法是删掉这些键，或补上引用点（动态拼接的登记进 DYNAMIC_I18N_FAMILIES）。
 * xtask 版 `gate_problems` 同序同措辞。
 */
export function gateProblems(report) {
  return [
    ...report.localeMismatch.onlyZh.map((key) => `en-US 缺键 ${key}`),
    ...report.localeMismatch.onlyEn.map((key) => `zh-CN 缺键 ${key}`),
    ...report.missingStatic.map((item) => `${item.file} 引用了缺失键 ${item.key}`),
    ...report.unregisteredDynamic.map(
      (item) => `${item.file} 的动态前缀 ${item.prefix} 未在 DYNAMIC_I18N_FAMILIES 登记`,
    ),
    ...report.invalidFamilies,
    ...(report.placeholderMismatch ?? []).map((item) => `占位符不一致 ${item}`),
    ...(report.unused ?? []).map((key) => `未引用键 ${key}`),
  ];
}

export function renderI18nReport(report) {
  const dynamicCount = new Set(report.families.flatMap((family) => family.keys)).size;
  const lines = [
    `i18n 键 ${report.totalKeys}：生产静态 ${report.usedProduction.length} / 动态族 ${dynamicCount} / 仅测试 ${report.testOnly.length} / 未引用 ${report.unused.length}`,
    `动态键族 ${report.families.length}：${report.families.map((f) => `${f.prefix}(${f.keys.length})`).join(', ')}`,
    `门禁问题 ${gateProblems(report).length}`,
    ...gateProblems(report).map((p) => `  ✖ ${p}`),
  ];
  if (report.testOnly.length) {
    lines.push(`\n仅测试引用：\n${report.testOnly.map((item) => `  ${item.key}`).join('\n')}`);
  }
  if (report.unused.length) {
    lines.push(`\n真正未引用：\n${report.unused.map((key) => `  ${key}`).join('\n')}`);
  }
  return lines.join('\n');
}

function main() {
  const args = new Set(process.argv.slice(2));
  const report = analyzeI18n();
  console.log(args.has('--json') ? JSON.stringify(report, null, 2) : renderI18nReport(report));
  if (args.has('--check') && gateProblems(report).length) process.exitCode = 1;
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) main();
