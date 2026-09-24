/**
 * 悬停卡牌大图弹层（app.ts / overlay.ts 共用）：
 * - 相关卡/衍生卡/动态关联区块（含约 200 行的生成池浏览器）为两窗口逐字同款，直接共享；
 * - 衍生牌按官服收藏式完整卡面网格铺在选中牌左侧（.has-related），不再用 26px 卡条；
 * - showCardPop / hideCardPop / reconcile / hover 委托的两窗口差异
 *   （定位函数、锚点查找范围、异步卡图重定位、possiblePool、meta 行、
 *   详情返回时锚点丢失的策略）经 CardPopConfig 注入，行为与原实现逐点等价。
 */

import { t, fmt, artLocale } from './i18n.js';
import { cardArtPopUrls, cardArtRenderUrls, bindImgSrcFallback, svgIcon } from './dom.js';
import { premiumTier } from './cardRow.js';
import { registerTextPopHost } from './cardPopText.js';
import { setTip } from '../ui/tip.js';
import {
  GEN_PAGE,
  POP_REL_MAX,
  dynamicEmptyOk,
  genPoolCostKey,
  genPoolEmptyKey,
  genPoolHeadingKey,
  genPoolPageClamp,
  genPoolPageCount,
  genPoolPageSlice,
  genPoolQueryMatch,
  genPoolStatMatch,
  i18nKeyOrRaw,
  oraclePopKeys,
  popRelGalleryCols,
  relatedHiddenCount,
} from '../../../shared/overlay.js';

export { GEN_PAGE, POP_REL_MAX };
export { hideTextPop, showKvPop, showLegendPop, showTextPop } from './cardPopText.js';

function fallbackText(name: string, cost: number | string): HTMLElement {
  const fb = document.createElement('div');
  fb.className = 'pop-fallback';
  fb.textContent = `${cost} ${name}`;
  return fb;
}

/** 生成池标题 / 空态 / 分支标签的键：单源 shared/overlay；有分支时按当前分支的来源（IR-A2-07） */
function genPoolHeading(poolSource: string | undefined): string {
  return t(genPoolHeadingKey(poolSource));
}

function genPoolBranchLabel(label: string): string {
  const key = `pop.pool_${label}`;
  return i18nKeyOrRaw(t(key), key, label);
}

function genPoolEmptyText(poolSource: string | undefined): string {
  return t(genPoolEmptyKey(poolSource));
}

function appendChip(
  host: HTMLElement,
  label: string,
  key: string,
  selected: string | null,
  onPick: (next: string | null) => void,
): void {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'pop-cost-chip' + (selected === key ? ' active' : '');
  btn.textContent = label;
  btn.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    onPick(selected === key ? null : key);
  });
  host.append(btn);
}

/** 相关卡完整卡面（官服收藏式网格），可再点进这张牌 */
function popRelCard(c: CardLiteVM): HTMLElement {
  const cell = document.createElement('button');
  cell.type = 'button';
  cell.className = 'pop-rel-card';
  cell.dataset.cardId = c.cardId;
  cell.dataset.cardName = c.name;
  cell.dataset.cardCost = String(c.cost);
  cell.setAttribute('aria-label', c.name);
  const img = document.createElement('img');
  img.alt = c.name;
  img.decoding = 'async';
  bindImgSrcFallback(img, cardArtRenderUrls(artLocale(), c.cardId), () => {
    cell.replaceChildren(fallbackText(c.name, c.cost));
  });
  cell.append(img);
  return cell;
}

function popRelGroup(title: string, cards: CardLiteVM[]): HTMLElement[] {
  if (cards.length === 0) return [];
  const head = document.createElement('div');
  head.className = 'pop-title';
  head.textContent = title;
  const grid = document.createElement('div');
  const cols = popRelGalleryCols(cards.length);
  grid.className = 'pop-rel-grid gallery';
  grid.dataset.cols = String(cols);
  grid.style.setProperty('--pop-rel-cols', String(cols));
  for (const c of cards) grid.append(popRelCard(c));
  return [head, grid];
}

/**
 * 生成池浏览器。showSearch=false 时不渲染搜索框（全屏悬浮层窗口 focusable:false，
 * 键盘焦点永远拿不到，输入框只会骗用户；P2-24），费用/属性 chip 与翻页照常可用。
 */
