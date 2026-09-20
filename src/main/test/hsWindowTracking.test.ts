/**
 * 侧车跟窗（协议 v2 §3-4 / 审阅 M2 M7 O1 O2 O3 O4）的行为测试。
 *
 * 三层：
 * ① 纯函数——范围校验、增量帧合并、DIP 视图、显隐与目标矩形判定；
 * ② 端到端——用 fixtures/fakeSidecar 真 spawn 一个吐 JSON 行的进程，走完
 *    握手 → 完整帧 → 窗口增量帧 → 心跳帧 的真实时序；
 * ③ 舞台几何回归——窗口贴客户区之后 1.4H×H 必须按客户区算（O3）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import {
  MemoryReaderService,
  lineToMemState,
  mergeSidecarFrame,
  parseSidecarHandshake,
  parseSidecarHsWindow,
  parseSidecarMonitorRect,
  parseSidecarRect,
  sidecarArtifactStale,
  sidecarFrameIsWindowOnly,
  sidecarHandshakeCompatible,
  sidecarSourceFingerprint,
  sidecarSupportsHsWindow,
  type MemReaderState,
  type SidecarHsWindow,
  type SidecarLine,
} from '../memoryReader';
import {
  HS_WINDOW_STALE_MS,
  hsWindowExclusiveFullscreen,
  hsWindowFingerprint,
  hsWindowFresh,
  hsWindowToVM,
  overlayShouldShow,
  overlayUnfocusedShouldHide,
  withCompanionForeground,
  overlayTargetBounds,
} from '../overlayPolicy';
import { arenaDraftStageRect } from '../../shared/overlay.js';
import type { DipRect } from '../types';

const identity = (r: DipRect): DipRect => r;

function rawWindow(patch: Partial<SidecarHsWindow> = {}): Record<string, unknown> {
  return {
    present: true,
    pid: 4242,
    hwnd: '0x000A0B2C',
    frame: { x: 0, y: 0, w: 2560, h: 1440 },
    client: { x: 10, y: 20, w: 2560, h: 1400 },
    monitor: { x: 0, y: 0, w: 2560, h: 1440, workX: 0, workY: 0, workW: 2560, workH: 1392 },
    dpi: 144,
    foreground: true,
    minimized: false,
    mode: 'borderless',
    ts: 1758268800123,
    ...patch,
  };
}

/* ───────────────────────── ① 范围校验（协议 §4） ───────────────────────── */

test('parseSidecarRect / parseSidecarMonitorRect：坐标 ±32768、尺寸 ≤16384', () => {
  assert.deepEqual(parseSidecarRect({ x: -5, y: 7, w: 1920, h: 1080 }), {
    x: -5,
    y: 7,
    w: 1920,
    h: 1080,
  });
  assert.equal(parseSidecarRect({ x: 32769, y: 0, w: 1, h: 1 }), undefined, '坐标越界');
  assert.equal(parseSidecarRect({ x: 0, y: 0, w: 16385, h: 1 }), undefined, '宽越界');
  assert.equal(parseSidecarRect({ x: 0, y: 0, w: 1, h: -1 }), undefined, '负尺寸');
  assert.equal(parseSidecarRect({ x: 0, y: 0, w: 1 }), undefined, '缺字段');
  assert.equal(parseSidecarRect({ x: 'a', y: 0, w: 1, h: 1 }), undefined, '类型错');
  assert.equal(parseSidecarRect(null), undefined);

  assert.equal(
    parseSidecarMonitorRect({ x: 0, y: 0, w: 10, h: 10, workX: 0, workY: 0, workW: 10 }),
    undefined,
    '缺 workH',
  );
  assert.ok(
    parseSidecarMonitorRect({
      x: 0,
      y: 0,
      w: 10,
      h: 10,
      workX: 0,
      workY: 0,
      workW: 10,
      workH: 9,
    }),
  );
});

