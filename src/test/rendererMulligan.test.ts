/**
 * 留牌统计与单局留牌对比（F1-02，WP-4B）。
 *
 * - 纯函数（shared/matchInsights）：同名多张的逐张决策、换入的牌、与建议一致；
 * - 战绩页「留牌统计」卡：在真实 index.html 上驱动 appMatches/mulligan.renderMulliganStats，
 *   断言分组下拉、逐张列、样本不足的行灰显并写「样本不足」、换组只重画表体、无数据整卡隐藏；
 * - 展开行「留牌对比」：留 / 换、建议与是否一致、换入的牌。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { Event } from 'happy-dom';
import type { HTMLElement, HTMLSelectElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';
import {
  mulliganAdviceAgreement,
  mulliganDecisions,
  mulliganDrawn,
  pctOrNull,
} from '../shared/matchInsights.js';
import type { MatchMulligan } from '../shared/contract/index.js';

const ROOT = path.resolve(__dirname, '../..');
const ZH = JSON.parse(fs.readFileSync(path.join(ROOT, 'locales/zh-CN.json'), 'utf8')) as Record<
  string,
  string
>;

type Doc = DomContext['document'];

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface MulliganModule {
  renderMulliganStats(summary: unknown): void;
  renderMatchMulligan(m: unknown): HTMLElement | null;
}

async function setup(): Promise<MulliganModule> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: ZH, settings: {} }));
  return importRenderer<MulliganModule>('appMatches/mulligan.js');
}

const ONE_SWAP: MatchMulligan = {
  initial: [
    { cardId: 'A', name: '甲', advice: 'keep' },
    { cardId: 'B', name: '乙', advice: 'keep' },
    { cardId: 'C', name: '丙', advice: 'swap' },
    { cardId: 'D', name: '丁' },
  ],
  replaced: [
    { cardId: 'B', name: '乙' },
    { cardId: 'C', name: '丙' },
  ],
  final: [
    { cardId: 'A', name: '甲' },
    { cardId: 'D', name: '丁' },
    { cardId: 'E', name: '戊' },
    { cardId: 'F', name: '己' },
  ],
  coin: true,
};

test('matchInsights：逐张决策与建议一致，同名多张按张次扣换掉的数量', () => {
  const d = mulliganDecisions(ONE_SWAP);
  assert.deepEqual(
    d.map((x) => [x.cardId, x.kept, x.agree]),
    [
      ['A', true, true],
      ['B', false, false],
      ['C', false, true],
      ['D', true, undefined],
    ],
  );
  assert.deepEqual(
    mulliganDrawn(ONE_SWAP).map((c) => c.cardId),
    ['E', 'F'],
  );
  assert.deepEqual(mulliganAdviceAgreement(ONE_SWAP), { agree: 2, n: 3 });

  const twins: MatchMulligan = {
    initial: [
      { cardId: 'A', name: '甲', advice: 'keep' },
      { cardId: 'A', name: '甲', advice: 'keep' },
    ],
    replaced: [{ cardId: 'A', name: '甲' }],
    final: [
      { cardId: 'A', name: '甲' },
      { cardId: 'X', name: '叉' },
    ],
    coin: false,
  };
  assert.deepEqual(
    mulliganDecisions(twins).map((x) => x.kept),
    [false, true],
    '两张换一张：一张换掉、一张留下',
  );
  assert.deepEqual(
    mulliganDrawn(twins).map((c) => c.cardId),
    ['X'],
    '留下的那张 A 不算换入',
  );
  assert.deepEqual(mulliganAdviceAgreement(twins), { agree: 1, n: 2 });
  assert.equal(pctOrNull(1, 3), 33);
  assert.equal(pctOrNull(1, 0), null);
});

function cardStat(cardId: string, name: string, extra: Record<string, unknown> = {}) {
  return {
    cardId,
    name,
    offered: 12,
    kept: 9,
    keptWins: 7,
    keptDecided: 11,
    replacedWins: 1,
    replacedDecided: 3,
    adviceN: 10,
    adviceAgree: 8,
    reliable: true,
    ...extra,
  };
}

const SUMMARY = {
  mulligan: {
    games: 14,
    minSample: 10,
    groups: [
      {
        deckKey: 'fpA',
        deckName: '奥秘法',
        myClass: 'MAGE',
        games: 14,
        wins: 8,
        decided: 13,
        adviceN: 20,
        adviceAgree: 15,
        reliable: true,
        cards: [
          cardStat('CS2_029', '火球术'),
          cardStat('EX1_066', '酸性沼泽软泥怪', { keptWins: 1, keptDecided: 2, reliable: false }),
        ],
      },
      {
        deckKey: 'fpA',
        deckName: '奥秘法',
        myClass: 'MAGE',
        oppClass: 'HUNTER',
        games: 3,
        wins: 1,
        decided: 3,
        adviceN: 0,
        adviceAgree: 0,
        reliable: false,
        cards: [
          cardStat('CS2_029', '火球术', {
            offered: 3,
            kept: 3,
            keptWins: 1,
            keptDecided: 3,
            adviceN: 0,
            adviceAgree: 0,
            reliable: false,
          }),
        ],
      },
    ],
  },
};

const rows = (doc: Doc): HTMLElement[] =>
  [...doc.querySelectorAll('#matches-mulligan-body tr')] as unknown as HTMLElement[];
const cells = (tr: HTMLElement): string[] =>
  [...tr.querySelectorAll('td')].map((td) => td.textContent ?? '');

test('留牌统计卡：分组下拉 + 逐张列，样本不足的行灰显并写「样本不足」，换组只重画表体', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await setup();
    const card = doc.getElementById('matches-mulligan') as unknown as HTMLElement;
    assert.ok(card.classList.contains('hidden'), '初始隐藏');
    mod.renderMulliganStats(SUMMARY);
    assert.equal(card.classList.contains('hidden'), false);

    const sel = doc.getElementById('matches-mulligan-group') as unknown as HTMLSelectElement;
    const options = [...sel.options].map((o) => o.textContent ?? '');
    assert.equal(options.length, 2);
    assert.match(options[0]!, /奥秘法 · 全部对手/);
    assert.match(options[1]!, new RegExp(`奥秘法 · ${ZH['class.HUNTER']}`));

    const body = rows(doc);
    assert.equal(body.length, 2);
    assert.deepEqual(cells(body[0]!), ['火球术', '12', '75%', '64%', '33%', '80%']);
    assert.equal(body[0]!.classList.contains('mulligan-row-low'), false);
    assert.ok(body[1]!.classList.contains('mulligan-row-low'), '样本不足的行灰显');
    assert.match(body[1]!.textContent ?? '', /样本不足/);

    const line = doc.getElementById('matches-mulligan-summary') as unknown as HTMLElement;
    assert.match(line.textContent ?? '', /14 局/);
    assert.match(line.textContent ?? '', /与云端建议一致 75%/);
    assert.doesNotMatch(line.textContent ?? '', /样本不足/, '全部对手那一组样本够');

    const table = doc.getElementById('matches-mulligan-table');
    const hunterValue = [...sel.options][1]!.value;
    sel.value = hunterValue;
    sel.dispatchEvent(new Event('change'));
    assert.equal(doc.getElementById('matches-mulligan-table'), table, '换组不重建整卡');
    const hunter = rows(doc);
    assert.equal(hunter.length, 1);
    assert.equal(cells(hunter[0]!)[5], '—', '没有建议写「—」');
    assert.match(line.textContent ?? '', /没有可对比的云端建议/);
    assert.match(line.textContent ?? '', /样本不足/);

    // 数据刷新后仍停在用户选的那一组
    mod.renderMulliganStats(SUMMARY);
    assert.equal(sel.value, hunterValue);
    assert.equal(rows(doc).length, 1);

    mod.renderMulliganStats(undefined);
    assert.ok(card.classList.contains('hidden'), '摘要没有留牌统计时整卡隐藏');
  });
});

test('展开行「留牌对比」：起手逐张留 / 换 + 调度时的建议（一致 / 不一致）+ 换入的牌', async () => {
  await withDom(hostBodyHtml('index'), async () => {
    const mod = await setup();
    assert.equal(mod.renderMatchMulligan(undefined), null, '旧记录不占行');
    const el = mod.renderMatchMulligan(ONE_SWAP);
    assert.ok(el);
    assert.equal(el.querySelectorAll('.match-mulligan-list > li').length, 4);
    assert.equal(el.querySelectorAll('li.mull-replaced').length, 2);
    assert.equal(el.querySelectorAll('li.mull-kept .chip.ok').length, 2);
    assert.equal(el.querySelectorAll('.chip.info').length, 2, '与建议一致两张');
    assert.equal(el.querySelectorAll('.chip.warn').length, 1, '建议留却换掉一张');
    const hint = el.querySelector('p.hint')?.textContent ?? '';
    assert.match(hint, /换入：戊 \/ 己/);
    assert.match(hint, /与建议一致 2\/3/);
  });
});
