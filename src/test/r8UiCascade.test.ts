/**
 * r8-ui（第六波）主窗样式的层叠断言与纯文案口径：按宿主真实加载的三张样式表做层叠（fixtures/cssCascade），
 * 在 index.html 真 body（设置行由真生成器铺出）上求「谁赢了 / 解析成什么字面值」。尺寸与像素位置交给
 * scripts/cascade-smoke 与 D2 截图，这里只锁层叠结论，每条都能在修复回退时变红。
 *
 * 覆盖：NEW-ui-css-01（依赖未开启行的「更多说明 ⓘ」可悬停）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { hostSheets, inheritedValue, loadRules, type CascadeEnv } from './fixtures/cssCascade';

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface RowsModule {
  fillAllSettingRows(root?: unknown): void;
}

async function fillRows(): Promise<void> {
  const ctx = await importRenderer<ContextModule>('shared/context.js');
  ctx.initSharedState(() => ({ lang: 'zh-CN', i18n: {}, settings: {} }));
  const rows = await importRenderer<RowsModule>('settingsRows.js');
  rows.fillAllSettingRows();
}

const rowOf = (doc: { getElementById(id: string): unknown }, id: string): Element => {
  const ctl = doc.getElementById(id) as Element | null;
  assert.ok(ctl, `index.html 里没有 #${id}，扫描不作数`);
  const row = ctl.closest('.setting-row');
  assert.ok(row, `#${id} 不在设置行里`);
  return row;
};

test('NEW-ui-css-01：依赖未开启的行整行停用，但行里的「更多说明 ⓘ」恢复指针事件（悬停 / 点开拿得到启用前须知）', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    await fillRows();
    const env: CascadeEnv = { rules, containerWidth: 1084 };
    // 四行依赖行都带 ⓘ：OBS 地址（wss 反代说明）、OBS 允许远程、Twitch OAuth（令牌到哪取）、独立面板窗
    for (const id of [
      'set-obs-url',
      'set-obs-allow-remote',
      'set-twitch-oauth',
      'set-extra-windows',
    ]) {
      const row = rowOf(document, id);
      assert.match(row.className, /\bdep\b/, `${id} 前提：是依赖行`);
      row.classList.add('off');
      assert.equal(
        inheritedValue(row, 'pointer-events', env),
        'none',
        `${id} 前提：依赖未开启的行整行停用`,
      );
      const more = row.querySelector('.hnt-more');
      assert.ok(more, `${id} 缺「更多说明 ⓘ」，扫描不作数`);
      // 修前：ⓘ 自己没有声明，继承整行的 none——悬停无 tip、点不开（与 E-04「开关前读得清」相悖）
      assert.equal(
        inheritedValue(more, 'pointer-events', env),
        'auto',
        `${id} 的 ⓘ 被整行 pointer-events:none 一起封死`,
      );
      // 行里的真控件仍停用（ⓘ 的例外不外溢到输入框 / 开关）
      const control = row.querySelector(`[id="${id}"]`)!;
      assert.equal(inheritedValue(control, 'pointer-events', env), 'none', `${id} 控件被一并放开`);
    }
  });
});
