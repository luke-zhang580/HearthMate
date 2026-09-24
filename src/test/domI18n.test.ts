/**
 * 两份 HTML 的结构契约（FINAL-SPEC v1.1 §9.2「第 2 档 · 测试」）。
 *
 * 三条硬约束：
 *   1. `[data-i18n]` 节点内**不得有子元素** —— `applyI18n` 写的是 `textContent`，
 *      有子元素就会被整个抹掉（这正是「给按钮加图标」必须把 data-i18n 挪进内层 `<span>` 的原因）；
 *   2. i18n 键集合 zh / en 完全一致，且总数等于常量（改文案表必须同步改常量）；
 *   3. 每个 `<use href="#i-*">` 都能在 icons.svg 里找到对应 `<symbol>`，
 *      且两份 HTML 内联的 sprite 与 icons.svg 保持同步。
 *
 * 同样遵守 §9.1 的「零匹配不算通过」：每条扫描先断言扫描面非空。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string =>
  fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
const HOSTS = ['src/renderer/index.html', 'src/renderer/overlay.html'] as const;

import { SETTING_ROWS } from '../shared/settingsMeta';
import { BG_TRIBE_RACES } from '../shared/bgTribes';

const locale = (lang: string): Record<string, string> =>
  JSON.parse(read(`locales/${lang}.json`)) as Record<string, string>;

/**
 * 文案总键数下限（IR-G2-06：从「等值常量」改成「下限」）。
 *
 * 缺一种语言的键已经由下面两条 `deepEqual`（zh 的键都在 en 里、en 的键都在 zh 里）
 * 双向锁死——两条都过就已经证明两个键集合完全相等，这条数字本身拦不住「漏收一种语言」，
 * 它拦的是另一件事：键集合有没有被大幅误删。用等值常量做这件事的代价是，
 * 并行开发的多个包各自新增文案键时，谁先合并这个数字都会跟后合并的分支冲突
 * （已实测同一区间 30 次改动），改成下限：各包新增键不再互相冲突（更高的数字总能
 * 通过下限判断），只有键数量明显下降（漏合并 / 误删一大片）才会红。调低这个数字
 * 仍然必须是一次有意的、写进提交信息的决定。
 */
// IR-G1c-12 / IR-G3-04：本轮净减 2（删 3 个孤儿键 skin.group / state.sample /
// settings.clearMatchesHint，新增 1 个 about.licensesDir），有意调低下限——按本文件头的
// 注释，调低是一次有意的决定，写在这里：改进计划 r5-infra 包的提交信息里有完整理由。
// IR-G2-06-r1：下限要在每轮集成合并后按实数回填，否则它会随各包加键越来越松——r5 合并
// （int/r5 @ 4fe3aac）后实数已是 1777，下限还停在 1684，一次误删 93 个键都不红。这里按
// 合并后的实数回填：4fe3aac 的 1777 + 本修复分支 IR-E-10-r1 新增 2 个（matches.rankTrendFallback
// 及其 .one）= 1779，zh-CN / en-US 各 1779、键集合相同（node 直接数两个 locales 文件所得）。
// 集成合入 FIX-r5b-rs（Twitch !wr 战棋名次 8 键）后再回填：int/r5 两语种各 1787、键集合相同。
// FIX-r5c（IR2-G-01）新增 onboard.act.previewClose / onboard.hint.previewOn：两语种各 1789。
// int/r6 合入 r5 终态后再回填：r6 六包 + r6-archive + r5 收尾修复，两语种各 1801、键集合相同。
// r7-infra（IR2-D-15）删掉 26 个生产与测试都不引用的键（C2-18 残留），实数降到 1775（b2bcb1aa 为 1801）：
// 下限按删后的实数调低——并行包各自新增的键合并后只会更多。
// int/r7 合完 12 包后按实数回填（IR-G2-06-r1 口径）：python 数 locales/zh-CN.json、en-US.json 两份，
// 各 1841 键、键集合相同。其中 r7-infra 删 26、r7-ui-b 保留的 5 个零引用旧键在集成时删掉（D-15 锁
// 「未引用 0」）、r7-ui-a 重新引用的 onboard.hint.hsPath / onboard.hint.cards 保留。
export const EXPECTED_I18N_KEYS = 1841;