test('parseSidecarHsWindow：present=false 只保留标记；给了但非法则整字段丢弃', () => {
  assert.deepEqual(parseSidecarHsWindow({ present: false, client: { x: 0 } }), { present: false });
  assert.equal(parseSidecarHsWindow({ client: rawWindow().client }), undefined, '缺 present');

  const ok = parseSidecarHsWindow(rawWindow());
  assert.ok(ok);
  assert.deepEqual(ok.client, { x: 10, y: 20, w: 2560, h: 1400 });
  assert.equal(ok.dpi, 144);
  assert.equal(ok.mode, 'borderless');
  assert.equal(ok.foreground, true);

  // 「非法整字段丢弃」：任一子字段坏掉都不得只丢那一个子字段
  assert.equal(parseSidecarHsWindow(rawWindow({ dpi: 47 })), undefined, 'dpi 下界');
  assert.equal(parseSidecarHsWindow(rawWindow({ dpi: 481 })), undefined, 'dpi 上界');
  assert.ok(parseSidecarHsWindow(rawWindow({ dpi: 48 })), 'dpi 48 合法');
  assert.ok(parseSidecarHsWindow(rawWindow({ dpi: 480 })), 'dpi 480 合法');
  assert.equal(
    parseSidecarHsWindow({ ...rawWindow(), client: { x: 0, y: 0, w: 99999, h: 10 } }),
    undefined,
    'client 越界',
  );
  assert.equal(
    parseSidecarHsWindow({ ...rawWindow(), monitor: { x: 0, y: 0, w: 1, h: 1 } }),
    undefined,
    'monitor 缺 work*',
  );
  assert.equal(parseSidecarHsWindow(rawWindow({ mode: 'weird' as never })), undefined, '模式枚举');
  assert.equal(
    parseSidecarHsWindow(rawWindow({ foreground: 1 as never })),
    undefined,
    'foreground 非布尔',
  );
  // 缺（而非错）的可选子字段按未知处理，其余字段照常可用
  const partial = parseSidecarHsWindow({ present: true, client: { x: 0, y: 0, w: 800, h: 600 } });
  assert.ok(partial);
  assert.equal(partial.foreground, undefined);
  assert.equal(partial.mode, undefined);
});

test('sidecarSupportsHsWindow：握手 capabilities 决定是否声明跟窗能力', () => {
  assert.equal(sidecarSupportsHsWindow(['scene', 'hsWindow']), true);
  assert.equal(sidecarSupportsHsWindow(['scene']), false);
  assert.equal(sidecarSupportsHsWindow(undefined), false);
});

/* ───────────────── ② 增量帧合并（协议 §3 的「变化才发」节奏） ───────────────── */

test('mergeSidecarFrame：只带窗口的增量帧不得抹掉上一帧的对局态', () => {
  const full: SidecarLine = {
    ok: true,
    attached: true,
    scene: 10,
    bgRating: 8123,
    hsWindow: rawWindow(),
  };
  const prev = lineToMemState(full);
  assert.equal(prev.scene, 10);

  const windowOnly: SidecarLine = {
    ok: true,
    attached: true,
    hsWindow: rawWindow({ foreground: false }),
  };
  assert.equal(sidecarFrameIsWindowOnly(windowOnly), true);
  assert.equal(sidecarFrameIsWindowOnly(full), false, '带 v1 载荷键就是完整帧');

  const merged = mergeSidecarFrame(prev, windowOnly);
  assert.equal(merged.scene, 10, '增量帧不得把 scene 清掉');
  assert.equal(merged.bgRating, 8123);
  assert.equal(merged.hsWindow?.foreground, false, '窗口本身要更新');
});

test('mergeSidecarFrame：不带窗口的心跳帧沿用上一帧窗口；present=false 如实覆盖', () => {
  const prev = lineToMemState({ ok: true, attached: true, scene: 10, hsWindow: rawWindow() });
  const heartbeat = mergeSidecarFrame(prev, { ok: true, attached: true, scene: 12 });
  assert.equal(heartbeat.scene, 12);
  assert.equal(heartbeat.hsWindow?.present, true, '2s 心跳不得把跟窗信息清掉');

  const gone = mergeSidecarFrame(prev, {
    ok: true,
    attached: true,
    hsWindow: { present: false },
  });
  assert.equal(gone.hsWindow?.present, false);
  assert.equal(gone.scene, 10, '窗口消失不影响对局态');
});

