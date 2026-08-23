import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';

const OVERLAY = path.resolve(__dirname, '../../../src/renderer/src/overlay.ts');
const OVERLAY_BG = path.resolve(__dirname, '../../../src/renderer/src/overlayBg.ts');

test('overlay 战棋面板走 overlayBg（源码锁）', () => {
  const overlay = fs.readFileSync(OVERLAY, 'utf8');
  const bg = fs.readFileSync(OVERLAY_BG, 'utf8');
  assert.match(overlay, /from '\.\/overlayBg\.js'/);
  assert.match(overlay, /initOverlayBg\(/);
  assert.match(overlay, /renderBgPanel\(\)/);
  assert.doesNotMatch(overlay, /function renderBgPanel/);
  assert.doesNotMatch(overlay, /function renderBgMain/);
  assert.doesNotMatch(overlay, /function renderBgPoolSection/);
  assert.match(bg, /export function initOverlayBg/);
  assert.match(bg, /export function renderBgPanel/);
});
