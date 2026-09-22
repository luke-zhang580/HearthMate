/**
 * 定向投递（改进计划 AR-04）：Tauri shim 的事件订阅必须带「本窗口」目标。
 *
 * 背景：Tauri v2 的 `WebviewWindow::emit` 是全局广播；Rust 侧改成
 * `emit_to(EventTarget::webview_window(label))` 之后，**目标为 Any 的 JS 监听器仍会吃掉
 * 所有定向事件**（tauri 2.11.5 `event/listener.rs::match_any_or_filter`：
 * `*target == EventTarget::Any || filter(target)`）。于是只改 Rust 一边时，悬浮层仍会收到
 * 发给独立面板的那一份热键——两份 toggle-panel 叠加等于没翻。
 *
 * 这里用一条按 tauri 源码语义复刻的假事件总线（`emit_to` 的 `filter_target` +
 * `match_any_or_filter`）挂两扇窗（`overlay` + `panel-deck`），断言：
 *
 * 1. shim 的每条 listen 都带 `{ kind: 'WebviewWindow', label: <本窗口> }`；
 * 2. 后端按窗口逐个 `emit_to` 一次热键，每扇窗的 onOverlayHotkey 只触发一次；
 * 3. 一次广播（每窗一份 state）每扇窗只交付自己那一帧。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';

type Target =
  | { kind: 'Any' }
  | { kind: 'AnyLabel'; label: string }
  | { kind: 'WebviewWindow'; label: string }
  | { kind: 'Window'; label: string }
  | { kind: 'Webview'; label: string };

interface Listener {
  /** 注册这条监听的 webview（tauri 按 webview label 分桶存 js_event_listeners） */
  webview: string;
  event: string;
  target: Target;
  handler: (e: { event: string; id: number; payload: unknown }) => void;
}

/** tauri 2.11.5 `manager/mod.rs::emit_to` 里的 `filter_target`。 */
function filterTarget(target: Target, candidate: Target): boolean {
  if (target.kind === 'AnyLabel') {
    return candidate.kind !== 'Any' && 'label' in candidate && candidate.label === target.label;
  }
  if (target.kind === 'Any') return candidate.kind === 'Any';
  if (candidate.kind === 'AnyLabel' || candidate.kind === target.kind) {
    return candidate.label === target.label;
  }
  return false;
}

/** 假事件总线：复刻 `emit_js_filter` + `match_any_or_filter`。 */
class FakeBus {
  readonly listeners: Listener[] = [];
  private nextId = 1;

  globalFor(label: string): unknown {
    return {
      core: {
        invoke: () => Promise.resolve(null),
        convertFileSrc: (p: string) => p,
      },
      event: {
        listen: (
          event: string,
          handler: Listener['handler'],
          options?: { target?: string | Target },
        ) => {
          // 与 bundle.global.js 的 listen 同口径：字符串目标 = AnyLabel，缺省 = Any
          const raw = options?.target;
          const target: Target =
            typeof raw === 'string' ? { kind: 'AnyLabel', label: raw } : (raw ?? { kind: 'Any' });
          this.listeners.push({ webview: label, event, target, handler });
          return Promise.resolve(() => undefined);
        },
      },
      webviewWindow: { getCurrentWebviewWindow: () => ({ label }) },
    };
  }

  /** Rust 侧 `app.emit_to(EventTarget::webview_window(label), event, payload)`。 */
  emitTo(label: string, event: string, payload: unknown): void {
    const target: Target = { kind: 'WebviewWindow', label };
    for (const l of this.listeners) {
      if (l.event !== event) continue;
      if (l.target.kind !== 'Any' && !filterTarget(target, l.target)) continue;
      l.handler({ event, id: this.nextId++, payload });
    }
  }
}

interface ApiModule {
  createTauriOverlayApi(g: unknown): {
    onOverlayHotkey(cb: (p: { action: string; panel?: string }) => void): () => void;
    onState(cb: (s: { seq: number }) => void): () => void;
  };
  createTauriMainApi(g: unknown): {
    onClipboardDeck(cb: (code: string) => void): () => void;
    onState(cb: (s: { seq: number }) => void): () => void;
  };
}

const flush = (): Promise<void> => new Promise((r) => setTimeout(r, 0));

