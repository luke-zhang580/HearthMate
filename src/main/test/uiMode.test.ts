/**
 * 「普通 / 专家模式」的回归锁。
 *
 * 和 tokens.test.ts 同样是**源码锁**：成文时渲染层进不了 .test-dist、Electron 在 CI 里也起不来，
 * 只能断言「那条判定确实按这个形态存在」。所以每条扫描都先断言扫描面非空
 * （文件读到了、命中数 > 0），再断言内容——grep 型断言零匹配会静默全绿。
 * 渲染层 TS 现已编译到 .test-dist/renderer/js，新增用例请按 fixtures/dom.ts 写真 DOM 断言。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { defaultSettings } from '../settings';
import { SETTING_SCHEMA, SETTING_ENUM_VALUES } from '../settingsSchema';
import { migrateV2toV3, CURRENT_SETTINGS_VERSION } from '../settingsMigrate';
import {
  NORMAL_MODULE_OFF,
  UI_MODE_SHOW_KEYS,
  uiModeCounterModes,
  uiModeShowPatch,
} from '../../shared/uiMode.js';
import { SPECIAL_COUNTER_IDS } from '../../shared/counters.js';

const ROOT = path.resolve(__dirname, '../../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 200, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};
const walk = (dir: string, out: string[] = []): string[] => {
  for (const name of fs.readdirSync(path.join(ROOT, dir))) {
    const rel = `${dir}/${name}`;
    if (fs.statSync(path.join(ROOT, rel)).isDirectory()) walk(rel, out);
    else if (rel.endsWith('.ts')) out.push(rel);
  }
  return out;
};

/* ───────────────── 设置键本身 ───────────────── */

test('uiMode：全新安装默认 normal，老用户迁移落 expert', () => {
  assert.equal(defaultSettings('zh-CN').uiMode, 'normal');
  // 升级不得把老用户习惯的完整界面悄悄砍简（沿用 v1→v2「不得被改现状」口径）
  assert.equal(migrateV2toV3({}).uiMode, 'expert');
  assert.equal(CURRENT_SETTINGS_VERSION, 3);
});

test('uiMode：schema 只认两个值', () => {
  assert.equal(SETTING_SCHEMA.uiMode, 'enum');
  assert.deepEqual([...SETTING_ENUM_VALUES.uiMode], ['normal', 'expert']);
});

