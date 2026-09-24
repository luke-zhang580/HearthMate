/**
 * IR2-F-08 / IR2-F-09：悬浮层「压暗行」与战棋英雄行「场均」的对比度矩阵。
 *
 * 用户口径（2026-09-24 拍板）：下限 3:1，保留压暗层级——压暗行的文字、辅助数字至少 3:1，
 * 且仍明显暗于正常行（正常行 ≥4.5）；全屏层与独立窗、全部预设 × 深 / 浅基底都要满足，
 * 与 IR2-F-01 用同一套「按实际面板面」的判据（data-tile-tone / 行内面板面色，都由真注入器写出）。
 *
 * 修前（IR2 F 组实测，全主题 < 3:1）：已用尽行整行 .5 再叠三级字，卡名 2.0–2.2、浅色宝石数字 1.1；
 * 奥秘已排除行整行 .32，卡名 1.95–2.88、触发标签 1.45–2.40；战棋英雄行尾「场均」直接压在原画最亮的
 * 一段（遮罩右端 .06），像素中位 2.1–2.9、最差 1.4。
 *
 * 做法同 overlayPanelToneSkin / soloPanelSurfaceSkin：happy-dom 里跑真注入器（renderer/skin.ts）+
 * 真卡牌行 / 奥秘行构建，按悬浮层宿主真实加载的样式表层叠（fixtures/cssCascade）取每一层的颜色与
 * 不透明度，再**把叠加层算全**（tokens.test IR-E2-05 漏算卡片层的教训）：
 *   游戏画面（黑 / 白两端）→ 面板玻璃底（--panel-alpha：出厂 .94 与滑杆下限 .4 各钳一次；独立窗 1）
 *   →（无卡图处）行底 → 卡图（黑 / 白两端）→ 压暗行的卡图淡出层 → 名牌区 shade .96 → 卡名底片 → 字；
 *   整行不透明度按组合成对前景与底一起作用（合成到行下面那层上）。
 * 贴屏奥秘浮窗不在面板里：它下面是浮窗自己的 .42 面色底，再下面直接是游戏画面。
 *
 * 门槛：压暗行的卡名 / 宝石数字 / 剩余张数 / 触发标签 ≥3:1，且不高于同位置正常行的 0.8 倍
 * （「明显暗于」，卡名以名牌区为准；长卡名伸进原画的那段只守下限）；宝石改灰：两端色标无彩且
 * 比四种稀有度宝石都暗。场均 / 升本回合 ≥3:1、不高于同一胶囊里酒馆等级的 0.8 倍；血量是正文，≥4.5。
 *
 * 单独一个文件，不起悬浮层入口（入口是页级单例）。
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Element, HTMLElement } from 'happy-dom';
import { hostBodyHtml, importRenderer, withDom } from './fixtures/dom';
import {
  customProperty,
  hostSheets,
  inheritedValue,
  loadRules,
  resolveVars,
  usedValue,
  type CascadeEnv,
} from './fixtures/cssCascade';
import {
  contrast,
  over,
  parseColor,
  presetBgColor,
  PRESET_IDS,
  SKIN_SETTING_DEFAULTS,
  type SkinSettings,
} from '../shared/skin.js';

const ROOT = path.resolve(__dirname, '../..');
const read = (rel: string): string => {
  const text = fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/\r\n/g, '\n');
  assert.ok(text.length > 1000, `${rel} 内容异常（${text.length} 字节），扫描不作数`);
  return text;
};

type Rgb = NonNullable<ReturnType<typeof parseColor>>;

/** 压暗行 / 辅助数字的下限（用户口径） */
const MIN = 3;
/** 「明显暗于正常行」：压暗后的比值不高于同位置正常行的这个倍数 */
const DIMMER = 0.8;
/** 名牌区 shade 的不透明度（tokens.css 卡牌行 .shade 渐变的末段；下面的用例先锁住字面） */
const PLATE = 0.96;

const gray = (v: number): Rgb => ({ r: v, g: v, b: v, a: 1 });
/** 整行 / 整组不透明度：局部已合成好的不透明色，按 a 叠到行下面那层上 */
const fade = (local: Rgb, under: Rgb, a: number): Rgb => over({ ...local, a }, under);