/* ───────────────────────── 1. data-i18n 节点无子元素 ───────────────────────── */

/**
 * 抓出每个 `[data-i18n]` 开标签到其闭合标签之间的内容。
 * 用栈式扫描而不是正则配对：`<span data-i18n=…><svg>…</svg></span>` 这种嵌套正则抓不准。
 */
function i18nNodeContents(html: string): { key: string; tag: string; inner: string }[] {
  const out: { key: string; tag: string; inner: string }[] = [];
  const openRe = /<([a-z][\w-]*)\b([^>]*\bdata-i18n="([^"]+)"[^>]*)>/g;
  const VOID = new Set(['input', 'img', 'br', 'hr', 'meta', 'link', 'source', 'use', 'path']);
  for (const m of html.matchAll(openRe)) {
    const tag = m[1]!;
    const key = m[3]!;
    if (VOID.has(tag) || m[0].endsWith('/>')) {
      out.push({ key, tag, inner: '' });
      continue;
    }
    // 从开标签之后起，按同名标签计数找到配对的闭合标签
    let depth = 1;
    let i = m.index! + m[0].length;
    const start = i;
    const scan = new RegExp(`</?${tag}\\b`, 'g');
    scan.lastIndex = i;
    let hit: RegExpExecArray | null;
    while ((hit = scan.exec(html))) {
      depth += hit[0].startsWith('</') ? -1 : 1;
      if (depth === 0) {
        i = hit.index;
        break;
      }
    }
    out.push({ key, tag, inner: html.slice(start, i) });
  }
  return out;
}

/**
 * 唯一豁免：`.skel` 占位条。§9.1 S15 要求状态页 `.k` **不写默认中文**（否则英文用户
 * 先闪一下中文再被 applyI18n 覆盖），改放 48×12 灰条；这条灰条**本来就该**被
 * `textContent` 抹掉，属设计如此，不是「图标被吃掉」那类事故。
 */
const SKEL_ONLY = /^\s*<span class="skel"[^>]*><\/span>\s*$/;

test('[data-i18n] 节点内不得有子元素（applyI18n 写 textContent 会抹掉它们）', () => {
  let total = 0;
  let skel = 0;
  for (const rel of HOSTS) {
    const nodes = i18nNodeContents(read(rel));
    total += nodes.length;
    const bad = nodes
      .filter((n) => /<[a-z]/i.test(n.inner))
      .filter((n) => {
        if (SKEL_ONLY.test(n.inner)) {
          skel++;
          return false;
        }
        return true;
      })
      .map((n) => `${rel} data-i18n="${n.key}" 内含子元素：${n.inner.trim().slice(0, 60)}`);
    assert.deepEqual(bad, [], bad.join('\n'));
  }
  // 零匹配守卫：index.html 至少有几百个 data-i18n，扫到个位数说明扫描本身坏了
  assert.ok(total > 200, `只扫到 ${total} 个 [data-i18n] 节点，扫描不作数`);
  // 豁免通道自身也要有下限：S15 点名了状态页整列 `.k`，一条都没扫到说明占位条被改没了
  assert.ok(skel >= 10, `只有 ${skel} 个 .skel 占位条走豁免，S15 的状态页 .k 占位条丢了`);
});

