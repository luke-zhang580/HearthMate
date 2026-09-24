/**
 * 第三波（r5）悬浮层包的模块级用例：不起悬浮层入口，直接调渲染层叶子模块 / 读样式与文案源。
 * 入口接线类的用例在 overlayR5Dom.test.ts（入口是页级单例，一个入口一个文件）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const locale = (lang: 'zh-CN' | 'en-US'): Record<string, string> =>
  JSON.parse(read(`locales/${lang}.json`)) as Record<string, string>;

/** 取样式表里某条规则的规则体（选择器须写全，按首次出现取） */
function ruleBody(css: string, head: string): string {
  const src = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const at = src.indexOf(head);
  assert.ok(at >= 0, `样式里没有 ${head}`);
  const open = src.indexOf('{', at);
  return src.slice(open + 1, src.indexOf('}', open));
}

interface UiModule {
  renderAlertLine(
    line: HTMLElement | null,
    alerts: readonly { state: string; text: string }[],
    setTipFn?: (el: unknown, text: string) => void,
  ): boolean;
}

const ALERT_LINE = `<div class="alert-line hidden" id="line">
  <svg class="ic" aria-hidden="true"></svg><span class="txt"></span><span class="more"></span>
</div>`;

test('IR-F-12：告警行正文不再按 12 个 UTF-16 单元硬截，截断交给 CSS 按宽度省略', async () => {
  await withDom(ALERT_LINE, async ({ byId }) => {
    const ui = await importRenderer<UiModule>('overlayConstructed/ui.js');
    const line = byId('line');
    const en = locale('en-US');
    const tips: string[] = [];
    // 英文五条告警里最长的几条：旧实现只剩「Log issue · …」「Local player…」
    for (const key of [
      'overlay.logIngest',
      'overlay.localUnresolved',
      'overlay.deckModelTainted',
    ]) {
      const text = en[key]!;
      assert.ok(text.length > 12, `${key} 本身不超过 12 个字符，用例不作数`);
      ui.renderAlertLine(line, [{ state: 'err', text }], (_el, tip) => tips.push(tip));
      assert.equal(line.querySelector('.txt')?.textContent, text, `${key} 被 JS 截断了`);
    }
    // 中文同理：完整一句进 .txt（放不下时由 CSS ellipsis 在行尾出省略号），完整文案仍在 tip
    const zh = locale('zh-CN')['overlay.localUnresolved']!;
    ui.renderAlertLine(line, [
      { state: 'warn', text: '追赶丢了事件' },
      { state: 'err', text: zh },
    ]);
    assert.equal(line.querySelector('.txt')?.textContent, zh);
    assert.equal(line.querySelector('.more')?.textContent, '+1');
    assert.equal(tips.at(-1), en['overlay.deckModelTainted']);
  });
  // 宽度截断的前提：行 nowrap + overflow:hidden，正文可收缩（min-width:0）且带省略号
  const css = read('src/renderer/styles/components-overlay.css');
  const lineRule = ruleBody(css, '.alert-line {');
  assert.match(lineRule, /white-space: nowrap;/);
  assert.match(lineRule, /overflow: hidden;/);
  const txt = ruleBody(css, '.alert-line .txt {');
  assert.match(txt, /text-overflow: ellipsis;/);
  assert.match(txt, /overflow: hidden;/);
  assert.match(txt, /min-width: 0;/, '.txt 缺 min-width:0：flex 子项不收缩，省略号出不来');
});

interface CardRowModule {
  buildCardRow(
    style: { rowClass: string; premiumNameTitle: (n: string, q: string) => string },
    opts: Record<string, unknown>,
  ): HTMLElement;
}
interface MarksUiModule {
  addMarks(row: HTMLElement | null, iconIds: readonly string[]): void;
}

