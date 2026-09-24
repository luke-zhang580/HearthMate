/**
 * D2-07 → IR2-F-02：对手手牌拥挤态的标记层——胶囊互不压盖（几何断言，不再只断言 class）。
 *
 * D2-07 的修法是「≥7 张揭示牌去卡名、≥9 张奇数位下移 1.8em」，对应用例只断言了 `compact` / `lower`
 * 两个 class，夹具里的已知牌也不带任何角标。IR2 复现：真实金标形态（第 3 张是被增益、已预备的已揭示
 * 「血法师萨尔诺斯」）下，下标 1 下移 1.8em 后恰好落到下标 2 同一排、横向只差 39px，被 109px 宽的
 * 已知牌胶囊 100% 盖住——1280×800 / 1366×768 / 1080p / 2560×1080 全复现。
 *
 * 现在：
 *   · 拥挤态（≥7 张）揭示牌只留「回合 + 宝石」，未知牌只留「回合 + 来源」，预备 / 增益 / 卡名进提示；
 *   · 错排按胶囊实际宽高逐张算（shared/overlay.oppHandMarkerDrops），放得下不动、放不下才下移。
 * 这里两段：纯函数按四个分辨率（含缩放）断言「任意两枚重叠 ≤10%、没有 ≥50% 的对」；
 * happy-dom 跑真 `renderOppHandMarkers`，按渲染层自己写下的落位（left / top vh + margin-top px）
 * 与胶囊盒模型重算矩形，断言同样的几何关系。真实排版（字体度量）另在 scripts/cascade-smoke 的
 * IR2-F-02 检查里用 Chromium 量；与游戏手牌扇形的对位仍是真机项。
 *
 * 渲染层模块级状态绑在首次 import 时的窗口上：本文件只开一次窗口，每次渲染前作废指纹。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import type { HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import { zhDict } from './fixtures/overlayHost';
import {
  handArcOffsetVh,
  oppHandMarkerCompact,
  oppHandMarkerDrops,
  oppHandMarkerFontPx,
  type OhmChipBox,
} from '../shared/overlay';
import type { AppState, OppHandCardVM } from '../shared/contract/index.js';

const ZH = zhDict();

interface ContextModule {
  initSharedState(getter: () => AppState | null): void;
}
interface StateModule {
  initOverlayConstructed(host: Record<string, unknown>): void;
  invalidateOverlayFps(keys?: readonly string[]): string[];
}
interface MarkersModule {
  renderOppHandMarkers(): boolean;
}

/**
 * 真实金标形态的 9 张对手手牌（D2 截图工具 ovl-constructed 场景同源：real-arena-underground 的
 * 9 张 + oppHand-cdce3e8e2392 的第 3 张）：下标 2 是生成、已预备、被增益的已揭示牌，下标 4 / 7 是
 * 生成的未知牌，下标 6 是揭示的奥秘。TURN 是半回合：1,3,3,5,7,9,11,11,11 → T1 T2 T2 T3 T4 T5 T6 T6 T6。
 */
function goldenHand(): OppHandCardVM[] {
  const turns = [1, 3, 3, 5, 7, 9, 11, 11, 11];
  return turns.map((turn, i) => {
    const base = { turn, origin: 'drawn', pos: i + 1 } as OppHandCardVM;
    if (i === 2)
      return {
        ...base,
        origin: 'created',
        prepared: true,
        cardId: 'EX1_012',
        name: '血法师萨尔诺斯',
        cost: 2,
        buffs: [{ cardId: 'EX1_009e', name: '激怒' }],
        turnsInHand: 3,
      } as OppHandCardVM;
    if (i === 4 || i === 7) return { ...base, origin: 'created', creatorCardId: 'TLC_461' };
    if (i === 6)
      return { ...base, cardId: 'EX1_287', name: '法术反制', cost: 3, markers: ['SECRET'] };
    return base;
  });
}

function makeState(hand: OppHandCardVM[], overlayScale = 1): AppState {
  return {
    lang: 'zh-CN',
    i18n: ZH,
    settings: {
      overlayEnabled: true,
      overlayScale,
      overlayFontScale: 1,
      showOppHandMarkers: true,
      uiMode: 'normal',
      overlayPosOppHandMarkers: { x: -1, y: -1 },
    },
    game: { inGame: true, gameType: 'GT_RANKED' },
    hs: { processRunning: true, hsWindow: { client: {}, updatedAt: 1 } },
    opp: { handSize: hand.length, hand },
  } as unknown as AppState;
}

/* ─────────────── 胶囊盒模型（与 overlay.css `.ohm-chip` 同口径的估算） ─────────────── */