test('要带图标的按钮，data-i18n 已从 <button> 移进内层 <span>（§2.4 按钮结构）', () => {
  const html = read('src/renderer/index.html');
  // §9.2 点名的清单：这些按钮本体上不得再挂 data-i18n
  const MOVED = [
    'btn-refresh-cards',
    'btn-open-logs',
    'btn-import',
    'btn-clear-manual',
    'btn-import-opp',
    'btn-clear-opp',
    'btn-decklib-add',
    'btn-decklib-save-current',
    'btn-builder-encode',
    'btn-builder-save',
    'btn-builder-copy',
    'btn-builder-clear',
    'btn-export-csv',
    'btn-settings-backup',
    'btn-share-image',
    'btn-clear-matches',
    'btn-matches-more',
    'btn-http-overlay-copy',
    'btn-http-overlay-rotate',
    'btn-reset-overlay',
    'fatal-banner-dismiss',
    'clipboard-import',
    'clipboard-dismiss',
  ];
  for (const id of MOVED) {
    const at = html.indexOf(`id="${id}"`);
    assert.ok(at > 0, `index.html 缺按钮 #${id}`);
    // 取开标签整体
    const open = html.lastIndexOf('<', at);
    const close = html.indexOf('>', at);
    const tag = html.slice(open, close + 1);
    assert.doesNotMatch(tag, /data-i18n=/, `#${id} 的 data-i18n 仍挂在 <button> 本体上`);
  }
  // 反向：TS 写这些按钮的文案时必须经 btnLabel（否则会连图标一起抹掉）
  const dom = read('src/renderer/src/shared/dom.ts');
  assert.match(dom, /export function btnLabel\(/);
});

/* ───────────────────────── 2. i18n 键集合 ───────────────────────── */

test('zh-CN 与 en-US 键集合完全一致，且总数不低于合并后回填的下限', () => {
  const zh = locale('zh-CN');
  const en = locale('en-US');
  const zhKeys = Object.keys(zh);
  const enKeys = Object.keys(en);
  assert.deepEqual(
    zhKeys.filter((k) => !(k in en)),
    [],
    'en-US 缺键',
  );
  assert.deepEqual(
    enKeys.filter((k) => !(k in zh)),
    [],
    'zh-CN 缺键',
  );
  // 两个键集合相等已由上面两条 deepEqual 证明；这里只核对总数不低于下限
  // （IR-G2-06：改等值为下限，避免并行包各自加键时在这个数字上互相冲突）。
  assert.ok(
    zhKeys.length >= EXPECTED_I18N_KEYS,
    `文案键数从 ${EXPECTED_I18N_KEYS} 降到了 ${zhKeys.length}——像是漏合并或误删了一批键`,
  );
  // 值不得为空串 / 非字符串
  for (const [lang, dict] of [
    ['zh-CN', zh],
    ['en-US', en],
  ] as const) {
    const bad = Object.entries(dict)
      .filter(([, v]) => typeof v !== 'string' || v.length === 0)
      .map(([k]) => k);
    assert.deepEqual(bad, [], `${lang} 有空值键：${bad.join(', ')}`);
  }
});

test('战棋种族白名单每一族都有 race.* 文案键（缺键时随从池 chip 走 tEnum 回退）', () => {
  assert.ok(BG_TRIBE_RACES.length > 0, '扫描面非空');
  for (const lang of ['zh-CN', 'en-US']) {
    const dict = locale(lang);
    const missing = BG_TRIBE_RACES.filter((r) => !(`race.${r}` in dict));
    assert.deepEqual(missing, [], `${lang} 缺 race.* 键`);
  }
  assert.equal(locale('zh-CN')['race.ABERRATION'], '畸变');
  assert.equal(locale('en-US')['race.ABERRATION'], 'Aberration');
});

test('破坏性动作只确认一遍：清除战绩没有原生对话框的文案键', () => {
  // 「清除全部战绩」原先确认两遍——渲染层 modal 一遍、主进程 dialog.showMessageBox 一遍，
  // 两段措辞还几乎相同。确认现在只在 modal 里做（UI 规范 §4.3），原生框那组键随之删除；
  // 键一旦回来，就说明某一侧又加回了第二道确认框。两个壳读的是同一份 locales，这条对
  // Electron 与 Tauri 同时生效。
  for (const lang of ['zh-CN', 'en-US'] as const) {
    const dict = locale(lang);
    const revived = Object.keys(dict).filter((k) => k.startsWith('dialog.clearMatches.'));
    assert.deepEqual(revived, [], `${lang} 又出现了原生确认框的文案键`);
    assert.ok(dict['modal.clearMatches.body'], `${lang} 缺 modal.clearMatches.body`);
  }
  // 备份与回滚口径从原生框的 detail 搬进了 modal 正文，不能只剩一句「将删除全部对局记录」
  assert.match(locale('zh-CN')['modal.clearMatches.body']!, /备份|回滚/);
  assert.match(locale('en-US')['modal.clearMatches.body']!, /back(ed)? up|rolls back/i);
});

test('IR-E-20：英文界面「普通模式」不再借用与「悬浮层展示档位 / 标准赛制」相同的 Standard', () => {
  // 英文普通模式设置页曾同屏出现三个「Standard」：普通模式（onboard.uiMode.normal）、
  // 显示内容档位（settings.overlayDensity.standard）、标准模式（ft.FT_STANDARD）。
  // 后两者是各自领域约定俗成的术语，改的是最不受约束的「模式名」。
  const en = locale('en-US');
  assert.notEqual(en['onboard.uiMode.normal'], 'Standard');
  assert.notEqual(en['onboard.uiMode.normal'], en['settings.overlayDensity.standard']);
  assert.notEqual(en['onboard.uiMode.normal'], en['ft.FT_STANDARD']);
});

test('UI 升级新增的文案分组都在（每组抽查，防整组漏收）', () => {
  const zh = locale('zh-CN');
  const en = locale('en-US');
  // §10 新增文案表里每个前缀各抽一个代表键
  const SAMPLES = [
    'onboard.title',
    'onboard.step.hsPath',
    'onboard.uiMode.normal',
    'status.hero.ok',
    'status.health.ok',
    'status.readiness',
    'act.restarted',
    'act.goSettings',
    'tools.adjust',
    'tools.lockedToast',
    'legend.title',
    // IR-G1c-12：原来这里的 'skin.group' 已被 'settings.group.appearance' 取代（同一句
    // 「外观」），生产代码零引用，只有这份抽样表自己在钉住它、掩盖它其实已经是孤儿——
    // 删这一行后随之从两份 locales 删掉那个键，'skin.*' 前缀仍有下面两条覆盖
    'skin.preset.slate.name',
    'toast.imported',
    'modal.confirm',
    'modal.cancel',
    'modal.hotkeyClear.title',
    'modal.hotkeyClear.bodyFor',
    'skin.baseAuto',
    'waiting.title',
    'matches.filterMore',
    'matches.clearFilters',
    'deck.matchupTitle',
    'arena.loadMoreRuns',
    'overlay.secretHint',
    // IR-G1c-12：同理，'state.sample' 生产零引用（生产用的是带 {n} 的 'state.sampleN'），
    // 只被这份抽样表自己钉住，一并删掉键；'state.*' 前缀仍有下面这条覆盖
    'state.lowSample',
    'settings.group.appearance',
    'settings.hotkeyCapture',
  ];
  for (const key of SAMPLES) {
    assert.ok(zh[key], `zh-CN 缺 ${key}`);
    assert.ok(en[key], `en-US 缺 ${key}`);
  }
  // 九个内置预设的名字与描述都要成对（§7.3）
  for (const id of [
    'slate',
    'ink',
    'charcoalGold',
    'deepSea',
    'ivory',
    'highContrast',
    'colorblind',
    'streamer',
    'photo',
  ]) {
    assert.ok(zh[`skin.preset.${id}.name`], `zh-CN 缺 skin.preset.${id}.name`);
    assert.ok(zh[`skin.preset.${id}.desc`], `zh-CN 缺 skin.preset.${id}.desc`);
  }
});

test('data-i18n* 引用的键在两份 locale 里都存在（含 -aria / -tip）', () => {
  const zh = locale('zh-CN');
  const en = locale('en-US');
  let seen = 0;
  for (const rel of HOSTS) {
    const html = read(rel);
    for (const m of html.matchAll(/\bdata-i18n(?:-placeholder|-aria|-tip)?="([^"]+)"/g)) {
      const key = m[1]!;
      seen += 1;
      assert.ok(zh[key], `${rel} 引用了 zh-CN 里没有的键 ${key}`);
      assert.ok(en[key], `${rel} 引用了 en-US 里没有的键 ${key}`);
    }
  }
  assert.ok(seen > 200, `只扫到 ${seen} 处 data-i18n* 引用，扫描不作数`);
});

