/**
 * IR2 第五波（r7-uicss）主窗样式的层叠断言：按宿主真实加载的三张样式表做层叠（fixtures/cssCascade），
 * 在 index.html 真 body（设置行由真生成器铺出）上求「谁赢了 / 解析成什么字面值」。
 * 尺寸与像素位置（表头 / 下拉中心、按钮列右缘、右栏右缘、单元格行数）在 scripts/cascade-smoke 里量，
 * 这里只锁层叠结论，且每条都能在修复回退时变红。
 *
 * 另含两条不依赖层叠的行为：折线末点标注的几何（IR2-E-13，纯属性计算）与「只剩图标时才出 tip」（IR2-E-11）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import {
  hostSheets,
  inheritedValue,
  loadRules,
  resolveVars,
  usedValue,
  type CascadeEnv,
} from './fixtures/cssCascade';

/** `#content` 的内联尺寸：≥1100 一档、1280 宽窗口（≈1084）、出厂 1000 宽（≈794）、最小 820 宽（≈614） */
const WIDTHS = [1500, 1084, 794, 614] as const;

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

const rowOf = (doc: { getElementById(id: string): unknown }, id: string): Element =>
  (doc.getElementById(id) as Element).closest('.setting-row') as Element;

test('IR2-E-07：计数器表头与五个小节的行用同一套定宽列（88px = 下拉宽），不再各自按 auto 算', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const head = document.getElementById('counter-modes');
    const sections = [...document.querySelectorAll('.counter-tone-rows')];
    assert.ok(head, 'index.html 缺 #counter-modes');
    assert.equal(sections.length, 5, '计数器五个 tone 小节少了');
    // 下拉探针：表头宿主（旧 HTML 没有小节时行退回这里）与小节各放一个
    head.insertAdjacentHTML('beforeend', '<div class="cm-row"><select></select></div>');
    sections[0]!.insertAdjacentHTML('beforeend', '<div class="cm-row"><select></select></div>');
    for (const containerWidth of WIDTHS) {
      const env: CascadeEnv = { rules, containerWidth };
      const cols = usedValue(head, 'grid-template-columns', env);
      assert.ok(cols, `@${containerWidth}：#counter-modes 缺 grid-template-columns`);
      assert.doesNotMatch(
        cols,
        /\bauto\b/,
        `@${containerWidth}：表头列写 auto，与小节不共享轨道宽`,
      );
      for (const sec of sections)
        assert.equal(
          usedValue(sec, 'grid-template-columns', env),
          cols,
          `@${containerWidth}：小节列与表头列不一致（「我 / 对手」会落到别的列上方）`,
        );
      const tracks = /(\d+)px (\d+)px$/.exec(cols);
      assert.ok(
        tracks && tracks[1] === tracks[2],
        `@${containerWidth}：两个下拉列应同宽定值：${cols}`,
      );
      for (const sel of [head.querySelector('select')!, sections[0]!.querySelector('select')!])
        assert.equal(usedValue(sel, 'width', env), `${tracks[1]}px`, '下拉宽与列宽不一致');
    }
  });
});

