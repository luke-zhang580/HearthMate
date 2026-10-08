/**
 * i18n 残留（改进计划 UI-16）：悬浮层英文写死的 aria-label、全角冒号拼接、`⚔` 字符当图标、
 * 复数未处理、英文副标题超预算。全部在 happy-dom 里跑真模块断言真输出。
 *
 * r15（删 TS 主窗）：主窗专用的两条（战绩明细「标签：值」模板——appMatches/detail；段位按 locale 拼——
 * ui/rankText + app.ts 源码锁）随 TS 主窗删除。落点：hm-ui `pages::matches::detail::tests::meta_lines_skip_unknown_format`
 * 与 `pages::matches::trend` 的段位用例、宿主 `hm_app::status_page` 的 `rank_tier` / rankDetail 结构化文案。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const load = (lang: string): Record<string, string> =>
  JSON.parse(fs.readFileSync(path.join(ROOT, `locales/${lang}.json`), 'utf8')) as Record<
    string,
    string
  >;
const ZH = load('zh-CN');
const EN = load('en-US');

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface I18nModule {
  applyI18nAttrs(root?: unknown): void;
  fmtPlural(key: string, n: number, vars?: Record<string, string | number>): string;
}

test('fmtPlural：英文 n=1 取 .one、其余取基键；中文只有 other 一档', async () => {
  await withDom('<div></div>', async () => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    const { fmtPlural } = await importRenderer<I18nModule>('shared/i18n.js');
    let st = { lang: 'en-US', i18n: EN };
    ctx.initSharedState(() => st);
    assert.equal(fmtPlural('deck.cards', 1), '1 card');
    assert.equal(fmtPlural('deck.cards', 2), '2 cards');
    assert.equal(fmtPlural('deck.cards', 0), '0 cards');
    assert.equal(fmtPlural('overlay.oppHandAged', 1), 'Held 1 turn');
    assert.equal(fmtPlural('status.hero.warn', 1), '1 item needs attention');
    st = { lang: 'zh-CN', i18n: ZH };
    assert.equal(fmtPlural('deck.cards', 1), ZH['deck.cards']!.replace('{n}', '1'));
    // 缺 .one 变体时退回基键，不显示键名
    st = { lang: 'en-US', i18n: { ...EN, 'deck.cards.one': undefined } as never };
    assert.equal(fmtPlural('deck.cards', 1), '1 cards');
  });
});

test('每个 .one 变体都有基键，且两种语言成对（复数变体不是孤儿键）', () => {
  const ones = Object.keys(EN).filter((k) => k.endsWith('.one'));
  assert.ok(ones.length >= 6, `只扫到 ${ones.length} 个 .one 变体，扫描不作数`);
  for (const k of ones) {
    const base = k.slice(0, -'.one'.length);
    assert.ok(base in EN && base in ZH, `${k} 没有基键 ${base}`);
    assert.ok(k in ZH, `zh-CN 缺 ${k}`);
  }
});

// r15-del-ovl-ts：「悬浮层：工具条按钮与三枚拖柄的 aria-label 全部来自 locale…」读的是已删的 TS 悬浮层页 overlay.html →
// hm-ui `overlay/tools.rs` tool_buttons_match_overlay_html、`stage/hand_markers.rs` handle_label_follows_window_tracking；
// 键存在由 hm-ui source_gate_tests.rs 管（docs/rust/ts-test-ledger.md §4.3 rendererI18nResidue 62）。

// r15-del-ovl-ts：原用例前半段「副标题 chip 图标走 <svg><use>」驱动的是已删的 overlayConstructed/ui.ts →
// hm-ui `overlay/deck/header.rs` sub_chips_follow_deck_ts_order；这里只留 locale 一半（另见 xtask
// locks::copy::locales_carry_no_glyph_icons，docs/rust/ts-test-ledger.md §4.3 rendererI18nResidue 95）。
test('副标题 chip：locale 里不留 ⚔ 之类字符图标，英文历史交手短版放得进 chip', () => {
  for (const [lang, dict] of [
    ['zh-CN', ZH],
    ['en-US', EN],
  ] as const) {
    const bad = Object.entries(dict).filter(([, v]) => /[⚔⚡★☆✓✔✎✋]/u.test(v));
    assert.deepEqual(bad, [], `${lang} 里还有字符图标`);
  }
  // 英文短版：chip 里的历史交手战绩不超过 8 个字符（「vs you 3W-2L」在 280px 面板放不下）
  assert.ok(EN['overlay.rematchShort']!.replace('{w}', '9').replace('{l}', '9').length <= 8);
});

/* ───────────── D1-10：UI-16 修漏——复数与全角标点 ───────────── */