test('index.html 不得再写字面 aria-label / data-tip（切语言不跟着变）', () => {
  const html = read('src/renderer/index.html');
  // 曾经的写法是把「中文 / English」双语串直接塞进属性，切语言时纹丝不动，
  // 读屏用户两种语言各听一半。新增图标按钮请改挂 data-i18n-aria / data-i18n-tip。
  const bad = [...html.matchAll(/\s(aria-label|data-tip)="([^"]*)"/g)].map(
    (m) => `${m[1]}="${m[2]}"`,
  );
  assert.deepEqual(bad, [], `改挂 data-i18n-aria / data-i18n-tip：${bad.join(', ')}`);
  // 零匹配守卫：HTML 里剩下的 aria 标记（设置行那些已随行搬进 settingsMeta，由生成器写 aria-label）
  const ariaKeys = [...html.matchAll(/\bdata-i18n-aria="([^"]+)"/g)].length;
  assert.ok(ariaKeys >= 4, `只扫到 ${ariaKeys} 个 data-i18n-aria，扫描不作数`);
});

test('页头与侧栏同名（§10 末段：nav 与 *.title 值统一）', () => {
  for (const lang of ['zh-CN', 'en-US']) {
    const d = locale(lang);
    for (const [navKey, titleKey] of [
      ['nav.status', 'status.title'],
      ['nav.deck', 'deck.title'],
      ['nav.matches', 'matches.title'],
      ['nav.arena', 'arena.title'],
      ['nav.settings', 'settings.title'],
    ] as const) {
      assert.equal(d[titleKey], d[navKey], `${lang}：${titleKey} 应与 ${navKey} 同值`);
    }
  }
});

