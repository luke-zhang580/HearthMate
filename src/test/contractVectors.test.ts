/**
 * C1-11：渲染层复刻的展示口径函数与 Rust 口径源逐条对拍。
 *
 * 口径源是 Rust（`hm_data::matches::record`、`hm_core::card_id`、`hm_core::game_type`、
 * `hm_data::arena::season`）；期望值由 `cargo test -p hm-app --test ts_contract` 用 Rust 实现算好、
 * 生成到 `src/shared/contract/vectors.ts`（没重新生成那边就红）。这里用同一组输入跑 TS 复刻：
 * 任一侧改了口径、另一侧没跟，总有一边红。此前两边只靠「TS 注释写着单源、Rust 注释写着照抄 TS」
 * 维持一致（审阅 C1-11），计数器 id 表则靠 Rust 用正则读 TS 源码。
 *
 * r7-wasm0a（WASM 重写批 0）：Rust 是唯一真源，Rust 测试不再读 `src/**` 的手写 TS。原先由 Rust 读 TS
 * 源码对拍的登记表（计数器 id 表、出厂模块开关、手写 types.d.ts 不重复声明契约类型）改为 Rust 把自己的
 * 值写进向量（`specialCounterIds` / `defaultShowSettings` / `contractTypeNames`），在文件末尾由这里比对；
 * IPC 入参名（`ipcArgNames`）在 tauriBridge.test.ts 对 `IPC_ARG_NAMES` 比对。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import {
  isBattlegroundsType,
  matchDurationBucket,
  matchMonthKey,
  matchOppNameHits,
  matchRateFromWl,
  matchWlOf,
} from '../shared/matches.js';
import { cardIdLookupKeys, isTheCoin, stripSetPrefix } from '../shared/cardId.js';
import { arenaHighWinsThreshold, arenaRunFormat, type ArenaFormat } from '../shared/arena.js';
import { cardArtCacheKey, cardArtUpstreamUrls, normalizeCardArt } from '../shared/cardArt.js';
import { manaCurveBucket } from '../shared/curve.js';
import {
  BUILDER_FORMAT_STANDARD,
  BUILDER_FORMAT_WILD,
  DECK_MAX_SIZE,
  DECK_STANDARD_SIZE,
  builderCanAdd,
  builderCanEncode,
  builderCapFor,
  builderDraftProblems,
  builderEncodeProblem,
  builderIsLegalDeck,
  builderMaxCopies,
  builderStandardSetsStaleVisible,
} from '../shared/deckBuilder.js';
import { hsPathShapeValid, SETTING_ROWS } from '../shared/settingsMeta.js';
import type {
  SettingAside,
  SettingControl,
  SettingRowSchema,
  SkinFrameVM,
  SkinHostsVM,
  SkinVM,
} from '../shared/contract/index.js';
import {
  clampPanelAlpha,
  deriveSimple,
  resolvedSurfaceTone,
  skinToCssVars,
  tileSurfaceTone,
  validateSkin,
  type SkinSettings,
} from '../shared/skin.js';
import {
  SPECIAL_COUNTER_IDS,
  SPECIAL_COUNTER_TONE,
  counterSideAvailable,
  type CounterVis,
  type SpecialCounterId,
} from '../shared/counters.js';
import {
  NORMAL_MODULE_OFF,
  UI_MODE_SHOW_KEYS,
  uiModeCounterModes,
  uiModeShowPatch,
  type UiMode,
} from '../shared/uiMode.js';

/** 组卡器草稿行（TS `BuilderCardLike` 的形状；缺省字段不写）。 */
interface VectorCard {
  dbfId: number;
  count: number;
  cardClass?: string;
  classes?: string[];
}