function tripleOf(v: string | undefined, a = 1): Rgb {
  const [r, g, b] = (v ?? '').trim().split(/\s+/).map(Number);
  assert.ok(
    [r, g, b].every((n) => Number.isFinite(n)),
    `不是 "r g b" 三元组：${v}`,
  );
  return { r: r!, g: g!, b: b!, a };
}

function colorOf(value: string | undefined, what: string): Rgb {
  assert.ok(value !== undefined && value !== '', `${what}：取不到颜色`);
  const c = parseColor(value);
  assert.ok(c, `${what}：解析不了颜色 ${value}`);
  return c;
}

/** 可选的底色层：未声明 / transparent 记 null（= 没有这一层） */
function layerOf(value: string | undefined, what: string): Rgb | null {
  if (value === undefined || value === 'transparent' || value === 'none') return null;
  const c = colorOf(value, what);
  return c.a > 0 ? c : null;
}

/** 渐变字面量里的 #hex 色标 */
function stopsOf(value: string | undefined, what: string): Rgb[] {
  const stops = [...(value ?? '').matchAll(/#[0-9a-f]{6}\b/gi)].map((m) => colorOf(m[0], what));
  assert.ok(stops.length >= 2, `${what}：取不到渐变色标（${value}）`);
  return stops;
}

/** 相对亮度（contrast 对黑反推，免得在用例里再抄一遍 sRGB 公式） */
const lum = (c: Rgb): number => contrast({ ...c, a: 1 }, gray(0)) * 0.05 - 0.05;

interface Combo {
  label: string;
  settings: SkinSettings;
  systemLight: boolean;
}

/**
 * 全部预设 × 深 / 浅基底：底色取该预设在该基底下的出厂底色（与设置页切基底同口径）。
 * 「跟随系统」落档后与显式深 / 浅走同一条 deriveSimple 路径，那条路径的判据由 overlayPanelToneSkin 锁着；
 * 这里只核配色，不重复跑四遍。
 */
function combos(): Combo[] {
  const out: Combo[] = [];
  for (const preset of PRESET_IDS) {
    for (const skinBase of ['dark', 'light'] as const) {
      out.push({
        label: `${preset}/${skinBase}`,
        settings: {
          ...SKIN_SETTING_DEFAULTS,
          skinPreset: preset,
          skinBase,
          skinBgColor: presetBgColor(preset, skinBase),
        },
        systemLight: false,
      });
    }
  }
  return out;
}

/**
 * 只保留要核算的几个宿主节点、祖先链与 overlay.html 一致（整页 body 每组合解析一次太慢；
 * 祖先链由下面「结构」用例对照真实 overlay.html 锁住）
 */
const PROBE_BODY =
  '<div id="deck-panel" class="panel"><div class="panel-body" id="deck-body"></div></div>' +
  '<div id="bg-panel" class="panel"><div class="panel-body" id="bg-body"><div id="bg-main"></div></div></div>' +
  '<div id="secret-cands" class="secret-cands"></div>';

/** 一行卡牌在某一皮肤下的各层颜色（全部取自真层叠） */
interface RowLayers {
  /** 整行不透明度（没有声明为 1） */
  opacity: number;
  /** 卡图淡出层（.shade 的 background-color；正常行没有） */
  dim: Rgb | null;
  nameFg: Rgb;
  /** 卡名底片（浅面配方才有） */
  nameBacking: Rgb | null;
  cntFg: Rgb | null;
  cntBg: Rgb | null;
  gemFg: Rgb;
  gemStops: Rgb[];
  trigFg: Rgb | null;
  trigBg: Rgb | null;
}

interface HeroLayers {
  metaBg: Rgb | null;
  tierBg: Rgb | null;
  cloudFg: Rgb;
  upsFg: Rgb;
  levelFg: Rgb;
  hpFg: Rgb;
}

interface Sample {
  label: string;
  host: 'overlay' | 'solo';
  surface: Rgb;
  shade: Rgb;
  rowRgb: Rgb;
  /** 面板玻璃底的不透明度：出厂值与滑杆下限各钳一次（独立窗恒 1） */
  panelAlphas: number[];
  /** 贴屏浮窗（面板外）的 --panel-alpha：行底联动公式用 */
  floatAlphas: number[];
  floatBg: Rgb;
  deck: { normal: RowLayers; dim: RowLayers };
  secret: { normal: RowLayers; dim: RowLayers };
  hero: HeroLayers;
  rarityStops: Rgb[][];
}

interface SkinInjector {
  applySkinFromSettings(s: Record<string, unknown>): unknown;
}
interface CardRowModule {
  buildCardRow(style: unknown, opts: Record<string, unknown>): HTMLElement;
}
interface SecretRowsModule {
  buildSecretCandidateRow(c: Record<string, unknown>, deps: Record<string, unknown>): HTMLElement;
}

const OVERLAY_STYLE = { rowClass: 'row', premiumNameTitle: (n: string): string => n };

/**
 * 一个组合 × 一个宿主：新开一份文档跑注入器，取出每一层的颜色。
 * 每个组合必须各开一份文档——happy-dom 的选择器匹配结果按元素缓存，<html> 上的 data-base /
 * data-tile-tone 换了以后，已查过的后代不会重算（同一份文档连换皮肤会读到上一套配方）。
 */
async function collectOne(
  env: CascadeEnv,
  combo: Combo,
  host: 'overlay' | 'solo',
): Promise<Sample> {
  return withDom(PROBE_BODY, async ({ window, document, byId }) => {
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: (query: string) => ({
        matches: combo.systemLight && query.includes('light'),
        media: query,
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      }),
    });
    document.documentElement.setAttribute('data-host', 'overlay');
    if (host === 'solo') document.body.classList.add('solo-panel');
    const skin = await importRenderer<SkinInjector>('skin.js', { fresh: true });
    const rows = await importRenderer<CardRowModule>('shared/cardRow.js');
    const secretRows = await importRenderer<SecretRowsModule>('overlayConstructed/secretRows.js');

    /* ---- 卡组面板：正常行 / 已用尽行（同一张牌，只差 depleted） ---- */
    const deckOpts = { cardId: 'CS2_029', name: '火球术', cost: 4, rarity: 'COMMON' };
    const deckNormal = rows.buildCardRow(OVERLAY_STYLE, { ...deckOpts, right: '×2' });
    const deckDim = rows.buildCardRow(OVERLAY_STYLE, { ...deckOpts, right: '×0', depleted: true });
    byId('deck-body').append(deckNormal, deckDim);

    /* ---- 贴屏奥秘浮窗：未排除 / 已排除 ---- */
    const list = document.createElement('div');
    list.className = 'secret-cands-list';
    byId('secret-cands').append(list);
    const mk = (possible: boolean): HTMLElement =>
      secretRows.buildSecretCandidateRow(
        {
          cardId: 'EX1_130',
          name: '崇高牺牲',
          cost: 1,
          possible,
          triggers: ['ATTACK_HERO'],
        },
        { mkRow: (o: Record<string, unknown>) => rows.buildCardRow(OVERLAY_STYLE, o) },
      );
    const secretNormal = mk(true);
    const secretDim = mk(false);
    list.append(secretNormal, secretDim);
    assert.ok(secretDim.classList.contains('excluded'), '已排除候选没挂 .excluded，结构变了');

    /* ---- 战棋英雄行（结构同 overlayBg/main.ts renderBgMain） ---- */
    byId('bg-main').innerHTML =
      '<div class="bg-hero-row"><div class="shade"></div><div class="avatar"></div>' +
      '<div class="name">雷诺</div><div class="bg-meta"><span class="hp">30</span>' +
      '<span class="bg-tier"><span class="ic"></span><span class="lvl">4</span>' +
      '<span class="up bg-tier-ups"><span class="ic"></span><span>7</span></span></span>' +
      '<span class="bg-cloud-avg">场均 3.51</span></div></div>';
    const q = <T extends Element>(root: Element, sel: string): T => {
      const el = root.querySelector(sel);
      assert.ok(el, `找不到 ${sel}，结构变了`);
      return el as unknown as T;
    };

    /** 自定义属性的使用值（沿祖先链取声明，再在该元素上展开 var()） */
    const prop = (el: Element, name: string): string | undefined => {
      const raw = customProperty(el, name, env);
      return raw === undefined ? undefined : resolveVars(el, raw, env);
    };

    const rowLayers = (row: HTMLElement, what: string): RowLayers => {
      const span = q(row, '.name > span');
      const cnt = row.querySelector('.cnt');
      const trig = row.querySelector('.secret-trig:not(.cond):not(.manual)');
      const opacity = usedValue(row, 'opacity', env);
      return {
        opacity: opacity === undefined ? 1 : Number(opacity),
        dim: layerOf(usedValue(q(row, '.shade'), 'background-color', env), `${what}卡图淡出层`),
        nameFg: colorOf(inheritedValue(span, 'color', env), `${what}卡名字色`),
        nameBacking: layerOf(usedValue(span, 'background', env), `${what}卡名底片`),
        cntFg:
          cnt && cnt.textContent ? colorOf(inheritedValue(cnt, 'color', env), `${what}张数`) : null,
        cntBg:
          cnt && cnt.textContent
            ? layerOf(usedValue(cnt, 'background', env), `${what}张数底`)
            : null,
        gemFg: colorOf(inheritedValue(q(row, '.gem'), 'color', env), `${what}宝石数字`),
        gemStops: stopsOf(usedValue(q(row, '.gem'), 'background', env), `${what}宝石底`),
        trigFg: trig ? colorOf(inheritedValue(trig, 'color', env), `${what}触发标签`) : null,
        trigBg: trig ? layerOf(usedValue(trig, 'background', env), `${what}触发标签底`) : null,
      };
    };

    const panel = byId('deck-panel');
    const hero = q<HTMLElement>(byId('bg-main'), '.bg-hero-row');
    const alphaOf = (opacity: number): [number, number] => {
      skin.applySkinFromSettings({ ...combo.settings, overlayOpacity: opacity });
      return [Number(prop(panel, '--panel-alpha')), Number(prop(secretDim, '--panel-alpha'))];
    };
    const floor = alphaOf(0.4);
    const factory = alphaOf(0.94); // 最后一次注入停在出厂值，下面按它取色
    for (const a of [...floor, ...factory])
      assert.ok(Number.isFinite(a) && a > 0, `${combo.label}：--panel-alpha 取不到`);
    const tier = q(hero, '.bg-tier');
    return {
      label: combo.label,
      host,
      surface: tripleOf(prop(panel, '--hm-surface-rgb')),
      shade: tripleOf(prop(q(deckDim, '.shade'), '--hm-shade-rgb')),
      rowRgb: tripleOf(prop(deckDim, '--hm-row-rgb')),
      panelAlphas: [...new Set([factory[0], floor[0]])],
      floatAlphas: [...new Set([factory[1], floor[1]])],
      floatBg: colorOf(usedValue(byId('secret-cands'), 'background', env), '奥秘浮窗底'),
      deck: { normal: rowLayers(deckNormal, '正常行'), dim: rowLayers(deckDim, '已用尽行') },
      secret: {
        normal: rowLayers(secretNormal, '未排除奥秘'),
        dim: rowLayers(secretDim, '已排除奥秘'),
      },
      hero: {
        metaBg: layerOf(usedValue(q(hero, '.bg-meta'), 'background', env), '英雄行行尾组底'),
        tierBg: layerOf(usedValue(tier, 'background', env), '酒馆等级胶囊底'),
        cloudFg: colorOf(inheritedValue(q(hero, '.bg-cloud-avg'), 'color', env), '场均'),
        upsFg: colorOf(inheritedValue(q(hero, '.bg-tier-ups'), 'color', env), '升本回合'),
        levelFg: colorOf(inheritedValue(q(tier, '.lvl'), 'color', env), '酒馆等级'),
        hpFg: colorOf(inheritedValue(q(hero, '.hp'), 'color', env), '血量'),
      },
      rarityStops: ['common', 'rare', 'epic', 'legendary'].map((r) =>
        stopsOf(prop(panel, `--hm-gem-${r}`), `${r} 宝石`),
      ),
    };
  });
}