/* ───────────────────────── 3. 图标 sprite ───────────────────────── */

function symbolIds(svg: string): Set<string> {
  return new Set([...svg.matchAll(/<symbol\s+id="(i-[a-z0-9-]+)"/g)].map((m) => m[1]!));
}

test('icons.svg：symbol id 唯一，且覆盖规范 §2.4 的 68 枚清单', () => {
  const svg = read('src/renderer/icons.svg');
  const ids = [...svg.matchAll(/<symbol\s+id="(i-[a-z0-9-]+)"/g)].map((m) => m[1]!);
  assert.ok(ids.length >= 68, `sprite 只有 ${ids.length} 枚 symbol，低于规范 §2.4 的 68 枚`);
  assert.equal(new Set(ids).size, ids.length, 'symbol id 有重复');
  // §2.4 清单里每组抽查（导航 6 / 状态 7 / 动作 / 工具 / 炉石语义 / 其他）
  for (const id of [
    'i-status',
    'i-deck',
    'i-library',
    'i-matches',
    'i-arena',
    'i-settings',
    'i-ok-f',
    'i-warn-f',
    'i-err-f',
    'i-info-f',
    'i-sample-f',
    'i-unknown',
    'i-loading',
    'i-play',
    'i-refresh',
    'i-folder',
    'i-download',
    'i-trash',
    'i-search',
    'i-close',
    'i-chevron-down',
    'i-eye',
    'i-eye-off',
    'i-pin',
    'i-lock',
    'i-drag',
    'i-resize',
    'i-reset',
    'i-filter',
    'i-more',
    'i-sliders',
    'i-layers',
    'i-sparkle',
    'i-gift',
    'i-forge',
    'i-steal',
    'i-buff',
    'i-link',
    'i-star-f',
    'i-diamond-f',
    'i-brush-f',
    'i-sword',
    'i-shield',
    'i-spell',
    'i-mana',
    'i-heart-f',
    'i-timer',
    'i-question',
    'i-note',
    'i-arrow-right-f',
    'i-tier',
    'i-undo',
    'i-opacity',
    'i-text-size',
    'i-scale',
    'i-minion',
    'i-face',
  ])
    assert.ok(new Set(ids).has(id), `icons.svg 缺 §2.4 清单里的 ${id}`);
});