/** 生成物是 JSON 字面量，推断出的类型是宽泛的联合数组；这里给出逐项的元组视图。 */
interface Vectors {
  matchRateFromWl: [number, number, number][];
  matchWlOf: {
    results: string[];
    out: { w: number; l: number; tied: number; decided: number; total: number; rate: number };
  }[];
  matchDurationBucket: [number, string][];
  matchMonthKey: [number, string][];
  matchOppNameHits: [string | null, string, boolean][];
  isBattlegroundsType: [string | null, boolean][];
  stripSetPrefix: [string, string][];
  cardIdLookupKeys: [string, string[]][];
  isTheCoin: [string, boolean][];
  arenaRunFormat: [ArenaFormat | null, number, number, ArenaFormat][];
  arenaHighWinsThreshold: [ArenaFormat, number][];
  /** [cardId, kind, premium, locale, size, Rust card_art_upstream_urls 的回源链] */
  cardArtUpstreamUrls: [
    string,
    'tile' | 'render',
    number | null,
    string | null,
    number | null,
    string[],
  ][];
  /** 同一组输入的缓存键；cardId 不过白名单为 null（IR-G3-02） */
  cardArtCacheKey: [
    string,
    'tile' | 'render',
    number | null,
    string | null,
    number | null,
    string | null,
  ][];
  hsPathShapeValid: [string, boolean][];
  manaCurveBucket: [number, number][];
  /** w2-host-status（WASM 批 2）：Rust `hm_app::onboarding::ui_mode_show_patch` 的 [档位, [键, 开关][]] */
  uiModeShowPatch: [UiMode, [string, boolean][]][];
  /** w2-host-status（WASM 批 2）：Rust `ui_mode_counter_modes(档位, () => 当前值)` 抽样 [档位, 当前值, [id, mine, opp][]] */
  uiModeCounterModes: [UiMode, CounterVis, [string, CounterVis, CounterVis][]][];
  /** w3-host-counters（WASM 批 3）：Rust `hm_contract::counters_ui` 的 [id, 小节, 对手侧可设置]，按 SPECIAL_COUNTER_IDS 序 */
  counterSections: [string, string, boolean][];
  /** w3-host-schema（WASM 批 3，M-08）：Rust `hm_app::settings::ui_schema::settings_ui_schema().rows`（76 行，契约形状） */
  settingsUiRows: SettingRowSchema[];
  /** r11-host-p3（D-18）：Rust `hm_contract::deck_rules` 的常量 [TS 常量名, 值] */
  builderConstants: [string, number][];
  /** r11-host-p3（D-18）：`draft_problems` / `encode_problem` / `can_encode` / `is_legal_deck` 同一组输入的结论 */
  builderDraftProblems: {
    klass: string;
    cards: VectorCard[];
    problems: string[];
    encodeProblem: string | null;
    canEncode: boolean;
    legal: boolean;
  }[];
  /** r11-host-p3（D-18）：[卡种数, 每种份数, klass, problems]，卡 = dbfId 1..=卡种数、无职业 */
  builderDraftProblemsByKinds: [number, number, string, string[]][];
  /** r11-host-p3（D-18）：`can_add` 的 { cards, dbfId, rarity, verdict } */
  builderCanAdd: { cards: VectorCard[]; dbfId: number; rarity: string | null; verdict: string }[];
  /** r11-host-p3（D-18）：`max_copies` 的 [rarity, 上限] */
  builderMaxCopies: [string | null, number][];
  /** r11-host-p3（D-18）：`cap_for` 的 [总量, 分母] */
  builderCapFor: [number, number][];
  /** r11-host-p3（D-18）：`standard_sets_stale_visible` 的 [format, cardSetsDegraded, 显示] */
  builderStandardSetsStaleVisible: [number, boolean | null, boolean][];
  /** r10-accept-fix4（P3-3）：Rust `skin_frame_vm`（输入经 `skin_vm::skin_inputs` 从设置 JSON 取）逐组 [名字, 13 个皮肤设置键, SkinFrameVM] */
  skinFrameVm: {
    name: string;
    settings: SkinSettings & { overlayOpacity: number };
    vm: SkinFrameVM;
  }[];
  /** r7-wasm0a：Rust `SPECIAL_COUNTER_IDS` 逐项的 serde 名（设置 counterModes 的键序） */
  specialCounterIds: string[];
  /** r7-wasm0a：Rust `AppSettings::default()` 里的 `show*` 模块开关 [键, 出厂值]，按字段序 */
  defaultShowSettings: [string, boolean][];
  /** r7-wasm0a：Rust `IPC_CHANNEL_POLICY` 的 [通道, 入参名]（tauriBridge.test.ts 对 IPC_ARG_NAMES 比对） */
  ipcArgNames: [string, string[]][];
  /** r7-wasm0a：全部生成的契约类型名（字典序） */
  contractTypeNames: string[];
}
const V = CONTRACT_VECTORS as unknown as Vectors;

test('C1-11：对拍向量本身非空（扫描面塌了不算通过）', () => {
  for (const [name, rows] of Object.entries(V)) {
    assert.ok(Array.isArray(rows) && rows.length > 0, `${name} 没有向量`);
  }
});