export function appendGenPoolSection(
  wrap: HTMLElement,
  dyn: NonNullable<CardDetailVM['dynamic']>,
  showSearch: boolean,
): void {
  const branches = dyn.branches ?? [];
  let branchIdx = 0;
  let selectedCost: string | null = null;
  let selectedType: string | null = null;
  let selectedAtk: string | null = null;
  let selectedHp: string | null = null;
  let selectedMech: string | null = null;
  let query = '';
  let page = 0;

  const tabs = document.createElement('div');
  tabs.className = 'pop-cost-chips';
  const search = showSearch ? document.createElement('input') : null;
  if (search) {
    search.type = 'search';
    search.className = 'pop-gen-search';
    search.placeholder = t('pop.genPoolSearch');
    search.addEventListener('input', () => {
      query = search.value.trim();
      page = 0;
      paint();
    });
    search.addEventListener('click', (e) => e.stopPropagation());
  }
  const chips = document.createElement('div');
  chips.className = 'pop-cost-chips';
  const listHost = document.createElement('div');
  const pager = document.createElement('div');
  pager.className = 'pop-gen-pager';

  const activeCards = (): CardLiteVM[] =>
    branches.length > 0 ? (branches[branchIdx]?.cards ?? []) : dyn.cards;
  const activeSource = (): string | undefined =>
    branches.length > 0 ? branches[branchIdx]?.poolSource : dyn.poolSource;

  const paint = (): void => {
    const cards = activeCards();
    let shown = cards;
    if (query) shown = shown.filter((c) => genPoolQueryMatch(c.name, c.cardId, query));
    if (selectedCost != null) {
      shown = shown.filter((c) => genPoolCostKey(c.cost) === selectedCost);
    }
    if (selectedType) shown = shown.filter((c) => (c.type ?? '') === selectedType);
    if (selectedAtk) shown = shown.filter((c) => genPoolStatMatch(c.attack, selectedAtk!));
    if (selectedHp) shown = shown.filter((c) => genPoolStatMatch(c.health, selectedHp!));
    if (selectedMech) shown = shown.filter((c) => (c.mechanics ?? []).includes(selectedMech!));

    const pages = genPoolPageCount(shown.length);
    page = genPoolPageClamp(page, shown.length);
    const slice = genPoolPageSlice(shown, page);
    const heading = `${genPoolHeading(activeSource())} ×${shown.length}`;
    listHost.replaceChildren();
    if (slice.length > 0) {
      listHost.append(...popRelGroup(heading, slice));
    } else {
      const head = document.createElement('div');
      head.className = 'pop-title';
      head.textContent = heading;
      const empty = document.createElement('div');
      empty.className = 'pop-rel-more';
      empty.textContent = genPoolEmptyText(activeSource());
      listHost.append(head, empty);
    }

    chips.replaceChildren();
    const costs = [...new Set(cards.map((c) => String(Math.max(0, Math.floor(c.cost)))))].sort(
      (a, b) => Number(a) - Number(b),
    );
    if (costs.length > 1) {
      appendChip(chips, t('pop.genPoolAll'), '', selectedCost ?? '', (next) => {
        selectedCost = next === '' ? null : next;
        page = 0;
        paint();
      });
      for (const cost of costs) {
        const n = cards.filter((c) => String(Math.max(0, Math.floor(c.cost))) === cost).length;
        appendChip(chips, `${cost}×${n}`, cost, selectedCost, (next) => {
          selectedCost = next;
          page = 0;
          paint();
        });
      }
    }
    const types = [...new Set(cards.map((c) => c.type).filter((x): x is string => !!x))].sort();
    if (types.length > 1) {
      for (const tp of types) {
        appendChip(chips, genPoolBranchLabel(tp.toLowerCase()), tp, selectedType, (next) => {
          selectedType = next;
          page = 0;
          paint();
        });
      }
    }
    const atks = [...new Set(cards.map((c) => c.attack).filter((n): n is number => n != null))];
    if (atks.length > 1) {
      const compact = atks.filter((n) => n < 6).sort((a, b) => a - b);
      for (const n of compact) {
        appendChip(chips, fmt('pop.atkN', { n }), String(n), selectedAtk, (next) => {
          selectedAtk = next;
          page = 0;
          paint();
        });
      }
      if (atks.some((n) => n >= 6)) {
        appendChip(chips, t('pop.atk6plus'), '6+', selectedAtk, (next) => {
          selectedAtk = next;
          page = 0;
          paint();
        });
      }
    }
    const hps = [...new Set(cards.map((c) => c.health).filter((n): n is number => n != null))];
    if (hps.length > 1) {
      const compact = hps.filter((n) => n < 6).sort((a, b) => a - b);
      for (const n of compact) {
        appendChip(chips, fmt('pop.hpN', { n }), String(n), selectedHp, (next) => {
          selectedHp = next;
          page = 0;
          paint();
        });
      }
      if (hps.some((n) => n >= 6)) {
        appendChip(chips, t('pop.hp6plus'), '6+', selectedHp, (next) => {
          selectedHp = next;
          page = 0;
          paint();
        });
      }
    }
    const mechCount = new Map<string, number>();
    for (const c of cards) {
      for (const m of c.mechanics ?? []) mechCount.set(m, (mechCount.get(m) ?? 0) + 1);
    }
    const mechs = [...mechCount.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
    for (const [m, n] of mechs) {
      appendChip(chips, `${m}×${n}`, m, selectedMech, (next) => {
        selectedMech = next;
        page = 0;
        paint();
      });
    }

    pager.replaceChildren();
    if (shown.length > GEN_PAGE) {
      const prev = document.createElement('button');
      prev.type = 'button';
      prev.className = 'pop-cost-chip';
      prev.textContent = t('pop.genPoolPrev');
      prev.disabled = page <= 0;
      prev.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        page -= 1;
        paint();
      });
      const info = document.createElement('span');
      info.className = 'pop-rel-more';
      info.textContent = fmt('pop.genPoolPage', { page: page + 1, pages });
      const next = document.createElement('button');
      next.type = 'button';
      next.className = 'pop-cost-chip';
      next.textContent = t('pop.genPoolNext');
      next.disabled = page >= pages - 1;
      next.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        page += 1;
        paint();
      });
      pager.append(prev, info, next);
    }

    if (branches.length > 1) {
      tabs.replaceChildren();
      branches.forEach((b, i) => {
        appendChip(
          tabs,
          `${genPoolBranchLabel(b.label)} ×${b.cards.length}`,
          String(i),
          String(branchIdx),
          (next) => {
            branchIdx = Number(next ?? 0);
            selectedCost = null;
            selectedType = null;
            selectedAtk = null;
            selectedHp = null;
            selectedMech = null;
            page = 0;
            paint();
          },
        );
      });
    }
  };

  if (branches.length > 1) wrap.append(tabs);
  if (search) wrap.append(search);
  wrap.append(chips, listHost, pager);
  paint();
}

