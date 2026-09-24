/**
 * 分享图（改进计划 UI-20）：×2 画布、胜率中档口径、字体栈与界面同源。
 *
 * happy-dom 没有 2D 上下文，这里给 HTMLCanvasElement 装一个记录型的假 context：
 * 真 buildShareImageDataUrl 照常调用 fillRect / fillText / scale，用例读记录断言。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';

interface ShareModule {
  buildShareImageDataUrl(summary: unknown): string;
  shareRateColor(rate: number, p: { ok: string; err: string; muted: string }): string;
  SHARE_SCALE: number;
  SHARE_W: number;
  SHARE_H: number;
}

interface Op {
  op: string;
  args: unknown[];
  fillStyle: unknown;
  font: unknown;
}

/** 记录型 2D context：方法调用连同当时的 fillStyle / font 一起记下 */
function fakeContext(ops: Op[]): Record<string, unknown> {
  const state: Record<string, unknown> = { fillStyle: '', font: '', strokeStyle: '', lineWidth: 1 };
  return new Proxy(state, {
    get(target, key: string) {
      if (key in target) return target[key];
      if (key === 'measureText') return (s: string) => ({ width: s.length * 10 });
      return (...args: unknown[]) => {
        ops.push({ op: key, args, fillStyle: target.fillStyle, font: target.font });
      };
    },
    set(target, key: string, value) {
      target[key] = value;
      return true;
    },
  });
}

test('分享图：画布按 SHARE_SCALE 倍出图、坐标系 scale 一次；字体栈读 --hm-font', async () => {
  await withDom('<div></div>', async ({ window: win }) => {
    win.document.documentElement.style.setProperty('--hm-font', 'TestSans, sans-serif');
    const ctx = await importRenderer<{ initSharedState(g: () => unknown): void }>(
      'shared/context.js',
    );
    ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: {} }));
    const share = await importRenderer<ShareModule>('appMatches/share.js');
    const ops: Op[] = [];
    const seen: { canvas?: { width: number; height: number } } = {};
    const proto = win.HTMLCanvasElement.prototype as unknown as Record<string, unknown>;
    const orig = { getContext: proto.getContext, toDataURL: proto.toDataURL };
    proto.getContext = function (this: { width: number; height: number }) {
      seen.canvas = this;
      return fakeContext(ops);
    };
    proto.toDataURL = () => 'data:image/png;base64,';
    try {
      // IR2-A-01：分享图只画摘要（全量口径）
      const bucket = { w: 1, l: 1, tied: 0, total: 2 };
      share.buildShareImageDataUrl({
        ...bucket,
        byClass: { MAGE: bucket },
        vsClass: {},
        months: { '2026-08': bucket },
        byCoin: {},
        byDuration: {},
        firstTs: Date.UTC(2026, 7, 1),
        lastTs: Date.UTC(2026, 7, 2),
        bg: {
          games: 0,
          placeN: 0,
          placeSum: 0,
          top4: 0,
          top1: 0,
          places: [0, 0, 0, 0, 0, 0, 0, 0],
          heroes: {},
        },
      });
    } finally {
      Object.assign(proto, orig);
    }
    const canvas = seen.canvas;
    assert.ok(canvas, '没有画布');
    assert.equal(share.SHARE_SCALE, 2);
    assert.equal(canvas.width, share.SHARE_W * 2);
    assert.equal(canvas.height, share.SHARE_H * 2);
    const scales = ops.filter((o) => o.op === 'scale');
    assert.deepEqual(
      scales.map((o) => o.args),
      [[2, 2]],
      '倍率只该在开头 scale 一次',
    );
    const texts = ops.filter((o) => o.op === 'fillText');
    assert.ok(texts.length > 5, `只画了 ${texts.length} 段字，扫描不作数`);
    for (const o of texts) {
      assert.match(
        String(o.font),
        /TestSans, sans-serif$/,
        `字体栈没走 --hm-font：${String(o.font)}`,
      );
    }
    // 规范 §5.5：标题 20/600、大数 40/600
    const title = texts.find((o) => o.args[0] === 'HearthMate');
    assert.match(String(title?.font), /^600 20px /);
    const total = texts.find((o) => o.args[0] === '2');
    assert.match(String(total?.font), /^600 40px /);
    // 原则 5 禁「双线框」（D1-20）：外框只描一次
    assert.equal(ops.filter((o) => o.op === 'strokeRect').length, 1, '外框又成了双线');
  });
});

test('分享图胜率条：≥56 ok / <45 err / 中档 text-2（不是 accent）', async () => {
  await withDom('<div></div>', async () => {
    const { shareRateColor } = await importRenderer<ShareModule>('appMatches/share.js');
    const p = { ok: 'OK', err: 'ERR', muted: 'TEXT2' };
    assert.equal(shareRateColor(56, p), 'OK');
    assert.equal(shareRateColor(55, p), 'TEXT2');
    assert.equal(shareRateColor(45, p), 'TEXT2');
    assert.equal(shareRateColor(44, p), 'ERR');
  });
});
