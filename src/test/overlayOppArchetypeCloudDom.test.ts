/**
 * IR-G3-01：悬浮层对手面板按宿主给的稳定云端键查原型环境胜率。
 *
 * 单独成文件：悬浮层入口是页面级单例，模块状态绑在第一次起入口的 DOM 上，与
 * overlayOppHeaderDom 同进程跑时第二条用例渲染到的是前一份文档（node --test 每个文件一个进程）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, GameVM, OppArchetypeVM, OppVM } from '../shared/contract/index.js';

const ZH = zhDict();

/**
 * IR-G3-01：云端原型胜率表以 Firestone 原型名（slug，如 `attack-druid`）为键；中文界面的原型显示名是
 * 「攻击德（树人德）」，按显示名查（精确 → 小写 → 空白改连字符）永远查不到。宿主给原型带稳定的云端键，
 * 渲染层按键查表。
 */
test('IR-G3-01：中文界面按原型的云端键查环境胜率，副标题 tooltip 带胜率与样本', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    const archetype = {
      name: '攻击德（树人德）',
      matchedCount: 3,
      confidence: 0.8,
      cloudKey: 'attack-druid',
    } as OppArchetypeVM;
    const initial: AppState = {
      ...baseOverlayState({ showOpponentPanel: true }),
      game: {
        inGame: true,
        turn: 5,
        myTurn: false,
        myThinkSec: 0,
        oppThinkSec: 0,
        gameType: 'GT_RANKED',
      } as GameVM,
      opp: {
        klass: 'DRUID',
        name: '对面的人#1234',
        handSize: 5,
        deckCount: 20,
        played: [],
        summoned: [],
        hand: [],
        deck: [],
        archetype,
      } as unknown as OppVM,
      cloud: {
        archetypes: { 'attack-druid': { wr: 55, n: 1000 } },
      } as unknown as AppState['cloud'],
    };
    const host = await bootOverlay(window, initial);
    try {
      const tip = document.getElementById('opp-sub')?.getAttribute('data-tip') ?? '';
      assert.ok(tip.includes('攻击德（树人德）'), `副标题 tooltip 没有原型名：${tip}`);
      const wrLine = ZH['cloud.archetypeWrSample']!.replace('{wr}', '55.0').replace('{n}', '1000');
      assert.equal(wrLine, '环境胜率 55.0% · 样本 1000');
      assert.ok(tip.includes(wrLine), `中文原型名查不到云端表，tooltip 缺环境胜率：${tip}`);
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});