/** 一个宿主上的全部组合（层叠规则只解析一次） */
async function collect(host: 'overlay' | 'solo'): Promise<Sample[]> {
  const env: CascadeEnv = { rules: loadRules(hostSheets('overlay')), containerWidth: 1000 };
  const out: Sample[] = [];
  for (const combo of combos()) out.push(await collectOne(env, combo, host));
  return out;
}

let samples: Promise<Sample[]> | null = null;
/** 两个宿主各跑一次，三条用例共用 */
function allSamples(): Promise<Sample[]> {
  samples ??= (async () => [...(await collect('overlay')), ...(await collect('solo'))])();
  return samples;
}

interface Tally {
  bad: string[];
  checked: number;
}
const tally = (): Tally => ({ bad: [], checked: 0 });

/** 压暗前景与正常前景一起判：≥MIN，且不高于正常行的 DIMMER 倍 */
function judgeDim(t: Tally, label: string, dim: number, normal: number | null): void {
  t.checked += 1;
  if (dim < MIN) t.bad.push(`${label}：${dim.toFixed(2)}:1（需 ≥${MIN}）`);
  if (normal !== null && dim > normal * DIMMER)
    t.bad.push(
      `${label}：${dim.toFixed(2)}:1，正常行 ${normal.toFixed(2)}:1——没有明显暗于正常行（需 ≤${DIMMER} 倍）`,
    );
}

