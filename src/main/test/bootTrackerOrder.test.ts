/**
 * T-25：`initTracker` 接线的 onMatch 必须先落库、后做副作用。
 * 落库抛错时该局进入 tracker 的受控重试队列，重试会整段重放 onMatch——
 * 副作用若排在 appendUnique 之前就会被重放（竞技场模式切换 / revision 递增 / 侧车补录）。
 * initTracker 依赖 electron 只用到类型与惰性导出，这里用最小假 ctx 直接驱动。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { CardsDb } from '../cards';
import type { AppContext } from '../mainContext';
import { initTracker } from '../mainBoot/bootTracker';
import { defaultSettings } from '../settings';
import type { MatchRecord } from '../types';

type RawPower = { onPower: (ev: unknown) => void };

interface Fake {
  ctx: AppContext;
  modeCalls: number;
  appended: MatchRecord[];
}

function makeCtx(t: { after(fn: () => void): void }, appendFails: () => boolean): Fake {
  const userData = fs.mkdtempSync(path.join(os.tmpdir(), 'hm-boot-'));
  t.after(() => fs.rmSync(userData, { recursive: true, force: true }));
  // 落库失败的重试告警是被测行为的一部分，不必打进测试输出
  const warn = console.warn;
  console.warn = () => {};
  t.after(() => {
    console.warn = warn;
  });
  const state = { modeCalls: 0, appended: [] as MatchRecord[] };
  const ctx = {
    cardsDb: new CardsDb(os.tmpdir()),
    settings: { all: defaultSettings('zh-CN') },
    memoryReader: undefined,
    matches: {
      appendUnique(m: MatchRecord) {
        if (appendFails()) throw new Error('EBUSY: wal locked');
        state.appended.push(m);
      },
    },
    arenaStore: {
      setCurrentMode() {
        state.modeCalls++;
        return true;
      },
    },
    arenaRevision: 0,
    matchesRevision: 0,
    rematchCache: null,
  } as unknown as AppContext;
  initTracker(ctx, {
    userData,
    archetypes: undefined as never,
    broadcast: () => {},
  });
  ctx.tracker.matchRetryMs = 1;
  ctx.tracker.postGameClearMs = 60_000;
  t.after(() => ctx.tracker.dispose());
  return {
    ctx,
    get modeCalls() {
      return state.modeCalls;
    },
    get appended() {
      return state.appended;
    },
  } as Fake;
}

function playArenaGame(ctx: AppContext): void {
  const onPower = (ctx.tracker as unknown as RawPower).onPower.bind(ctx.tracker);
  onPower({ type: 'gameStart', logTime: '10:00:00.0000000' });
  onPower({ type: 'gameMeta', gameType: 'GT_ARENA', formatType: 'FT_WILD' });
  onPower({
    type: 'gameOver',
    result: 'WON',
    turns: 6,
    localResolved: true,
    logTime: '10:06:00.0000000',
  });
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test('T-25：落库失败时不得先跑竞技场模式切换等副作用', (t) => {
  const fake = makeCtx(t, () => true);
  playArenaGame(fake.ctx);
  assert.equal(fake.appended.length, 0, '落库失败');
  assert.equal(fake.modeCalls, 0, '副作用必须排在 appendUnique 之后');
  assert.equal(fake.ctx.arenaRevision, 0);
  assert.equal(fake.ctx.tracker.pendingMatchWrites.length, 1, '该局进入受控重试队列');
});

test('T-25：重试成功时副作用只发生一次（不随重试次数重放）', async (t) => {
  let fails = true;
  const fake = makeCtx(t, () => fails);
  playArenaGame(fake.ctx);
  assert.equal(fake.modeCalls, 0);
  await wait(20);
  assert.equal(fake.modeCalls, 0, '重试仍失败期间也不得跑副作用');
  fails = false;
  await wait(40);
  assert.equal(fake.appended.length, 1, '重试最终落库一次');
  assert.equal(fake.modeCalls, 1, '副作用恰好一次');
  assert.equal(fake.ctx.tracker.pendingMatchWrites.length, 0);
});
