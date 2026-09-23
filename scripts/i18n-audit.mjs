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
 * domain（可选，C2-18）：值域可枚举的族给出「代码里的值域」读法，门禁对拍两件事——值域里的
 * 每个值都有键（漏译即红），族里的每个键都在值域里（`.one` 等复数变体按基键算；多出来的是孤儿）。
 * 此前只要求「locales 里至少有一个同前缀的键」，值域漏一个也看不出来。
 */
export const DYNAMIC_I18N_FAMILIES = [
  { prefix: 'arena.synergy.', source: 'src/shared/overlay/panel.ts' },
  { prefix: 'bg.poolRemainingDoubt.', source: 'src/renderer/src/overlayBg/pool.ts' },
  { prefix: 'bg.sampleOutcome.', source: 'src/renderer/src/overlayBg/combat.ts' },
  { prefix: 'bg.simUnknown.', source: 'src/renderer/src/overlayBg/combat.ts' },
  { prefix: 'bg.simUnsupported.', source: 'src/shared/overlay/bg.ts' },
  { prefix: 'bg.simUnsupportedShort.', source: 'src/renderer/src/overlayBg/combat.ts' },
  { prefix: 'class.', source: 'src/renderer/src/appBuilder.ts' },
  { prefix: 'counter.', source: 'src/renderer/src/app.ts' },
  { prefix: 'counterTip.', source: 'src/renderer/src/overlayHud.ts' },
  { prefix: 'ft.', source: 'src/renderer/src/appDeck.ts' },
  { prefix: 'grave.pool.', source: 'src/renderer/src/overlayHud.ts' },
  { prefix: 'gt.', source: 'src/renderer/src/appMatches.ts' },
  { prefix: 'marker.', source: 'crates/hm-core/src/markers.rs' },
  { prefix: 'modal.', source: 'src/renderer/src/ui/modal.ts' },
  { prefix: 'onboard.uiMode.', source: 'src/renderer/src/app.ts' },
  { prefix: 'overlay.unsupported.', source: 'src/renderer/src/overlayConstructed/deck.ts' },
  { prefix: 'pool.', source: 'src/renderer/src/overlayConstructed/opp.ts' },
  { prefix: 'pop.pool_', source: 'src/renderer/src/shared/cardPop.ts' },
  { prefix: 'quality.', source: 'src/renderer/src/shared/cardRow.ts' },
  { prefix: 'race.', source: 'src/renderer/src/overlayBg/pool.ts' },
  { prefix: 'result.', source: 'src/renderer/src/appMatches.ts' },
  { prefix: 'scene.', source: 'src/shared/overlay/panel.ts' },
  { prefix: 'school.', source: 'src/renderer/src/overlayHud.ts' },
  { prefix: 'secretTrig.', source: 'src/renderer/src/overlayHud.ts' },
  { prefix: 'settings.counter.', source: 'src/renderer/src/app.ts' },
  { prefix: 'settings.hsPath.reject.', source: 'src/renderer/src/appSettings.ts' },
  { prefix: 'rank.', source: 'src/renderer/src/ui/rankText.ts', domain: rankTierDomain },
  {
    prefix: 'skin.',
    keys: ['skin.badExt', 'skin.empty', 'skin.tooBig'],
    source: 'src/renderer/src/appSettings.ts',
  },
  { prefix: 'skin.issue.', source: 'src/renderer/src/appSettings.ts', domain: skinIssueDomain },
  { prefix: 'skin.preset.', source: 'src/renderer/src/appSettings.ts' },
  { prefix: 'status.catchup.', source: 'src/renderer/src/app.ts' },
  { prefix: 'status.store.', source: 'src/renderer/src/app.ts' },
  { prefix: 'tools.', source: 'src/renderer/src/overlay.ts' },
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
/** skin.issue.<code>：shared/skin.SKIN_ISSUE_CODES */
function skinIssueDomain() {
  return constStringArray('src/shared/skin.ts', 'SKIN_ISSUE_CODES');
}

const isTestFile = (file) => {
  const name = rel(file);
  return (
    /(^|\/)(test|tests)\//.test(name) ||
    /\.test\.[cm]?[jt]s$/.test(name) ||
    // 金标 harness 整个 crate 都是测试基建（C2-18：此前算作生产引用）
    name.startsWith('crates/hm-golden/')
  );
};

/**
 * Rust 源码里只保留生产部分（C2-18）：去掉注释（此前连注释里提到的键名都算引用），
 * 去掉 `#[cfg(test)]` 标注的条目（通常是 `mod tests { … }`，此前被当成生产引用）。
 */
export function rustProductionText(text) {
  const noComments = text
    .replace(/\/\*[\s\S]*?\*\//g, ' ')
    .replace(/(^|[^:"'\\])\/\/[^\n]*/g, '$1');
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
  if (!['t', 'fmt', 'tOr', 'fmtOr', 'fmtPlural'].includes(name)) return null;
  const first = node.arguments[0];
  return first && (ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first))
    ? first.text
    : null;
}

/** Intl.PluralRules 的非 other 类别：fmtPlural(key, n) 会按类别查 `<key>.<类别>` */
const PLURAL_CATEGORIES = ['zero', 'one', 'two', 'few', 'many'];

/** fmtPlural('<key>', …) 的字面键；其余调用返回 null */
function pluralCallKey(node) {
  if (!ts.isCallExpression(node)) return null;
  const callee = node.expression;
  const name = ts.isIdentifier(callee)
    ? callee.text
    : ts.isPropertyAccessExpression(callee)
      ? callee.name.text
      : '';
  if (name !== 'fmtPlural') return null;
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
    const source = path.join(projectRoot, family.source);
    const keys = familyKeys(family, zhKeys);
    if (!existsSync(source))
      invalidFamilies.push(`${family.prefix}: source 不存在 ${family.source}`);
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