/**
 * 一种卡牌行（卡组面板行 / 贴屏奥秘行）在一个样本上的全部组合。
 * under：行下面那层（面板玻璃底或浮窗底，已合成到游戏画面上）；rowBg：无卡图处的行底。
 */
function judgeRows(
  t: Tally,
  s: Sample,
  kind: string,
  pair: { normal: RowLayers; dim: RowLayers },
  under: Rgb,
  rowBg: Rgb,
): void {
  const { normal: n, dim: d } = pair;
  const plateLayer: Rgb = { ...s.shade, a: PLATE };
  const tag = `${s.label}·${s.host === 'solo' ? '独立窗' : '全屏层'}·${kind}`;
  const arts: [string, Rgb, boolean][] = [
    ['卡图黑', gray(0), true],
    ['卡图白', gray(255), true],
    ['无卡图', rowBg, false],
  ];
  for (const [artName, art, isArt] of arts) {
    const dimArt = d.dim ? over(d.dim, art) : art;
    // 名牌区：shade .96 压在（淡出后的）卡图上
    const zones: [string, Rgb, Rgb][] = [
      ['名牌区', over(plateLayer, art), over(plateLayer, dimArt)],
    ];
    // 卡图区（长卡名伸进原画）：只有带底片的浅面配方才核——深色配方靠 text-shadow，正常行同样如此。
    // 这里只守下限：卡图淡出层把原画压向面板面色，溢出段的底反而比正常行稳，「暗一档」以名牌区为准
    if (isArt && d.nameBacking && n.nameBacking) zones.push(['卡图区', art, dimArt]);
    for (const [zone, nBase, dBase] of zones) {
      const nBg = n.nameBacking ? over(n.nameBacking, nBase) : nBase;
      const dBg = d.nameBacking ? over(d.nameBacking, dBase) : dBase;
      const normalRatio = zone === '名牌区' ? contrast(n.nameFg, nBg) : null;
      const dimRatio = contrast(
        fade(over(d.nameFg, dBg), under, d.opacity),
        fade(dBg, under, d.opacity),
      );
      judgeDim(t, `${tag} 卡名（${zone}/${artName}）`, dimRatio, normalRatio);
    }
    if (!isArt) continue;
    // 剩余张数：行尾胶囊压在卡图上
    if (d.cntFg && d.cntBg && n.cntFg && n.cntBg) {
      const nBg = over(n.cntBg, art);
      const dBg = over(d.cntBg, dimArt);
      judgeDim(
        t,
        `${tag} 剩余张数（${artName}）`,
        contrast(fade(over(d.cntFg, dBg), under, d.opacity), fade(dBg, under, d.opacity)),
        contrast(n.cntFg, nBg),
      );
    }
    // 触发标签：胶囊压在卡图上
    if (d.trigFg && d.trigBg && n.trigFg && n.trigBg) {
      const nBg = over(n.trigBg, art);
      const dBg = over(d.trigBg, dimArt);
      judgeDim(
        t,
        `${tag} 触发标签（${artName}）`,
        contrast(fade(over(d.trigFg, dBg), under, d.opacity), fade(dBg, under, d.opacity)),
        contrast(n.trigFg, nBg),
      );
    }
  }
  // 宝石数字：白字压宝石两端色标；灰宝石的「暗一档」由色标本身判（下面）
  for (const stop of d.gemStops)
    judgeDim(
      t,
      `${tag} 宝石数字（压 ${stop.r},${stop.g},${stop.b}）`,
      contrast(fade(over(d.gemFg, stop), under, d.opacity), fade(stop, under, d.opacity)),
      null,
    );
  t.checked += 1;
  const chroma = Math.max(
    ...d.gemStops.map((c) => Math.max(c.r, c.g, c.b) - Math.min(c.r, c.g, c.b)),
  );
  if (chroma > 6) t.bad.push(`${tag} 宝石没有灰化（色标色度 ${chroma}）`);
  d.gemStops.forEach((stop, i) => {
    const darkest = Math.min(...s.rarityStops.map((r) => lum(r[i] ?? r[r.length - 1]!)));
    t.checked += 1;
    if (lum(stop) >= darkest)
      t.bad.push(
        `${tag} 宝石第 ${i + 1} 个色标不比稀有度宝石暗（${lum(stop).toFixed(3)} ≥ ${darkest.toFixed(3)}）`,
      );
  });
}