test('IR2-E-04：依赖未开启的行不再整行 opacity——行名降三级字，说明段不再被压，控件交给各自的 :disabled', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    await fillRows();
    const env: CascadeEnv = { rules, containerWidth: 1084 };
    // OBS 地址 / 回合音量 / 浏览器源地址三种形态（列式行、滑杆行、键值行），都挂 .off
    const obs = rowOf(document, 'set-obs-url');
    const vol = rowOf(document, 'set-turn-volume');
    const kv = document.querySelector('.kv.dep.dep-http');
    assert.ok(obs && vol && kv, '依赖行找不到，扫描不作数');
    for (const row of [obs, vol, kv]) row.classList.add('off');
    const text3 = resolveVars(document.documentElement, 'var(--hm-text-3)', env);
    assert.match(text3, /^rgba\(/, `--hm-text-3 解析不出：${text3}`);
    for (const row of [obs, vol, kv]) {
      // 整行与行内各块都不再有 opacity（修前 .dep.off { opacity: .45 } 把说明段压到 1.87 / 2.0）
      for (const el of [row, ...row.querySelectorAll('.lbl, .hnt, .ctl, .k, .v')])
        assert.equal(
          usedValue(el, 'opacity', env),
          undefined,
          `压暗行又有 opacity：${el.className}`,
        );
    }
    const lbl = obs.querySelector('.lbl')!;
    assert.equal(inheritedValue(lbl, 'color', env), text3, '压暗行行名应降到三级字');
    const val = vol.querySelector('.val')!;
    assert.equal(inheritedValue(val, 'color', env), text3, '压暗行的滑杆数值应降到三级字');
    assert.equal(inheritedValue(kv.querySelector('.k')!, 'color', env), text3);
    assert.equal(inheritedValue(kv.querySelector('.v')!, 'color', env), text3);
    // 说明段：本就是三级字，压暗行里不再额外处理
    const hnt = document.querySelector('.setting-row.dep .hnt');
    assert.ok(hnt, '找不到带说明的依赖行');
    hnt.closest('.setting-row')!.classList.add('off');
    assert.equal(inheritedValue(hnt, 'color', env), text3);
    assert.equal(usedValue(hnt, 'opacity', env), undefined);
  });
});

test('IR2-E-31：依赖行缩进——键值行 / 按钮行与设置行同为 16px；不透明度 / 缩放 / 字号归悬浮层组、与组内依赖行同一缩进，外观组不再有依赖悬浮层开关的行', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), async ({ document }) => {
    await fillRows();
    const env: CascadeEnv = { rules, containerWidth: 1084 };
    const pad = (el: Element): string | undefined => usedValue(el, 'padding-left', env);
    // 普通依赖行（悬浮层组里的「独立面板窗」）：16px
    assert.equal(pad(rowOf(document, 'set-extra-windows')), '16px');
    // 浏览器源地址键值行与复制 / 换新按钮行：修前拿不到缩进（比同组依赖行少 12px）
    assert.equal(pad(document.querySelector('.kv.dep.dep-http')!), '16px');
    assert.equal(pad(document.querySelector('.btn-row.dep.dep-http')!), '16px');
    assert.equal(pad(rowOf(document, 'set-http-overlay-port')), '16px');
    // 不透明度 / 缩放 / 字号：审阅时在外观组、缩进挂在「强调色」下（像强调色的子项）。IR2-G-23 起两种模式
    // 都归悬浮层组、紧跟「启用游戏内悬浮层」——raw 验收的另一条路「挪到悬浮层组」；依赖的就是同组总开关，
    // 与组内其它依赖行同一缩进
    const sibling = pad(rowOf(document, 'set-extra-windows'));
    for (const id of ['set-opacity', 'set-scale', 'set-font-scale']) {
      const row = rowOf(document, id);
      assert.ok(
        row.closest('.settings-fold[data-group="overlay"]'),
        `${id} 不在悬浮层组（IR2-G-23）`,
      );
      assert.equal(pad(row), sibling, `${id} 与悬浮层组其它依赖行缩进不一致`);
    }
    assert.equal(
      document.querySelectorAll('.settings-fold[data-group="appearance"] .setting-row.dep-overlay')
        .length,
      0,
      '外观组里仍有依赖悬浮层开关的行（会像强调色的子项）',
    );
    // 普通模式搬进平铺列表后（紧跟「显示悬浮层」），缩进语义成立，照旧 16px
    const flat = document.createElement('div');
    flat.id = 'settings-normal';
    document.querySelector('.card.settings')!.prepend(flat);
    const opacity = rowOf(document, 'set-opacity');
    flat.append(opacity);
    assert.equal(pad(opacity), '16px');
  });
});