/** 对局动态关联区块：备牌区 / 受影响的牌 / 已知抽牌池 */
function dynamicSection(det: CardDetailVM, genPoolSearch: boolean): HTMLElement | null {
  const dyn = det.dynamic;
  if (!dyn) return null;
  const emptyOk = dynamicEmptyOk(dyn.kind, dyn.unknownCount);
  if (dyn.cards.length === 0 && !emptyOk) return null;
  const wrap = document.createElement('div');
  // 与 relatedSection 的 .pop-related 不同 class：清理时按 querySelectorAll('.pop-related-wrap') 全删（R-04）
  wrap.className = 'pop-related-wrap pop-dynamic';
  const oracleKeys = oraclePopKeys(dyn.oracleKind);
  const affectTitle =
    dyn.affectKind === 'costReduce'
      ? t('pop.costReduce')
      : dyn.affectKind === 'buff'
        ? t('pop.deckBuff')
        : '';
  const title =
    dyn.kind === 'sideboard'
      ? t('pop.sideboard')
      : affectTitle
        ? affectTitle
        : dyn.kind === 'drawpool'
          ? t('pop.drawPool')
          : dyn.kind === 'genpool'
            ? dyn.cards.length > 0
              ? `${t('pop.genPool')} ×${dyn.cards.length}`
              : t('pop.genPool')
            : dyn.kind === 'oracle'
              ? t(oracleKeys.title)
              : t('pop.affected');
  if (dyn.kind === 'genpool') {
    // 生成池区块打标：悬浮层裁高时按 .pop-genpool 认出「已分页、禁止再裁行」的网格，
    // 不再依赖搜索框是否存在（搜索框在全屏悬浮层里已不渲染，P2-24）
    wrap.classList.add('pop-genpool');
    appendGenPoolSection(wrap, dyn, genPoolSearch);
  } else if (dyn.cards.length > 0) {
    wrap.append(...popRelGroup(title, dyn.cards.slice(0, POP_REL_MAX)));
  } else if (dyn.kind === 'drawpool' || dyn.kind === 'oracle') {
    const head = document.createElement('div');
    head.className = 'pop-title';
    head.textContent = title;
    wrap.append(head);
    // 已观测但全部无法识别时只显示 unknown 行，避免与绝对空态并列
    if (!(dyn.unknownCount && dyn.unknownCount > 0)) {
      const empty = document.createElement('div');
      empty.className = 'pop-rel-more';
      empty.textContent = t(dyn.kind === 'oracle' ? oracleKeys.empty : 'pop.drawPoolEmpty');
      wrap.append(empty);
    }
  }
  if (dyn.unknownCount && dyn.unknownCount > 0) {
    const u = document.createElement('div');
    u.className = 'pop-rel-more';
    const unknownKey = dyn.kind === 'oracle' ? oracleKeys.unknown : 'pop.affectedUnknown';
    u.textContent = fmt(unknownKey, { n: dyn.unknownCount });
    wrap.append(u);
  }
  return wrap;
}

/** 衍生/相关卡区块：来源（母卡）与衍生物分组，收藏式完整卡面网格 */
function relatedSection(det: CardDetailVM): HTMLElement | null {
  const parents = det.parents;
  const tokens = det.related;
  const total = parents.length + tokens.length;
  if (total === 0) return null;

  const wrap = document.createElement('div');
  wrap.className = 'pop-related-wrap pop-related';
  const shownParents = parents.slice(0, POP_REL_MAX);
  const shownTokens = tokens.slice(0, POP_REL_MAX - shownParents.length);
  wrap.append(...popRelGroup(t('pop.sources'), shownParents));
  const tokenTitle = tokens.length > 1 ? `${t('pop.related')} ×${tokens.length}` : t('pop.related');
  wrap.append(...popRelGroup(tokenTitle, shownTokens));
  const hidden = relatedHiddenCount(total, shownParents.length, shownTokens.length);
  if (hidden > 0) {
    const more = document.createElement('div');
    more.className = 'pop-rel-more';
    more.textContent = fmt('pop.more', { n: hidden });
    wrap.append(more);
  }
  return wrap;
}

/* ---------- 悬停弹层控制器 ---------- */