/** 一枚胶囊的内容：回合文字、图标数、宝石数字（已知牌）、增益计数 */
interface ChipSpec {
  turn: string;
  icons: number;
  gem?: string;
  buff?: string;
}

const textEm = (s: string): number =>
  [...s].reduce((n, ch) => n + ((ch.codePointAt(0) ?? 0) >= 0x2e80 ? 1 : 0.6), 0);

/**
 * 胶囊布局尺寸（像素，未乘缩放）：左右内距 0.4em×2 + 1px 边×2，格间距 0.25em，
 * 宝石至少 1.35em 见方，图标 16px；高 = 内容最高者 + 上下内距 0.16em×2 + 边。
 */
function chipSize(spec: ChipSpec, font: number): { w: number; h: number } {
  const parts: number[] = [textEm(spec.turn) * font];
  let content = font;
  for (let i = 0; i < spec.icons; i += 1) {
    parts.push(16);
    content = Math.max(content, 16);
  }
  if (spec.gem !== undefined) {
    parts.push(Math.max(1.35 * font, (textEm(spec.gem) + 0.4) * font));
    content = Math.max(content, 1.35 * font);
  }
  if (spec.buff !== undefined) {
    parts.push(16 + 0.12 * font + textEm(spec.buff) * font);
    content = Math.max(content, 16);
  }
  const w = 0.8 * font + 2 + parts.reduce((a, b) => a + b, 0) + 0.25 * font * (parts.length - 1);
  return { w, h: content + 0.32 * font + 2 };
}

/** 金标 9 张在拥挤态下的胶囊内容（揭示牌只留回合 + 宝石，未知生成牌留回合 + 来源） */
const COMPACT_SPECS: ChipSpec[] = [
  { turn: 'T1', icons: 0 },
  { turn: 'T2', icons: 0 },
  { turn: 'T2', icons: 0, gem: '2' },
  { turn: 'T3', icons: 0 },
  { turn: 'T4', icons: 1 },
  { turn: 'T5', icons: 0 },
  { turn: 'T6', icons: 0, gem: '3' },
  { turn: 'T6', icons: 1 },
  { turn: 'T6', icons: 0 },
];

/** 屏上矩形（舞台坐标，已乘缩放；胶囊以中心为原点缩放） */
function boxesFor(specs: ChipSpec[], innerH: number, scale: number): OhmChipBox[] {
  const vh = innerH / 100;
  const font = oppHandMarkerFontPx(innerH, 1, scale);
  return specs.map((spec, i) => {
    const { leftVh, topVh } = handArcOffsetVh(specs.length, i);
    const { w, h } = chipSize(spec, font);
    return { cx: leftVh * vh, top: topVh * vh + (h * (1 - scale)) / 2, w: w * scale, h: h * scale };
  });
}

/** 两枚胶囊的重叠比例：交叠面积 ÷ 较小那枚的面积 */
function overlapRatio(a: OhmChipBox, ay: number, b: OhmChipBox, by: number): number {
  const ix = Math.min(a.cx + a.w / 2, b.cx + b.w / 2) - Math.max(a.cx - a.w / 2, b.cx - b.w / 2);
  const iy = Math.min(ay + a.h, by + b.h) - Math.max(ay, by);
  if (ix <= 0 || iy <= 0) return 0;
  return (ix * iy) / Math.min(a.w * a.h, b.w * b.h);
}

/** 按错排结果算出全部两两重叠：[i, j, ratio] */
function pairOverlaps(boxes: OhmChipBox[], tops: number[]): [number, number, number][] {
  const out: [number, number, number][] = [];
  for (let i = 0; i < boxes.length; i += 1)
    for (let j = i + 1; j < boxes.length; j += 1) {
      const r = overlapRatio(boxes[i]!, tops[i]!, boxes[j]!, tops[j]!);
      if (r > 0) out.push([i, j, Math.round(r * 100) / 100]);
    }
  return out;
}

/* ═════════════════════════ ① 纯函数 ═════════════════════════ */

test('oppHandMarkerCompact：≥7 张进拥挤态（含爆手牌），6 张及以下照常', () => {
  for (const n of [0, 1, 3, 6]) assert.equal(oppHandMarkerCompact(n), false, `${n}`);
  for (const n of [7, 8, 9, 12, 15]) assert.equal(oppHandMarkerCompact(n), true, `${n}`);
});