test('IR2-F-08：卡组 / 对手面板已用尽行——卡名、宝石数字、剩余张数 ≥3:1 且明显暗于正常行（全部预设 × 深浅基底 × 全屏层 / 独立窗）', async () => {
  const t = tally();
  for (const s of await allSamples()) {
    t.checked += 1;
    if (s.deck.dim.opacity >= 1) t.bad.push(`${s.label}：已用尽行不再整行压暗，层级丢了`);
    if (!s.deck.dim.dim) t.bad.push(`${s.label}：已用尽行的卡图没有淡出层`);
    for (const alpha of s.panelAlphas) {
      for (const px of [0, 255]) {
        const under = over({ ...s.surface, a: Math.max(alpha, 0.4) }, gray(px));
        // 行底联动公式（tokens.css --hm-row-bg，tokens.test 锁字面）：.55 + .45 × 面板不透明度
        const rowBg = over({ ...s.rowRgb, a: 0.55 + 0.45 * alpha }, under);
        judgeRows(
          t,
          { ...s, label: `${s.label}·α${alpha}·画面${px}` },
          '已用尽行',
          s.deck,
          under,
          rowBg,
        );
      }
    }
  }
  assert.ok(t.checked > 800, `只核算了 ${t.checked} 组，扫描不作数`);
  assert.deepEqual(t.bad, [], '已用尽行这些组合读不出或不够暗');
});