test('两份 HTML 引用的每个 #i-* 都能解析到 symbol；sprite 与 icons.svg 同步', () => {
  const ids = symbolIds(read('src/renderer/icons.svg'));
  let refs = 0;
  for (const rel of HOSTS) {
    const html = read(rel);
    // 内联 sprite 与源文件一致（去空白比较，prettier 会重排这段）
    const start = html.indexOf('<!-- icons:start');
    const end = html.indexOf('<!-- icons:end -->');
    assert.ok(start > 0 && end > start, `${rel} 缺 icons:start / icons:end 标记`);
    const inlined = symbolIds(html.slice(start, end));
    assert.deepEqual(
      [...inlined].sort(),
      [...ids].sort(),
      `${rel} 内联的 sprite 与 icons.svg 不同步，请跑 node scripts/sync-icons.mjs`,
    );

    // 标记之外的正文里的每个 <use href="#i-*"> 都必须能解析
    const bodyOnly = html.slice(0, start) + html.slice(end);
    const used = [...bodyOnly.matchAll(/<use\s+href="#(i-[a-z0-9-]+)"/g)].map((m) => m[1]!);
    refs += used.length;
    const missing = [...new Set(used)].filter((id) => !ids.has(id));
    assert.deepEqual(missing, [], `${rel} 引用了不存在的图标：${missing.join(', ')}`);
  }
  assert.ok(refs > 30, `两份 HTML 一共只引用了 ${refs} 处图标，扫描不作数`);
});

/**
 * 只在**代码里的字符串字面量**中找 `#i-*`：注释里的 `<use href="#i-x"/>` 是写法示例，
 * 不是真引用，连它一起扫会让这条锁变成「注释拼写检查」。逐字符走一遍，
 * 跟踪「在不在字符串 / 注释里」，把注释整段抹成空格（保留长度与换行，报错行号不漂）。
 */
function stripComments(src: string): string {
  const out = src.split('');
  let i = 0;
  let quote: string | null = null;
  while (i < src.length) {
    const c = src[i]!;
    const next = src[i + 1];
    if (quote) {
      if (c === '\\') i += 2;
      else {
        if (c === quote) quote = null;
        i++;
      }
      continue;
    }
    if (c === "'" || c === '"' || c === '`') {
      quote = c;
      i++;
      continue;
    }
    if (c === '/' && next === '/') {
      while (i < src.length && src[i] !== '\n') out[i++] = ' ';
      continue;
    }
    if (c === '/' && next === '*') {
      const end = src.indexOf('*/', i + 2);
      const stop = end < 0 ? src.length : end + 2;
      for (; i < stop; i++) if (src[i] !== '\n') out[i] = ' ';
      continue;
    }
    i++;
  }
  return out.join('');
}