test('oppHandMarkerFontPx：屏上字号 = 字号 × 悬浮层大小，不低于 9px；下限不再借面板的自动基准', () => {
  // 1080p：舞台 1.15vh = 12.42px，胶囊 .95em = 11.8px
  assert.equal(Math.round(oppHandMarkerFontPx(1080, 1, 1) * 100) / 100, 11.8);
  // 800 高：舞台夹到 9px，胶囊 max(8.55, 9 / 1) = 9——此前借 --overlay-scale（0.8）抬到 11.25px
  assert.equal(oppHandMarkerFontPx(800, 1, 1), 9);
  // 缩放 0.8：屏上 9px 要求字号 ≥ 11.25（9 / 0.8）
  assert.equal(oppHandMarkerFontPx(800, 1, 0.8), 11.25);
});

test('IR2-F-02：真实金标 9 张手牌在 1280×800 / 1366×768 / 1080p / 2560×1080（含缩放）下任意两枚重叠 ≤10%', () => {
  const cases: [number, number, number][] = [
    [1280, 800, 1],
    [1280, 800, 1.1],
    [1366, 768, 1],
    [1920, 1080, 1],
    [1920, 1080, 1.4],
    // 21:9：舞台宽取 min(W, H)，胶囊坐标只随客户区高——与 1080p 同一组数，单列一次留证
    [2560, 1080, 1],
  ];
  for (const [W, H, scale] of cases) {
    const boxes = boxesFor(COMPACT_SPECS, H, scale);
    const rowStep = Math.max(...boxes.map((b) => b.h)) + 2;
    const drops = oppHandMarkerDrops(boxes, rowStep);
    assert.equal(drops.length, 9);
    const tops = boxes.map((b, i) => b.top + drops[i]! * rowStep);
    const hits = pairOverlaps(boxes, tops);
    assert.deepEqual(
      hits.filter(([, , r]) => r > 0.1),
      [],
      `${W}x${H} s${scale}：有胶囊互相压盖 ${JSON.stringify(hits)}（drops ${drops.join(',')}）`,
    );
    // 最多下移几排：不至于把整条标记层压到对手英雄脸上
    assert.ok(Math.max(...drops) <= 3, `${W}x${H} s${scale}：错排过深 ${drops.join(',')}`);
  }
});

test('IR2-F-02：放得下就不动（6 张以下不错排）；放不下时取压得最少的那一排而不是丢胶囊', () => {
  // 间距足够的两枚：都在原位
  const roomy: OhmChipBox[] = [
    { cx: 0, top: 10, w: 40, h: 20 },
    { cx: 60, top: 10, w: 40, h: 20 },
  ];
  assert.deepEqual(oppHandMarkerDrops(roomy, 22), [0, 0]);
  // 完全重合的三枚：逐排往下错开，互不相交
  const stacked: OhmChipBox[] = [
    { cx: 0, top: 0, w: 40, h: 20 },
    { cx: 0, top: 0, w: 40, h: 20 },
    { cx: 0, top: 0, w: 40, h: 20 },
  ];
  assert.deepEqual(oppHandMarkerDrops(stacked, 22), [0, 1, 2]);
  // 排数用尽：取交叠面积最小的一排（这里是最后一排），不抛、不丢
  assert.deepEqual(oppHandMarkerDrops(stacked, 22, 1), [0, 1, 1]);
});

/* ═════════════════════════ ② 真 DOM ═════════════════════════ */

/** 从渲染层写下的行内样式复原一枚胶囊的屏上矩形（舞台坐标）与错排后的上缘 */
function renderedBox(
  chip: HTMLElement,
  spec: ChipSpec,
  innerH: number,
  scale: number,
): { box: OhmChipBox; top: number } {
  const vh = innerH / 100;
  const left = /calc\(50% \+ (-?[\d.]+)vh\)/.exec(chip.style.left);
  assert.ok(left, `胶囊 left 不是扇形表口径：${chip.style.left}`);
  const topVh = Number.parseFloat(chip.style.top);
  const font = oppHandMarkerFontPx(innerH, 1, scale);
  const { w, h } = chipSize(spec, font);
  const box: OhmChipBox = {
    cx: Number(left[1]) * vh,
    top: topVh * vh + (h * (1 - scale)) / 2,
    w: w * scale,
    h: h * scale,
  };
  const margin = Number.parseFloat(chip.style.marginTop || '0') || 0;
  return { box, top: box.top + margin };
}

