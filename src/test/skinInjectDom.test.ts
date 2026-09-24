/**
 * 皮肤注入的指纹守卫与缓存写入（改进计划 UI-05）。
 *
 * 旧行为：悬浮层每帧都整套重算皮肤（高级层 JSON.parse + 几十次 setProperty）并同步写两次
 * localStorage；主窗有设置指纹守卫，悬浮层没有。这里在 happy-dom 里跑真 renderer/skin.ts，
 * 数真实的 setProperty / setItem 调用次数。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';
import { SKIN_SETTING_DEFAULTS } from '../shared/skin.js';

interface SkinInput extends Record<string, unknown> {
  overlayOpacity: number;
}
interface SkinModule {
  applySkinIfChanged(s: SkinInput): unknown;
  applySkinFromSettings(s: SkinInput): unknown;
  clearSkin(): void;
  SKIN_FP_KEYS: readonly string[];
}

const input = (patch: Partial<SkinInput> = {}): SkinInput => ({
  ...SKIN_SETTING_DEFAULTS,
  overlayOpacity: 0.85,
  ...patch,
});

/** 给 localStorage.setItem 与 documentElement.style.setProperty 装计数器 */
function spy(doc: { documentElement: { style: { setProperty: unknown } } }): {
  sets: string[];
  props: () => number;
  reset(): void;
  restore(): void;
} {
  const sets: string[] = [];
  let props = 0;
  // 打在原型上：Storage 的具名属性赋值会被当成存一条数据，直接改实例上的 setItem 不可靠
  const proto = Object.getPrototypeOf(globalThis.localStorage) as {
    setItem(this: Storage, k: string, v: string): void;
  };
  const origSet = proto.setItem;
  proto.setItem = function (this: Storage, k: string, v: string): void {
    sets.push(k);
    origSet.call(this, k, v);
  };
  const style = doc.documentElement.style as unknown as {
    setProperty(k: string, v: string): void;
  };
  const origProp = style.setProperty.bind(style);
  style.setProperty = (k: string, v: string): void => {
    props += 1;
    origProp(k, v);
  };
  return {
    sets,
    props: () => props,
    reset() {
      sets.length = 0;
      props = 0;
    },
    /** Storage 原型在各窗口间共用：用完必须还原，否则计数器漏到别的用例里 */
    restore() {
      proto.setItem = origSet;
    },
  };
}

test('悬浮层：皮肤设置没变的帧不重算 token、不写 localStorage；变了才注入且只写变了的缓存', async () => {
  await withDom('<div></div>', async ({ document: doc }) => {
    doc.documentElement.dataset.host = 'overlay';
    const skin = await importRenderer<SkinModule>('skin.js', { fresh: true });
    const counter = spy(doc as never);
    try {
      assert.notEqual(skin.applySkinIfChanged(input()), null, '首帧必须注入');
      assert.ok(counter.props() > 10, `首帧只写了 ${counter.props()} 个属性，扫描不作数`);
      assert.deepEqual(counter.sets.sort(), ['hm.skin.meta', 'hm.skin.vars']);

      // 100 帧 state 推送，皮肤设置一个都没变
      counter.reset();
      for (let i = 0; i < 100; i += 1) {
        assert.equal(skin.applySkinIfChanged(input({ clickThroughLocked: i % 2 === 0 })), null);
      }
      assert.equal(counter.props(), 0, '皮肤没变却重写了 token');
      assert.deepEqual(counter.sets, [], '皮肤没变却写了 localStorage');

      // 换强调色：重算注入；meta（base / classScheme）没变就不写
      counter.reset();
      assert.notEqual(skin.applySkinIfChanged(input({ skinAccent: '#1e9e5a' })), null);
      assert.ok(counter.props() > 0);
      assert.deepEqual(counter.sets, ['hm.skin.vars'], 'meta 内容没变也写了');

      // 不透明度进指纹（悬浮层 alpha 钳制要用）
      counter.reset();
      assert.notEqual(
        skin.applySkinIfChanged(input({ skinAccent: '#1e9e5a', overlayOpacity: 0.6 })),
        null,
      );
      // clearSkin 之后同一份设置必须能重新注入（设置页「全部重置外观」）
      skin.clearSkin();
      assert.notEqual(
        skin.applySkinIfChanged(input({ skinAccent: '#1e9e5a', overlayOpacity: 0.6 })),
        null,
      );
    } finally {
      counter.restore();
    }
  });
});

test('IR-E2-06：data-base 按真实底色的明暗档定，不是名义 skin.base——高级层「浅基底 + 深底色」不会被当成浅色', async () => {
  await withDom('<div></div>', async ({ document: doc }) => {
    const skin = await importRenderer<SkinModule>('skin.js', { fresh: true });
    // 名义基底 light，但 surface.baseColor 是深色——专家用户粘一份「以浅色预设为底，
    // 只改了底色」的 JSON 时常见的组合
    skin.applySkinFromSettings(
      input({
        skinAdvancedJson: JSON.stringify({ base: 'light', surface: { baseColor: '#161820' } }),
      }),
    );
    assert.equal(
      doc.documentElement.dataset.base,
      undefined,
      'IR-E2-06：真实底色是深的，data-base 不该挂 light（否则浅色薄叠加层会叠在深底上，' +
        '卡片 / 输入框 / 进度条这些只靠 tokens.css B 段撑的面会消失）',
    );

    // 反过来：名义 dark、真实底色是浅的，也要能翻回 light
    skin.applySkinFromSettings(
      input({
        skinAdvancedJson: JSON.stringify({ base: 'dark', surface: { baseColor: '#f5f5f8' } }),
      }),
    );
    assert.equal(doc.documentElement.dataset.base, 'light');

    // 首屏缓存（primeSkinFromCache 消费的 hm.skin.meta）也要按真实底色写，不是名义值
    const meta = JSON.parse(globalThis.localStorage.getItem('hm.skin.meta') ?? '{}') as {
      base?: string;
    };
    assert.equal(meta.base, 'light', 'IR-E2-06：缓存的 meta.base 必须与刚写的 data-base 同档');
  });
});

test('指纹键表覆盖全部 skin* 设置键与 overlayOpacity', async () => {
  await withDom('<div></div>', async () => {
    const skin = await importRenderer<SkinModule>('skin.js', { fresh: true });
    const keys = new Set(skin.SKIN_FP_KEYS);
    for (const k of Object.keys(SKIN_SETTING_DEFAULTS)) assert.ok(keys.has(k), `指纹漏了 ${k}`);
    assert.ok(keys.has('overlayOpacity'));
  });
});