test('IR-H2-06：标记槽超过两枚时只放 1 枚图标 +「+n」，不再溢出 32px 槽压到右侧计数胶囊', async () => {
  await withDom('<div id="host"></div>', async ({ byId, document }) => {
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const ui = await importRenderer<MarksUiModule>('overlayConstructed/ui.js');
    const style = { rowClass: 'row', premiumNameTitle: (n: string) => n };
    const host = byId('host');
    const icons = (row: HTMLElement): string[] =>
      [...row.querySelectorAll('.marks svg use')].map((u) => u.getAttribute('href') ?? '');
    const more = (row: HTMLElement): string => row.querySelector('.marks .more')?.textContent ?? '';

    // 三枚标记（生成 + 已预备 + 增益）：14 + 2 + 14 = 30px 已占满 32px 槽，「+1」越界压到「回合 1」胶囊
    const three = rows.buildCardRow(style, {
      cost: 1,
      name: '血法师萨尔诺斯',
      right: '回合 1',
      cardId: 'EX1_012',
      marks: [
        { id: 'i-sparkle', label: '生成' },
        { id: 'i-bolt', label: '已预备' },
        { id: 'i-buff', label: '增益 ×1' },
      ],
    });
    host.append(three);
    assert.deepEqual(icons(three), ['#i-sparkle'], '溢出时只留优先级最高的一枚图标');
    assert.equal(more(three), '+2');
    assert.equal(
      three.querySelector('.marks .more')?.getAttribute('data-tip') ?? '',
      '已预备 · 增益 ×1',
      '收进「+n」的标记要在说明里列全',
    );
    // 两枚：原样两枚，不出「+n」
    const two = rows.buildCardRow(style, {
      cost: 1,
      name: '镜像',
      right: '×1',
      cardId: 'CS2_027',
      marks: [
        { id: 'i-sparkle', label: '生成' },
        { id: 'i-gift', label: '礼物' },
      ],
    });
    assert.deepEqual(icons(two), ['#i-sparkle', '#i-gift']);
    assert.equal(two.querySelector('.marks .more'), null);
    // 事后补标记（overlayConstructed/ui.addMarks）同口径
    const late = document.createElement('div') as unknown as HTMLElement;
    late.className = 'row';
    late.innerHTML = '<div class="gem">1</div><div class="name"></div><div class="cnt">×1</div>';
    ui.addMarks(late, ['i-ok-f', 'i-gift', 'i-buff']);
    assert.deepEqual(icons(late), ['#i-ok-f']);
    assert.equal(more(late), '+2');
    ui.addMarks(null, ['i-gift']);
  });
  // 槽宽仍是规范的 0–32px：「1 枚 14px + gap 2 +「+n」」在槽内（字号 .77em 的「+2」约 12px）
  const tokens = read('src/renderer/styles/tokens.css');
  assert.match(
    ruleBody(tokens, '.deck-row .marks,\n.row .marks,\n.hm-cardrow .marks {\n  display: flex;'),
    /max-width: 32px;/,
  );
});

test('IR-F-19：教练行 / 设置提示按实际把手写「右下角」，锁定提示写全三条解锁路径（含锁定热键）', () => {
  // 实现只有右下角 16px 把手（.resize-grip），没有「拖右缘 / 下缘」的边
  const grip = ruleBody(read('src/renderer/styles/components-overlay.css'), '.resize-grip {');
  assert.match(grip, /right: 0;/);
  assert.match(grip, /bottom: 0;/);
  assert.match(grip, /cursor: nwse-resize;/);
  const zh = locale('zh-CN');
  const en = locale('en-US');
  for (const key of ['waiting.coach1', 'settings.hint2']) {
    assert.doesNotMatch(zh[key]!, /右缘|下缘|边缘/, `zh ${key} 仍说拖边缘：${zh[key]}`);
    assert.match(zh[key]!, /右下角/, `zh ${key} 没说右下角把手：${zh[key]}`);
    assert.doesNotMatch(en[key]!, /\bedge\b/i, `en ${key} still says edge: ${en[key]}`);
    assert.match(en[key]!, /bottom-right/i, `en ${key} lacks the bottom-right grip: ${en[key]}`);
  }
  // 锁定后的解锁路径：托盘菜单 / 主窗 / 「锁定 / 解锁鼠标穿透」热键（此前漏了热键）
  for (const key of ['tools.lockHint', 'tools.lockedToast']) {
    assert.ok(zh[key]!.includes('托盘菜单') && zh[key]!.includes('主窗'), `zh ${key}`);
    assert.ok(zh[key]!.includes(zh['settings.hotkeyLock']!), `zh ${key} 漏了锁定热键：${zh[key]}`);
    assert.match(en[key]!, /tray menu/i);
    assert.match(en[key]!, /main window/i);
    assert.ok(en[key]!.includes(en['settings.hotkeyLock']!), `en ${key} lacks the lock hotkey`);
    // 整层显隐热键（Alt+H）不是锁定键：不得写成「按热键解锁」（F2-02，overlayEntryDom 同锁）
    assert.doesNotMatch(zh[key]!, /Alt\+H|热键解锁/);
  }
});