test('AR-04：每条订阅都带本窗口目标（WebviewWindow + label）', async () => {
  await withDom('<main></main>', async () => {
    const api = await importRenderer<ApiModule>('tauri/api.js');
    const bus = new FakeBus();
    const overlay = api.createTauriOverlayApi(bus.globalFor('overlay'));
    overlay.onOverlayHotkey(() => undefined);
    const main = api.createTauriMainApi(bus.globalFor('main'));
    main.onClipboardDeck(() => undefined);
    await flush();
    assert.ok(bus.listeners.length >= 8, '三条状态流 × 2 + 两条单播');
    for (const l of bus.listeners) {
      assert.deepEqual(
        l.target,
        { kind: 'WebviewWindow', label: l.webview },
        `${l.webview} 的 ${l.event} 监听没带本窗口目标`,
      );
    }
  });
});

test('AR-04：悬浮层 + 1 个独立面板下 toggle-panel 每扇窗只翻一次', async () => {
  await withDom('<main></main>', async () => {
    const api = await importRenderer<ApiModule>('tauri/api.js');
    const bus = new FakeBus();
    const labels = ['overlay', 'panel-deck'];
    const flips = new Map<string, number>();
    for (const label of labels) {
      const win = api.createTauriOverlayApi(bus.globalFor(label));
      let open = false;
      win.onOverlayHotkey((p) => {
        if (p.action !== 'toggle-panel') return;
        open = !open;
        flips.set(label, (flips.get(label) ?? 0) + 1);
      });
    }
    await flush();
    // 后端 hotkeys::send_overlay_hotkey：对每个存活的悬浮窗各 emit_to 一次
    for (const label of labels) {
      bus.emitTo(label, 'overlay-hotkey', { action: 'toggle-panel', panel: 'deck' });
    }
    assert.equal(flips.get('overlay'), 1, '悬浮层收到了发给面板的那一份（偶数次 = 没翻）');
    assert.equal(flips.get('panel-deck'), 1);
  });
});

test('AR-04：一次广播每扇窗只交付自己那一帧', async () => {
  await withDom('<main></main>', async () => {
    const api = await importRenderer<ApiModule>('tauri/api.js');
    const bus = new FakeBus();
    const labels = ['main', 'overlay', 'panel-deck'];
    const got = new Map<string, number[]>();
    for (const label of labels) {
      const win =
        label === 'main'
          ? api.createTauriMainApi(bus.globalFor(label))
          : api.createTauriOverlayApi(bus.globalFor(label));
      win.onState((s) => {
        const list = got.get(label) ?? [];
        list.push(s.seq);
        got.set(label, list);
      });
    }
    await flush();
    // 每窗一份、seq 各异：错收别人的那一份会被 seq 单调合并吞掉或抢先交付，用计数直接断言
    labels.forEach((label, i) => bus.emitTo(label, 'state', { seq: 10 + i }));
    assert.deepEqual(got.get('main'), [10]);
    assert.deepEqual(got.get('overlay'), [11]);
    assert.deepEqual(got.get('panel-deck'), [12]);
  });
});

test('CR-60：热键推送载荷非法的一律丢弃，合法的原样交付', async () => {
  await withDom('<main></main>', async () => {
    const api = await importRenderer<ApiModule>('tauri/api.js');
    const bus = new FakeBus();
    const win = api.createTauriOverlayApi(bus.globalFor('overlay'));
    const got: { action: string; panel?: string }[] = [];
    win.onOverlayHotkey((p) => got.push(p));
    await flush();
    for (const bad of [
      null,
      'toggle-lock',
      42,
      {},
      { action: 'reload' },
      { action: 42 },
      { action: 'toggle-panel' },
      { action: 'toggle-panel', panel: 'mulligan' },
      { action: 'toggle-panel', panel: '#deck-panel, script' },
    ]) {
      bus.emitTo('overlay', 'overlay-hotkey', bad);
    }
    assert.deepEqual(got, [], '非法载荷漏到了回调');
    bus.emitTo('overlay', 'overlay-hotkey', { action: 'toggle-panel', panel: 'opp' });
    bus.emitTo('overlay', 'overlay-hotkey', { action: 'next-deck', panel: 'deck' });
    assert.deepEqual(got, [{ action: 'toggle-panel', panel: 'opp' }, { action: 'next-deck' }]);
  });
});
