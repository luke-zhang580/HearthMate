/**
 * IR-E-09：「含归档」范围里的归档行与口径说明。
 *
 * 勾上「含归档」后表格会出现归档对局，但归档是只追加的 JSONL，笔记写不进去——旧实现照常可编辑，
 * 失焦必「保存失败」；页顶 `#matches-scope` 与场次格 tip 也固定写「只算最近 2000 条」。
 * 这里锁住：
 *   · 分页行带 `archived: true` 时笔记框只读、给出原因、失焦不发 set-match-note；活动行照常可编辑；
 *   · 页顶口径说明随范围开关切换文案键。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { Event } from 'happy-dom';
import type { HTMLElement, HTMLInputElement, HTMLTextAreaElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom, type DomContext } from './fixtures/dom';

type Doc = DomContext['document'];

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

interface DetailModule {
  renderMatchDetailRow(m: Record<string, unknown>): HTMLElement;
}

interface MatchesModule {
  initAppMatches(host: Record<string, unknown>): void;
  syncMatchesScopeNote(): void;
}

const I18N = new Proxy({} as Record<string, string>, { get: (_t, k: string) => k });

async function setup(doc: Doc): Promise<{
  detail: DetailModule;
  matches: MatchesModule;
  noteCalls: [string, string][];
}> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({
    lang: 'zh-CN',
    i18n: I18N,
    settings: { streamerMode: false },
    hs: {},
    game: {},
  }));
  const matches = await importRenderer<MatchesModule>('appMatches.js');
  const detail = await importRenderer<DetailModule>('appMatches/detail.js');
  const noteCalls: [string, string][] = [];
  matches.initAppMatches({
    $: (sel: string) => doc.querySelector(sel),
    api: {
      setMatchNote: (key: string, note: string) => {
        noteCalls.push([key, note]);
        return Promise.resolve(false);
      },
    },
    syncActionButtons: () => {},
    reconcileMainCardPop: () => {},
    renderDeckLibIfLoaded: () => {},
    scheduleRender: () => {},
  });
  return { detail, matches, noteCalls };
}

function record(key: string, extra: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    ts: 1_700_000_000_000,
    sourceKey: key,
    recordKey: `source:${key}`,
    result: 'WON',
    turns: 8,
    durationSec: 300,
    gameType: 'GT_RANKED',
    ...extra,
  };
}

test('归档行：笔记只读并说明原因，失焦不发 set-match-note；活动行照常可编辑', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const { detail, noteCalls } = await setup(doc);

    const archivedRow = detail.renderMatchDetailRow(
      record('old', { archived: true, note: '旧笔记' }),
    );
    const ta = archivedRow.querySelector('textarea.match-note') as HTMLTextAreaElement | null;
    assert.ok(ta, '归档行也要显示笔记');
    assert.equal(ta.readOnly, true, '归档行笔记必须只读');
    assert.equal(ta.value, '旧笔记', '已有笔记照常显示');
    assert.equal(
      archivedRow.querySelector('.match-note-hint')?.textContent,
      'matches.noteArchivedReadonly',
      '要说明为什么不能改',
    );
    ta.value = '改一下';
    ta.dispatchEvent(new Event('blur'));
    await new Promise((r) => setTimeout(r, 0));
    assert.deepEqual(noteCalls, [], '归档行失焦不得去写笔记（宿主必回失败）');
    assert.ok(
      archivedRow.querySelector('.btn-row button'),
      '导出回放等只读操作照常给出（宿主会到归档里取这一条）',
    );

    const activeRow = detail.renderMatchDetailRow(record('new'));
    const activeTa = activeRow.querySelector('textarea.match-note') as HTMLTextAreaElement | null;
    assert.ok(activeTa);
    assert.equal(activeTa.readOnly, false, '活动行照常可编辑');
    assert.notEqual(
      activeRow.querySelector('.match-note-hint')?.textContent,
      'matches.noteArchivedReadonly',
    );
  });
});

test('页顶口径说明随「含归档」切换文案键', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc, byId }) => {
    const { matches } = await setup(doc);
    const span = () => byId('matches-scope').querySelector('span[data-i18n]') as HTMLElement | null;
    matches.syncMatchesScopeNote();
    assert.equal(span()?.dataset.i18n, 'stats.activeScopeHint');

    byId<HTMLInputElement>('match-filter-archived').checked = true;
    matches.syncMatchesScopeNote();
    assert.equal(span()?.dataset.i18n, 'stats.archivedScopeHint', '勾上含归档仍写「只算 2000 条」');
    assert.equal(span()?.textContent, 'stats.archivedScopeHint');

    byId<HTMLInputElement>('match-filter-archived').checked = false;
    matches.syncMatchesScopeNote();
    assert.equal(span()?.dataset.i18n, 'stats.activeScopeHint');
  });
});
