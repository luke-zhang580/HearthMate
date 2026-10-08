/**
 * 视觉零变化的锁（WASM 批 3「皮肤单源」，w3-ts-overlay-skin）：同一份皮肤设置，旧路径（渲染层按设置派生，
 * `applySkinFromSettings`）写进文档的东西，与新路径（照宿主下发的 SkinVM 写，`applySkinVMIfChanged`）逐项相同。
 *
 * VM 不是 TS 现算的，而是 Rust 引擎生成的跨语言向量 `skinFrameVm`（13 组：深 / 浅 / 跟随系统，简单层 /
 * 高级层 / 坏高级层整份回落 / 成对颜色一侧合法 / 底图 / 色盲方案 / 琥珀守卫 / alpha 钳制）——也就是宿主
 * 出货时真会发的内容。每组 × 宿主（全屏悬浮层 / 独立面板窗 / 主窗）× 系统深浅色（只有跟随系统才分两档）
 * 各起两扇干净窗口，一扇走旧路径、一扇走新路径，比较：
 *   · documentElement 的内联样式全文（令牌值 + `--panel-alpha`，**连写入顺序一起**）；
 *   · data-base / data-tile-tone / data-class-scheme / data-semantic-scheme；
 *   · body.has-bg-image（底图层开关）；
 *   · 两条 localStorage 缓存（hm.skin.vars / hm.skin.meta，主窗首屏预写读它们）。
 * contractVectors.test.ts P3-3 证的是「Rust VM = TS 引擎算的 VM」，这里证的是「照 VM 写出的文档 = 旧注入器
 * 写出的文档」，两段合起来即：悬浮层改读宿主 VM 前后，同一份设置画出来的东西不变。
 *
 * 底图组带 `file://`：装一个 Tauri 替身（convertFileSrc），两条路径都必须把它换成资产协议地址
 * （宿主 VM 给的是原始地址，改写留在渲染层）；Image 换成不加载的桩——探测底图只记地址，
 * 不发请求，也不会在窗口关掉之后回调。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { importRenderer, withDom } from './fixtures/dom';
import { stubSystemScheme } from './fixtures/skinVm';
import { CONTRACT_VECTORS } from '../shared/contract/vectors.js';
import type { SkinFrameVM } from '../shared/contract/index.js';

interface SkinModule {
  applySkinFromSettings(s: Record<string, unknown>): unknown;
  applySkinVMIfChanged(frame: SkinFrameVM): unknown;
}

interface VectorCase {
  name: string;
  /** 13 个皮肤设置键（12 个 skin* + overlayOpacity），与宿主 skin_inputs 的输入同一份 */
  settings: Record<string, unknown>;
  vm: SkinFrameVM;
}

const CASES = (CONTRACT_VECTORS as unknown as { skinFrameVm: VectorCase[] }).skinFrameVm;

type Host = 'overlay' | 'solo' | 'main';
const HOSTS: readonly Host[] = ['overlay', 'solo', 'main'];

/** 一扇窗注入之后文档上的皮肤痕迹（全是字符串 / 布尔，「(无)」= 不存在） */
interface SkinDom {
  style: string;
  base: string;
  tileTone: string;
  classScheme: string;
  semanticScheme: string;
  bgImage: boolean;
  vars: string;
  meta: string;
}

/** 只为底图改写：bridge.ts 在首次 import 时读 `window.__TAURI__`，之后各窗口共用这一份 */
const TAURI_STUB = {
  core: {
    convertFileSrc: (p: string, protocol = 'asset'): string => `${protocol}://localhost/${p}`,
    invoke: (): Promise<unknown> => Promise.resolve(undefined),
  },
};

/** 不加载的 Image：注入器只拿它探测底图能否加载 */
class InertImage {
  src = '';
  onerror: unknown = null;
}

async function inject(
  host: Host,
  systemLight: boolean,
  run: (skin: SkinModule) => void,
): Promise<SkinDom> {
  return withDom('<div></div>', async ({ window, document }) => {
    (window as unknown as { __TAURI__: unknown }).__TAURI__ = TAURI_STUB;
    stubSystemScheme(window, systemLight);
    const g = globalThis as unknown as { Image: unknown };
    const origImage = g.Image;
    g.Image = InertImage;
    try {
      const html = document.documentElement;
      if (host !== 'main') html.dataset.host = 'overlay';
      if (host === 'solo') document.body.classList.add('solo-panel');
      // fresh：模块级的上一批键 / 守卫 / 缓存记忆每扇窗都从零开始
      const skin = await importRenderer<SkinModule>('skin.js', { fresh: true });
      run(skin);
      return {
        style: html.style.cssText,
        base: html.getAttribute('data-base') ?? '(无)',
        tileTone: html.getAttribute('data-tile-tone') ?? '(无)',
        classScheme: html.getAttribute('data-class-scheme') ?? '(无)',
        semanticScheme: html.getAttribute('data-semantic-scheme') ?? '(无)',
        bgImage: document.body.classList.contains('has-bg-image'),
        vars: globalThis.localStorage.getItem('hm.skin.vars') ?? '(无)',
        meta: globalThis.localStorage.getItem('hm.skin.meta') ?? '(无)',
      };
    } finally {
      g.Image = origImage;
    }
  });
}

test('同一份皮肤设置：照宿主 SkinVM（Rust 向量）写出的文档与按设置派生写出的逐项相同', async () => {
  assert.ok(
    Array.isArray(CASES) && CASES.length >= 13,
    'vectors.ts 缺 skinFrameVm（或组数塌了）：执行 HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract',
  );
  let compared = 0;
  let withImage = 0;
  for (const c of CASES) {
    const schemes = c.vm.autoLight ? [false, true] : [false];
    for (const systemLight of schemes) {
      for (const host of HOSTS) {
        const where = `${c.name} / ${host} / ${systemLight ? '系统浅色' : '系统深色'}`;
        const legacy = await inject(host, systemLight, (m) => {
          m.applySkinFromSettings({ ...c.settings });
        });
        const viaVm = await inject(host, systemLight, (m) => {
          // null = 守卫判「没变」，false = 形状闸拒收（Rust 产出的分片必须原样通过）
          const applied = m.applySkinVMIfChanged(c.vm);
          assert.ok(applied !== null && applied !== false, `${where}：VM 首帧没注入（${applied}）`);
        });
        assert.ok(legacy.style.includes('--hm-accent'), `${where}：旧路径没写令牌，对拍不作数`);
        assert.equal(
          legacy.style.includes('--panel-alpha'),
          host !== 'main',
          `${where}：--panel-alpha 只该出现在悬浮层类宿主`,
        );
        assert.deepEqual(viaVm, legacy, where);
        compared += 1;
        if (legacy.bgImage) {
          withImage += 1;
          assert.ok(
            viaVm.style.includes('asset://localhost/') && viaVm.vars.includes('asset://localhost/'),
            `${where}：底图 file:// 没换成资产协议地址`,
          );
        }
      }
    }
  }
  assert.ok(compared >= CASES.length * HOSTS.length, `只比了 ${compared} 组`);
  // photo 组：主窗 / 悬浮层 / 独立窗各一次
  assert.ok(withImage >= 3, `底图组只比到 ${withImage} 次，底图改写未受检`);
});
