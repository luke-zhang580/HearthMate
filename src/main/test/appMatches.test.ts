import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'path';

const APP = path.resolve(__dirname, '../../../src/renderer/src/app.ts');
const MATCHES = path.resolve(__dirname, '../../../src/renderer/src/appMatches.ts');

test('主窗战绩页走 appMatches（源码锁）', () => {
  const app = fs.readFileSync(APP, 'utf8');
  const matches = fs.readFileSync(MATCHES, 'utf8');
  assert.match(app, /from '\.\/appMatches\.js'/);
  assert.match(app, /initAppMatches\(/);
  assert.match(app, /renderMatches\(\)/);
  assert.match(app, /bindMatchesEvents\(\)/);
  assert.doesNotMatch(app, /function renderMatches/);
  assert.doesNotMatch(app, /function bindMatchesEvents/);
  assert.doesNotMatch(app, /function maybeRefetchMatches/);
  assert.match(matches, /export function initAppMatches/);
  assert.match(matches, /export function renderMatches/);
  assert.match(matches, /export async function maybeRefetchMatches/);
  assert.match(matches, /export function bindMatchesEvents/);
});