interface CardPopConfig {
  /** 弹层根元素（#main-card-pop / #card-pop） */
  pop: HTMLElement;
  /** 弹层选择器：mouseout 落点在弹层内时保持显示 */
  popSelector: string;
  /** 悬浮层专用：mouseleave 弹层时落点仍在弹层内则保持（主窗无此守卫） */
  guardPopLeave?: boolean;
  /** 定位函数（主窗 positionMainPop / 悬浮层 positionPop 含视口裁剪） */
  position: (anchor: HTMLElement) => void;
  /** 重建后按 cardId 找回锚点（主窗限当前 tab；悬浮层全文档 + 无 CSS.escape 回退） */
  findAnchor: (cardId: string) => HTMLElement | null;
  getCardDetails: (cardId: string, premium?: number) => Promise<CardDetailVM>;
  /** 悬浮层：img.decoding='async' + onload 后重定位（加载前测得偏矮会溢出） */
  asyncArt?: boolean;
  /** 悬浮层：anchor.dataset.possiblePool==='1' 时用创建者 related 作「可能的牌」池 */
  possiblePool?: boolean;
  /** 悬浮层：详情就绪后追加本地 meta 行（无数据返回 null） */
  buildMetaLine?: (cardId: string) => HTMLElement | null;
  /** 详情返回时锚点已脱离 DOM：true=收起（悬浮层），false=退回旧锚定位（主窗） */
  hideWhenDetailAnchorLost: boolean;
  /** 详情到达后回调（协同高亮；anchor 用于读取 possibleIds） */
  onDetails?: (cardId: string, det: CardDetailVM, anchor: HTMLElement) => void;
  /**
   * 固定态变化（点击 / Ctrl 固定，或固定后被移开保持）。
   * 协同高亮要据此在「悬停态」与「钉住态」之间换档：clickToPin 的固定发生在
   * `show()` 之后，`onDetails` 那一刻还没钉住，只看 onDetails 会永远画成悬停态。
   * 收起走 `onHide`，不再重复发一次 false。
   */
  onPinChange?: (pinned: boolean) => void;
  onHide?: () => void;
  /**
   * 用穿透鼠标事件上的 ctrlKey 上升沿模拟按 Ctrl（悬浮层 focusable:false 需要；缺省 true）。
   * 主窗可聚焦、已有 keydown 监听，传 false 不再注册 document 级 mousemove 每帧回调（R-13）。
   */
  mouseCtrlPin?: boolean;
  /**
   * 生成池浏览器是否带搜索框（缺省 true）。全屏悬浮层窗口 focusable:false，
   * 输入框拿不到键盘焦点，传 false 直接不渲染（P2-24）。
   */
  genPoolSearch?: boolean;
  /**
   * 点击记牌器行：立即展示并固定弹层（再点同一张关闭）。
   * 主窗组卡器行自有点击语义，缺省 false。
   */
  clickToPin?: boolean;
}

interface CardPopController {
  show(cardId: string, anchor: HTMLElement): Promise<void>;
  hide(): void;
  /**
   * 重渲染后维持弹层：同一张牌仍在时重新锚定并跟随新行位置，
   * 已消失才隐藏（对局中状态频繁广播时不再闪烁/秒消）。
   */
  reconcile(): void;
  /** 当前悬停中的 cardId；无悬停为 null */
  activeCardId(): string | null;
  /** 是否已用 Ctrl 固定（移开鼠标仍保持） */
  isPinned(): boolean;
  /** hover 事件委托绑到稳定容器上（重建 innerHTML 不会累积监听器） */
  bindHoverContainer(container: HTMLElement): void;
}

/* ---------- 弹层 DOM 构件（无会话状态；createCardPop 的闭包只留 hover / pin / seq） ---------- */

/** 锚点行上能读到的卡面信息：行内 `.name`/`.gem` 优先，其次 dataset，最后 cardId（R-23） */
function anchorCardMeta(
  anchor: HTMLElement,
  cardId: string,
  retainAnchor: boolean,
): { rowName: string; rowCost: string; premium: number } {
  const src = retainAnchor ? null : anchor;
  return {
    rowName: src?.querySelector('.name')?.textContent || src?.dataset.cardName || cardId,
    rowCost: src?.querySelector('.gem')?.textContent || src?.dataset.cardCost || '?',
    // dataset 回读过 premium 白名单：越界值不进 pq-/qm- className（纵深防御）
    premium: retainAnchor ? 0 : premiumTier(parseInt(anchor.dataset.premium ?? '0', 10) || 0),
  };
}

/**
 * 卡图区（`.pop-art` + `<img>`）与它的回退链（{@link cardArtPopUrls}，IR2-A-15）。
 *
 * 普通卡：card-art:// 磁盘缓存 → HSJSON 普图 → 文字兜底。
 * 品质卡：品质图的 card-art://（宿主品质键只收 Firestone 品质图，没有就 404）→ 普通卡的 card-art://
 * → CDN 直连回退 → 文字兜底。首档恒为缓存协议，手动代理 / 国服镜像 / 磁盘缓存对品质卡同样生效；
 * 落到普图那一档时 `upgradePremiumArt` 据 `plainUrls` 认出来，再改挂官网品质图。
 */
function buildPopArt(opts: {
  cardId: string;
  rowName: string;
  rowCost: string;
  premium: number;
  asyncArt: boolean;
  onLoad: () => void;
}): { art: HTMLElement; img: HTMLImageElement; plainUrls: string[] } {
  const { cardId, rowName, rowCost, premium } = opts;
  const art = document.createElement('div');
  art.className = 'pop-art' + (premium > 0 ? ` pq-${premium}` : '');
  const img = document.createElement('img');
  if (opts.asyncArt) {
    img.decoding = 'async';
    // 卡图异步加载：加载完尺寸才确定，需重新按视口裁剪 + 定位
    img.onload = opts.onLoad;
  }
  const locale = artLocale();
  // 普图那一档（普通卡的缓存协议地址 + HSJSON 普图）：品质卡落到这里说明 Firestone 没有品质图
  const plainUrls = cardArtRenderUrls(locale, cardId, 0);
  img.alt = rowName;
  bindImgSrcFallback(img, cardArtPopUrls(locale, cardId, premium), () => {
    art.innerHTML = '';
    art.append(fallbackText(rowName, rowCost));
  });
  art.append(img);
  return { art, img, plainUrls };
}