test('IR2-E-12 / IR2-E-32：竞技场两栏按列宽收缩；选牌格列下限 240，内容区 ≤1099 固定两列', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const side = document.getElementById('arena-side');
    const main = document.getElementById('arena-main');
    assert.ok(side && main, 'index.html 缺竞技场两栏');
    const list = document.getElementById('arena-list')!;
    list.insertAdjacentHTML(
      'beforeend',
      '<div class="card arena-run"><div class="deck-list arena-picks"></div></div>',
    );
    const picks = list.querySelector('.arena-picks')!;
    for (const containerWidth of WIDTHS) {
      const env: CascadeEnv = { rules, containerWidth };
      assert.equal(
        usedValue(side, 'min-width', env),
        '0',
        `@${containerWidth}：右栏被 min-content 撑出栅格`,
      );
      assert.equal(usedValue(main, 'min-width', env), '0');
      assert.equal(usedValue(side, 'grid-template-columns', env), 'minmax(0, 1fr)');
      const cols = usedValue(picks, 'grid-template-columns', env);
      if (containerWidth <= 1099)
        assert.equal(
          cols,
          'repeat(2, minmax(0, 1fr))',
          `@${containerWidth}：出厂 / 最小尺寸应固定两列`,
        );
      else
        assert.equal(
          cols,
          'repeat(auto-fill, minmax(240px, 1fr))',
          `@${containerWidth}：列下限应为 240px（修前 200px，1280 英文三列 207px 截卡名）`,
        );
    }
  });
});

test('IR2-E-43：卡组库条目头行不换行，卡名收缩出省略号，职业 / 战绩 / 动作不收缩', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const host = document.createElement('div');
    host.innerHTML =
      '<div class="decklib-item"><div class="decklib-body"><div class="decklib-head">' +
      '<div class="decklib-name">Cannon Warrior (Legend #412 list, updated after patch 36.4)</div>' +
      '<div class="decklib-klass">战士</div><div class="decklib-record"></div>' +
      '<div class="decklib-actions"><button class="btn primary"></button></div>' +
      '</div></div></div>';
    document.body.append(host);
    for (const containerWidth of WIDTHS) {
      const env: CascadeEnv = { rules, containerWidth };
      const q = (sel: string): Element => host.querySelector(sel)!;
      assert.equal(
        usedValue(q('.decklib-head'), 'flex-wrap', env),
        'nowrap',
        '头行又会把动作折到第二行最左',
      );
      assert.equal(usedValue(q('.decklib-name'), 'flex', env), '0 1 auto');
      assert.equal(usedValue(q('.decklib-name'), 'min-width', env), '0');
      for (const sel of ['.decklib-klass', '.decklib-record', '.decklib-actions'])
        assert.equal(usedValue(q(sel), 'flex', env), 'none', `${sel} 不该被压缩`);
      assert.equal(usedValue(q('.decklib-record'), 'margin-left', env), 'auto');
    }
  });
});

test('IR2-E-24：战绩表七格单行（固定布局 + 定宽列 + 省略号）；「更多筛选」「清除筛选」编成一组整组换行', async () => {
  const rules = loadRules(hostSheets('index'));
  await withDom(hostBodyHtml('index'), ({ document }) => {
    const body = document.getElementById('matches-body')!;
    body.innerHTML = `<tr class="match-row">${'<td>x</td>'.repeat(7)}</tr>`;
    const tds = [...body.querySelectorAll('td')];
    const env: CascadeEnv = { rules, containerWidth: 794 };
    for (const i of [1, 2, 5, 6, 7])
      assert.equal(usedValue(tds[i - 1]!, 'white-space', env), 'nowrap', `第 ${i} 列会折行`);
    // fix7（cascade-smoke 实测仍 36 / 48 两种行高）：只给 2 / 5 列 nowrap 时，自动表格布局把挤压转给唯一
    // 还能折行的第 3 列（战棋英雄名 / 两词职业）。改为固定布局 + 五列定宽，七格一律单行、放不下出省略号
    for (let i = 1; i <= 7; i += 1) {
      assert.equal(usedValue(tds[i - 1]!, 'white-space', env), 'nowrap', `第 ${i} 列会折行`);
      assert.equal(
        usedValue(tds[i - 1]!, 'text-overflow', env),
        'ellipsis',
        `第 ${i} 列不出省略号`,
      );
    }
    const table = document.getElementById('matches-table')!;
    assert.equal(
      usedValue(table, 'table-layout', env),
      'fixed',
      '战绩表仍是自动布局，挤压落到折行列',
    );
    const ths = [...table.querySelectorAll('thead th')];
    assert.equal(ths.length, 7);
    assert.deepEqual(
      ths.map((th) => usedValue(th, 'width', env) ?? 'auto'),
      ['132px', '156px', 'auto', 'auto', '96px', '56px', '72px'],
      '五列定宽（英文最长内容 + 内边距），我方 / 对方两列平分余下',
    );
    // 最小窗口一档（#content ≤640）给表宽下限、在包裹里横向滚动；出厂 1000 宽不设下限（不撑出 #content）
    assert.equal(usedValue(table, 'min-width', { rules, containerWidth: 614 }), '720px');
    assert.equal(usedValue(table, 'min-width', env), undefined);
    const group = document.querySelector('.matches-filters > .fb-actions');
    assert.ok(group, '筛选条缺 .fb-actions 按钮组');
    assert.deepEqual(
      [...group.querySelectorAll('button')].map((b) => b.id),
      ['btn-filter-more', 'btn-filter-clear'],
    );
    assert.equal(usedValue(group, 'display', env), 'flex');
  });
});