test('C1-11：matches.ts 的胜率 / W-L / 时长桶 / 月份键 / 对手名筛选与 Rust 逐条一致', () => {
  for (const [w, l, rate] of V.matchRateFromWl) {
    assert.equal(matchRateFromWl(w, l), rate, `matchRateFromWl(${w}, ${l})`);
  }
  for (const { results, out } of V.matchWlOf) {
    assert.deepEqual(
      matchWlOf(results.map((result) => ({ result }))),
      out,
      `matchWlOf(${results.join(',')})`,
    );
  }
  for (const [sec, bucket] of V.matchDurationBucket) {
    assert.equal(matchDurationBucket(sec), bucket, `matchDurationBucket(${sec})`);
  }
  // 向量取各月 15 日 12:00 UTC：本地时区算出的自然月与 Rust 的 UTC 口径一致
  for (const [ts, month] of V.matchMonthKey) {
    assert.equal(matchMonthKey(ts), month, `matchMonthKey(${ts})`);
  }
  for (const [name, query, hit] of V.matchOppNameHits) {
    assert.equal(
      matchOppNameHits(name ?? undefined, query),
      hit,
      `matchOppNameHits(${name}, ${query})`,
    );
  }
  for (const [gameType, bg] of V.isBattlegroundsType) {
    assert.equal(
      isBattlegroundsType(gameType ?? undefined),
      bg,
      `isBattlegroundsType(${gameType})`,
    );
  }
});

test('C1-11：cardId.ts 的前缀归一 / 互查键 / 幸运币判定与 Rust hm_core::card_id 逐条一致', () => {
  for (const [id, stripped] of V.stripSetPrefix) {
    assert.equal(stripSetPrefix(id), stripped, `stripSetPrefix(${id})`);
  }
  for (const [id, keys] of V.cardIdLookupKeys) {
    assert.deepEqual(cardIdLookupKeys(id), keys, `cardIdLookupKeys(${id})`);
  }
  for (const [id, coin] of V.isTheCoin) {
    assert.equal(isTheCoin(id), coin, `isTheCoin(${id})`);
  }
});

test('C1-11：arena.ts 的赛制推断与高胜门槛与 Rust hm_data::arena::season 逐条一致', () => {
  for (const [mode, wins, losses, format] of V.arenaRunFormat) {
    assert.equal(
      arenaRunFormat({ mode: mode ?? undefined, wins, losses }),
      format,
      `arenaRunFormat(${mode}, ${wins}, ${losses})`,
    );
  }
  for (const [format, threshold] of V.arenaHighWinsThreshold) {
    assert.equal(arenaHighWinsThreshold(format), threshold, `arenaHighWinsThreshold(${format})`);
  }
});

test('IR-G3-10：cardArt.ts 的卡图回源链与 Rust hm_data::art::url::card_art_upstream_urls 逐条一致', () => {
  for (const [cardId, kind, premium, locale, size, urls] of V.cardArtUpstreamUrls) {
    const art = normalizeCardArt({
      cardId,
      kind,
      premium: premium ?? undefined,
      locale: locale ?? undefined,
      size: size ?? undefined,
    });
    if (urls.length === 0) {
      assert.equal(art, undefined, `Rust 拒掉的 cardId「${cardId}」TS 也要拒`);
      continue;
    }
    assert.ok(art, `normalizeCardArt(${cardId}) 不该拒掉合法 id`);
    assert.deepEqual(
      cardArtUpstreamUrls(art),
      urls,
      `cardArtUpstreamUrls(${cardId}, ${kind}, ${premium}, ${locale}, ${size})`,
    );
  }
});

test('IR-G3-02：cardArt.ts 的归一与缓存键与 Rust card_art_cache_key 逐条一致（协议路径 = 磁盘键）', () => {
  assert.ok(V.cardArtCacheKey.length >= 8, '缓存键向量塌了');
  for (const [cardId, kind, premium, locale, size, key] of V.cardArtCacheKey) {
    const art = normalizeCardArt({
      cardId,
      kind,
      premium: premium ?? undefined,
      locale: locale ?? undefined,
      size: size ?? undefined,
    });
    assert.equal(
      art ? cardArtCacheKey(art) : null,
      key,
      `cardArtCacheKey(${cardId}, ${kind}, ${premium}, ${locale}, ${size})`,
    );
  }
});

