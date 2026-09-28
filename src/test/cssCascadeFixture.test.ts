/**
 * `fixtures/cssCascade.ts` 自身的自测（NEW-overlay-03）。
 *
 * happy-dom 的 `Element.matches()` 按 (元素, 选择器字符串) 缓存匹配结果，只在结构变动
 * （appendChild / removeChild）时清缓存；对 `html[data-locked='false'] .unlock-badge` 这类跨层级
 * 选择器，改祖先属性（`<html data-locked>`）不会让已缓存的后代匹配结果失效——机制细节见
 * `fixtures/cssCascade.ts` 文件头注释。fix7-overlay 在 IR2-F-10/F-23 上踩过这个坑（假红），当时
 * 的解法是把锁定态另起一份文档来测，绕开缓存而不是修缓存本身；`overlayR7Units.test.ts` 的
 * IR2-F-10/F-23 用例至今仍是两份文档。
 *
 * 这里直接测 fixture 本身：同一份文档里先查、改祖先属性、再查，结果必须跟着变——而且要经得起
 * 来回多次翻转，不能只是「第一次问是新鲜的」。用的是 IR2-F-10/F-23 当年真正暴露过假红的那条生产
 * 规则（`overlay.css` 的 `.lock-badge` / `.unlock-badge`），比自造一个合成场景更有说服力：如果这条
 * 修复后退，这个用例会用当年同一条规则复现同一种假红。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, withDom, type DomContext } from './fixtures/dom';
import { hostSheets, loadRules, usedValue, type CascadeEnv } from './fixtures/cssCascade';

type Doc = DomContext['document'];

function cascade<T>(fn: (doc: Doc, env: CascadeEnv) => T): Promise<T> {
  const env: CascadeEnv = { rules: loadRules(hostSheets('overlay')), containerWidth: 1000 };
  return withDom(hostBodyHtml('overlay'), ({ document }) => fn(document, env));
}

const q = (doc: Doc, sel: string): Element => {
  const el = doc.querySelector(sel);
  assert.ok(el, `文档里没有 ${sel}`);
  return el as unknown as Element;
};

test('NEW-overlay-03：同一份文档里翻转祖先属性（html[data-locked]）再复查，结果必须跟着变——不读到陈旧缓存', async () => {
  await cascade((doc, env) => {
    const html = doc.documentElement as unknown as HTMLElement;
    const unlock = q(doc, '#deck-panel .unlock-badge');
    const lock = q(doc, '#deck-panel .lock-badge');

    // 起点：解锁态。先求一次值，让 happy-dom 有机会把 matches() 结果缓存住
    html.dataset.locked = 'false';
    assert.equal(usedValue(unlock, 'display', env), 'inline-flex', '解锁态应有开锁角标');
    assert.equal(usedValue(lock, 'display', env), 'none', '解锁态不该有锁标');

    // 同一份文档里翻成锁定态复查：这正是 IR2-F-10/F-23 当年读到陈旧缓存的那一步
    // （fix7-overlay 的解法是另起文档；这里就是要证明不用再另起也对）
    html.dataset.locked = 'true';
    assert.equal(
      usedValue(unlock, 'display', env),
      'none',
      '锁定态不该挂开锁角标——陈旧缓存会读成 inline-flex',
    );
    assert.equal(usedValue(lock, 'display', env), 'inline-flex', '锁定态应有锁标');

    // 来回翻转两轮，不能只是「换了一次就好使」
    html.dataset.locked = 'false';
    assert.equal(usedValue(unlock, 'display', env), 'inline-flex');
    assert.equal(usedValue(lock, 'display', env), 'none');
    html.dataset.locked = 'true';
    assert.equal(usedValue(unlock, 'display', env), 'none');
    assert.equal(usedValue(lock, 'display', env), 'inline-flex');
  });
});

test('NEW-overlay-03：换一条完全不相关的选择器（低不透明度光晕 html[data-halo]）同样不读陈旧缓存', async () => {
  await cascade((doc, env) => {
    // 换一条不同的祖先属性、不同的元素，避免这个自测只是「刚好对上 unlock-badge 那一条规则的
    // 具体实现」——证明修的是 safeMatches() 本身，不是碰巧只对某一条规则起作用
    const html = doc.documentElement as unknown as HTMLElement;
    const panel = q(doc, '#deck-panel');
    html.dataset.halo = 'off';
    assert.equal(
      usedValue(panel, 'text-shadow', env),
      undefined,
      'data-halo=off 时面板本不该有这条声明',
    );
    html.dataset.halo = 'on';
    const withHalo = usedValue(panel, 'text-shadow', env);
    assert.ok(withHalo, `data-halo=on 后应挂光晕，实际 ${withHalo}`);
    html.dataset.halo = 'off';
    assert.equal(
      usedValue(panel, 'text-shadow', env),
      undefined,
      '关掉光晕后不该还读到 data-halo=on 时缓存下的旧值',
    );
  });
});
