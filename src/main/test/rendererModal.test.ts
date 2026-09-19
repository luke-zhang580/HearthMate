/**
 * 渲染层 DOM 用例的示范之二（docs/12 §5.2 Q3）：ui/modal.ts 的确认框行为。
 *
 * 文档用的是 src/renderer/index.html 的真 `<body>` 片段（fixtures/dom.hostBodyHtml），
 * 所以断言同时锁住「HTML 里的 #hm-modal 结构」与「modal.ts 对它的操作」——HTML 把
 * #hm-modal-cancel 改名或删掉，这里就红，而不是等到运行期回退成系统 confirm。
 *
 * 没有注入 AppState，shared/i18n.t() 按口径回显键名，因此按钮文案断言的是 `modal.confirm`
 * 这类键名本身（缺键显示键名是 t() 的既定回退）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLButtonElement, HTMLDialogElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

/** `.test-dist/renderer/js/ui/modal.js` 的消费面 */
interface ModalModule {
  confirmModal(opts: {
    title: string;
    body: string;
    confirmLabel?: string;
    cancelLabel?: string;
    danger?: boolean;
  }): Promise<boolean>;
  confirmByKey(id: string, danger?: boolean): Promise<boolean>;
}

const loadModal = (): Promise<ModalModule> => importRenderer<ModalModule>('ui/modal.js');

/** 主窗 HTML 的 body 片段（含 #hm-modal / #toast-host / #hm-tip） */
const INDEX_BODY = hostBodyHtml('index');

test('index.html 的 body 片段里确实带着 #hm-modal 四件套（零匹配不算通过）', () => {
  for (const id of ['hm-modal', 'hm-modal-title', 'hm-modal-body', 'hm-modal-confirm']) {
    assert.match(INDEX_BODY, new RegExp(`id="${id}"`), `片段里缺 #${id}`);
  }
  assert.doesNotMatch(INDEX_BODY, /<script/i, 'body 片段不得带 <script>');
});

test('confirmModal：开原生 dialog、写标题正文、默认聚焦取消键；点取消回 false', async () => {
  await withDom(INDEX_BODY, async ({ byId, document }) => {
    const { confirmModal } = await loadModal();
    const dialog = byId<HTMLDialogElement>('hm-modal');
    assert.equal(dialog.open, false);

    const pending = confirmModal({ title: '清除卡组', body: '当前卡组将被清空。' });

    assert.equal(dialog.open, true);
    assert.equal(byId('hm-modal-title').textContent, '清除卡组');
    assert.equal(byId('hm-modal-body').textContent, '当前卡组将被清空。');
    assert.equal(byId('hm-modal-confirm').textContent, 'modal.confirm');
    assert.equal(byId('hm-modal-cancel').textContent, 'modal.cancel');
    assert.equal(byId('hm-modal-confirm').className, 'btn primary');
    assert.equal(document.activeElement?.id, 'hm-modal-cancel', '默认焦点必须在取消键上');

    byId<HTMLButtonElement>('hm-modal-cancel').click();
    assert.equal(await pending, false);
    assert.equal(dialog.open, false, '收口后 dialog 必须关闭');
  });
});

test('confirmModal：danger 走 .btn.danger，点确认回 true', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const { confirmModal } = await loadModal();
    const pending = confirmModal({
      title: '清除全部战绩',
      body: '不可撤销。',
      confirmLabel: '清除',
      cancelLabel: '算了',
      danger: true,
    });

    const confirmBtn = byId<HTMLButtonElement>('hm-modal-confirm');
    assert.equal(confirmBtn.className, 'btn danger');
    assert.equal(confirmBtn.textContent, '清除');
    assert.equal(byId('hm-modal-cancel').textContent, '算了');

    confirmBtn.click();
    assert.equal(await pending, true);
    assert.equal(byId<HTMLDialogElement>('hm-modal').open, false);
  });
});

test('confirmModal：点遮罩（事件目标是 dialog 本体）按取消处理', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const { confirmModal } = await loadModal();
    const dialog = byId<HTMLDialogElement>('hm-modal');
    const pending = confirmModal({ title: '重置布局', body: '悬浮层位置将恢复默认。' });

    dialog.click();
    assert.equal(await pending, false);
    assert.equal(dialog.open, false);
  });
});

test('confirmModal：原生 close（Esc）落在取消语义上', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const { confirmModal } = await loadModal();
    const dialog = byId<HTMLDialogElement>('hm-modal');
    const pending = confirmModal({ title: '轮换令牌', body: '旧地址立即失效。' });

    dialog.close();
    assert.equal(await pending, false);
  });
});

test('confirmModal：已经开着时再调一次直接回 false，不叠第二个确认', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const { confirmModal } = await loadModal();
    const first = confirmModal({ title: '甲', body: '甲正文' });
    assert.equal(await confirmModal({ title: '乙', body: '乙正文' }), false);
    // 第二次没有改写标题，也没有把第一次的等待挤掉
    assert.equal(byId('hm-modal-title').textContent, '甲');

    byId<HTMLButtonElement>('hm-modal-cancel').click();
    assert.equal(await first, false);
  });
});

test('confirmByKey：标题正文按 modal.<id>.title / .body 取键；danger 用 modal.danger 作确认文案', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const { confirmByKey } = await loadModal();
    const pending = confirmByKey('clearMatches');

    assert.equal(byId('hm-modal-title').textContent, 'modal.clearMatches.title');
    assert.equal(byId('hm-modal-body').textContent, 'modal.clearMatches.body');
    assert.equal(byId('hm-modal-confirm').textContent, 'modal.danger');
    assert.equal(byId('hm-modal-confirm').className, 'btn danger');

    byId<HTMLButtonElement>('hm-modal-confirm').click();
    assert.equal(await pending, true);
  });
});

test('缺 #hm-modal 时回退到 window.confirm，破坏性动作不会被静默放行', async () => {
  await withDom('<div id="toast-host"></div>', async ({ dialogs, answerConfirm }) => {
    const { confirmModal } = await loadModal();

    assert.equal(await confirmModal({ title: '清除卡组', body: '当前卡组将被清空。' }), false);
    assert.deepEqual(dialogs.confirms, ['清除卡组\n\n当前卡组将被清空。']);

    answerConfirm(true);
    assert.equal(await confirmModal({ title: '清除卡组', body: '当前卡组将被清空。' }), true);
    assert.equal(dialogs.confirms.length, 2);
  });
});