test('IR-G3-02：settingsMeta.hsPathShapeValid 与宿主 settings::hs_path_shape_valid 逐条一致', () => {
  assert.ok(V.hsPathShapeValid.some(([, ok]) => ok) && V.hsPathShapeValid.some(([, ok]) => !ok));
  for (const [input, ok] of V.hsPathShapeValid) {
    assert.equal(hsPathShapeValid(input), ok, `hsPathShapeValid(${JSON.stringify(input)})`);
  }
});

test('IR-G3-02：curve.manaCurveBucket 与 Rust cards::analysis::mana_curve_bucket 逐条一致', () => {
  for (const [cost, bucket] of V.manaCurveBucket) {
    assert.equal(manaCurveBucket(cost), bucket, `manaCurveBucket(${cost})`);
  }
});

/* ───── r7-wasm0a：Rust 单源登记表（此前由 Rust 测试读 TS 源码对拍，现由这里读生成物比对） ───── */

test('r7-wasm0a：counters.ts 的 SPECIAL_COUNTER_IDS 与 Rust 同序同集（原 hm-core counters::tests 读 TS 源）', () => {
  assert.ok(V.specialCounterIds.length >= 50, `计数器 id 向量塌了：${V.specialCounterIds.length}`);
  assert.deepEqual(
    [...SPECIAL_COUNTER_IDS],
    V.specialCounterIds,
    'SPECIAL_COUNTER_IDS 与 Rust hm_contract::types::SPECIAL_COUNTER_IDS 不同序或不同集',
  );
});

test("r7-wasm0a：出厂模块开关 = uiModeShowPatch('normal')（U1 裁决；原 hm-app settings::tests 读 uiMode.ts）", () => {
  const rust = new Map(V.defaultShowSettings);
  assert.ok(rust.size >= 10, `出厂 show* 向量塌了：${rust.size}`);
  const off = new Set<string>(NORMAL_MODULE_OFF);
  const normal = uiModeShowPatch('normal');
  for (const key of UI_MODE_SHOW_KEYS) {
    const want = !off.has(key);
    assert.equal(
      rust.get(key),
      want,
      `AppSettings::default().${key} 与 uiModeShowPatch('normal') 不一致`,
    );
    // showSession 在普通模式补丁里不出现（NORMAL_UNTOUCHED），只比出厂值
    const patched = normal[key];
    if (patched !== undefined) assert.equal(patched, want, `uiModeShowPatch('normal').${key}`);
  }
  for (const key of NORMAL_MODULE_OFF) {
    assert.ok(
      (UI_MODE_SHOW_KEYS as readonly string[]).includes(key),
      `NORMAL_MODULE_OFF 的 ${key} 不在 UI_MODE_SHOW_KEYS 里`,
    );
  }
});

test('w2-host-status：set-ui-mode 的宿主补丁口径 = uiModeShowPatch / uiModeCounterModes（IR2-G-03 一键开启）', () => {
  assert.equal(V.uiModeShowPatch.length, 2, '普通 / 专家两档');
  for (const [mode, rows] of V.uiModeShowPatch) {
    assert.deepEqual(
      rows,
      Object.entries(uiModeShowPatch(mode)),
      `ui_mode_show_patch(${mode}) 与 uiModeShowPatch('${mode}') 不同键、不同值或不同序`,
    );
  }
  assert.equal(V.uiModeCounterModes.length, 4);
  for (const [mode, read, rows] of V.uiModeCounterModes) {
    const ts = uiModeCounterModes(mode, () => read);
    assert.ok(rows.length >= 5, `计数器抽样塌了：${rows.length}`);
    for (const [id, mine, opp] of rows) {
      assert.deepEqual(
        ts[id as SpecialCounterId],
        { mine, opp },
        `ui_mode_counter_modes(${mode}, ${read}).${id}`,
      );
    }
  }
});

test('w3-host-counters：设置页计数器表的小节归属 / 对手侧可得 = SPECIAL_COUNTER_TONE / counterSideAvailable（M-08 ①）', () => {
  assert.equal(V.counterSections.length, SPECIAL_COUNTER_IDS.length, '57 项逐一给出');
  V.counterSections.forEach(([id, section, oppAvailable], i) => {
    assert.equal(id, SPECIAL_COUNTER_IDS[i], `第 ${i} 行的 id 与 SPECIAL_COUNTER_IDS 顺序不同`);
    assert.equal(
      section,
      SPECIAL_COUNTER_TONE[id as SpecialCounterId],
      `counter_section(${id}) 与 SPECIAL_COUNTER_TONE 不同`,
    );
    assert.equal(
      oppAvailable,
      counterSideAvailable(id as SpecialCounterId, 'opp'),
      `counter_side_available(${id}, opp) 与 counterSideAvailable 不同`,
    );
  });
});