test('IR-F-11：竞技场局奥秘标题不再写「(全卡池)」——B2-05 起竞技场卡组奥秘走本赛季竞技场池', () => {
  const zh = locale('zh-CN')['overlay.secretsArenaNote']!;
  const en = locale('en-US')['overlay.secretsArenaNote']!;
  assert.doesNotMatch(zh, /全卡池/, `zh 仍写全卡池：${zh}`);
  assert.doesNotMatch(en, /full pool/i, `en still says full pool: ${en}`);
  assert.match(zh, /竞技场/);
  assert.match(en, /arena/i);
  // 注释同步：不再说「竞技场未建模轮换池，助手用狂野全集」
  assert.doesNotMatch(read('src/renderer/src/overlayHud.ts'), /狂野全集/);
});

interface ContextModule {
  initSharedState(getter: () => unknown): void;
}
interface ConstructedModule {
  initOverlayConstructed(host: Record<string, unknown>): void;
  renderArenaDraftPanel(): { drafting: boolean; dirty: boolean };
}

test('IR-F-17：独立竞技场窗的列表复用舞台的五档原因（不再只有「开内存读取 / 等待中」），统计全缺时列表顶出原因', async () => {
  const zh = locale('zh-CN');
  await withDom(hostBodyHtml('overlay'), async ({ document }) => {
    let state: Record<string, unknown> = {
      lang: 'zh-CN',
      i18n: zh,
      settings: { memoryReaderEnabled: true, cloudStatsEnabled: true },
      game: { inGame: false },
      hs: { scene: 'DRAFT', memReader: { attached: true, accessDenied: true } },
    };
    const ctx = await importRenderer<ContextModule>('shared/context.js');
    ctx.initSharedState(() => state);
    const constructed = await importRenderer<ConstructedModule>('overlayConstructed.js');
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    constructed.initOverlayConstructed({
      soloPanel: 'arena',
      deckPanel: document.getElementById('deck-panel'),
      oppPanel: document.getElementById('opp-panel'),
      bgPanel: document.getElementById('bg-panel'),
      arenaDraftPanel: document.getElementById('arena-draft-panel'),
      arenaDraftStage: document.getElementById('arena-draft-stage'),
      $: (sel: string) => document.querySelector(sel),
      mkRow: (opts: Record<string, unknown>) =>
        rows.buildCardRow({ rowClass: 'row', premiumNameTitle: (n: string) => n }, opts),
    });
    // ① 还没读到候选：列表等待卡写的是舞台同一套原因（这里：无权读取炉石进程）
    assert.equal(constructed.renderArenaDraftPanel().drafting, true);
    const waitState = document.querySelector('#arena-draft-body > .waiting-card .state');
    assert.equal(
      waitState?.textContent,
      zh['arena.missAccessDenied'],
      '独立窗等待原因与舞台口径不一',
    );
    // ② 读到三张候选但统计全缺（云统计关）：列表照常列牌，顶上一行说明为什么没有胜率
    state = {
      ...state,
      settings: { memoryReaderEnabled: true, cloudStatsEnabled: false },
      hs: {
        scene: 'DRAFT',
        arenaOffer: {
          source: 'memory',
          cards: [
            { cardId: 'CS2_029', name: '火球术', cost: 4 },
            { cardId: 'CS2_033', name: '水元素', cost: 4 },
            { cardId: 'LOOT_062', name: '狗头人地卜师', cost: 2 },
          ],
        },
      },
    };
    constructed.renderArenaDraftPanel();
    const body = document.querySelector('#arena-draft-body');
    assert.equal(body?.querySelectorAll('.row').length, 3, '前置：三张候选照常成行');
    const note = body?.querySelector('.arena-draft-miss-note');
    assert.ok(note, '统计全缺时列表没有原因说明');
    assert.equal(note.textContent, zh['arena.offerNeedCloud']);
  });
});

