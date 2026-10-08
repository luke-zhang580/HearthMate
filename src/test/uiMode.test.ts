/**
 * 「普通 / 专家模式」的回归锁。
 *
 * 和 tokens.test.ts 同样是**源码锁**：成文时渲染层进不了 .test-dist、Electron 在 CI 里也起不来，
 * 只能断言「那条判定确实按这个形态存在」。所以每条扫描都先断言扫描面非空
 * （文件读到了、命中数 > 0），再断言内容——grep 型断言零匹配会静默全绿。
 * 渲染层 TS 现已编译到 .test-dist/renderer/js，新增用例请按 fixtures/dom.ts 写真 DOM 断言。
 *
 * r15（删 TS 主窗）：`src/shared/uiMode.ts` 与 TS 主窗（appSettings / app / ui/deepLink / index.html）一起删除。
 * 只锁主窗那一半的用例按 r13 w3-test-port §2.2 的映射删掉——落点：
 *   - uiModeShowPatch / uiModeCounterModes → `hm_app::onboarding::tests::ui_mode_show_patch_matches_ts`、
 *     `hm_contract::counters_ui::tests::ui_mode_counter_modes_matches_ts`；
 *   - 模式补丁只有一份 → 结构上等价（hm-ui 经 `counter_pending::ui_mode_request` 交宿主 `set-ui-mode`）；
 *   - 显示内容只有两档 → `ui_schema_tests::detail_levels_port_ir_e_17` + `port_settings_schema.rs`（无孤儿档位键）；
 *   - 深链先摘 .hidden → `status_page::tests::settings_anchors_are_rows_of_the_settings_schema` + D2；
 *   - 普通模式搜索提示 → `port_settings_schema.rs::settings_filter_note_keys_exist_and_retired_advanced_key_is_gone`。
 * 锁**悬浮层**（出货仍是 TS）的整条 / 半条照 w3-test-port §4.5 保留：战场部件宿主节点 / 不吃鼠标 / 贴屏浮窗闸门、
 * 奥秘候选 excluded、回合单位、墓地的 deck.ts / opp.ts 那一半、对手手牌标记层的 geometry.ts / overlay.html 那一半、
 * 「每行下一抽 %」之外的记牌器区块不回来；删除锁（helpLevel / 关键牌）与判定口径的扫描面随之缩到悬浮层与共享层。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 200, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};
const walk = (dir: string, out: string[] = []): string[] => {
  for (const name of fs.readdirSync(path.join(ROOT, dir))) {
    const rel = `${dir}/${name}`;
    // 旧 ts-rs 对照件目录的本机残留（.gitignore 遮住、CI 上不存在）不扫，免得本机与 CI 两个结论（IR-G-13）
    if (rel === 'src/shared/generated') continue;
    if (fs.statSync(path.join(ROOT, rel)).isDirectory()) walk(rel, out);
    else if (rel.endsWith('.ts')) out.push(rel);
  }
  return out;
};

/* ───────────────── 设置键本身 ───────────────── */

test('uiMode：默认值 / 迁移 / 枚举值已归 Rust 设置层（源码锁）', () => {
  // TS 主进程 2026-09-22 归档到 archive/electron-ts 后，settings / settingsSchema / settingsMigrate
  // 三个模块随之消失，这三条口径由 crates/hm-app/src/settings.rs 独占（行为断言在
  // `cargo test -p hm-app settings`）。这里留一条源码锁，免得渲染层两档界面与设置层悄悄分叉。
  const rust = read('crates/hm-app/src/settings.rs');
  assert.ok(rust.includes('("uiMode", SettingKind::Enum)'), 'Rust SETTING_SCHEMA 缺 uiMode');
  assert.match(rust, /"uiMode" => &\["normal", "expert"\]/, 'Rust 侧 uiMode 枚举值变了');
  // 升级不得把老用户习惯的完整界面悄悄砍简（沿用 v1→v2「不得被改现状」口径）
  assert.match(
    rust,
    /raw\.insert\("uiMode"\.to_string\(\), Value::from\("expert"\)\)/,
    'v2→v3 迁移不再把老用户落到 expert',
  );
  assert.match(rust, /pub const CURRENT_SETTINGS_VERSION: i64 = 3;/);
});