/**
 * Firestone 未命中、仍停在普图那一档时，改挂官网品质图（如金色 imageGold）。
 * 官网品质图的地址来自官网接口（`get-card-details`），没有 card-art 键，仍由 WebView 直连（IR2-A-15 余项）。
 */
function upgradePremiumArt(opts: {
  art: HTMLElement;
  img: HTMLImageElement;
  plainUrls: string[];
  premium: number;
  det: CardDetailVM;
  name: string;
  cost: number | string;
}): void {
  const { art, img, premium, det } = opts;
  const officialPremium = det.premiumImage || (premium === 1 ? det.goldImage : undefined);
  const loaded = img.currentSrc || img.src;
  const onPlain = opts.plainUrls.includes(loaded) || loaded.includes('hearthstonejson.com');
  if (premium <= 0 || !officialPremium || !img.isConnected || img.naturalWidth <= 0 || !onPlain) {
    return;
  }
  bindImgSrcFallback(img, [officialPremium, ...opts.plainUrls], () => {
    art.innerHTML = '';
    art.append(fallbackText(opts.name, opts.cost));
  });
}

/** 侧栏区块：「可能的牌」池（悬浮层未知生成）或相关卡，加上动态生成池 */
function buildPopSideBlocks(
  det: CardDetailVM,
  anchor: HTMLElement,
  opts: { usePossible: boolean; genPoolSearch: boolean },
): HTMLElement[] {
  const blocks: HTMLElement[] = [];
  if (opts.usePossible) {
    // 未知生成 / 衍生物：dataset.possibleJson 优先，否则用创建者 related
    let poolCards = det.related;
    const raw = anchor.dataset.possibleJson;
    if (raw) {
      try {
        const parsed: unknown = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0) {
          poolCards = parsed as CardDetailVM['related'];
        }
      } catch {
        /* 损坏的 dataset 回退 related */
      }
    }
    if (poolCards.length > 0) {
      const wrap = document.createElement('div');
      wrap.className = 'pop-related-wrap pop-possible';
      const shown = poolCards.slice(0, POP_REL_MAX);
      wrap.append(...popRelGroup(t('pop.possiblePool'), shown));
      const hidden = poolCards.length - shown.length;
      if (hidden > 0) {
        const more = document.createElement('div');
        more.className = 'pop-rel-more';
        more.textContent = fmt('pop.more', { n: hidden });
        wrap.append(more);
      }
      blocks.push(wrap);
    }
  } else {
    const rel = relatedSection(det);
    if (rel) blocks.push(rel);
  }
  const dyn = dynamicSection(det, opts.genPoolSearch);
  if (dyn) blocks.push(dyn);
  return blocks;
}

/**
 * 悬停 / 点击能唤出弹层的锚点：带卡面身份的行，或**只有**一组「可能的牌」的锚点
 * （对手未知手牌行、贴屏手牌标记的未知胶囊）。后者没有 data-card-id，
 * 此前 `closest('[data-card-id]')` 直接把它们排除在外——池子建好了却没有出口。
 */
export const CARD_POP_ANCHOR_SEL = '[data-card-id],[data-possible-pool]';

/**
 * 纯池子锚点在 `show()` 里的占位身份。`hoverCardId` 参与 popVisible / reconcile 判定，
 * 空串会让弹层「显示着却判定为不可见」；用一个不可能与真实 cardId 相撞的哨兵。
 */
export const POOL_ONLY_CARD_ID = '__pool_only__';

function clearPopRelated(pop: HTMLElement): void {
  pop.querySelector('.pop-side')?.remove();
  pop.querySelectorAll('.pop-related-wrap').forEach((el) => el.remove());
  pop.classList.remove('has-related');
}

function mountPopRelated(pop: HTMLElement, blocks: HTMLElement[]): void {
  if (blocks.length === 0) return;
  const side = document.createElement('div');
  side.className = 'pop-side';
  side.append(...blocks);
  const main = pop.querySelector('.pop-main');
  if (main) pop.insertBefore(side, main);
  else pop.append(side);
  pop.classList.add('has-related');
}

/**
 * 固定态的胶囊与说明句（§6.10）。
 * 胶囊只留 ≤4 字（`i-pin` + 「已固定」），说明句「Ctrl 或点击取消」移进 `.pop-meta`。
 * 文案键不新增：`pop.pinnedHint` 本身就是「已固定 · Ctrl 或点击取消」，按分隔符拆两段。
 */
