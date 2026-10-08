/**
 * 宿主 HTML 的结构契约（FINAL-SPEC v1.1 §9.2「第 2 档 · 测试」）。
 *
 * 三条硬约束：
 *   1. `[data-i18n]` 节点内**不得有子元素** —— `applyI18n` 写的是 `textContent`，
 *      有子元素就会被整个抹掉（这正是「给按钮加图标」必须把 data-i18n 挪进内层 `<span>` 的原因）；
 *   2. i18n 键集合 zh / en 完全一致，且总数等于常量（改文案表必须同步改常量）；
 *   3. 每个 `<use href="#i-*">` 都能在 icons.svg 里找到对应 `<symbol>`，
 *      且宿主 HTML 内联的 sprite 与 icons.svg 保持同步。
 *
 * 同样遵守 §9.1 的「零匹配不算通过」：每条扫描先断言扫描面非空。
 *
 * r15（删 TS 主窗）：`src/renderer/index.html` 随 TS 主窗删除，宿主 HTML 只剩悬浮层 / 独立面板窗的
 * `overlay.html`（出货仍是 TS）。只锁 index.html 的三条（按钮结构、字面 aria-label、第 2 档主窗节点）与
 * 「设置行键 / id 全局唯一」随之删除：主窗 DOM 由 hm-ui 产出（D2 截图对拍 + cascade-smoke），设置行
 * 键 / id 唯一由宿主 `hm_app::settings::ui_schema_tests::{every_schema_key_has_exactly_one_row_or_is_registered_hidden,
 * ids_are_unique_and_groups_are_contiguous_in_nav_order}` 锁住。各条零匹配守卫按 overlay.html 的实数重定。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string =>
  fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
// r15-prep-stack：TS 主窗页（r15-rebase-main）与 TS 悬浮层页（r15-del-ovl-ts）都已删除，仓库里不再有 TS 宿主 HTML。
// 只扫宿主 HTML 的几条（data-i18n 无子元素、data-i18n* 键在位、#i-* 引用与内联 sprite、第 2 档宿主节点、EN-17 CSP）
// 随之整条删除：hm-ui 两页的同类扫描在 xtask locks::dom_i18n（host_use_refs_resolve_and_sprite_comes_from_icons_svg、
// en_17_host_csp_has_no_file_scheme 等）；「渲染层 TS 里写死的 #i-*」的扫描面（TS 渲染层）也已不在，同删。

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

// r15-del-ovl-ts：「战棋种族白名单每一族都有 race.* 文案键…」读的是已删的 src/shared/bgTribes.ts（悬浮层专用）→
// xtask locks::dom_i18n::every_bg_tribe_has_race_copy（白名单以 Rust BG_TRIBE_RACES 为真源；ledger §4.4 domI18n 158 / §8）。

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