test('渲染层 TS 里写死的 #i-* 也都存在（<use href> 与 setAttribute 两种写法）', () => {
  const ids = symbolIds(read('src/renderer/icons.svg'));
  const dir = path.join(ROOT, 'src/renderer/src');
  const files: string[] = [];
  const walk = (d: string): void => {
    for (const name of fs.readdirSync(d)) {
      const full = path.join(d, name);
      if (fs.statSync(full).isDirectory()) walk(full);
      else if (full.endsWith('.ts')) files.push(full);
    }
  };
  walk(dir);
  assert.ok(files.length > 20, `只收集到 ${files.length} 个渲染层 TS 文件，扫描不作数`);
  const missing: string[] = [];
  let scanned = 0;
  for (const file of files) {
    const src = stripComments(fs.readFileSync(file, 'utf8'));
    // 两种写法：`<use href="#i-ok-f">` 的 '#i-*'，以及传给图标助手的裸 id 'i-ok-f'
    for (const m of src.matchAll(/['"`]#?(i-[a-z0-9-]+)['"`]/g)) {
      scanned++;
      if (!ids.has(m[1]!)) missing.push(`${path.relative(ROOT, file)}: #${m[1]}`);
    }
  }
  // 零匹配守卫：注释剥离写坏了会把整份源码吃掉，扫描随之静默全绿
  assert.ok(scanned > 20, `TS 里只扫到 ${scanned} 处 i-* 图标字面量，扫描不作数`);
  assert.deepEqual(missing, [], `TS 引用了不存在的图标：\n${missing.join('\n')}`);
});

/* ───────────────────────── 4. 第 2 档新节点存在 ───────────────────────── */

test('第 2 档新增的宿主节点都在（TS 侧全部按「缺节点就跳过」降级，少一个就是静默失效）', () => {
  const index = read('src/renderer/index.html');
  for (const id of [
    'banner-stack',
    'toast-host',
    'hm-tip',
    'hm-modal',
    'hm-modal-title',
    'hm-modal-body',
    'hm-modal-confirm',
    'hm-modal-cancel',
    'onboard-card',
    'health-pill',
    'btn-lang-quick',
    'btn-filter-more',
    'settings-search',
    'skin-presets',
    'skin-preview',
    // 外观组的设置行现在由 shared/settingsMeta.SETTING_ROWS 生成（见下一条用例），
    // 留在 HTML 里的只有非行节点：高级层 JSON、引导按钮。
    'set-skin-json',
    'btn-onboard-reshow',
    'btn-restore-prev',
  ])
    assert.ok(index.includes(`id="${id}"`), `index.html 缺 #${id}`);
  for (const cls of [
    'page-head',
    'page-tools',
    'status-hero',
    'st-group',
    'metric-row',
    'metric-strip',
    'filter-bar',
    'settings-nav',
    'setting-row',
    'empty-state',
  ])
    assert.ok(index.includes(cls), `index.html 缺 .${cls}`);

  const overlay = read('src/renderer/overlay.html');
  for (const cls of [
    'panel-title-row',
    'panel-sub-row',
    'panel-tools',
    'tools-pop',
    'alert-line',
    'waiting-card',
    'counter-more',
    'resize-grip',
    'klass-dot',
  ])
    assert.ok(overlay.includes(cls), `overlay.html 缺 .${cls}`);
});

test('设置行的键与 id 全局唯一（生成的 + index.html 手写的合起来算）', () => {
  const index = read('src/renderer/index.html');
  const handwrittenKeys = [...index.matchAll(/\bdata-setting="(\w+)"/g)].map((m) => m[1]!);
  const generatedKeys = SETTING_ROWS.map((r) => r.key).filter((k): k is string => !!k);
  const keys = [...handwrittenKeys, ...generatedKeys];
  // 一个键出现两次，flashSettingFailed / setSaveDot 只会命中第一个（§0.1 #22）
  const dupKeys = [...new Set(keys.filter((k, i) => keys.indexOf(k) !== i))];
  assert.deepEqual(dupKeys, [], `data-setting 重复：${dupKeys.join(', ')}`);
  assert.ok(keys.length > 40, `只扫到 ${keys.length} 个 data-setting，扫描不作数`);
  for (const key of ['overlayOpacity', 'overlayScale', 'overlayFontScale']) {
    assert.ok(keys.includes(key), `设置面丢了 ${key}`);
  }

  // id 同样不能撞：生成器按 id 定位控件，撞了就是另一行被改掉
  const handwrittenIds = [...index.matchAll(/\bid="([\w-]+)"/g)].map((m) => m[1]!);
  const ids = [...handwrittenIds, ...SETTING_ROWS.map((r) => r.id)];
  const dupIds = [...new Set(ids.filter((i, n) => ids.indexOf(i) !== n))];
  assert.deepEqual(dupIds, [], `id 重复：${dupIds.join(', ')}`);
});

test('EN-17：两份 HTML 的 CSP 不再放行 file:（Tauri 下皮肤底图经 convertFileSrc 走 asset 协议）', () => {
  for (const rel of HOSTS) {
    const html = read(rel);
    const csp = /content="([^"]*img-src[^"]*)"/.exec(html)?.[1];
    assert.ok(csp, `${rel} 缺 CSP meta`);
    const imgSrc = /img-src([^;]*)/.exec(csp)?.[1] ?? '';
    assert.ok(imgSrc.includes('data:'), `${rel} 的 img-src 丢了 data:`);
    // file:// 在 Tauri 页面源（tauri: / http://tauri.localhost）下本就被 webview 按跨源拦截，
    // 留着只是多开一个口子；asset: 来源由 stage-tauri-frontend 的 TAURI_CSP_ADDITIONS 追加
    assert.doesNotMatch(csp, /(^|[\s;])file:/, `${rel} 的 CSP 不该再放行 file:`);
  }
});