test('IR2-F-02：真 renderOppHandMarkers——拥挤态胶囊只留回合 + 宝石 / 来源，按实际宽度错排、互不压盖', async () => {
  await withDom(hostBodyHtml('overlay'), async ({ document, window }) => {
    const { initSharedState } = await importRenderer<ContextModule>('shared/context.js');
    const { initOverlayConstructed, invalidateOverlayFps } = await importRenderer<StateModule>(
      'overlayConstructed/state.js',
    );
    const { renderOppHandMarkers } = await importRenderer<MarkersModule>(
      'overlayConstructed/oppHandMarkers.js',
    );
    let state: AppState | null = null;
    initSharedState(() => state);
    initOverlayConstructed({ soloPanel: null });
    const setViewport = (width: number, height: number): void => {
      window.happyDOM.setViewport({ width, height });
      Object.assign(globalThis, { innerWidth: width, innerHeight: height });
    };
    const render = (hand: OppHandCardVM[], scale = 1): HTMLElement[] => {
      state = makeState(hand, scale);
      invalidateOverlayFps(['hand']);
      renderOppHandMarkers();
      return [
        ...(document.querySelectorAll(
          '#opp-hand-markers-chips .ohm-chip',
        ) as unknown as HTMLElement[]),
      ];
    };

    // 6 张：间距够，揭示牌照常带卡名与角标（非拥挤态回归）
    setViewport(1920, 1080);
    const six = render(goldenHand().slice(0, 6));
    assert.equal(six.length, 6);
    assert.ok(six[2]!.querySelector('.ohm-name'), '6 张时揭示牌应带卡名');
    assert.ok(six[2]!.querySelector('.ohm-prep'), '6 张时预备角标应在胶囊上');
    assert.ok(six[2]!.querySelector('.ohm-buff'), '6 张时增益角标应在胶囊上');

    for (const [W, H, scale] of [
      [1920, 1080, 1],
      [1280, 800, 1],
      [1366, 768, 1],
      [1280, 800, 1.1],
    ] as const) {
      setViewport(W, H);
      const chips = render(goldenHand(), scale);
      assert.equal(chips.length, 9, `${W}x${H}：应为 9 枚胶囊`);

      // 拥挤态内容：揭示牌只剩回合 + 宝石（卡名 / 来源 / 预备 / 增益都进提示）
      for (const i of [2, 6]) {
        const chip = chips[i]!;
        assert.ok(chip.classList.contains('known'), `第 ${i} 张应是已知牌`);
        assert.deepEqual(
          [...(chip.children as unknown as HTMLElement[])].map((c) => c.className),
          ['ohm-turn', 'ohm-gem'],
          `第 ${i} 张拥挤态仍带角标 / 卡名：${chip.innerHTML}`,
        );
      }
      // 未知生成牌：回合 + 来源（没有宝石可留，来源是它唯一的信息）
      for (const i of [4, 7]) {
        assert.deepEqual(
          [...(chips[i]!.children as unknown as HTMLElement[])].map((c) => c.className),
          ['ohm-turn', 'ohm-src'],
          `第 ${i} 张（未知生成牌）应只留回合 + 来源`,
        );
      }
      // 收起的角标全在提示里：卡名是标题，预备 / 增益各一行
      const kv = JSON.parse(chips[2]!.getAttribute('data-tip-kv') ?? '[]') as [string, string][];
      assert.equal(chips[2]!.getAttribute('data-tip-title'), '血法师萨尔诺斯');
      assert.ok(
        kv.some(([k]) => k === ZH['legend.mark.prepared']),
        `提示缺「已预备」：${JSON.stringify(kv)}`,
      );
      assert.ok(
        kv.some(([k]) => k === ZH['legend.mark.buffed']),
        `提示缺增益：${JSON.stringify(kv)}`,
      );

      // 几何：按渲染层写下的落位复原矩形，任意两枚重叠 ≤10%；下标 1（T2）不再被下标 2 盖住
      chips.forEach((chip) => {
        assert.match(chip.getAttribute('data-drop') ?? '', /^\d+$/, '每枚胶囊都要有错排结果');
      });
      const placed = chips.map((chip, i) => renderedBox(chip, COMPACT_SPECS[i]!, H, scale));
      const hits = pairOverlaps(
        placed.map((p) => p.box),
        placed.map((p) => p.top),
      );
      assert.deepEqual(
        hits.filter(([, , r]) => r > 0.1),
        [],
        `${W}x${H} s${scale}：胶囊互相压盖 ${JSON.stringify(hits)}`,
      );
      // 只有下移过的胶囊带 .lower，margin-top 与 data-drop 同步
      chips.forEach((chip, i) => {
        const d = Number(chip.getAttribute('data-drop'));
        assert.equal(
          chip.classList.contains('lower'),
          d > 0,
          `第 ${i} 张 .lower 与 data-drop 不一致`,
        );
        assert.equal(
          chip.style.marginTop === '',
          d === 0,
          `第 ${i} 张 margin-top 与 data-drop 不一致`,
        );
      });
    }
  });
});