function applyPinChrome(pop: HTMLElement, pinned: boolean, onUnpin: () => void): void {
  pop.classList.toggle('is-pinned', pinned);
  pop.querySelector('.pop-pin-hint')?.remove();
  pop.querySelector('.pop-pin-note')?.remove();
  if (!pinned) return;
  const [badge, ...rest] = t('pop.pinnedHint').split(' · ');
  const hint = document.createElement('button');
  hint.type = 'button';
  hint.className = 'pop-pin-hint';
  hint.append(svgIcon('i-pin'));
  const label = document.createElement('span');
  label.textContent = badge ?? '';
  hint.append(label);
  setTip(hint, t('pop.pinnedHint'));
  hint.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    onUnpin();
  });
  const host = pop.querySelector('.pop-main') ?? pop;
  host.append(hint);
  if (rest.length > 0) {
    const note = document.createElement('div');
    note.className = 'pop-meta pop-pin-note';
    note.textContent = rest.join(' · ');
    host.append(note);
  }
}

/** 指针几何上仍在弹层矩形内（穿透悬浮层：非白名单区 pointer-events:none 会触发假 mouseleave） */
function pointerInsidePop(pop: HTMLElement, e: MouseEvent): boolean {
  const r = pop.getBoundingClientRect();
  return e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
}

function isEditableTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  const tag = el.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || el.isContentEditable;
}

/**
 * 悬停弹层控制器。
 *
 * 闭包里只留**会话状态**——悬停中的 cardId / 锚点、固定态、Ctrl 边沿、show() 序号、
 * hover 去抖定时器——以及依赖这些状态的事件接线。纯粹「照着数据造 DOM」的部分
 * （卡面信息读取、卡图区与回退链、官网品质图升级、侧栏区块、固定胶囊、命中测试）
 * 都在上面的模块级函数里：它们不碰状态，可以单独读、单独测。
 */