test('helpLevel 已彻底删除（留着会和模式开关重复调同一个复杂度）', () => {
  const files = [...walk('src/main'), ...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  assert.ok(files.length > 100, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  // 遍历时不能用 read() 的体积守卫：src/main/types.ts 只是个 110 字节的再导出桩，
  // 合法地小。这里该守的是「文件数」（上面已断言 > 100），不是每个文件的大小。
  const hits = files.filter((f) => /helpLevel/i.test(fs.readFileSync(path.join(ROOT, f), 'utf8')));
  assert.deepEqual(hits, [], `仍引用 helpLevel：${hits.join(', ')}`);
  for (const rel of ['locales/zh-CN.json', 'locales/en-US.json', 'src/renderer/index.html']) {
    assert.doesNotMatch(read(rel), /helpLevel/i, `${rel} 仍含 helpLevel`);
  }
});

/* ───────────────── 判定口径 ───────────────── */

test('模式判定一律写 !== expert —— 缺 state 时必须安全地落到普通', () => {
  const files = walk('src/renderer/src');
  // 与 helpLevel 那条同理：遍历全量文件时守的是「文件数」，不是每个文件的大小
  //（renderer 里合法地存在只有几行的再导出桩，套 read() 的 200 字节门槛会无关地红）
  assert.ok(files.length > 30, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  let checked = 0;
  const bad: string[] = [];
  for (const rel of files) {
    const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
    for (const m of src.matchAll(/uiMode\s*(===|!==)\s*'(normal|expert)'/g)) {
      checked++;
      // 允许 `=== 'expert'`（判专家）与 `!== 'expert'`（判普通）；
      // `=== 'normal'` 会在 uiMode 缺值时判成专家，等于把全套复杂界面塞给新用户
      if (m[2] === 'normal') bad.push(`${rel}: ${m[0]}`);
    }
  }
  assert.ok(checked >= 5, `只扫到 ${checked} 处 uiMode 判定，扫描不作数`);
  assert.deepEqual(bad, [], `这些判定在缺值时会倒向专家：\n${bad.join('\n')}`);
});

/* ───────────────── 关键牌已彻底移除 ───────────────── */

test('关键牌（gameChangers）已彻底移除 —— 留半截比没有更糟', () => {
  const files = [...walk('src/main'), ...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  assert.ok(files.length > 100, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  const hits = files.filter((f) =>
    /gameChanger/i.test(fs.readFileSync(path.join(ROOT, f), 'utf8')),
  );
  assert.deepEqual(hits, [], `仍引用 gameChangers：${hits.join(', ')}`);
  for (const rel of [
    'locales/zh-CN.json',
    'locales/en-US.json',
    'src/renderer/overlay.html',
    'src/renderer/styles/overlay.css',
  ])
    assert.doesNotMatch(read(rel), /gameChanger|gc-strip|gc-card/i, `${rel} 仍有关键牌残留`);
  // 三枚只为五分类加的图标随之退场
  const sprite = read('src/renderer/icons.svg');
  for (const ic of ['i-quest"', 'i-titan"', 'i-target"'])
    assert.ok(!sprite.includes(`id="${ic}`), `icons.svg 仍有 ${ic}`);
});

test('抽牌概率只回来「每行下一抽 %」这一处，整块记牌器区块 / 费用段 / 迷你曲线不回来', () => {
  // 2026-09-19：docs/12 §4.2 把「每行下一抽概率」按 README 的承诺恢复了（shared/overlay/prob.ts
  // + overlayProb.test.ts + overlayDeckDom.test.ts 锁行为）。不恢复的是当年一起删掉的另外三样：
  // 面板里那块独立的「记牌器统计」区块、按费用分段的 COST_BUCKETS、以及迷你法力曲线——
  // 它们在 280px 面板里占掉半屏，且与主窗卡组页的曲线图重复。
  const files = [...walk('src/main'), ...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  assert.ok(files.length > 100, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  const banned = /drawStats|drawBucket|COST_BUCKETS|manaCurveMini/;
  const hits = files.filter((f) => banned.test(fs.readFileSync(path.join(ROOT, f), 'utf8')));
  assert.deepEqual(hits, [], `仍引用已删的记牌器区块 / 费用段：${hits.join(', ')}`);
  for (const rel of [
    'locales/zh-CN.json',
    'locales/en-US.json',
    'src/renderer/styles/overlay.css',
    'src/renderer/styles/components-overlay.css',
    'src/renderer/styles/tokens.css',
  ])
    assert.doesNotMatch(read(rel), /drawStats|draw-stats|mana-curve|oppHoldChance/);
});

/* ───────────────── 战场宿主节点 ───────────────── */

test('战场部件的宿主节点都在，且初始 hidden（TS 侧一律「缺节点就跳过」）', () => {
  const html = read('src/renderer/overlay.html');
  for (const id of ['secret-cands']) {
    const re = new RegExp(`id="${id}"[^>]*class="[^"]*hidden`);
    assert.match(html, re, `overlay.html 缺 #${id}，或它没带 hidden`);
  }
  // 这个节点不该带 data-i18n：内容全由 TS 渲染，applyI18n 会把子节点抹掉
  for (const id of ['secret-cands']) {
    const tag = html.slice(html.indexOf(`id="${id}"`) - 200, html.indexOf(`id="${id}"`) + 200);
    assert.doesNotMatch(tag, new RegExp(`id="${id}"[^>]*data-i18n`), `#${id} 不该带 data-i18n`);
  }
});

test('战场部件不吃鼠标 —— 否则会吞掉屏幕中央的游戏点击', () => {
  const css = read('src/renderer/styles/overlay.css');
  const at = css.indexOf('.secret-cands {');
  assert.ok(at > 0, 'overlay.css 缺 .secret-cands');
  const block = css.slice(at, at + 2800);
  assert.match(block, /pointer-events:\s*none/, '.secret-cands 必须 pointer-events: none');
  assert.match(block, /top:\s*36vh/, '奥秘浮窗须在对手英雄/武器/奥秘计数下方');
});

/* ───────────────── 战场部件的闸门与节流（D1 / D2 / D6） ───────────────── */

test('贴屏浮窗闸门：inGame + showSecrets，且不得再套外层指纹', () => {
  const ov = read('src/renderer/src/overlay.ts');
  const at = ov.indexOf('const boardBase =');
  assert.ok(at > 0, 'overlay.ts 缺 boardBase 闸门');
  const gate = ov.slice(at, at + 400);
  // handMarksShouldShow 同口径：少了 inGame，对局结束后这两块会继续糊在游戏画面上
  assert.match(gate, /state\.game\.inGame/, 'boardBase 缺 inGame');
  assert.match(gate, /!soloPanel/, 'boardBase 缺 soloPanel');
  assert.match(gate, /!drafting/, 'boardBase 缺 drafting');
  assert.match(gate, /overlayEnabled/, 'boardBase 缺 overlayEnabled');
  // 简洁档（show* 全关）必须真的关掉它
  assert.match(gate, /boardBase && !!s\.showSecrets/, '奥秘候选浮窗未吃 showSecrets');

  // 外层指纹漏字段会把内容冻住（D1 的教训）：节流单点收在 overlayBoard 内部那份上。
  const fnAt = ov.indexOf('function renderOverlayBoard(');
  assert.ok(fnAt > 0, '找不到 renderOverlayBoard');
  const body = ov.slice(fnAt, ov.indexOf('\n}', fnAt));
  assert.doesNotMatch(body, /contentFp|lastBoardFp/, 'renderOverlayBoard 不得自带指纹早退（D1）');
});

/* ───────────────── 模式补丁的口径单源（D4 / D5） ───────────────── */

test('全新安装的默认值就是 normal 的那套模块开关 —— 不能等用户点完引导第 5 步', () => {
  const d = defaultSettings('zh-CN');
  assert.equal(d.uiMode, 'normal');
  const patch = uiModeShowPatch('normal') as Record<string, boolean>;
  const rec = d as unknown as Record<string, unknown>;
  for (const [key, want] of Object.entries(patch)) {
    assert.equal(rec[key], want, `defaultSettings.${key} 与 uiModeShowPatch('normal') 不一致`);
  }
  // 普通模式关掉的四项确实落在默认值里（这条是 D4 的正题：否则新用户拿到 54 项计数器）
  assert.ok(NORMAL_MODULE_OFF.length >= 4, '普通模式关掉的模块清单为空，扫描不作数');
  for (const key of NORMAL_MODULE_OFF) assert.equal(rec[key], false, `默认值里 ${key} 仍是 true`);
  // showSession 普通模式不动（它同时管状态页今日会话摘要）
  assert.equal(d.showSession, true);
  assert.ok(!(('showSession' as string) in patch), 'showSession 不该进普通模式的补丁');
  // counterModes 默认全 auto，与 uiModeCounterModes('normal', …) 等价
  assert.deepEqual(
    d.counterModes,
    uiModeCounterModes('normal', () => 'always'),
  );
});

test('uiModeShowPatch：专家全开、普通只关 NORMAL_MODULE_OFF 四项', () => {
  assert.equal(UI_MODE_SHOW_KEYS.length, 13, 'show* 全集数量变了，请同步 defaultSettings');
  const expert = uiModeShowPatch('expert') as Record<string, boolean>;
  assert.equal(Object.keys(expert).length, UI_MODE_SHOW_KEYS.length);
  assert.ok(
    Object.values(expert).every(Boolean),
    '专家模式必须把 13 个模块全打开（uiModeHint 就是这么写的）',
  );
  const normal = uiModeShowPatch('normal') as Record<string, boolean>;
  const off = Object.entries(normal)
    .filter(([, v]) => !v)
    .map(([k]) => k);
  assert.deepEqual([...off].sort(), [...NORMAL_MODULE_OFF].sort());
});

test('uiModeCounterModes：专家把 auto 抬成 always，但保留用户手调的 never', () => {
  const id = SPECIAL_COUNTER_IDS[0]!;
  const asNever = uiModeCounterModes('expert', () => 'never');
  assert.equal(asNever[id].mine, 'never', '专家模式不得把用户调好的 never 推平成 always');
  const asAuto = uiModeCounterModes('expert', () => 'auto');
  assert.equal(asAuto[id].mine, 'always');
  assert.equal(uiModeCounterModes('normal', () => 'never')[id].mine, 'auto');
});

test('模式补丁只有一份 —— 两个调用点都吃 shared/uiMode，不得再自带 show* 字面表', () => {
  for (const rel of ['src/renderer/src/app.ts', 'src/renderer/src/appSettings.ts']) {
    const src = read(rel);
    assert.match(src, /from '\.\.\/\.\.\/shared\/uiMode\.js'/, `${rel} 没吃 shared/uiMode`);
    // 两处此前各有一份 14 键字面表（SHOW_ALL_SETTINGS / SHOW_KEYS），expert 分支已经分叉过
    assert.doesNotMatch(src, /SHOW_ALL_SETTINGS|const SHOW_KEYS\b/, `${rel} 仍自带 show* 字面表`);
  }
});

/* ───────────────── 「显示内容」只有两档（D14） ───────────────── */

test('墓地不进普通模式关掉的模块清单，简洁档也必须打开', () => {
  assert.ok(!NORMAL_MODULE_OFF.includes('showGrave'), '普通模式补丁不得关墓地');
  assert.equal(uiModeShowPatch('normal').showGrave, true);
  const src = read('src/renderer/src/appSettings.ts');
  const lite = /lite:\s*\[([^\]]*)\]/.exec(src);
  assert.ok(lite, '找不到 DETAIL_ON.lite');
  assert.match(lite[1]!, /showGrave/, '简洁档必须打开 showGrave，不能把墓地藏进专家');
  const deck = read('src/renderer/src/overlayConstructed/deck.ts');
  const opp = read('src/renderer/src/overlayConstructed/opp.ts');
  assert.match(deck, /gravePanelVisible/, '卡组面板墓地须走 gravePanelVisible，不得只认 showGrave');
  assert.match(opp, /gravePanelVisible/, '对手面板墓地须走 gravePanelVisible');
  assert.doesNotMatch(
    deck.slice(deck.indexOf('function buildDeckBody')),
    /if\s*\(\s*!normal[\s\S]{0,200}showGrave/,
    '卡组面板不得用 !normal 包墓地',
  );
});

test('普通模式「显示内容」只有 简洁 / 标准 —— 没有名不副实的「全部」', () => {
  const src = read('src/renderer/src/appSettings.ts');
  const m = /const DETAIL_LEVELS: readonly DetailLevel\[\] = \[([^\]]*)\]/.exec(src);
  assert.ok(m, '找不到 DETAIL_LEVELS');
  const levels = [...m![1]!.matchAll(/'([a-z]+)'/g)].map((x) => x[1]);
  assert.deepEqual(levels, ['lite', 'standard']);
  // 普通模式下关键牌 / 奥秘 / 对手手牌推测等由渲染层硬早退，开关全开也回不来，
  // 所以那一档不能叫「全部」；对应文案键也必须一并删掉，免得留成孤儿
  for (const rel of ['locales/zh-CN.json', 'locales/en-US.json'])
    assert.doesNotMatch(read(rel), /settings\.overlayDensity\.all/, `${rel} 仍有孤儿档位文案`);
});

/* ───────────────── 深链在普通模式下必须可达（D3） ───────────────── */

test('深链先摘掉整组的 .hidden 再滚 —— 普通模式下折叠组是 display:none', () => {
  const set = read('src/renderer/src/appSettings.ts');
  const at = set.indexOf('export function revealSettingAnchor');
  assert.ok(at > 0, 'appSettings 缺导出 revealSettingAnchor');
  const fn = set.slice(at, at + 700);
  // 只 details.open = true 摘不掉 .hidden（display:none !important），页面会毫无反应
  assert.match(fn, /classList\.contains\('hidden'\)/, 'revealSettingAnchor 没处理 .hidden');
  assert.match(fn, /setHidden\(p, false\)/, 'revealSettingAnchor 没真的摘掉 .hidden');
  assert.match(fn, /p\.open = true/, 'revealSettingAnchor 没展开 <details>');

  // 深链原先有两份实现（app.ts / appArena.ts 各一份），这里曾逐份检查；
  // 现在只此一份（ui/deepLink.ts），行为由 rendererDeepLink.test.ts 用真 DOM 覆盖。
  assert.match(
    read('src/renderer/src/ui/deepLink.ts'),
    /revealSettingAnchor\(anchor\)/,
    '深链没过 revealSettingAnchor',
  );

  // 深链锚点里真正落在折叠组（而非普通模式那 12 行）的安装路径
  const app = read('src/renderer/src/app.ts');
  assert.ok(app.includes('set-hspath'), 'app.ts 不再深链 set-hspath？请同步本用例');
});

test('普通模式的搜索会告诉用户「还有 N 项在专家模式下」', () => {
  const src = read('src/renderer/src/appSettings.ts');
  assert.match(src, /function hiddenMatchCount\(/, '缺 hiddenMatchCount：搜不到就只剩一片空白');
  assert.match(src, /settings\.filterMoreInExpert/, '缺提示文案');
  for (const rel of ['locales/zh-CN.json', 'locales/en-US.json'])
    for (const key of [
      'settings.filterMoreInExpert',
      'settings.filterSwitchExpert',
      'settings.filterEmpty',
    ])
      assert.ok(read(rel).includes(key), `${rel} 缺 ${key}`);
});

/* ───────────────── 已排除候选复用现成类名（D9） ───────────────── */

test('奥秘候选的「已排除」走 buildCardRow 的 excluded，不另造同义类名', () => {
  const board = read('src/renderer/src/overlayBoard.ts');
  assert.match(board, /excluded: !c\.possible/, 'buildSecretRow 没用 buildCardRow 的 excluded');
  assert.doesNotMatch(board, /classList\.add\('out'\)/, '仍在造平行类名 .out');
  assert.doesNotMatch(read('src/renderer/styles/overlay.css'), /\.secret-cands \.row\.out/);
});

/* ───────────────── 对手手牌标记层（两档都出） / 回合单位 ───────────────── */

test('对手手牌标记层两档都出 —— 不进 NORMAL_MODULE_OFF，也不进「显示内容」的简洁例外', () => {
  // 2026-09-22 用户裁决推翻 34e2bb7 的移除：标记层回归（Firestone 口径）。
  // 原来这里是一条**产品决策锁**（全库不得出现 handMarks / showOppHand / overlayPosHandMarks），
  // 裁决一变它就只剩「挡住已批准的功能」这一个作用，故按新行为改写。
  // 锁的是裁决本身的两半：ROADMAP U2「对手手牌是对局事实类」→ 普通 / 专家都显示；
  // 34e2bb7 列的三条移除理由 → 新实现里各有对应物（vh 客户区坐标 / 胶囊 / 拖柄）。
  assert.ok(
    UI_MODE_SHOW_KEYS.includes('showOppHandMarkers'),
    '标记层开关没进模块开关全集，两处模式补丁就覆盖不到它',
  );
  assert.ok(
    !(NORMAL_MODULE_OFF as readonly string[]).includes('showOppHandMarkers'),
    '普通模式补丁不得关掉对手手牌标记层（对局事实类）',
  );
  assert.equal(uiModeShowPatch('normal').showOppHandMarkers, true);
  assert.equal(uiModeShowPatch('expert').showOppHandMarkers, true);
  assert.equal(defaultSettings('zh-CN').showOppHandMarkers, true, '全新安装默认要开');

  // 两个设置键在四处登记面上齐全（TS schema / 默认值 / 设置行 / Rust 白名单）
  assert.equal(SETTING_SCHEMA.showOppHandMarkers, 'bool');
  assert.equal(SETTING_SCHEMA.overlayPosOppHandMarkers, 'posPx');
  assert.deepEqual(defaultSettings('zh-CN').overlayPosOppHandMarkers, { x: -1, y: -1 });
  const rustSchema = read('crates/hm-app/src/settings.rs');
  for (const key of ['showOppHandMarkers', 'overlayPosOppHandMarkers'])
    assert.ok(rustSchema.includes(`("${key}", SettingKind::`), `Rust SETTING_SCHEMA 缺 ${key}`);

  // 34e2bb7 的三条理由逐条有对应物
  const geom = read('src/shared/overlay/geometry.ts');
  assert.match(geom, /export function handMarkersStageRect\(/, '缺舞台几何纯函数');
  assert.match(geom, /export function handArcOffsetVh\(/, '缺 Firestone 扇形落位表');
  const overlayHtml = read('src/renderer/overlay.html');
  assert.match(overlayHtml, /id="opp-hand-markers"/, 'overlay.html 缺标记层宿主');
  assert.match(overlayHtml, /id="opp-hand-markers-handle"/, '缺校准拖柄（本机唯一校准手段）');
  // 宿主不得挂 .panel：Tauri 侧按矩形做命中测试，会把整条透明带变成点击黑洞
  const host = /<div id="opp-hand-markers"[^>]*>/.exec(overlayHtml);
  assert.ok(host, '找不到标记层宿主开标签');
  assert.doesNotMatch(host[0], /class="[^"]*\bpanel\b/, '标记层宿主不得挂 .panel');
});

test('回合单位单源 —— TURN tag 与 NUM_TURNS_IN_HAND 都要过 gameRound', () => {
  // gameRound 随 shared/overlay 拆分落到 overlay/panel.ts（overlay.ts 现在只是再导出桶）
  const shared = read('src/shared/overlay/panel.ts');
  assert.match(shared, /export function gameRound\(turn: number\): number/, '缺 gameRound');
  // 真机报过「回合 5 / 在手 10 回合」：同屏两套单位，就是漏了这一步换算
  const deck = read('src/renderer/src/overlayConstructed/deck.ts');
  assert.match(
    deck,
    /fmt\('overlay\.turn', \{ n: gameRound\(game\.turn\) \}\)/,
    '回合行未过 gameRound',
  );
  // 我方手牌区已去掉，NUM_TURNS_IN_HAND 不再上屏；回合行仍必须走 gameRound。
  // 除 2 上取整只许有这一处实现
  for (const rel of [
    'src/renderer/src/overlayConstructed/deck.ts',
    'src/renderer/src/overlayHud.ts',
  ])
    assert.doesNotMatch(read(rel), /Math\.ceil\([^)]*turn[^)]*\/ 2\)/i, `${rel} 自己又除了一次 2`);
});