test('helpLevel 已彻底删除（留着会和模式开关重复调同一个复杂度）', () => {
  const files = [...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  // r15 起两棵树只剩两窗共用的共享层（约 45 个 .ts），守卫按实数降到 40（本用例随 r15-de-npm 删除）
  assert.ok(files.length > 40, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  // 遍历时不能用 read() 的体积守卫：两棵树里合法地存在只有几行的再导出桩，
  // 套 200 字节门槛会无关地红。这里该守的是「文件数」（上面已断言 > 40），不是每个文件的大小。
  const hits = files.filter((f) => /helpLevel/i.test(fs.readFileSync(path.join(ROOT, f), 'utf8')));
  assert.deepEqual(hits, [], `仍引用 helpLevel：${hits.join(', ')}`);
  // r15：TS 悬浮层页已删，宿主页一侧改扫 hm-ui 悬浮层页
  for (const rel of ['locales/zh-CN.json', 'locales/en-US.json', 'crates/hm-ui/overlay.html']) {
    assert.doesNotMatch(read(rel), /helpLevel/i, `${rel} 仍含 helpLevel`);
  }
});

/* ───────────────── 判定口径 ───────────────── */

// r15：「模式判定一律写 !== expert」扫的是 TS 渲染层（src/renderer/src）的 uiMode 判定点，TS 两窗删后扫描面只剩共享层、
// 判定点为零，整条删除；hm-ui 侧口径在 hm_app::onboarding / hm-ui 设置页的 UiMode 枚举（不再有字符串比较）。


/* ───────────────── 关键牌已彻底移除 ───────────────── */

test('关键牌（gameChangers）已彻底移除 —— 留半截比没有更糟', () => {
  const files = [...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  assert.ok(files.length > 40, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
  const hits = files.filter((f) =>
    /gameChanger/i.test(fs.readFileSync(path.join(ROOT, f), 'utf8')),
  );
  assert.deepEqual(hits, [], `仍引用 gameChangers：${hits.join(', ')}`);
  for (const rel of [
    'locales/zh-CN.json',
    'locales/en-US.json',
    // r15：TS 悬浮层页已删，宿主页一侧改扫 hm-ui 悬浮层页（DOM 由 hm-ui 声明式渲染，另由 port_settings.rs:110 扫源码）
    'crates/hm-ui/overlay.html',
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
  const files = [...walk('src/shared'), ...walk('src/renderer/src')].filter(
    (f) => !f.endsWith('uiMode.test.ts'),
  );
  assert.ok(files.length > 40, `只收集到 ${files.length} 个 TS 文件，扫描不作数`);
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

// r15-del-ovl-ts：「战场部件的宿主节点都在，且初始 hidden…」锁的是已删的 TS 悬浮层页 overlay.html → 随删；hm-ui 声明式
// 渲染，节点有无归 D2 对拍（docs/rust/ts-test-ledger.md §4.3 uiMode 146）。

test('战场部件不吃鼠标 —— 否则会吞掉屏幕中央的游戏点击', () => {
  const css = read('src/renderer/styles/overlay.css');
  const at = css.indexOf('.secret-cands {');
  assert.ok(at > 0, 'overlay.css 缺 .secret-cands');
  const block = css.slice(at, at + 2800);
  assert.match(block, /pointer-events:\s*none/, '.secret-cands 必须 pointer-events: none');
  // UI-03 / D2-29（WP-3A）：旧落位 top 36vh + 贴右会压住两排随从的最右格；改到对手英雄簇右侧、
  // 对手手牌下方，底边停在对手随从行之上（数值见 overlay.css 注释，待真机校准）
  assert.match(block, /left:\s*calc\(50% \+ 24vh\)/, '奥秘浮窗须在对手英雄簇右侧');
  assert.match(block, /top:\s*11vh/, '奥秘浮窗须在对手手牌扇形下方');
  assert.match(block, /max-height:\s*20vh/, '奥秘浮窗底边须停在对手随从行之上');
  assert.doesNotMatch(block, /--board-inset|top:\s*36vh/, '旧落位（压随从行）不许回来');
});

/* ───────────────── 战场部件的闸门与节流（D1 / D2 / D6） ───────────────── */

// r15-del-ovl-ts：「贴屏浮窗闸门：inGame + showSecrets，且不得再套外层指纹」锁的是已删的 overlay.ts → 宿主
// `crates/hm-core/src/opp_panel.rs` live_secrets_title_count_and_float_gate（float_ready；ledger §4.3 uiMode 175）。

/* ───────────────── 「显示内容」只有两档（D14） ───────────────── */

// r15：「墓地不进普通模式关掉的模块清单 / 悬浮层两块面板的墓地走 gravePanelVisible」两半各随 TS 主窗（shared/uiMode、
// appSettings）与 TS 悬浮层（overlayConstructed/{deck,opp}）删除，整条删除；口径在宿主 hm_app::onboarding::tests::
// ui_mode_show_patch_matches_ts 与 ui_schema_tests::detail_levels_port_ir_e_17。


/* ───────────────── 已排除候选复用现成类名（D9） ───────────────── */

// r15-del-ovl-ts：原用例「奥秘候选的『已排除』走 buildCardRow 的 excluded…」的渲染一半锁的是已删的
// overlayConstructed/secretRows.ts、overlayBoard.ts → hm-ui `overlay/hud/mod.rs` row_class_order_matches_ts_class_list_adds
// （ledger §4.3 uiMode 214）；这里只留样式表一半。
test('奥秘候选的「已排除」不另造同义类名（样式表一侧不留 .row.out）', () => {
  assert.doesNotMatch(read('src/renderer/styles/overlay.css'), /\.secret-cands \.row\.out/);
});

/* ───────────────── 对手手牌标记层（两档都出） / 回合单位 ───────────────── */

test('对手手牌标记层两档都出 —— 设置键在宿主登记、悬浮层有舞台几何与拖柄', () => {
  // 2026-09-22 用户裁决推翻 34e2bb7 的移除：标记层回归（Firestone 口径）。
  // 原来这里是一条**产品决策锁**（全库不得出现 handMarks / showOppHand / overlayPosHandMarks），
  // 裁决一变它就只剩「挡住已批准的功能」这一个作用，故按新行为改写。
  // 锁的是裁决本身的两半：ROADMAP U2「对手手牌是对局事实类」→ 普通 / 专家都显示；
  // 34e2bb7 列的三条移除理由 → 新实现里各有对应物（vh 客户区坐标 / 胶囊 / 拖柄）。
  // 「普通 / 专家补丁都打开它」那一半原锁 shared/uiMode（r15 删除），口径在宿主：
  // hm_app::onboarding::tests::ui_mode_show_patch_matches_ts、port_settings_schema.rs::opp_hand_markers_are_registered_on_every_surface

  // 两个设置键在 Rust SETTING_SCHEMA 上登记齐全
  const rustSchema = read('crates/hm-app/src/settings.rs');
  for (const [key, kind] of [
    ['showOppHandMarkers', 'Bool'],
    ['overlayPosOppHandMarkers', 'PosPx'],
  ] as const)
    assert.ok(
      rustSchema.includes(`("${key}", SettingKind::${kind})`),
      `Rust SETTING_SCHEMA 里 ${key} 缺失或 kind 不是 ${kind}`,
    );

  // 34e2bb7 的三条理由逐条有对应物
  const geom = read('src/shared/overlay/geometry.ts');
  assert.match(geom, /export function handMarkersStageRect\(/, '缺舞台几何纯函数');
  assert.match(geom, /export function handArcOffsetVh\(/, '缺 Firestone 扇形落位表');
  // r15-del-ovl-ts：「标记层宿主 / 校准拖柄在位、宿主不挂 .panel」锁的是已删的 TS 悬浮层页 overlay.html →
  // hm-ui `overlay/stage/hand_markers.rs` 的用例（拖柄与几何）；登记面另有 port_settings_schema.rs:129（ledger §4.3 uiMode 226）。
});

test('回合单位单源 —— TURN tag 与 NUM_TURNS_IN_HAND 都要过 gameRound', () => {
  // gameRound 随 shared/overlay 拆分落到 overlay/panel.ts（overlay.ts 现在只是再导出桶）
  const shared = read('src/shared/overlay/panel.ts');
  assert.match(shared, /export function gameRound\(turn: number\): number/, '缺 gameRound');
  // r15-del-ovl-ts：「回合行过 gameRound、除 2 上取整只此一处」锁的是已删的 overlayConstructed/deck.ts、overlayHud.ts →
  // 宿主 opp_panel.rs opp_hand_turn_label_folds_half_turns、deck_panel.rs turn_no_only_in_game_without_result、
  // overlay_stage.rs marker_round_matches_the_chip_turn（ledger §4.3 uiMode 259）。
});
