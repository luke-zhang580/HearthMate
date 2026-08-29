import test from 'node:test';
import assert from 'node:assert/strict';
import {
  EXTRA_WIN_MIN_HEIGHT,
  EXTRA_WIN_MIN_WIDTH,
  fitBoundsToWorkArea,
  extraPanelBoundsPatch,
  extraPanelOffsetX,
  extraPanelRequestedSize,
  extraPanelSavedIsSentinel,
  EXTRA_PANEL_BOUNDS_SAVE_MS,
  overlayBoundsMatchWorkArea,
  parseHsWindowCenter,
  hsWindowCenterKnown,
  resolveExtraPanelBounds,
} from '../windowBounds';

const wa = { x: 100, y: 50, width: 800, height: 600 };

test('fitBoundsToWorkArea：落在工作区内的窗口原样保留（宽高不低于最小）', () => {
  assert.deepEqual(fitBoundsToWorkArea(120, 80, 300, 400, wa), {
    x: 120,
    y: 80,
    width: 300,
    height: 400,
  });
});

test('fitBoundsToWorkArea：越界坐标夹进工作区，过大尺寸缩小', () => {
  assert.deepEqual(fitBoundsToWorkArea(-50, -20, 2000, 2000, wa), {
    x: 100,
    y: 50,
    width: 800,
    height: 600,
  });
  const right = fitBoundsToWorkArea(5000, 5000, 300, 400, wa);
  assert.equal(right.x, 100 + 800 - 300);
  assert.equal(right.y, 50 + 600 - 400);
  assert.equal(right.width, 300);
  assert.equal(right.height, 400);
});

test('fitBoundsToWorkArea：工作区小于最小尺寸时跟工作区走，不撑破', () => {
  const tiny = { x: 0, y: 0, width: 100, height: 80 };
  assert.deepEqual(fitBoundsToWorkArea(0, 0, 300, 400, tiny), {
    x: 0,
    y: 0,
    width: 100,
    height: 80,
  });
});

test('fitBoundsToWorkArea：请求小于最小尺寸时抬到 240×300', () => {
  const b = fitBoundsToWorkArea(100, 50, 10, 10, wa);
  assert.equal(b.width, EXTRA_WIN_MIN_WIDTH);
  assert.equal(b.height, EXTRA_WIN_MIN_HEIGHT);
  assert.equal(b.x, 100);
  assert.equal(b.y, 50);
});

test('resolveExtraPanelBounds：哨兵 -1/-1 在工作区居中并加横向偏移', () => {
  const b = resolveExtraPanelBounds({ x: -1, y: -1, w: 300, h: 400 }, 40, wa);
  assert.equal(b.width, 300);
  assert.equal(b.height, 400);
  assert.equal(b.x, 100 + Math.floor((800 - 300) / 2) + 40);
  assert.equal(b.y, 50 + Math.floor((600 - 400) / 2));
  assert.equal(extraPanelSavedIsSentinel({ x: -1, y: -1 }), true);
  assert.equal(extraPanelSavedIsSentinel({ x: 0, y: -1 }), false);
  assert.deepEqual(extraPanelRequestedSize({ w: 320, h: 360 }), { width: 320, height: 360 });
  assert.deepEqual(extraPanelRequestedSize({ w: 0, h: -1 }), { width: 300, height: 600 });
  assert.deepEqual(extraPanelRequestedSize({ w: 10, h: 10 }), {
    width: EXTRA_WIN_MIN_WIDTH,
    height: EXTRA_WIN_MIN_HEIGHT,
  });
});

test('resolveExtraPanelBounds：已保存坐标夹进工作区；非正宽高走默认 300×600', () => {
  const saved = resolveExtraPanelBounds({ x: 120, y: 80, w: 320, h: 360 }, 0, wa);
  assert.deepEqual(saved, { x: 120, y: 80, width: 320, height: 360 });
  const fallback = resolveExtraPanelBounds({ x: 120, y: 80, w: 0, h: -1 }, 0, wa);
  assert.equal(fallback.width, 300);
  assert.equal(fallback.height, 600);
  const clamped = resolveExtraPanelBounds({ x: 5000, y: 5000, w: 300, h: 400 }, 0, wa);
  assert.equal(clamped.x, 100 + 800 - 300);
  assert.equal(clamped.y, 50 + 600 - 400);
});

test('overlayBoundsMatchWorkArea：四边完全相等才算已贴合', () => {
  const current = { x: 100, y: 50, width: 800, height: 600 };
  assert.equal(overlayBoundsMatchWorkArea(current, wa), true);
  assert.equal(overlayBoundsMatchWorkArea({ ...current, x: 101 }, wa), false);
  assert.equal(overlayBoundsMatchWorkArea({ ...current, height: 599 }, wa), false);
});

test('parseHsWindowCenter：合法 JSON 取中心；脏输出拒绝', () => {
  assert.deepEqual(parseHsWindowCenter('{"x": 640, "y": 360}'), { x: 640, y: 360 });
  assert.equal(parseHsWindowCenter('not json'), undefined);
  assert.equal(parseHsWindowCenter('{"x": "nope", "y": 1}'), undefined);
  assert.equal(parseHsWindowCenter('{"x": 1}'), undefined);
  assert.equal(hsWindowCenterKnown({ x: 1, y: 2 }), true);
  assert.equal(hsWindowCenterKnown(undefined), false);
});

test('extraPanelBoundsPatch：width/height 写成设置里的 w/h', () => {
  assert.deepEqual(extraPanelBoundsPatch({ x: 10, y: 20, width: 300, height: 600 }), {
    x: 10,
    y: 20,
    w: 300,
    h: 600,
  });
  assert.equal(EXTRA_PANEL_BOUNDS_SAVE_MS, 500);
});

test('extraPanelOffsetX：卡组左偏、对手右偏，战棋/竞技场更远', () => {
  assert.equal(extraPanelOffsetX('deck'), -170);
  assert.equal(extraPanelOffsetX('opp'), 170);
  assert.equal(extraPanelOffsetX('bg'), -340);
  assert.equal(extraPanelOffsetX('arena'), 340);
});
