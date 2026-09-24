/**
 * IR-E2-04：战绩页页头的行内结果提示（`#matches-io-msg`）。
 *
 * 结果路径（导出 CSV / 备份）是不可断行的长词，56px 定高、不折行的页头放不下一整条——
 * CSS 侧（components-main.css）已经把它收成单行省略（层叠类用例，见 layoutLocks.test.ts），
 * 这里只锁 JS 侧必须做的另一半：完整文本要能通过 tooltip 读到，不能随省略号一起消失。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

interface IoModule {
  setIoMsg(kind: 'ok' | 'err' | 'info' | 'none', text: string): void;
}

test('setIoMsg：结果文案完整进 tooltip（data-tip），省略号不会把路径藏死', async () => {
  await withDom(hostBodyHtml('index'), async ({ document: doc }) => {
    const mod = await importRenderer<IoModule>('appMatches/io.js');
    const longPath =
      'Exported to C:\\Users\\Alice\\Documents\\HearthMate\\exports\\matches-20260923-full.csv';
    mod.setIoMsg('ok', longPath);
    const el = doc.getElementById('matches-io-msg')!;
    assert.equal(el.className, 'form-msg ok');
    assert.equal((el.querySelector('span')?.textContent ?? '').trim(), longPath);
    assert.equal(el.getAttribute('data-tip'), longPath, 'IR-E2-04：完整路径必须进 tooltip');

    // 清空态（kind: 'none'）：不留旧 tooltip
    mod.setIoMsg('none', '');
    assert.equal(el.className, 'hint');
    assert.equal(el.getAttribute('data-tip'), null, '清空态不该残留旧的 tooltip');
  });
});