/* ───────────── IR2-E-13：折线末点标注在末段折线之上（纯属性几何） ───────────── */

interface SparkModule {
  buildSparkline(values: readonly number[], aria: string, label: string): HTMLElement;
}

/** 解析 polyline 与标注：返回 viewBox 坐标下的点列与标注底边 y / 右缘 x */
function sparkGeometry(wrap: HTMLElement): {
  pts: { x: number; y: number }[];
  labelBottom: number;
  labelRight: number;
} {
  const pts = (wrap.querySelector('polyline')?.getAttribute('points') ?? '')
    .trim()
    .split(/\s+/)
    .map((p) => {
      const [x, y] = p.split(',').map(Number);
      return { x: x!, y: y! };
    });
  const label = wrap.querySelector('.rank-spark-label') as HTMLElement;
  assert.ok(label, '缺末点标注');
  const pct = (v: string): number => Number(/^(-?[\d.]+)%$/.exec(v)?.[1] ?? NaN);
  // 标注 translate(-100%,-100%)：left / top 是它的右下角
  return {
    pts,
    labelBottom: (pct(label.style.top) / 100) * 48,
    labelRight: (pct(label.style.left) / 100) * 320,
  };
}

test('IR2-E-13：折线末点标注底边高于末段折线（缓升到顶、下跌、锯齿都不相交），且整块落在图内', async () => {
  await withDom('<div></div>', async () => {
    const { buildSparkline } = await importRenderer<SparkModule>('appMatches/sparkline.js');
    const cases: [string, number[]][] = [
      // MMR 连涨、末点即最高点：修前标注顶端夹到 10，被夹到末点下方、折线从字面穿过
      ['缓升到顶', [6400, 6420, 6440, 6460, 6480, 6506]],
      ['陡升', [1, 1, 1, 1, 50]],
      ['下跌', [60, 50, 40, 30, 20]],
      ['锯齿', [10, 30, 10, 30, 10, 30, 12]],
      ['单点', [42]],
    ];
    for (const [name, values] of cases) {
      const wrap = buildSparkline(values, 'aria', '6506');
      const { pts, labelBottom, labelRight } = sparkGeometry(wrap);
      assert.equal(pts.length, values.length, `${name}：点数不对`);
      const last = pts[pts.length - 1]!;
      assert.ok(labelRight < last.x, `${name}：标注右缘应在末点左侧`);
      // 末段（前一点 → 末点）整段在标注底边之下（y 更大 = 更低）
      const prev = pts.length > 1 ? pts[pts.length - 2]! : last;
      assert.ok(
        labelBottom <= Math.min(prev.y, last.y) - 1,
        `${name}：标注底边 ${labelBottom.toFixed(1)} 压在末段折线上（末段最高 ${Math.min(prev.y, last.y).toFixed(1)}）`,
      );
      // 11px 标注在 64px 高的图里约 8.3 个单位：底边不能高于它，否则顶到图外
      assert.ok(labelBottom >= 8.3, `${name}：标注顶出图外（底边 ${labelBottom.toFixed(1)}）`);
    }
  });
});