test('IR-F-14：竞技场「推荐」胶囊只在一处定义，高度随 vh 字号走（不再钉 18px，4K 下字高溢出底色）', () => {
  // 只看常规层：@media（forced-colors 兜底）里的同名选择器是有意的条件覆盖
  const topLevel = (rel: string): string => {
    let src = read(rel).replace(/\/\*[\s\S]*?\*\//g, '');
    for (;;) {
      const at = src.search(/@(?:media|supports)[^{]*\{/);
      if (at < 0) return src;
      let i = src.indexOf('{', at);
      let depth = 0;
      for (; i < src.length; i += 1) {
        if (src[i] === '{') depth += 1;
        else if (src[i] === '}') {
          depth -= 1;
          if (depth === 0) break;
        }
      }
      src = src.slice(0, at) + src.slice(i + 1);
    }
  };
  const comp = topLevel('src/renderer/styles/components-overlay.css');
  const ovl = topLevel('src/renderer/styles/overlay.css');
  const heads = (css: string): number =>
    [...css.matchAll(/(^|[},]\s*)\.arena-draft-card-badge\s*[,{]/g)].length;
  assert.equal(
    heads(comp),
    0,
    'components-overlay.css 仍有一份 .arena-draft-card-badge（与 overlay.css 冲突）',
  );
  assert.equal(heads(ovl), 1, 'overlay.css 应恰有一条 .arena-draft-card-badge 主规则');
  const badge = ruleBody(ovl, '.arena-draft-card-badge {');
  assert.doesNotMatch(badge, /(^|;)\s*height:/, '胶囊仍钉死高度（px 高度压不住 vh 字号）');
  assert.match(badge, /font-size: calc\(1\.05vh \* var\(--arena-draft-font-scale, 1\)\);/);
  assert.match(badge, /padding: 0\.15vh 0\.7vh;/, '胶囊内距要随 vh 走');
  // 置格顶中央（§6.12「推荐」ok 胶囊置格顶中央 -0.8vh）：定位属性一并落在这一条里
  assert.match(badge, /position: absolute;/);
  assert.match(badge, /top: -0\.8vh;/);
  // overlay.css 头注释不再说骨架在 tokens.css（实际在 components-overlay.css）
  assert.doesNotMatch(
    read('src/renderer/styles/overlay.css'),
    /骨架（宽高、玻璃底[^）]*）\s*\n\s*全在 tokens\.css/,
  );
});

test('IR-F-10 收口：环境区单列之后卡名 chip 上限为整行宽，不再按 120px 把英文卡名截成省略号', () => {
  const css = read('src/renderer/styles/overlay.css');
  const chip = ruleBody(css, '.bg-env-trinket {');
  assert.match(chip, /max-width: 100%;/, '卡名 chip 仍有固定像素上限');
  assert.doesNotMatch(chip, /max-width: \d+px;/);
  // 单列前提（PD 的 IR-F-10 修复）仍在：环境区是纵向 flex，不是两行按列增长的网格
  const env = ruleBody(css, '.bg-env {');
  assert.match(env, /flex-direction: column;/);
  assert.doesNotMatch(env, /grid-auto-flow: column/);
});