test('mergeSidecarFrame：错误帧整体替换，不从上一帧继承任何内容', () => {
  const prev = lineToMemState({ ok: true, attached: true, scene: 10, hsWindow: rawWindow() });
  const err = mergeSidecarFrame(prev, { ok: false, err: 'boom' });
  assert.equal(err.attached, false);
  assert.equal(err.error, 'boom');
  assert.equal(err.hsWindow, undefined);
  assert.equal(err.scene, undefined);
});

/* ───────────────────────── ③ DIP 视图与显隐决策 ───────────────────────── */

test('hsWindowToVM：客户区与工作区各自转 DIP；present=false / 零尺寸不成 VM', () => {
  const half = (r: DipRect): DipRect => ({
    x: r.x / 2,
    y: r.y / 2,
    width: r.width / 2,
    height: r.height / 2,
  });
  const vm = hsWindowToVM(parseSidecarHsWindow(rawWindow()), half, 1000);
  assert.ok(vm);
  assert.deepEqual(vm.client, { x: 5, y: 10, width: 1280, height: 700 });
  assert.deepEqual(vm.monitorWork, { x: 0, y: 0, width: 1280, height: 696 });
  assert.equal(vm.dpi, 144);
  assert.equal(vm.updatedAt, 1000);

  assert.equal(hsWindowToVM({ present: false }, identity, 1), undefined);
  assert.equal(hsWindowToVM(undefined, identity, 1), undefined);
  assert.equal(
    hsWindowToVM({ present: true, client: { x: 0, y: 0, w: 0, h: 0 } }, identity, 1),
    undefined,
    '零尺寸客户区不跟窗',
  );
});

test('hsWindowFingerprint：ts 变化不入纹，几何/前台/模式变化才入纹', () => {
  const a = parseSidecarHsWindow(rawWindow());
  const b = parseSidecarHsWindow(rawWindow({ ts: 1758268899999 }));
  assert.equal(hsWindowFingerprint(a), hsWindowFingerprint(b), 'ts 抖动不得引发重算');
  assert.notEqual(
    hsWindowFingerprint(a),
    hsWindowFingerprint(parseSidecarHsWindow(rawWindow({ foreground: false }))),
  );
  assert.notEqual(
    hsWindowFingerprint(a),
    hsWindowFingerprint(
      parseSidecarHsWindow({ ...rawWindow(), client: { x: 0, y: 0, w: 1, h: 1 } }),
    ),
  );
  assert.equal(hsWindowFingerprint(undefined), '');
  assert.equal(hsWindowFingerprint({ present: false }), 'absent');
});

test('O1 overlayShouldShow：炉石切后台即隐藏；未知前台状态不隐藏（fail-open）', () => {
  const base = {
    overlayEnabled: true,
    overlayPreview: false,
    hideWhenHsExited: false,
    inGame: true,
    sceneGameplay: true,
    hideWhenUnfocused: true,
  };
  assert.equal(overlayShouldShow({ ...base, hsForeground: true }), true);
  assert.equal(overlayShouldShow({ ...base, hsForeground: false }), false, '切后台隐藏');
  assert.equal(
    overlayShouldShow({ ...base, hsForeground: false, companionForeground: true }),
    true,
    '本应用窗口在前台不得藏悬浮层',
  );
  assert.equal(
    overlayUnfocusedShouldHide({
      hideWhenUnfocused: true,
      hsForeground: false,
      companionForeground: true,
    }),
    false,
  );
  assert.equal(
    withCompanionForeground({ client: { x: 0, y: 0, width: 1, height: 1 }, updatedAt: 1 }, true)
      ?.companionForeground,
    true,
  );
  assert.equal(
    overlayShouldShow({ ...base, hsForeground: undefined }),
    true,
    '侧车没给前台状态时不得把整层吞掉',
  );
  assert.equal(
    overlayShouldShow({ ...base, hsForeground: false, hideWhenUnfocused: false }),
    true,
    '设置关掉即不隐藏',
  );
  assert.equal(
    overlayShouldShow({ ...base, hsForeground: false, streamerMode: true }),
    true,
    '主播模式遮罩常驻',
  );
  assert.equal(
    overlayShouldShow({ ...base, overlayPreview: true, hsForeground: false }),
    true,
    '预览例外',
  );
  // 最小化与设置项无关：游戏画面根本不在屏幕上
  assert.equal(overlayShouldShow({ ...base, hsMinimized: true, hideWhenUnfocused: false }), false);
  assert.equal(overlayShouldShow({ ...base, hsMinimized: true, streamerMode: true }), false);
  // 既有门禁不受影响
  assert.equal(overlayShouldShow({ ...base, overlayEnabled: false, hsForeground: true }), false);
  assert.equal(overlayShouldShow({ ...base, hideWhenHsExited: true, hsForeground: true }), false);
  assert.equal(
    overlayShouldShow({ ...base, inGame: false, sceneGameplay: false, hsForeground: true }),
    false,
  );
  assert.equal(
    overlayShouldShow({
      ...base,
      inGame: false,
      sceneGameplay: false,
      arenaDrafting: true,
      hsForeground: true,
    }),
    true,
  );
});

