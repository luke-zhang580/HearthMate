/**
 * 状态页「今日会话」指标条（D2-09，规范 §5.2 ④「32/700『2-1』+ 11『今日』」）。
 *
 * 旧形态：首格是 13px 小字「今日 5-3 · 战棋场均 3.7 · 吃鸡 1 · 前四 2 · MMR +86」，被省略号截断，
 * 副行又写一遍「今日会话」（英文 Today 出现三次）；战棋四项右边三格本来就单独显示了。
 * 这里在真实 index.html 的状态页 DOM 上驱动 renderSessionStrip，断言首格只写 W-L 大数、
 * 副行写「今日 n 场」、战棋项只进右边三格。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const EN = JSON.parse(fs.readFileSync(path.join(ROOT, 'locales/en-US.json'), 'utf8')) as Record<
  string,
  string
>;

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StripModule {
  renderSessionStrip(session: Record<string, unknown> | null): void;
}

test('D2-09：首格只写 W-L 大数，副行「n games today」，战棋四项不再拼进首格', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ lang: 'en-US', i18n: EN }));
    const mod = await importRenderer<StripModule>('ui/sessionStrip.js');
    mod.renderSessionStrip({
      wins: 5,
      losses: 3,
      tied: 0,
      bgGames: 3,
      bgAvgPlace: 3.7,
      bgTop1: 1,
      bgTop4: 2,
      bgRatingDelta: 86,
    });
    const value = doc.getElementById('st-session') as unknown as HTMLElement;
    assert.equal(value.textContent, '5-3');
    assert.equal(value.classList.contains('empty'), false);
    const sub = doc.getElementById('st-session-sub') as unknown as HTMLElement;
    // IR-H2-04：宿主的 wins / losses 已只算非战棋——8 局构筑之外另有 3 局战棋，副行如实补上
    assert.equal(sub.textContent, '8 games today · +3 Battlegrounds games');
    assert.doesNotMatch(sub.textContent, /Today's session/i, '副行不该再重复卡片标题');
    assert.equal(
      (doc.getElementById('st-session-bgavg') as unknown as HTMLElement).textContent,
      '3.7',
    );
    assert.equal(
      (doc.getElementById('st-session-bgtop4') as unknown as HTMLElement).textContent,
      '67%',
    );
    assert.equal(
      (doc.getElementById('st-session-bgtop1') as unknown as HTMLElement).textContent,
      '33%',
    );

    mod.renderSessionStrip({ wins: 1, losses: 0, tied: 0, bgGames: 0 });
    assert.equal(sub.textContent, '1 game today');
    assert.equal(
      (doc.getElementById('st-session-bgavg') as unknown as HTMLElement).textContent,
      '—',
    );

    mod.renderSessionStrip(null);
    assert.equal(value.textContent, '—');
    assert.ok(value.classList.contains('empty'));
  });
});

test('IR-H2-04：当天只打了战棋——首格 W-L 走空态，副行写「今日战棋 n 局，不计胜负」，三格照常写战棋指标', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ lang: 'en-US', i18n: EN }));
    const mod = await importRenderer<StripModule>('ui/sessionStrip.js');
    const value = doc.getElementById('st-session') as unknown as HTMLElement;
    const sub = doc.getElementById('st-session-sub') as unknown as HTMLElement;
    const cell = (id: string): string =>
      (doc.getElementById(id) as unknown as HTMLElement).textContent ?? '';

    // 宿主新口径：3 局战棋（前四 2 局）不再记成 2-1
    mod.renderSessionStrip({
      wins: 0,
      losses: 0,
      tied: 0,
      bgGames: 3,
      bgAvgPlace: 3.3,
      bgTop1: 1,
      bgTop4: 2,
    });
    assert.equal(value.textContent, '—', '只打了战棋：首格不写「0-0」');
    assert.ok(value.classList.contains('empty'));
    assert.equal(sub.textContent, EN['session.bgOnlyToday']!.replace('{n}', '3'));
    assert.equal(cell('st-session-bgavg'), '3.3');
    assert.equal(cell('st-session-bgtop4'), '67%');
    assert.equal(cell('st-session-bgtop1'), '33%');

    // 只打 Duo 同理（Duo 桶的三格）
    mod.renderSessionStrip({
      wins: 0,
      losses: 0,
      tied: 0,
      bgGames: 0,
      bgDuoGames: 2,
      bgDuoAvgPlace: 2.5,
      bgDuoTop1: 0,
      bgDuoTop2: 1,
    });
    assert.equal(value.textContent, '—');
    assert.equal(sub.textContent, EN['session.bgOnlyToday']!.replace('{n}', '2'));
    assert.equal(cell('st-session-bgtop4'), '50%', 'Duo 前二率');

    // 一局没打（也没有战棋）仍是原样的 0-0 / 今日 0 场
    mod.renderSessionStrip({ wins: 0, losses: 0, tied: 0, bgGames: 0 });
    assert.equal(value.textContent, '0-0');
    assert.equal(sub.textContent, '0 games today');
  });
});

test('D2-09：首格的 .kv 在指标卡里按大数排版（不再是 13px 单行省略）', () => {
  const css = fs.readFileSync(path.join(ROOT, 'src/renderer/styles/main.css'), 'utf8');
  const at = css.indexOf(".metric[data-metric='session'] #st-session {");
  assert.ok(at >= 0, '缺首格大数样式');
  const body = css.slice(at, css.indexOf('}', at));
  assert.match(body, /font:\s*700 32px\/36px var\(--hm-font-num\)/);
});
