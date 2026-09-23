/**
 * 对手面板头部（D2-04）：起真入口，量 `#opp-sub` 放不下时先删谁、HUD 胶囊的排列次序。
 *
 * 旧行为：副标题 chip 的保留优先级是「职业 1 < 昵称 2 < 历史 3 < 疑似套路 4」（数字小的先删），
 * 窄宽时先删职业和昵称，头部既没有职业也没有昵称，只剩一句「疑似：奥秘法（7）」。
 * 第 1 行的 HUD 胶囊组又 `flex: none` 不肯收缩，把标题「对手」挤到宽 0、末枚胶囊越出面板。
 *
 * happy-dom 不做布局：这里给 `#opp-sub` 装一个按字数估宽的 clientWidth / scrollWidth，
 * 只验「删的次序」这一段逻辑；胶囊折行隐藏靠 CSS（overlayUiLocks.test 锁声明、D2 截图量实效）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom } from './fixtures/dom';
import { baseOverlayState, bootOverlay, zhDict } from './fixtures/overlayHost';
import type { AppState, GameVM, OppArchetypeVM, OppVM } from '../shared/contract/index.js';

const ZH = zhDict();

test('对手副标题窄宽时先删「疑似套路」与历史，职业 / 昵称留到最后；HUD 胶囊按可删次序排', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ window, document }) => {
    // 按字数估宽：CJK 13px、其余 7px，chip 左右 padding + gap 共 10px
    const sub = document.getElementById('opp-sub') as unknown as HTMLElement;
    const width = (el: HTMLElement): number =>
      [...(el.textContent ?? '')].reduce((n, ch) => n + (/[一-鿿]/.test(ch) ? 13 : 7), 0) + 10;
    Object.defineProperty(sub, 'clientWidth', { configurable: true, get: () => 120 });
    Object.defineProperty(sub, 'scrollWidth', {
      configurable: true,
      get: () =>
        [...(sub.children as unknown as HTMLElement[])].reduce((n, el) => n + width(el), 0),
    });

    const initial: AppState = {
      ...baseOverlayState({ showOpponentPanel: true }),
      game: {
        inGame: true,
        turn: 7,
        myTurn: false,
        myThinkSec: 0,
        oppThinkSec: 0,
        gameType: 'GT_RANKED',
        oppHeroHp: 24,
        oppHeroArmor: 5,
      } as GameVM,
      opp: {
        klass: 'MAGE',
        name: '对面的人#1234',
        handSize: 6,
        deckCount: 18,
        played: [],
        summoned: [],
        hand: [],
        deck: [],
        archetype: { name: '奥秘法', matchedCount: 7 },
        history: { wins: 3, losses: 2 },
      } as unknown as OppVM,
      secrets: { count: 1, candidates: [] } as unknown as AppState['secrets'],
    };
    const host = await bootOverlay(window, initial);
    try {
      const chips = [...(sub.querySelectorAll('.sub-chip') as unknown as HTMLElement[])].map(
        (el) => el.textContent ?? '',
      );
      assert.ok(chips.includes(ZH['class.MAGE']!), `职业被删了：${JSON.stringify(chips)}`);
      assert.ok(chips.includes('对面的人'), `昵称被删了：${JSON.stringify(chips)}`);
      assert.ok(
        !chips.some((c) => c.startsWith('疑似')),
        `放不下时应先删「疑似套路」：${JSON.stringify(chips)}`,
      );
      // 完整信息仍在副标题的 tooltip 里
      assert.ok((sub.getAttribute('data-tip') ?? '').includes('奥秘法'));

      // 第 1 行：标题在、胶囊按「生命 → 手牌 → 牌库 → 奥秘」排——放不下时 CSS 折行藏掉的是
      // 队尾，也就是与奥秘框、底栏重复的奥秘数 / 牌库数，生命与手牌留到最后
      assert.equal(document.getElementById('opp-title')?.textContent, ZH['overlay.opponent']);
      const pills = [
        ...(document.querySelectorAll('#opp-hp .hud-pill') as unknown as HTMLElement[]),
      ].map((el) => el.className.replace('hud-pill ', ''));
      assert.deepEqual(pills, ['hp', 'hand', 'deck', 'secret']);
      assert.deepEqual(host.errors, [], `入口报错：\n${host.errors.join('\n')}`);
    } finally {
      host.dispose();
    }
  });
});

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
