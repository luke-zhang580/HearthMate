/**
 * IR2-E-28：战绩页「原型对阵」首拉未返回或失败时的三态（happy-dom，真 index.html + 真模块）。
 *
 * 旧行为：`refreshArchetypeMatrix` 的 catch 里「保留上一份矩阵」，首拉时上一份就是 null——
 * 在途与失败都只剩「刷新原型库」按钮和一段说明，没有骨架、没有错误态、没有空态。
 * 现在：手上还没有矩阵时，在途出骨架（#matrix-loading），失败出错误态 +「重试」（#matrix-error）；
 * 拉到一份以后重拉不闪骨架、失败也继续显示旧的那份。
 *
 * 模块级状态（矩阵缓存）跨用例共享，所以单独一个文件（r5 约定：一个入口一个测试文件）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { flush } from './fixtures/entry';

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface StateModule {
  setHost(host: Record<string, unknown>): void;
}
interface MatrixModule {
  refreshArchetypeMatrix(): Promise<void>;
  bindArchetypeMatrix(): void;
}

const I18N = new Proxy({} as Record<string, string>, { get: (_t, k: string) => k });

const bucket = (w: number, l: number): Record<string, number> => ({
  w,
  l,
  tied: 0,
  total: w + l,
});

const MATRIX = {
  decks: [{ key: 'fp-a', name: '我的法', klass: 'MAGE', games: 3 }],
  rows: [
    {
      id: 'druid-attack',
      name: '攻击德',
      klass: 'DRUID',
      total: bucket(2, 1),
      cells: [bucket(2, 1)],
      backfilled: 0,
      ambiguous: 0,
    },
  ],
  total: 3,
  identified: 3,
  backfilled: 0,
  scope: 'active',
  library: { origin: 'bundled', count: 30, patch: '36.6' },
};

/** 可手动结算的 promise：用来把一次 IPC 停在「在途」 */
function deferred<T>(): {
  promise: Promise<T>;
  resolve: (v: T) => void;
  reject: (e: unknown) => void;
} {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

test('IR2-E-28：原型对阵首拉在途出骨架、失败出错误态 +「重试」，重试拿到后换成矩阵；已有矩阵时重拉失败不回退', async () => {
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({
      lang: 'zh-CN',
      i18n: I18N,
      settings: { streamerMode: false, cloudStatsEnabled: true },
      hs: {},
      game: {},
    }));
    const pending: ReturnType<typeof deferred<unknown>>[] = [];
    const state = await importRenderer<StateModule>('appMatches/state.js');
    state.setHost({
      $: (sel: string) => document.querySelector(sel),
      api: {
        getArchetypeMatrix: () => {
          const d = deferred<unknown>();
          pending.push(d);
          return d.promise;
        },
        refreshArchetypes: () => Promise.resolve({ ok: false, error: 'noDraft' }),
      },
      syncActionButtons: () => {},
      reconcileMainCardPop: () => {},
      renderDeckLibIfLoaded: () => {},
      scheduleRender: () => {},
    });
    const mod = await importRenderer<MatrixModule>('appMatches/archetypeMatrix.js');
    mod.bindArchetypeMatrix();
    const shown = (id: string): boolean =>
      !(document.getElementById(id) as unknown as HTMLElement).classList.contains('hidden');

    /* ① 首拉在途：骨架，错误态 / 空态 / 表都不出 */
    const first = mod.refreshArchetypeMatrix();
    assert.equal(pending.length, 1, '应发出一次 get-archetype-matrix');
    assert.equal(shown('matrix-loading'), true, '首拉在途应出骨架（修前整块只剩说明段）');
    assert.equal(shown('matrix-error'), false);
    assert.equal(shown('matrix-empty'), false);
    assert.equal(shown('matrix-table'), false);

    /* ② 首拉失败：错误态 +「重试」，骨架收起 */
    pending[0]!.reject(new Error('ipc down'));
    await first;
    assert.equal(shown('matrix-loading'), false);
    assert.equal(shown('matrix-error'), true, '首拉失败应出错误态（修前什么都没有）');
    assert.equal(
      document.querySelector('#matrix-error [data-i18n]')?.getAttribute('data-i18n'),
      'matrix.loadFailed',
    );
    const retry = document.getElementById('btn-matrix-retry') as unknown as HTMLElement;
    assert.ok(retry, '错误态缺「重试」');

    /* ③ 点「重试」：再发一次，在途时回到骨架；拿到矩阵后画表，错误态收起 */
    retry.click();
    await flush();
    assert.equal(pending.length, 2, '「重试」应立即再拉一次');
    assert.equal(shown('matrix-loading'), true);
    assert.equal(shown('matrix-error'), false);
    pending[1]!.resolve(MATRIX);
    await flush();
    assert.equal(shown('matrix-loading'), false);
    assert.equal(shown('matrix-error'), false);
    assert.equal(shown('matrix-table'), true, '拿到矩阵后画表');
    assert.equal(document.querySelectorAll('#matrix-body tr').length, 1);

    /* ④ 已有一份矩阵：重拉在途不闪骨架，失败也继续显示旧的那份 */
    const again = mod.refreshArchetypeMatrix();
    assert.equal(shown('matrix-loading'), false, '已有矩阵时重拉不该闪骨架');
    pending[2]!.reject(new Error('ipc down'));
    await again;
    assert.equal(shown('matrix-error'), false, '已有矩阵时失败不该换成错误态');
    assert.equal(shown('matrix-table'), true, '失败时保留上一份矩阵');
  });
});