test('D-1：手写 TS 不重复声明契约类型，src/shared/types.ts 已删（原 hm-app ts_contract 读 types.d.ts）', () => {
  const root = path.resolve(__dirname, '../..');
  assert.ok(
    !fs.existsSync(path.join(root, 'src/shared/types.ts')),
    'src/shared/types.ts 已随 D-1 删除：契约类型从 src/shared/contract 生成',
  );
  const names = new Set(V.contractTypeNames);
  assert.ok(names.has('AppState') && names.size >= 100, `契约类型名向量塌了：${names.size}`);
  const text = fs.readFileSync(path.join(root, 'src/renderer/src/types.d.ts'), 'utf8');
  let scanned = 0;
  for (const line of text.split(/\r?\n/)) {
    const t = line.trimStart();
    for (const prefix of ['interface ', 'type ']) {
      if (!t.startsWith(prefix)) continue;
      scanned += 1;
      const rest = t.slice(prefix.length);
      const name = /^[A-Za-z0-9_]*/.exec(rest)?.[0] ?? '';
      const aliased = rest.includes("import('../../shared/contract/index.js')");
      assert.ok(
        !names.has(name) || aliased,
        `types.d.ts 手写了契约类型 ${name}（应改为 import 生成物）：${line}`,
      );
    }
  }
  assert.ok(scanned > 0, 'types.d.ts 里一条 interface / type 都没扫到，扫描不作数');
});

/* ───────────── w3-host-schema（WASM 批 3，M-08）：设置页宿主元数据 ↔ settingsMeta.SETTING_ROWS ───────────── */

/** 宿主 `SettingControl` → TS `settingsMeta.SettingControl` 的形状（只投影 TS 有的那几种）。 */
function tsControlOf(c: SettingControl): unknown {
  switch (c.kind) {
    case 'range':
      return { kind: c.kind, min: c.min, max: c.max, step: c.step };
    case 'number':
      // TS 把默认值写成字符串（落到 data-setting-default 属性上）
      return {
        kind: c.kind,
        min: c.min,
        max: c.max,
        step: c.step,
        defaultValue: String(c.defaultValue),
      };
    case 'select':
    case 'seg':
      return {
        kind: c.kind,
        options: c.options.map((o) => ({ value: o.value, labelKey: o.labelKey })),
      };
    case 'text':
      return {
        kind: c.kind,
        placeholder: c.placeholder,
        autocompleteOff: c.autocompleteOff || undefined,
        browse: c.browse && { id: c.browse.id, labelKey: c.browse.labelKey },
      };
    case 'lang':
      return { kind: c.kind, options: c.options.map((o) => ({ value: o.value, label: o.label })) };
    case 'color':
      return {
        kind: c.kind,
        resetId: c.resetId,
        resetColor: c.resetColor,
        resetAriaKey: c.resetAriaKey,
        hexId: c.hexId,
        dots: c.dots.length
          ? c.dots.map((d) => ({ color: d.color, ariaKey: d.ariaKey }))
          : undefined,
      };
    case 'secret':
      return {
        kind: c.kind,
        eyeId: c.eyeId,
        eyeAriaKey: c.eyeAriaKey,
        autocompleteOff: c.autocompleteOff || undefined,
      };
    case 'hotkey':
      return {
        kind: c.kind,
        clearId: c.clearId,
        clearLabelKey: c.clearLabelKey,
        placeholderKey: c.placeholderKey,
      };
    // switch / image 与宿主独有的形态（uiMode / actions / detailLevel / expertActive）只剩 kind；
    // 逐个列出而不是 default：switch-exhaustiveness-check 不把 default 当穷举（契约新增形态时这里要编不过）
    case 'switch':
    case 'image':
    case 'uiMode':
    case 'actions':
    case 'detailLevel':
    case 'expertActive':
      return { kind: c.kind };
  }
}

