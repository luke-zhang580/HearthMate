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
import type { HTMLButtonElement, HTMLDialogElement, HTMLInputElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { ZH } from './fixtures/entry';

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}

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

/** happy-dom 没有布局：给 dialog 装一个固定的框（420×200，左上 100,100） */
function stubDialogRect(dialog: unknown): void {
  (dialog as { getBoundingClientRect: () => unknown }).getBoundingClientRect = () => ({
    left: 100,
    top: 100,
    right: 520,
    bottom: 300,
    width: 420,
    height: 200,
    x: 100,
    y: 100,
  });
}

test('confirmModal：点框内空白（padding / 段落间隙，目标同样是 dialog 本体）不关闭；点框外遮罩才取消（D1-04）', async () => {
  await withDom(INDEX_BODY, async ({ byId, window }) => {
    const { confirmModal } = await loadModal();
    const dialog = byId<HTMLDialogElement>('hm-modal');
    stubDialogRect(dialog);
    const pending = confirmModal({ title: '重置布局', body: '悬浮层位置将恢复默认。' });
    const clickAt = (x: number, y: number): void => {
      dialog.dispatchEvent(
        new window.MouseEvent('click', { bubbles: true, clientX: x, clientY: y }),
      );
    };

    // 右下角 padding 里：想点确认手一偏，整框不能消失
    clickAt(510, 290);
    clickAt(110, 150);
    assert.equal(dialog.open, true, '框内空白被当成了点遮罩');

    clickAt(40, 40);
    assert.equal(await pending, false);
    assert.equal(dialog.open, false);
  });
});

test('#hm-modal 有可访问名与描述：aria-labelledby / aria-describedby 指向标题与正文（D1-05）', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const dialog = byId('hm-modal');
    assert.equal(dialog.getAttribute('aria-labelledby'), 'hm-modal-title');
    assert.equal(dialog.getAttribute('aria-describedby'), 'hm-modal-body');
  });
});

test('常驻 toast 的关闭键读作「关闭」（fatal.dismiss），不是「取消」（D1-05）', async () => {
  await withDom(INDEX_BODY, async ({ document }) => {
    const { toast } = await importRenderer<{
      toast(kind: string, text: string, opts?: { sticky?: boolean }): () => void;
    }>('ui/toast.js');
    toast('err', '保存失败', { sticky: true });
    const close = document.querySelector('.toast .close');
    assert.ok(close, '常驻 toast 没有关闭键');
    assert.equal(close.getAttribute('aria-label'), 'fatal.dismiss');
  });
});

test('promptModal：复用 #hm-modal 带输入框，回车确认回填值、取消回 null；之后的确认框不带输入框（D1-18）', async () => {
  await withDom(INDEX_BODY, async ({ byId, document, window }) => {
    const { promptModal, confirmModal } = (await loadModal()) as ModalModule & {
      promptModal(opts: {
        title: string;
        value?: string;
        maxLength?: number;
      }): Promise<string | null>;
    };
    const input = byId<HTMLInputElement>('hm-modal-input');
    assert.ok(input.classList.contains('hidden'), '平时输入框藏着');

    const pending = promptModal({ title: '预设名称', value: '我的皮肤', maxLength: 64 });
    assert.equal(byId<HTMLDialogElement>('hm-modal').open, true);
    assert.equal(input.classList.contains('hidden'), false);
    assert.equal(input.value, '我的皮肤');
    assert.equal(input.maxLength, 64);
    assert.equal(document.activeElement, input, '输入框要拿到焦点');
    input.value = '  深海改  ';
    input.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    assert.equal(await pending, '深海改');

    const cancelled = promptModal({ title: '预设名称', value: 'x' });
    byId<HTMLButtonElement>('hm-modal-cancel').click();
    assert.equal(await cancelled, null);

    const again = confirmModal({ title: '甲', body: '乙' });
    assert.ok(input.classList.contains('hidden'), '确认框不该露出上一次的输入框');
    byId<HTMLButtonElement>('hm-modal-cancel').click();
    await again;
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

test('confirmByKey：标题正文按 modal.<id>.title / .body 取键；danger 时确认键改用动作词，不再是「此操作不可撤销」（IR-E-01）', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    // 挂上真实 zh-CN 字典：只有这样才能验证 confirmByKey 真的按 id 取到了各自的动作词，
    // 而不是巧合地都回显同一个键名（没有注入 state 时 t()/tOr() 都会回显键名本身）。
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ i18n: ZH, lang: 'zh-CN' }));
    const { confirmByKey } = await loadModal();
    const pending = confirmByKey('clearDeck');

    assert.equal(byId('hm-modal-title').textContent, ZH['modal.clearDeck.title']);
    assert.equal(byId('hm-modal-body').textContent, ZH['modal.clearDeck.body']);
    // IR-E-01：确认键必须是动作词（「清除」），旧文案「此操作不可撤销」与清除战绩成功后
    // 紧跟的「撤销」toast 直接矛盾——这里既钉住新文案，也钉死旧文案不得再出现。
    assert.equal(byId('hm-modal-confirm').textContent, ZH['modal.clearDeck.confirm']);
    assert.equal(byId('hm-modal-confirm').textContent, '清除');
    assert.notEqual(byId('hm-modal-confirm').textContent, '此操作不可撤销');
    assert.equal(byId('hm-modal-confirm').className, 'btn danger');

    byId<HTMLButtonElement>('hm-modal-confirm').click();
    assert.equal(await pending, true);
  });
});

test('confirmByKey：没有专门收录 .confirm 键的 id 退回通用 modal.confirm，不再假定「不可撤销」（IR-E-01）', async () => {
  await withDom(INDEX_BODY, async ({ byId }) => {
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => ({ i18n: ZH, lang: 'zh-CN' }));
    const { confirmByKey } = await loadModal();
    void confirmByKey('somethingNotRegistered');
    assert.equal(byId('hm-modal-confirm').textContent, ZH['modal.confirm']);
    byId<HTMLButtonElement>('hm-modal-cancel').click();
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