test('O2 overlayTargetBounds：贴客户区；侧车不可用 / 过期 / 过小时回落工作区', () => {
  const fallback: DipRect = { x: 0, y: 0, width: 1920, height: 1040 };
  const client: DipRect = { x: 100, y: 50, width: 1600, height: 900 };
  const vm = { client, updatedAt: 10_000 };

  assert.deepEqual(
    overlayTargetBounds({ hsWindow: vm, fallbackWorkArea: fallback, now: 10_100 }),
    client,
  );
  assert.deepEqual(
    overlayTargetBounds({ hsWindow: undefined, fallbackWorkArea: fallback, now: 10_100 }),
    fallback,
    '侧车关闭 / present=false',
  );
  assert.deepEqual(
    overlayTargetBounds({
      hsWindow: vm,
      fallbackWorkArea: fallback,
      now: 10_000 + HS_WINDOW_STALE_MS,
    }),
    fallback,
    '快照过期不得一直贴着旧矩形',
  );
  assert.deepEqual(
    overlayTargetBounds({
      hsWindow: { client: { x: 0, y: 0, width: 120, height: 120 }, updatedAt: 1 },
      fallbackWorkArea: fallback,
      now: 2,
    }),
    fallback,
    '登录期的过渡小窗不跟',
  );

  assert.equal(hsWindowFresh({ updatedAt: 5 }, 5 + HS_WINDOW_STALE_MS - 1), true);
  assert.equal(hsWindowFresh({ updatedAt: 5 }, 5 + HS_WINDOW_STALE_MS), false);
  assert.equal(hsWindowFresh(undefined, 0), false);
});

test('O4：独占全屏可判定，供状态页给出改无边框窗口的提示', () => {
  assert.equal(
    hsWindowExclusiveFullscreen({
      client: { x: 0, y: 0, width: 1, height: 1 },
      updatedAt: 0,
      mode: 'fullscreen',
    }),
    true,
  );
  assert.equal(
    hsWindowExclusiveFullscreen({
      client: { x: 0, y: 0, width: 1, height: 1 },
      updatedAt: 0,
      mode: 'borderless',
    }),
    false,
  );
  assert.equal(hsWindowExclusiveFullscreen(undefined), false);
});

/* ───────────────────── ④ O3：舞台几何按客户区而非工作区 ───────────────────── */

test('O3：悬浮层贴客户区后，1.4H×H 舞台按游戏高度算（不再被任务栏啃掉 40px）', () => {
  // 1080p 全屏游戏 + 可见任务栏：workArea 高 1040，client 高 1080
  const workArea: DipRect = { x: 0, y: 0, width: 1920, height: 1040 };
  const client: DipRect = { x: 0, y: 0, width: 1920, height: 1080 };
  const target = overlayTargetBounds({
    hsWindow: { client, updatedAt: 1 },
    fallbackWorkArea: workArea,
    now: 2,
  });
  // 窗口即客户区 → 渲染层 innerHeight 即游戏高度，舞台几何随之正确
  assert.deepEqual(target, client);
  const stage = arenaDraftStageRect(target.width, target.height);
  assert.equal(stage.height, 1080);
  assert.equal(stage.width, Math.round(1080 * 1.4));
  // 回落到工作区时才会出现审阅记录的那 40px 偏差
  const stale = arenaDraftStageRect(workArea.width, workArea.height);
  assert.equal(stage.height - stale.height, 40);
});

