import test from 'node:test';
import assert from 'node:assert/strict';
import * as os from 'node:os';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { CsOps, ZONE_PIPELINE } from '../trackerCs';
import { fullEntity, G, minimalGameHeader, P } from './fixtures/powerLog';

type StepName = (typeof ZONE_PIPELINE)[number];

/** 给 CsOps 原型的每个 pipeline 步骤包一层记录器；测试结束后还原 */
function recordPipeline(t: { after(fn: () => void): void }): StepName[] {
  const calls: StepName[] = [];
  const proto = CsOps.prototype as unknown as Record<StepName, (...args: unknown[]) => unknown>;
  const originals = new Map<StepName, (...args: unknown[]) => unknown>();
  for (const step of ZONE_PIPELINE) {
    const original = proto[step];
    assert.equal(typeof original, 'function', `pipeline 步骤 ${step} 必须是 CsOps 方法`);
    originals.set(step, original);
    proto[step] = function (this: unknown, ...args: unknown[]) {
      calls.push(step);
      return original.apply(this, args);
    };
  }
  t.after(() => {
    for (const [step, original] of originals) proto[step] = original;
  });
  return calls;
}

function makeTracker(): Tracker {
  const db = new CardsDb(os.tmpdir());
  db.loadFromArray([
    { id: 'A1', dbfId: 101, name: '甲卡', cost: 1, type: 'MINION', cardClass: 'MAGE' },
  ]);
  return new Tracker(db, () => defaultSettings('zh-CN'));
}

test('T-10：zone 事件的七个子步骤按 ZONE_PIPELINE 顺序执行，且随从阵亡一次走全', (t) => {
  const calls = recordPipeline(t);
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...minimalGameHeader(),
      ...fullEntity(40, 'A1', 'PLAY', 1, 'MINION'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  calls.length = 0;
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=甲卡 id=40 zone=PLAY zonePos=1 cardId=A1 player=1] tag=ZONE value=GRAVEYARD ',
      ),
    ],
    false,
  );
  assert.deepEqual(calls, [...ZONE_PIPELINE], '顺序即语义：任一步换位都必须让本用例失败');
  assert.equal(tracker.debugSessions().cs.myMinionsDied, 1);
  assert.equal(tracker.boardVM(), null, 'trackMinionsInPlay 是最后一步：随从已离场');
});

test('T-10：collectGrave 只在进墓地且身份已知时进入 pipeline，其余步骤顺序不变', (t) => {
  const calls = recordPipeline(t);
  const tracker = makeTracker();
  tracker.feedPower(
    [
      ...minimalGameHeader(),
      ...fullEntity(20, '', 'DECK', 1, 'INVALID'),
      G('PlayerID=1, PlayerName=Me#123'),
      G('PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER'),
      P('TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY'),
    ],
    false,
  );
  calls.length = 0;
  // 暗牌 DECK→HAND（无身份）：不进墓地 → 不调 collectGrave
  tracker.feedPower(
    [
      P(
        'TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] tag=ZONE value=HAND ',
      ),
    ],
    false,
  );
  assert.deepEqual(
    calls,
    ZONE_PIPELINE.filter((step) => step !== 'collectGrave'),
  );
});

test('T-10：ZONE_PIPELINE 清单与 CsOps 实际方法一一对应（改名 / 删步骤必须同改清单）', () => {
  const proto = CsOps.prototype as unknown as Record<string, unknown>;
  for (const step of ZONE_PIPELINE) assert.equal(typeof proto[step], 'function', step);
  assert.deepEqual(
    [...ZONE_PIPELINE],
    [
      'applyDeckZone',
      'applyHandZone',
      'applyDestZone',
      'applySecretsZone',
      'collectGrave',
      'trackEffectsZone',
      'trackMinionsInPlay',
    ],
  );
});