export function createCardPop(cfg: CardPopConfig): CardPopController {
  let hoverTimer: ReturnType<typeof setTimeout> | null = null;
  let hoverCardId: string | null = null;
  let hoverAnchor: HTMLElement | null = null;
  /** 记牌器定位锚点的 cardId（网格内点进衍生牌时与 hoverCardId 可能不同） */
  let anchorCardId: string | null = null;
  let pinned = false;
  /** 配合穿透悬浮层：用鼠标事件上的 ctrlKey 边沿模拟 Ctrl 按下 */
  let prevCtrlKey = false;
  /** show() 请求序号：A→B→A 时迟到的 A#1 详情不得追加到 A#2 的弹层上（R-04） */
  let showSeq = 0;
  const pop = cfg.pop;
  // 文字模式复用同一个宿主与同一套定位/hide 生命周期，不另建弹层。
  registerTextPopHost({ pop, position: cfg.position, hide: () => hide() });

  function syncPinChrome(): void {
    applyPinChrome(pop, pinned, hide);
  }

  function setPinned(next: boolean): void {
    const changed = pinned !== next;
    pinned = next;
    syncPinChrome();
    if (changed) cfg.onPinChange?.(next);
  }

  function popVisible(): boolean {
    return !!hoverCardId && !pop.classList.contains('hidden');
  }

  /** 显示中：未固定则固定；已固定则关闭 */
  function togglePinOrHide(): void {
    if (!popVisible()) return;
    if (pinned) hide();
    else setPinned(true);
  }

  function hide(): void {
    if (hoverTimer) {
      clearTimeout(hoverTimer);
      hoverTimer = null;
    }
    hoverCardId = null;
    hoverAnchor = null;
    anchorCardId = null;
    pinned = false;
    prevCtrlKey = false;
    pop.classList.remove('is-pinned', 'text-mode', 'has-related');
    pop.classList.add('hidden');
    pop.innerHTML = '';
    cfg.onHide?.();
  }

  function reconcile(): void {
    if (!hoverCardId || pop.classList.contains('hidden')) return;
    const key = anchorCardId ?? hoverCardId;
    const row = hoverAnchor && document.contains(hoverAnchor) ? hoverAnchor : cfg.findAnchor(key);
    if (row) {
      hoverAnchor = row;
      cfg.position(row);
    } else {
      hide();
    }
  }

  /**
   * 只有「可能的牌」池、没有卡面身份的锚点。内容全部现成
   * （`dataset.possibleJson`），不发 IPC、不建卡图区，故是同步的。
   * 池子为空（锚点标了 possiblePool 却没给 json）时收起，不留一个空壳弹层。
   */
  function showPoolOnly(anchor: HTMLElement): void {
    const blocks = cfg.possiblePool
      ? buildPopSideBlocks({ related: [] } as unknown as CardDetailVM, anchor, {
          usePossible: true,
          genPoolSearch: cfg.genPoolSearch !== false,
        })
      : [];
    if (blocks.length === 0) {
      hide();
      return;
    }
    hoverCardId = POOL_ONLY_CARD_ID;
    hoverAnchor = anchor;
    anchorCardId = POOL_ONLY_CARD_ID;
    pop.innerHTML = '';
    pop.classList.remove('text-mode', 'has-related');
    pop.classList.remove('hidden');
    mountPopRelated(pop, blocks);
    cfg.position(anchor);
    if (pinned) syncPinChrome();
  }

  async function show(
    cardId: string,
    anchor: HTMLElement,
    opts?: { retainAnchor?: boolean },
  ): Promise<void> {
    const seq = ++showSeq;
    // 纯池子锚点（未知的对手手牌 / 生成牌）：没有卡面身份可查，
    // 空 id 调 get-card-detail 必然落空，直接铺「可能的牌」网格就是全部内容。
    if (!cardId || cardId === POOL_ONLY_CARD_ID) {
      showPoolOnly(anchor);
      return;
    }
    hoverCardId = cardId;
    if (!opts?.retainAnchor) {
      hoverAnchor = anchor;
      anchorCardId = cardId;
    } else if (!hoverAnchor) {
      hoverAnchor = anchor;
      anchorCardId = anchor.dataset.cardId || cardId;
    }
    const { rowName, rowCost, premium } = anchorCardMeta(anchor, cardId, !!opts?.retainAnchor);

    pop.innerHTML = '';
    // 卡牌模式与文字模式共用 #card-pop：进卡牌模式先摘掉文字模式的宽度类（§6.10）
    pop.classList.remove('text-mode', 'has-related');
    const { art, img, plainUrls } = buildPopArt({
      cardId,
      rowName,
      rowCost,
      premium,
      asyncArt: !!cfg.asyncArt,
      onLoad: () => {
        if (hoverCardId === cardId && hoverAnchor && document.contains(hoverAnchor))
          cfg.position(hoverAnchor);
      },
    });
    const main = document.createElement('div');
    main.className = 'pop-main';
    main.append(art);
    pop.append(main);
    pop.classList.remove('hidden');
    if (pinned) syncPinChrome();
    cfg.position(hoverAnchor ?? anchor);

    let det: CardDetailVM;
    try {
      det = await cfg.getCardDetails(cardId, premium);
    } catch {
      // 详情失败：弹层保持「仅卡图」态（卡图已在），不留半成品区块；同步序号避免误判（O-09）
      if (seq === showSeq && hoverCardId === cardId) clearPopRelated(pop);
      return;
    }
    // 迟到的旧请求（同卡 A#1 在 A#2 之后返回）也要丢弃，否则两份区块互相矛盾（R-04）
    if (seq !== showSeq || hoverCardId !== cardId) return;
    cfg.onDetails?.(cardId, det, hoverAnchor ?? anchor);

    const name = det.card?.name ?? rowName;
    const cost = det.card?.cost ?? rowCost;
    img.alt = name;
    upgradePremiumArt({ art, img, plainUrls, premium, det, name, cost });

    clearPopRelated(pop);
    mountPopRelated(
      pop,
      buildPopSideBlocks(det, anchor, {
        usePossible:
          !opts?.retainAnchor && !!cfg.possiblePool && anchor.dataset.possiblePool === '1',
        genPoolSearch: cfg.genPoolSearch !== false,
      }),
    );
    if (cfg.buildMetaLine) {
      // 本地 meta 表现（有数据才显示）
      const host = pop.querySelector('.pop-main') ?? pop;
      host.querySelector('.pop-meta:not(.pop-pin-note)')?.remove();
      const line = cfg.buildMetaLine(cardId);
      if (line) host.append(line);
    }
    // 等待详情期间列表可能已重建：闭包捕获的 anchor 可能已脱离 DOM
    // （reconcile 已换新锚点），优先用最新 hoverAnchor 定位
    if (cfg.hideWhenDetailAnchorLost) {
      if (hoverAnchor && document.contains(hoverAnchor)) cfg.position(hoverAnchor);
      else hide();
    } else {
      cfg.position(hoverAnchor ?? anchor);
    }
    // show 会重建 innerHTML：固定态需补回提示条
    if (pinned) syncPinChrome();
  }

  function shouldKeepOnLeave(to: HTMLElement | null, ev: MouseEvent): boolean {
    if (pinned) return true;
    // 按住 Ctrl 移开：固定后继续查看
    if (ev.ctrlKey && popVisible()) {
      setPinned(true);
      return true;
    }
    if (to?.closest?.(CARD_POP_ANCHOR_SEL)) return true;
    if (to?.closest?.(cfg.popSelector)) return true;
    return false;
  }

  pop.addEventListener('click', (e) => {
    const cell = (e.target as HTMLElement).closest('.pop-rel-card') as HTMLElement | null;
    if (!cell || !pop.contains(cell)) return;
    e.preventDefault();
    e.stopPropagation();
    const nextId = cell.dataset.cardId;
    if (!nextId || nextId === hoverCardId) return;
    const row = hoverAnchor;
    if (!row || !document.contains(row)) return;
    void show(nextId, row, { retainAnchor: true }).then(() => {
      if (hoverCardId === nextId) setPinned(true);
    });
  });
  if (cfg.asyncArt) {
    pop.addEventListener(
      'load',
      (e) => {
        if (!(e.target instanceof HTMLImageElement)) return;
        if (!e.target.closest('.pop-rel-card')) return;
        if (hoverCardId && hoverAnchor && document.contains(hoverAnchor)) cfg.position(hoverAnchor);
      },
      true,
    );
  }

  // 弹层 mouseleave：移回带 cardId 的行时由对方 mouseover 接管
  pop.addEventListener('mouseleave', (e) => {
    const to = e.relatedTarget as HTMLElement | null;
    if (cfg.guardPopLeave && to?.closest?.(cfg.popSelector)) return;
    // 悬浮层：从搜索框/费用 chip 移到弹层内非白名单区时落点穿透到弹层外，但指针并未离开弹层（O-10）
    if (cfg.guardPopLeave && pointerInsidePop(pop, e)) return;
    if (shouldKeepOnLeave(to, e)) return;
    hide();
  });

  // 主窗可聚焦：Ctrl 键直接切换固定/关闭
  window.addEventListener('keydown', (e) => {
    if (e.key !== 'Control' || e.repeat || isEditableTarget(e.target)) return;
    prevCtrlKey = true;
    togglePinOrHide();
  });
  window.addEventListener('keyup', (e) => {
    if (e.key === 'Control') prevCtrlKey = false;
  });
  // 悬浮层 focusable:false，用穿透鼠标事件上的 ctrlKey 上升沿模拟按 Ctrl；
  // 主窗 keydown 已覆盖，传 mouseCtrlPin:false 不注册这个 document 级每帧回调（R-13）
  if (cfg.mouseCtrlPin !== false) {
    document.addEventListener(
      'mousemove',
      (e) => {
        if (e.ctrlKey && !prevCtrlKey) togglePinOrHide();
        prevCtrlKey = e.ctrlKey;
      },
      { passive: true },
    );
  }

  function bindHoverContainer(container: HTMLElement): void {
    container.addEventListener('mouseover', (e) => {
      const row = (e.target as HTMLElement).closest(CARD_POP_ANCHOR_SEL) as HTMLElement | null;
      if (!row || !container.contains(row)) return;
      const from = e.relatedTarget as HTMLElement | null;
      if (from && row.contains(from)) return;
      // 未知牌只有池子：走 show() 的纯池子分支（cardId 为空）
      const cardId = row.dataset.cardId ?? '';
      if (hoverTimer) clearTimeout(hoverTimer);
      hoverTimer = setTimeout(() => {
        show(cardId, row).catch(() => {
          // 卡图/定位阶段抛错：收起弹层而不是停在半成品态（O-09）
          if (hoverCardId === cardId) hide();
        });
      }, 250);
    });
    container.addEventListener('mouseout', (e) => {
      const row = (e.target as HTMLElement).closest(CARD_POP_ANCHOR_SEL) as HTMLElement | null;
      if (!row || !container.contains(row)) return;
      const to = e.relatedTarget as HTMLElement | null;
      if (to && row.contains(to)) return;
      if (hoverTimer) {
        clearTimeout(hoverTimer);
        hoverTimer = null;
      }
      if (shouldKeepOnLeave(to, e)) return;
      hide();
    });
    // 键盘聚焦（UI-17）：Tab 到一张可聚焦的卡牌行（组卡器结果按钮、tabindex 行）时同样出大图，
    // 焦点离开且未固定时收起。鼠标按下也会引发 focusin——那条路 mouseover / clickToPin 已经
    // 管了，按下后紧跟的那次 focusin 不接管，免得和点击固定打架。
    let pointerFocus = false;
    container.addEventListener(
      'pointerdown',
      () => {
        pointerFocus = true;
      },
      true,
    );
    // 标记只由下一次 focusin 消费；按下落在不可聚焦处时，下一次按键（Tab）把它作废，
    // 免得键盘聚焦被一次无关的点击吞掉
    document.addEventListener(
      'keydown',
      () => {
        pointerFocus = false;
      },
      true,
    );
    container.addEventListener('focusin', (e) => {
      if (pointerFocus) {
        pointerFocus = false;
        return;
      }
      const row = (e.target as HTMLElement).closest(CARD_POP_ANCHOR_SEL) as HTMLElement | null;
      if (!row || !container.contains(row)) return;
      const cardId = row.dataset.cardId ?? '';
      if (hoverTimer) {
        clearTimeout(hoverTimer);
        hoverTimer = null;
      }
      show(cardId, row).catch(() => {
        if (hoverCardId === cardId) hide();
      });
    });
    container.addEventListener('focusout', (e) => {
      const row = (e.target as HTMLElement).closest(CARD_POP_ANCHOR_SEL) as HTMLElement | null;
      if (!row || !container.contains(row)) return;
      const to = e.relatedTarget as HTMLElement | null;
      if (to && (row.contains(to) || to.closest?.(cfg.popSelector))) return;
      if (pinned) return;
      hide();
    });
    // scroll 不冒泡：用捕获阶段同时覆盖 .table-scroll / .match-timeline-list 等内层滚动容器；
    // 未固定收起，已固定则跟随锚点重定位，不再与锚点脱节（R-17）
    container.addEventListener(
      'scroll',
      () => {
        if (!pinned) hide();
        else reconcile();
      },
      { passive: true, capture: true },
    );
    if (cfg.clickToPin) {
      container.addEventListener('click', (e) => {
        const row = (e.target as HTMLElement).closest(CARD_POP_ANCHOR_SEL) as HTMLElement | null;
        if (!row || !container.contains(row)) return;
        e.stopPropagation();
        const cardId = row.dataset.cardId || POOL_ONLY_CARD_ID;
        if (hoverTimer) {
          clearTimeout(hoverTimer);
          hoverTimer = null;
        }
        if (hoverCardId === cardId && pinned && popVisible()) {
          hide();
          return;
        }
        void show(cardId, row).then(() => {
          if (hoverCardId === cardId) setPinned(true);
        });
      });
    }
  }

  return {
    show,
    hide,
    reconcile,
    activeCardId: () => hoverCardId,
    isPinned: () => pinned,
    bindHoverContainer,
  };
}