test('IR2-F-08：贴屏奥秘浮窗已排除行——卡名、触发标签、宝石数字 ≥3:1 且明显暗于未排除行', async () => {
  const t = tally();
  for (const s of await allSamples()) {
    t.checked += 1;
    if (s.secret.dim.opacity >= 1) t.bad.push(`${s.label}：已排除行不再整行压暗，层级丢了`);
    for (const alpha of s.floatAlphas) {
      for (const px of [0, 255]) {
        const under = over(s.floatBg, gray(px));
        const rowBg = over({ ...s.rowRgb, a: 0.55 + 0.45 * alpha }, under);
        judgeRows(
          t,
          { ...s, label: `${s.label}·α${alpha}·画面${px}` },
          '已排除奥秘',
          s.secret,
          under,
          rowBg,
        );
      }
    }
  }
  assert.ok(t.checked > 800, `只核算了 ${t.checked} 组，扫描不作数`);
  assert.deepEqual(t.bad, [], '已排除奥秘行这些组合读不出或不够暗');
});

test('IR2-F-09：战棋英雄行尾「场均」/ 升本回合 ≥3:1 且淡于酒馆等级，血量 ≥4.5（压在原画最亮一段上）', async () => {
  const t = tally();
  for (const s of await allSamples()) {
    const h = s.hero;
    t.checked += 1;
    if (!h.metaBg || h.metaBg.a < 0.9)
      t.bad.push(`${s.label}：行尾组没有不透光底，场均直接压在原画上`);
    for (const px of [0, 255]) {
      // 行尾在遮罩透明端（.06）：底下就是原画像素本身（行尾组有底时再垫一层）
      const meta = h.metaBg ? over(h.metaBg, gray(px)) : gray(px);
      const tier = h.tierBg ? over(h.tierBg, meta) : meta;
      const tag = `${s.label}·${s.host === 'solo' ? '独立窗' : '全屏层'}·卡图${px}`;
      const level = contrast(h.levelFg, tier);
      t.checked += 2;
      if (level < 4.5) t.bad.push(`${tag} 酒馆等级：${level.toFixed(2)}:1（需 ≥4.5）`);
      const hp = contrast(h.hpFg, meta);
      if (hp < 4.5) t.bad.push(`${tag} 血量：${hp.toFixed(2)}:1（需 ≥4.5）`);
      judgeDim(t, `${tag} 场均`, contrast(h.cloudFg, meta), level);
      judgeDim(t, `${tag} 升本回合`, contrast(h.upsFg, tier), level);
    }
  }
  assert.ok(t.checked > 200, `只核算了 ${t.checked} 组，扫描不作数`);
  assert.deepEqual(t.bad, [], '英雄行尾这些组合读不出或层级倒挂');
});