/* ───────────────────── ⑤ 端到端：真 spawn 一个假侧车 ───────────────────── */

const FAKE_SIDECAR = path.resolve(__dirname, 'fixtures/fakeSidecar.js');

/** 起一个假侧车，等到 predicate 成立或超时 */
function runFakeSidecar(
  script: string,
  predicate: (st: MemReaderState) => boolean,
  timeoutMs = 8000,
): Promise<{ state: MemReaderState; service: MemoryReaderService }> {
  return new Promise((resolve, reject) => {
    const service = new MemoryReaderService({
      spawnCommand: process.execPath,
      spawnArgs: [FAKE_SIDECAR, script],
      restartDelayMs: 50,
      killTimeoutMs: 50,
    });
    const timer = setTimeout(() => {
      service.setEnabled(false);
      reject(new Error(`fakeSidecar(${script}) 超时，末态 ${JSON.stringify(service.current)}`));
    }, timeoutMs);
    service.onChange = () => {
      if (!predicate(service.current)) return;
      clearTimeout(timer);
      const state = service.current;
      service.setEnabled(false);
      resolve({ state, service });
    };
    service.setEnabled(true);
  });
}

test('端到端：握手 → 完整帧 → 窗口增量帧 → 心跳帧，跟窗信息不被心跳抹掉', async () => {
  // 剧本 follow 的末帧是不带 hsWindow 的心跳帧：等到它到达（scene 已有且前台为 false）
  const { state } = await runFakeSidecar(
    'follow',
    (st) => st.hsWindow?.foreground === false && st.scene === 10 && !!st.sidecarVersion,
  );
  assert.equal(state.attached, true);
  assert.equal(state.sidecarVersion, '2.0.0-fake');
  assert.equal(state.offsetsSchema, 'unity2019-22/v2');
  assert.equal(sidecarSupportsHsWindow(state.capabilities), true);
  assert.equal(state.scene, 10, '心跳帧的 v1 字段照常可用');
  assert.equal(state.bgRating, 8123);
  assert.deepEqual(state.hsWindow?.client, { x: 0, y: 0, w: 2560, h: 1440 });
  assert.equal(state.hsWindow?.mode, 'borderless');
  assert.equal(state.hsWindow?.foreground, false, '切后台的增量帧要生效');
  // 跟窗 → 显隐决策：这一刻悬浮层必须隐藏
  const vm = hsWindowToVM(state.hsWindow, identity, 1);
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: false,
      inGame: true,
      sceneGameplay: true,
      hideWhenUnfocused: true,
      hsForeground: vm?.foreground,
      hsMinimized: vm?.minimized,
    }),
    false,
  );
});

test('端到端：present=false 的增量帧让跟窗回落到按显示器逻辑', async () => {
  const { state } = await runFakeSidecar('gone', (st) => st.hsWindow?.present === false);
  assert.equal(state.scene, 10, '窗口消失不影响对局态');
  const fallback: DipRect = { x: 0, y: 0, width: 1920, height: 1040 };
  assert.deepEqual(
    overlayTargetBounds({
      hsWindow: hsWindowToVM(state.hsWindow, identity, 1),
      fallbackWorkArea: fallback,
      now: 2,
    }),
    fallback,
  );
});

test('端到端：非法 hsWindow 整字段丢弃并计 diag，其余字段照常落账', async () => {
  const { state, service } = await runFakeSidecar('bad', (st) => st.scene === 10);
  assert.equal(state.hsWindow, undefined, '两帧的窗口都非法 → 不得有任何跟窗数据');
  assert.equal(state.scene, 10, '非法窗口不得连累 v1 字段');
  assert.ok(service.hsWindowRejectCount >= 1, '必须计 diag');
});

test('端到端：独占全屏帧被如实透出（状态页据此提示改无边框窗口）', async () => {
  const { state } = await runFakeSidecar('fullscreen', (st) => !!st.hsWindow);
  assert.equal(hsWindowExclusiveFullscreen(hsWindowToVM(state.hsWindow, identity, 1)), true);
});