function tsAsideOf(a: SettingAside): unknown {
  return a.kind === 'note'
    ? { kind: a.kind, tone: a.tone, labelKey: a.labelKey }
    : { kind: a.kind, labelKey: a.labelKey };
}

/** 宿主行 → TS `SettingRowMeta` 的形状：竖排与依赖拼回 rowClass，语言行不挂键，空数组 / 缺省字段不写出。 */
function tsRowOf(r: SettingRowSchema): unknown {
  const rowClass = [r.col ? 'col' : '', ...(r.deps.length ? ['dep', ...r.deps] : [])]
    .filter(Boolean)
    .join(' ');
  return JSON.parse(
    JSON.stringify({
      key: r.control.kind === 'lang' ? undefined : r.key,
      id: r.id,
      group: r.group,
      labelKey: r.labelKey,
      labelId: r.labelId,
      hintKey: r.hintKey,
      hintId: r.hintId,
      hintClass: r.hintClass,
      hintTipKey: r.hintTipKey,
      rowClass: rowClass || undefined,
      tag: r.tag,
      newIn: r.newIn,
      badgeKey: r.badgeKey,
      keywordsKey: r.keywordsKey,
      control: tsControlOf(r.control),
      before: r.before.length ? r.before.map(tsAsideOf) : undefined,
      after: r.after.length ? r.after.map(tsAsideOf) : undefined,
    }),
  ) as unknown;
}

test('w3-host-schema：宿主 ui_schema 的行表与 settingsMeta.SETTING_ROWS 逐行同形（批 3 切换前两份并存，改一边忘一边就红）', () => {
  const rows = V.settingsUiRows;
  assert.ok(
    Array.isArray(rows),
    'vectors.ts 缺 settingsUiRows：改了宿主行表后执行 HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract',
  );
  // 宿主多出的 4 行：index.html 手写的模式开关 / 备份两行，与 appSettings 现场建的两条普通模式专属行
  const hostOnly = ['set-detail-level', 'set-expert-active', 'set-ui-mode', 'set-data-backup-row'];
  assert.deepEqual(
    rows
      .filter((r) => hostOnly.includes(r.id))
      .map((r) => r.id)
      .sort(),
    [...hostOnly].sort(),
  );
  const ported = rows.filter((r) => !hostOnly.includes(r.id));
  assert.equal(ported.length, SETTING_ROWS.length, '宿主行表与 SETTING_ROWS 行数不同');
  ported.forEach((r, i) => {
    assert.deepEqual(
      tsRowOf(r),
      JSON.parse(JSON.stringify(SETTING_ROWS[i])),
      `第 ${i} 行 #${r.id} 与 SETTING_ROWS 不同形`,
    );
  });
});

test('r11-host-p3（D-18）：组卡器规则 deckBuilder.ts 与 Rust deck_rules 逐条一致（七问题 / 份数 / 传说 / 40 张 / 职业冲突含双职业 / 标准过期提示）', () => {
  const consts: Record<string, number> = {
    DECK_STANDARD_SIZE,
    DECK_MAX_SIZE,
    BUILDER_FORMAT_WILD,
    BUILDER_FORMAT_STANDARD,
  };
  assert.equal(V.builderConstants.length, Object.keys(consts).length, '常量逐一给出');
  for (const [name, value] of V.builderConstants) {
    assert.equal(consts[name], value, `${name} 与 Rust 不同`);
  }
  for (const {
    klass,
    cards,
    problems,
    encodeProblem,
    canEncode,
    legal,
  } of V.builderDraftProblems) {
    const label = `builderDraftProblems(${JSON.stringify(cards)}, ${JSON.stringify(klass)})`;
    const ts = builderDraftProblems(cards, klass);
    assert.deepEqual(ts, problems, label);
    assert.equal(builderEncodeProblem(cards), encodeProblem, `builderEncodeProblem：${label}`);
    assert.equal(builderCanEncode(ts), canEncode, `builderCanEncode：${label}`);
    assert.equal(builderIsLegalDeck(ts), legal, `builderIsLegalDeck：${label}`);
  }
  assert.ok(
    V.builderDraftProblems.some((r) => r.cards.some((c) => (c.classes?.length ?? 0) > 1)),
    '向量里要有双职业牌（NEW-w2-deck-matches-01）',
  );
  for (const [kinds, each, klass, problems] of V.builderDraftProblemsByKinds) {
    const cards = Array.from({ length: kinds }, (_, i) => ({ dbfId: i + 1, count: each }));
    assert.deepEqual(
      builderDraftProblems(cards, klass),
      problems,
      `builderDraftProblems(${kinds} 种 × ${each} 张, ${JSON.stringify(klass)})`,
    );
  }
  for (const { cards, dbfId, rarity, verdict } of V.builderCanAdd) {
    assert.equal(
      builderCanAdd(cards, dbfId, rarity ?? undefined),
      verdict,
      `builderCanAdd(${JSON.stringify(cards)}, ${dbfId}, ${rarity})`,
    );
  }
  for (const [rarity, cap] of V.builderMaxCopies) {
    assert.equal(builderMaxCopies(rarity ?? undefined), cap, `builderMaxCopies(${rarity})`);
  }
  for (const [total, cap] of V.builderCapFor) {
    assert.equal(builderCapFor(total), cap, `builderCapFor(${total})`);
  }
  for (const [format, degraded, visible] of V.builderStandardSetsStaleVisible) {
    assert.equal(
      builderStandardSetsStaleVisible(format, degraded ?? undefined),
      visible,
      `builderStandardSetsStaleVisible(${format}, ${degraded})`,
    );
  }
});