/* ───────────── IR2-E-11：战绩页页头按钮只剩图标时才出 tip ───────────── */

interface TipModule {
  installTips(): void;
  hideTip(): void;
  showTipAtPoint(x: number, y: number): boolean;
}

test('IR2-E-11：页头两颗按钮带与文案同键的 tip，且只在文案被窄宽规则裁成图标时才出', async () => {
  await withDom(hostBodyHtml('index'), async ({ window, document }) => {
    // IR2-G-05 用户裁决：「备份数据」只留设置页，战绩页页头只剩导出 CSV 与分享图
    assert.equal(document.getElementById('btn-backup'), null, '战绩页页头仍有备份按钮');
    for (const id of ['btn-export-csv', 'btn-share-image']) {
      const btn = document.getElementById(id) as unknown as HTMLElement;
      const label = btn.querySelector(':scope > span[data-i18n]') as HTMLElement;
      assert.ok(label, `${id} 缺文案槽`);
      assert.equal(btn.dataset.i18nTip, label.dataset.i18n, `${id} 的 tip 键应与按钮文案同键`);
      assert.ok(btn.hasAttribute('data-tip-when-iconic'), `${id} 缺 data-tip-when-iconic`);
    }
    const tip = await importRenderer<TipModule>('ui/tip.js', { fresh: true });
    tip.installTips();
    const host = document.querySelector('#hm-tip') as unknown as HTMLElement;
    const btn = document.getElementById('btn-export-csv') as unknown as HTMLElement;
    btn.setAttribute('data-tip', '导出 CSV');
    const label = btn.querySelector(':scope > span') as HTMLElement;
    const win = window as unknown as { document: { elementFromPoint: () => unknown } };
    win.document.elementFromPoint = (): unknown => label;
    let width = 72;
    Object.defineProperty(label, 'getBoundingClientRect', {
      configurable: true,
      value: () => ({ width, height: 16, left: 0, top: 0, right: width, bottom: 16, x: 0, y: 0 }),
    });
    // 文案可见：不出 tip（与按钮上的字重复）
    tip.showTipAtPoint(10, 10);
    assert.equal(host.hidden, true, '文案可见时不该再叠一个同文 tip');
    tip.hideTip();
    // ≤640 容器把文案裁成 1px（820×600 最小尺寸）：出 tip
    width = 1;
    tip.showTipAtPoint(11, 11);
    assert.equal(host.hidden, false, '只剩图标时应出 tip（修前既无 data-tip 也无 title）');
    assert.ok((host.textContent ?? '').includes('导出 CSV'));
  });
});

/* ───────────── IR2-E-09：恢复没有发生的两种 toast 常驻（入口模块不便起 DOM，锁源码） ───────────── */

test('IR2-E-09：「从备份恢复」延期 / 丢弃的 toast 常驻（sticky），不再 6 秒后消失即无处可查', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const src = fs.readFileSync(
    path.join(path.resolve(__dirname, '../..'), 'src/renderer/src/app.ts'),
    'utf8',
  );
  const at = src.indexOf('function maybeToastRestoreNotice(');
  assert.ok(at > 0, 'app.ts 缺 maybeToastRestoreNotice');
  const body = src.slice(at, src.indexOf('\n}\n', at)).replace(/\s+/g, ' ');
  for (const kind of ['deferred', 'discarded'])
    assert.match(
      body,
      new RegExp(`'status\\.restoreNotice\\.${kind}', vars\\), \\{ sticky: true \\}`),
      `${kind} 的 toast 应常驻`,
    );
  // 状态页那一行由 renderRestoreRow 常驻（rendererStatusRows 用例）；这里核它确实接进了状态页
  assert.match(src, /renderRestoreRow\(setV, \{ fmt \}, hs\.restoreNotice,/);
});