test('端到端：最小化帧隐藏悬浮层', async () => {
  const { state } = await runFakeSidecar('minimized', (st) => st.hsWindow?.minimized === true);
  assert.equal(
    overlayShouldShow({
      overlayEnabled: true,
      overlayPreview: false,
      hideWhenHsExited: false,
      inGame: true,
      sceneGameplay: true,
      hideWhenUnfocused: false,
      hsMinimized: state.hsWindow?.minimized,
    }),
    false,
  );
});

/* ───────────── ⑥ 与 WP-B（Rust 侧车）的对接：握手新字段与 crate 源码指纹 ───────────── */

test('握手：协议 v2 的 impl / offsetsSource 被解析并透出（诊断包据此分辨实现）', () => {
  const hs = parseSidecarHandshake({
    hello: true,
    sidecarVersion: '1.0.0',
    offsetsSchema: 'unity2019-22/v2',
    capabilities: ['scene', 'rank', 'bgRating', 'hsWindow'],
    impl: 'rust',
    offsetsSource: 'embedded',
  });
  assert.ok(hs);
  assert.equal(hs.impl, 'rust');
  assert.equal(hs.offsetsSource, 'embedded');
  assert.equal(sidecarSupportsHsWindow(hs.capabilities), true);
  // 老侧车（无这两个字段）照常握手，不得因缺字段判不兼容
  const legacy = parseSidecarHandshake({
    hello: true,
    sidecarVersion: '0.9.0',
    offsetsSchema: 'unity2019-22/v1',
  });
  assert.ok(legacy);
  assert.equal(legacy.impl, undefined);
  assert.equal(sidecarHandshakeCompatible(legacy), true);
});

test('WP-B：完整帧携带 hsWindow（Rust 侧车不发稀疏帧）时，两端口径都成立', () => {
  // WP-B 的窗口变化帧会带上最近一次完整帧的全部 v1 字段，于是它不是「只带窗口」的增量帧
  const rustFrame: SidecarLine = {
    ok: true,
    attached: true,
    scene: 10,
    rank: { standard: { league: 2, stars: 3 } },
    bgRating: 8123,
    hsWindow: rawWindow({ foreground: false }),
  };
  assert.equal(sidecarFrameIsWindowOnly(rustFrame), false);
  const prev = lineToMemState({ ok: true, attached: true, scene: 10, hsWindow: rawWindow() });
  const next = mergeSidecarFrame(prev, rustFrame);
  assert.equal(next.scene, 10);
  assert.equal(next.bgRating, 8123);
  assert.equal(next.hsWindow?.foreground, false, '整行替换路径同样要把窗口更新到位');
});

test('sidecarSourceFingerprint：按路径+内容的有序指纹；跳过 target/；内容或路径变即变', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-crate-'));
  const write = (rel: string, body: string): void => {
    const abs = path.join(root, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, body, 'utf8');
  };
  write('Cargo.toml', '[package]\nname = "hm-reader"\n');
  write('src/main.rs', 'fn main() {}\n');
  const base = sidecarSourceFingerprint(root);
  assert.match(String(base), /^[a-f0-9]{64}$/);

  // cargo 产物不入指纹，否则一次构建就把自己判成过期
  write('target/debug/HmReader.exe', 'binary');
  assert.equal(sidecarSourceFingerprint(root), base, 'target/ 必须跳过');

  write('src/main.rs', 'fn main() { println!("x"); }\n');
  assert.notEqual(sidecarSourceFingerprint(root), base, '内容变化必须反映');

  write('src/main.rs', 'fn main() {}\n');
  assert.equal(sidecarSourceFingerprint(root), base, '改回去应回到同一指纹');

  write('src/extra.rs', 'fn main() {}\n');
  assert.notEqual(sidecarSourceFingerprint(root), base, '新增文件必须反映（路径也入纹）');

  assert.equal(sidecarSourceFingerprint(path.join(root, 'nope')), null, '目录不存在 → 判不出');
  fs.rmSync(root, { recursive: true, force: true });
});

test('sidecarArtifactStale：判不出就不算过期（打包态 / 无 sidecar-rs 时不得强制重编）', () => {
  // 本 worktree 尚无 sidecar-rs（WP-B 分支才有）：必须返回 false 而不是 true
  assert.equal(typeof sidecarArtifactStale(), 'boolean');
  assert.equal(sidecarArtifactStale(), false);
});