test('IR2-F-08 / F-09：反证——修前的整行 .5 / .32 与无底场均在同一套合成口径下确实 <3:1（算术锁不是空转）', async () => {
  const tokens = read('src/renderer/styles/tokens.css');
  // 合成模型的前提：名牌区 shade 恒 .96（改了这里要同步改 PLATE）
  assert.match(tokens, /rgba\(var\(--hm-shade-rgb\) \/ 0\.96\) 100%/, '名牌区 shade 不再是 .96');
  const overlayCss = read('src/renderer/styles/overlay.css');
  const heroShade =
    /\.bg-hero-row \.shade \{[^}]*rgba\(var\(--hm-shade-rgb\) \/ (0?\.\d+)\)\s*\)/.exec(overlayCss);
  assert.ok(heroShade, '取不到英雄行遮罩右端的不透明度');
  const all = await allSamples();
  const slateDark = all.find((s) => s.label === 'slate/dark' && s.host === 'overlay');
  const ivoryLight = all.find((s) => s.label === 'ivory/light' && s.host === 'overlay');
  assert.ok(slateDark && ivoryLight, '样本里缺石板深色 / 象牙浅色');
  for (const s of [slateDark, ivoryLight]) {
    const d = s.deck.dim;
    const under = over({ ...s.surface, a: s.panelAlphas[0]! }, gray(255));
    const plate = over({ ...s.shade, a: PLATE }, gray(255));
    const bg = d.nameBacking ? over(d.nameBacking, plate) : plate;
    // 修前：整行 .5、卡图不淡出（名牌区几乎不受影响，差别全在整行透明度）
    const old = contrast(fade(over(d.nameFg, bg), under, 0.5), fade(bg, under, 0.5));
    assert.ok(old < MIN, `${s.label}：整行 .5 时卡名 ${old.toFixed(2)}:1——反证不成立`);
    // 修前场均：二级字直接压遮罩透明端（.06），原画取与字色相近的那一端（黑 / 白里比值低的）
    const oldCloud = Math.min(
      ...[0, 255].map((px) =>
        contrast(s.hero.cloudFg, over({ ...s.shade, a: Number(heroShade[1]) }, gray(px))),
      ),
    );
    assert.ok(oldCloud < MIN, `${s.label}：无底场均 ${oldCloud.toFixed(2)}:1——反证不成立`);
  }
});

test('IR2-F-08 / F-09：核算用的宿主节点与祖先链和 overlay.html 一致（精简 body 锁的不是空气）', async () => {
  await withDom(hostBodyHtml('overlay'), ({ document }) => {
    for (const sel of [
      'body > #deck-panel.panel > #deck-body.panel-body',
      'body > #bg-panel.panel #bg-body.panel-body > #bg-main',
      'body > #secret-cands.secret-cands',
    ])
      assert.ok(
        document.querySelector(sel),
        `overlay.html 里没有 ${sel}：PROBE_BODY 与真实结构脱节`,
      );
  });
});