/**
 * 英文模板里「计数 + 可数名词复数」的写法（`{n} games`）必须有 `.one` 变体，且所有调用点走
 * fmtPlural——否则英文界面出现「Tracking threads restarted 1 times」「Cleared 1 matches」。
 * 计数恒远大于 1 的（卡库张数、模拟局数、token 数、上限值）列白名单并写明理由。
 */
const PLURAL_EXEMPT: Readonly<Record<string, string>> = {
  'cards.ready': '卡库张数恒为上万',
  'builder.count': '{cap} 是 30 / 40 上限',
  'builder.full': '{cap} 是 30 / 40 上限',
  'matches.cacheFull': '本地列表上限（数千）',
  'overlay.bgPoolLeft': '「yours」不是复数名词（误报）',
  'status.storeIssue.corruptElements': '「{dropped}/{total} entries」是分数读法，名词随分母',
  'stats.activeScope': '{n} 是活跃窗口上限常量（数千）',
  'skin.issue.hueGuard': '「{name} status」不是复数名词（误报）',
  'arena.packageScored': '「{m} of {n} cards」是分数读法，名词随分母；{n} 是传说组张数（恒 ≥ 2）',
  'metaDecks.stats': '环境卡组按 META_DECKS_MIN_GAMES（100）过滤，局数恒 ≥ 100',
  'metaDecks.note': '环境卡组按 META_DECKS_MIN_GAMES（100）过滤，局数恒 ≥ 100',
  'matrix.thinTip': '{min} 是样本阈值常量 MATRIX_SAMPLE_MIN（5）',
  'matrix.draft.source': '「{source} public stats」的 stats 不是计数名词（误报）',
  'matrix.draft.addedItem': '云端按局数取前 REFRESH_TOP_N（24）个原型，局数恒为数百以上',
  'matrix.draft.skippedItem': '云端按局数取前 REFRESH_TOP_N（24）个原型，局数恒为数百以上',
};

test('D1-10：英文「{计数} 名词s」都有 .one 变体，调用点一律 fmtPlural', () => {
  const nounAfterCount = /\{(\w+)\}\s+(?:\w+\s+)?([a-z]+s)\b/i;
  const need: string[] = [];
  for (const [k, v] of Object.entries(EN)) {
    if (k.endsWith('.one') || `${k}.one` in EN) continue;
    const m = nounAfterCount.exec(v);
    if (!m) continue;
    if (/^(is|was|has|its|this|plus|vs|as|us)$/i.test(m[2]!)) continue;
    if (k in PLURAL_EXEMPT) continue;
    need.push(`${k}：${v}`);
  }
  assert.deepEqual(need, [], '这些键英文 n = 1 时读作「1 games」：');

  // r15：「调用点一律 fmtPlural」那一半扫的是 TS 渲染层（src/renderer/src），TS 两窗删后只剩十余个共享模块、扫描面不作数，
  // 随之删除；hm-ui 调用点由 i18n-audit 的 RUST_PLURAL 识别与 hm-ui source_gate_tests 管。
});

// r15：「D1-10：渲染层界面字符串不写死全角标点」扫的是 TS 渲染层字符串字面量（守卫 > 2000），TS 两窗删后扫描面不作数，
// 整条删除；hm-ui 的同类检查归 xtask locks（ledger §4.3 rendererI18nResidue）。