/* ───────────── r10-accept-fix4（P3-3）：宿主 SkinVM ↔ TS 注入器（TS 悬浮层改读 SkinVM 之前两份并存） ───────────── */

/**
 * TS 注入器同口径（`renderer/src/skin.ts` 的 resolveSkin + applySkinFromSettings 写的宿主属性，去掉 DOM 与底图协议改写）：
 * 预设 → 简单层 → 高级层（validateSkin.ok 才采纳）→ 令牌表 + data-base / data-tile-tone / 两个 scheme / --panel-alpha。
 */
function tsSkinVm(
  s: SkinSettings & { overlayOpacity: number },
  prefersLight: boolean,
  host: 'main' | 'overlay',
): SkinVM {
  const simple = deriveSimple(s, prefersLight);
  const advanced = validateSkin(s.skinAdvancedJson || '{}', simple);
  const skin = advanced.ok ? advanced.skin : simple;
  const tileTone = tileSurfaceTone(skin, host);
  const vm: SkinVM = {
    cssVars: skinToCssVars(skin, host),
    base: resolvedSurfaceTone(skin),
    tileTone,
    classScheme: skin.semantic.classScheme,
    semanticScheme: skin.semantic.semanticScheme,
  };
  if (host !== 'main') vm.panelAlpha = clampPanelAlpha(s.overlayOpacity, s.skinPreset, tileTone);
  return vm;
}

test('P3-3：宿主 SkinVM（主窗 / 悬浮层；跟随系统时另带系统浅色两套）与 TS 注入器逐键一致', () => {
  const cases = V.skinFrameVm;
  assert.ok(
    Array.isArray(cases) && cases.length >= 13,
    'vectors.ts 缺 skinFrameVm（或组数塌了）：改了 Rust 皮肤引擎 / 向量后执行 HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract',
  );
  // 覆盖面：深 / 浅 / 跟随系统三档基底，简单层与高级层都在
  assert.deepEqual([...new Set(cases.map((c) => c.settings.skinBase))].sort(), [
    'auto',
    'dark',
    'light',
  ]);
  assert.ok(cases.some((c) => c.settings.skinAdvancedJson === '{}'));
  assert.ok(cases.some((c) => c.settings.skinAdvancedJson !== '{}'));
  for (const c of cases) {
    assert.equal(
      c.vm.autoLight !== undefined,
      c.settings.skinBase === 'auto',
      `${c.name}：autoLight 只在基底 auto 时出现`,
    );
    const sets: [string, boolean, SkinHostsVM][] = [['系统深色', false, c.vm]];
    if (c.vm.autoLight) sets.push(['系统浅色', true, c.vm.autoLight]);
    for (const [label, prefersLight, hosts] of sets) {
      for (const host of ['main', 'overlay'] as const) {
        const want = hosts[host];
        const got = tsSkinVm(c.settings, prefersLight, host);
        const where = `${c.name} / ${label} / ${host}`;
        assert.deepEqual(got, want, where);
        // 令牌写入序：Rust IndexMap 插入序 = TS skinToCssVars 写入序（注入器逐键 setProperty）
        assert.deepEqual(Object.keys(got.cssVars), Object.keys(want.cssVars), `${where}：令牌键序`);
      }
    }
  }
});
