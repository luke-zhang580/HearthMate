/**
 * 悬浮层定位 / 缩放 / 拖拽 / 鼠标穿透。
 */
import { currentState as liveState } from './shared/context.js';
import { hideTip, showTipAtPoint } from './ui/tip.js';
import { svgIcon } from './shared/dom.js';
import {
  bodyZoomFit,
  bodyZoomNeedsFix,
  bodyZoomRefit,
  clampOverlayPanelPos,
  measureVisibleSpan,
  migrateOverlayPixelPos,
  nextIgnoreSend,
  overlayAnchorFromPixel,
  overlayDragPos,
  overlayEffectiveScale,
  overlayPanelAutoMaxHeight,
  overlayPanelFixedHeight,
  overlayPanelWidth,
  overlayPanelZoomKey,
  overlayResizeWidth,
  resolveOverlayPanelPos,
  OVERLAY_IGNORE_CLOSEST_SEL,
  type IgnoreSendMemo,
  type OverlayAnchorMode,
} from '../../shared/overlay.js';
import type {
  OverlayPixelPos,
  OverlayPixelPosKey,
  OverlayRatioPos,
  OverlayRatioPosKey,
} from '../../shared/contract/index.js';

/** 可拖拽位置键：像素键与比例键在类型层分开（O-12），commitDrag 按键类型产出对应量纲 */
type DragPosKey = OverlayPixelPosKey | OverlayRatioPosKey;

interface OverlayFrameHost {
  soloPanel: string | null;
  api: OverlayApi;
  deckPanel: HTMLElement;
  oppPanel: HTMLElement;
  fitBodyZoom?(panel: HTMLElement, explicitH: boolean): void;
}

let ui: OverlayFrameHost;
/** 穿透状态去重记忆：clickThroughLocked 翻转时上次已发值失效（O-22） */
let ignoreMemo: IgnoreSendMemo = { lastSent: null, lastLocked: null };
/** 最近一次指针位置：解锁时据此立刻重算穿透，不等下一次移动 */
let lastPointer: { x: number; y: number } | null = null;
const RATIO_POS_KEYS: ReadonlySet<DragPosKey> = new Set<OverlayRatioPosKey>([
  'overlayPosStreamerMask',
  'overlayPosStreamerMaskBg',
]);
function isRatioPosKey(key: DragPosKey): key is OverlayRatioPosKey {
  return RATIO_POS_KEYS.has(key);
}
let drag: {
  el: HTMLElement;
  key: DragPosKey;
  /** 提交时记哪种锚点（D-7）：列表面板贴边、舞台类相对居中缺省 */
  anchor: OverlayAnchorMode;
  dx: number;
  dy: number;
  /** 按下点：位移不到 {@link DRAG_THRESHOLD_PX} 算单击，不挪面板、不提交（IR2-F-14） */
  startX: number;
  startY: number;
  moved: boolean;
  pointerId?: number;
  captureEl?: HTMLElement;
} | null = null;

/**
 * 拖拽门槛（IR2-F-14）：按下后任一轴位移 ≥3px 才算拖。此前标题栏上零位移的单击也走完整提交，
 * 把「用缺省」的 `{x:-1,y:-1}` 改写成当前像素 + 锚点并落盘，面板从此不再跟随缺省落位算法。
 */
export const DRAG_THRESHOLD_PX = 3;
/** 拉伸提交时一并重记位置的键（D-7）：贴右的面板拉宽后左缘不动，右缘锚点跟着更新 */
const SIZE_POS_KEY: Record<'overlaySizeDeck' | 'overlaySizeOpp', OverlayPixelPosKey> = {
  overlaySizeDeck: 'overlayPosDeck',
  overlaySizeOpp: 'overlayPosOpp',
};
/**
 * 本会话已迁移（或已被用户拖过）的像素位置键（D-7）：旧版绝对像素 → 锚边 + 比例每键至多回写
 * 一次；拖拽提交也记在这里，免得回显到达前的那一帧拿旧 state 把刚拖好的位置盖回去。
 */
const migratedPosKeys = new Set<OverlayPixelPosKey>();
let resize: {
  el: HTMLElement;
  key: 'overlaySizeDeck' | 'overlaySizeOpp';
  startX: number;
  startY: number;
  startW: number;
  startH: number;
  hTouched: boolean;
  fixedH: boolean;
  pointerId?: number;
  captureEl?: HTMLElement;
} | null = null;
const lastZoomKey = { deck: '', opp: '' };
const zoomDirty = new Set<HTMLElement>();
let zoomRaf = 0;

export function initOverlayFrame(h: OverlayFrameHost): void {
  ui = h;
  bindOverlayPointerChrome();
}

/**
 * 这块节点正被指针拖着 / 拉着（UI-04）。每帧 render 都会按设置值重写位置与尺寸，
 * 而设置值要等 pointerup 提交、主进程回显之后才更新——拖动中照写就会把面板一帧一帧
 * 拽回旧位置（一跳一跳），所以拖动 / 缩放中的那块节点整帧不碰。
 */
export function isPointerHeld(el: Element | null | undefined): boolean {
  return !!el && (drag?.el === el || resize?.el === el);
}

/**
 * 已提交、尚未回显的位置 / 尺寸（UI-04）。
 *
 * pointerup 时 setSetting 是异步的：松手后的头几帧 state 里还是旧值，照旧值落位就会
 * 「松手闪回」一下再跳到新位置。提交值记在这里，直到 state 回显出同值（或超时——
 * 主进程可能拒写 / 夹取，不能让本地值永远压着设置）才让位。
 */
interface PendingGeom<T> {
  value: T;
  at: number;
}
/** 回显等待上限：超过即认为主进程没照写（拒写 / 夹取），回到设置值 */
export const PENDING_ECHO_TIMEOUT_MS = 1500;
const pendingPos = new WeakMap<Element, PendingGeom<{ x: number; y: number }>>();
const pendingSize = new WeakMap<Element, PendingGeom<{ w: number; h: number }>>();

function samePoint(a: { x: number; y: number }, b: { x: number; y: number }): boolean {
  // 比例坐标（0–1）落盘后可能有浮点抖动，1e-6 以内算同值；像素坐标是整数，不受影响
  return Math.abs(a.x - b.x) < 1e-6 && Math.abs(a.y - b.y) < 1e-6;
}

/**
 * 取本帧该用的位置：有未回显的提交值且 state 还没追上 → 用提交值；
 * state 已回显同值或已超时 → 清掉记忆，用 state。
 */
export function resolvePendingPos<T extends { x: number; y: number }>(
  el: Element,
  saved: T | undefined,
): T | undefined {
  const p = pendingPos.get(el);
  if (!p) return saved;
  if ((saved && samePoint(saved, p.value)) || Date.now() - p.at > PENDING_ECHO_TIMEOUT_MS) {
    pendingPos.delete(el);
    return saved;
  }
  return { ...saved, ...p.value } as T;
}

function resolvePendingSize(
  el: Element,
  saved: { w: number; h: number },
): { w: number; h: number } {
  const p = pendingSize.get(el);
  if (!p) return saved;
  if (
    (saved.w === p.value.w && saved.h === p.value.h) ||
    Date.now() - p.at > PENDING_ECHO_TIMEOUT_MS
  ) {
    pendingSize.delete(el);
    return saved;
  }
  return p.value;
}

/**
 * 面板落位。`width` 是屏上的实际宽（设置宽 × 实际缩放），带锚点的位置按它折算（D-7）；
 * 不传时按上一帧的 offsetWidth × 缩放估（测试与旧调用点）。
 */
export function positionPanel(
  panel: HTMLElement,
  pos: OverlayPixelPos,
  defX: number,
  defY: number,
  width?: number,
): OverlayPixelPos | null {
  // 独立窗口单面板：由窗口本身定位，禁用绝对定位
  if (ui.soloPanel) return null;
  // 拖动 / 缩放中：位置归指针管，本帧不回写（UI-04）
  if (isPointerHeld(panel)) return { x: panel.offsetLeft, y: panel.offsetTop };
  const want = resolvePendingPos(panel, pos) ?? pos;
  // 拉伸刚提交、尺寸还没回显：按提交的宽折算锚点（D-7）——调用方按 state 里的旧宽算的 width，
  // 贴右的面板这几帧会整块错开 Δw
  const pendingW = pendingSize.get(panel)?.value.w;
  const w =
    pendingW !== undefined
      ? overlayPanelWidth(pendingW) * panelScale()
      : (width ?? panel.offsetWidth * panelScale());
  const px = resolveOverlayPanelPos(want, w, innerWidth, innerHeight);
  const { x, y } = clampOverlayPanelPos(px, defX, defY, innerWidth, innerHeight);
  panel.style.left = `${x}px`;
  panel.style.top = `${y}px`;
  return { x, y };
}

/** 面板实际缩放（UI-06：自动基准 × 用户倍率，单源 shared/overlay.overlayEffectiveScale） */
function panelScale(): number {
  return overlayEffectiveScale(liveState()?.settings.overlayScale, innerHeight);
}

/**
 * 宽默认 280；固定高夹进视口；自动高度按上缘与缩放写上限
 * （单源：shared/overlay.overlayPanelWidth / overlayPanelFixedHeight / overlayPanelAutoMaxHeight）
 */
export function applySize(panel: HTMLElement, saved: { w: number; h: number }, top?: number): void {
  // 拉伸中：宽高归指针管（UI-04）
  if (isPointerHeld(panel)) return;
  const size = resolvePendingSize(panel, saved);
  const w = overlayPanelWidth(size.w);
  panel.style.width = `${w}px`;
  const scale = panelScale();
  const y = top ?? panel.offsetTop;
  // h>0：面板整体固定高（内容随之缩放）；h<=0：自动高度（随内容）
  if (size.h > 0) {
    panel.style.height = `${overlayPanelFixedHeight(size.h, y, innerHeight, scale)}px`;
    panel.style.maxHeight = 'none';
  } else {
    panel.style.height = '';
    // IR-F-08：CSS 的 82vh / 缩放只管「不超过八成屏高」，拖低之后底栏照样掉出屏外——按上缘折算
    applyAutoMaxHeight(panel, y, scale);
  }
}

/** 自动高度面板的上限（IR-F-08）：战棋面板不走 applySize，由 layoutPanels 直接调 */
export function applyAutoMaxHeight(panel: HTMLElement, top: number, scale: number): void {
  panel.style.maxHeight = `${overlayPanelAutoMaxHeight(top, innerHeight, scale)}px`;
}

/**
 * 内容区自然高度（可见子元素跨度 + 上下内边距，IR2-F-06）。scrollHeight 不会小于容器高，不能用于
 * 「内容比面板矮」的场景。旧量法取 DOM 首尾子元素：`display:none` 的末尾空宿主（墓地 / 持续物）
 * offsetTop / offsetHeight 都是 0，开局自然高被量成 ≈8px；CSS `order` 又让 DOM 首尾不是视觉首尾。
 * 判据单源：shared/overlay.measureVisibleSpan。
 */
export function measureContentH(body: HTMLElement): number {
  const items: { top: number; height: number; visible: boolean }[] = [];
  for (const child of body.children) {
    const el = child as HTMLElement;
    items.push({
      top: el.offsetTop,
      height: el.offsetHeight,
      visible: getComputedStyle(el).display !== 'none',
    });
  }
  if (!items.length) return 0;
  const cs = getComputedStyle(body);
  const pad = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
  return measureVisibleSpan(items, pad);
}

/**
 * 固定高度面板：先全部写 zoom=1，再全部读自然高，再全部写目标 zoom，再校正。
 * 多面板同一帧内不交错读写，避免多次强制同步布局。
 * 只缩不放（IR2-F-06）：装得下就 1，缩到 0.7 也装不下就不缩、滚动（shared/overlay.bodyZoomFit）。
 */
export function fitBodiesZoom(jobs: { panel: HTMLElement; explicitH: boolean }[]): void {
  const active: { panel: HTMLElement; body: HTMLElement }[] = [];
  for (const j of jobs) {
    const body = j.panel.querySelector('.panel-body') as HTMLElement | null;
    if (!body) continue;
    if (!j.explicitH) {
      j.panel.style.removeProperty('--body-zoom');
      continue;
    }
    active.push({ panel: j.panel, body });
  }
  if (active.length === 0) return;

  for (const a of active) a.panel.style.setProperty('--body-zoom', '1');

  const measured = active.map((a) => ({
    panel: a.panel,
    body: a.body,
    natural: measureContentH(a.body),
    avail: a.body.clientHeight,
  }));

  const second: { panel: HTMLElement; body: HTMLElement; z: number; avail: number }[] = [];
  for (const m of measured) {
    const z = bodyZoomFit(m.avail, m.natural);
    // 不缩（装得下 / 缩到下限也装不下）：摘掉变量，CSS 回到 1，不做二次校正
    if (z >= 1) {
      m.panel.style.removeProperty('--body-zoom');
      continue;
    }
    m.panel.style.setProperty('--body-zoom', z.toFixed(3));
    second.push({ panel: m.panel, body: m.body, z, avail: m.avail });
  }

  const fixes: { panel: HTMLElement; z: number }[] = [];
  for (const m of second) {
    const now = measureContentH(m.body);
    // 偏差 > 2px 才二次校正（单源：shared/overlay.bodyZoomNeedsFix）；校正后仍只缩不放
    if (bodyZoomNeedsFix(now, m.avail)) {
      fixes.push({ panel: m.panel, z: bodyZoomRefit(m.z, m.avail, now) });
    }
  }
  for (const f of fixes) f.panel.style.setProperty('--body-zoom', f.z.toFixed(3));
}

function fitBodyZoom(panel: HTMLElement, explicitH: boolean): void {
  fitBodiesZoom([{ panel, explicitH }]);
}

/** 单源：shared/overlay.overlayPanelZoomKey */
function panelZoomKey(panel: HTMLElement, explicitH: boolean): string {
  const s = liveState()?.settings;
  return overlayPanelZoomKey({
    explicitH,
    fontScale: s?.overlayFontScale ?? 1,
    overlayScale: panelScale(),
    width: panel.style.width,
    height: panel.style.height,
    innerW: innerWidth,
    innerH: innerHeight,
  });
}

export function enqueueZoom(
  panel: HTMLElement,
  key: 'deck' | 'opp',
  dirty: boolean,
  explicitH: boolean,
  jobs: { panel: HTMLElement; explicitH: boolean }[],
): void {
  if (panel.classList.contains('hidden')) return;
  const zk = panelZoomKey(panel, explicitH);
  if (!dirty && zk === lastZoomKey[key]) return;
  lastZoomKey[key] = zk;
  if (!jobs.some((j) => j.panel === panel)) jobs.push({ panel, explicitH });
}

/** 卡图异步 load 后合并到下一帧再测缩放（load 不冒泡，用捕获） */
function scheduleFitFromLoad(panel: HTMLElement): void {
  if (panel.classList.contains('hidden')) return;
  zoomDirty.add(panel);
  if (zoomRaf) return;
  zoomRaf = requestAnimationFrame(() => {
    zoomRaf = 0;
    const s = liveState()?.settings;
    const jobs: { panel: HTMLElement; explicitH: boolean }[] = [];
    for (const p of zoomDirty) {
      const explicitH =
        ui.soloPanel === 'deck' || ui.soloPanel === 'opp'
          ? true
          : p === ui.deckPanel
            ? (s?.overlaySizeDeck.h ?? 0) > 0
            : p === ui.oppPanel
              ? (s?.overlaySizeOpp.h ?? 0) > 0
              : false;
      jobs.push({ panel: p, explicitH });
    }
    zoomDirty.clear();
    fitBodiesZoom(jobs);
  });
}

export function bindBodyLoadRefit(panel: HTMLElement): void {
  panel.addEventListener(
    'load',
    (e) => {
      if (!(e.target instanceof HTMLImageElement)) return;
      scheduleFitFromLoad(panel);
    },
    true,
  );
}

/* ---------- 拖拽 / 拉伸 / 鼠标穿透 ---------- */
function setIgnore(ignore: boolean): void {
  // 独立窗口不走鼠标穿透
  if (ui.soloPanel) return;
  const locked = !!liveState()?.settings.clickThroughLocked;
  const next = nextIgnoreSend(ignoreMemo, locked, ignore);
  ignoreMemo = next.memo;
  if (!next.send) return;
  void ui.api.overlaySetIgnore(next.value);
}

/**
 * 每帧由 renderOverlayFrame 调用：穿透锁翻转时立刻按锁定值重发一次，
 * 不等下一次鼠标移动才自愈（锁上 → 立即穿透；解锁 → 记忆作废，按最后的指针位置重算）。
 *
 * IR-F-01：首帧（`lastLocked === null`）与「解锁时指针不在窗内」同样**必须发一次**。
 * Tauri 宿主按上报的可交互矩形做命中测试、矩形为空一律穿透，而矩形上报器（tauri/api.ts）
 * 在第一次 `overlaySetIgnore` 时才开始观察 DOM；穿透态下 webview 又收不到指针事件——
 * 未锁定冷启动若只等指针事件，就永远等不来，整个会话面板点不到、拖不动。没有指针位置可算时
 * 报 `ignore = true`（不知道指针在哪就当没压在面板上），真正的命中交给宿主按矩形判。
 */
export function syncClickThroughLock(locked: boolean): void {
  if (ui.soloPanel) return;
  if (ignoreMemo.lastLocked === locked) return;
  if (locked) {
    setIgnore(true);
    return;
  }
  ignoreMemo = { lastSent: null, lastLocked: locked };
  if (lastPointer) updateIgnoreAt(lastPointer.x, lastPointer.y);
  else setIgnore(true);
}

/** 以指针捕获开始拖拽：指针移出窗口仍持续收到 move/up，不会卡在拖拽态 */
function startDrag(
  panel: HTMLElement,
  key: DragPosKey,
  captureEl: HTMLElement,
  e: PointerEvent,
  anchor: OverlayAnchorMode,
): void {
  try {
    captureEl.setPointerCapture(e.pointerId);
  } catch {
    // 指针已失效等场景：退化为无捕获拖拽，仍有 buttons 自愈兜底
  }
  // 拖动中画出避让区（UX-1，CSS html[data-dragging]）：校准就发生在这一刻
  document.documentElement.dataset.dragging = 'true';
  drag = {
    el: panel,
    key,
    anchor,
    dx: e.clientX - panel.offsetLeft,
    dy: e.clientY - panel.offsetTop,
    startX: e.clientX,
    startY: e.clientY,
    moved: false,
    pointerId: e.pointerId,
    captureEl,
  };
}

/**
 * 锁定穿透态（D-8 / D-12，WP-3A）：不开始拖拽与拉伸。
 *
 * 锁定时指针只有在「按住 Alt 临时交互」时才落得到面板上，那是用来看说明、滚列表的；
 * 落位校准在解锁态做（拖柄此时也已淡出、不上报命中矩形），一次 Alt+点击不该把面板拽走。
 */
function pointerOpsLocked(): boolean {
  return !!liveState()?.settings.clickThroughLocked;
}

/**
 * 绑定拖拽。`anchor` 决定提交时记哪种锚点（D-7）：缺省按「有没有专属手柄」判——三类舞台
 * （三选一 / 留牌 / 手牌标记）都用左上角专属手柄、内容相对客户区居中，记 `center`；
 * 列表面板用标题栏拖、贴屏边，记 `edge`。比例键（主播遮罩）照旧存 0–1 屏幕比例，不看它。
 */
export function bindDrag(
  panel: HTMLElement,
  key: DragPosKey,
  handle?: HTMLElement,
  anchor: OverlayAnchorMode = handle ? 'center' : 'edge',
): void {
  // 独立窗口用标题栏拖动窗口本身（-webkit-app-region），禁用面板绝对拖拽
  if (ui.soloPanel) return;
  // 默认用标题栏作把手；显式传入 handle（如手牌标记条的专属手柄）时只有手柄可拖
  const header = handle ?? (panel.querySelector('.panel-header') as HTMLElement) ?? panel;
  header.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || pointerOpsLocked()) return;
    e.preventDefault();
    startDrag(panel, key, header, e, anchor);
  });
}

export function bindResize(panel: HTMLElement, key: 'overlaySizeDeck' | 'overlaySizeOpp'): void {
  // §6.1 槽⑧：HTML 里已有常驻 `.resize-grip`（内含 i-resize），复用它作把手；
  // 旧 HTML / 独立面板窗缺节点时退回原来的「运行期造一个」路径。
  const existing = panel.querySelector<HTMLElement>(':scope > .resize-grip');
  const grip = existing ?? document.createElement('div');
  if (!existing) {
    grip.className = 'resize-grip';
    grip.setAttribute('aria-hidden', 'true');
    grip.append(svgIcon('i-resize', 'ic xs'));
  }
  grip.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || pointerOpsLocked()) return;
    e.preventDefault();
    e.stopPropagation();
    try {
      grip.setPointerCapture(e.pointerId);
    } catch {
      // 同 startDrag：捕获失败仍可拖，靠自愈兜底
    }
    document.documentElement.dataset.dragging = 'true';
    resize = {
      el: panel,
      key,
      startX: e.clientX,
      startY: e.clientY,
      startW: panel.offsetWidth,
      startH: panel.offsetHeight,
      hTouched: false,
      fixedH: panel.style.height !== '',
      pointerId: e.pointerId,
      captureEl: grip,
    };
  });
  if (!existing) panel.append(grip);
}

function releaseCapture(pointerId?: number, captureEl?: HTMLElement): void {
  if (pointerId == null || !captureEl) return;
  try {
    captureEl.releasePointerCapture(pointerId);
  } catch {
    // 指针已由浏览器自动释放
  }
}

/**
 * 元素此刻位置的「像素 + 锚点」（D-7）。像素照写给旧构建（R2 双向），锚点给本版落位。
 * `width` 是屏上实际宽：面板 = offsetWidth × 实际缩放；舞台不缩放，就是自身宽。
 */
function anchoredPos(el: HTMLElement, mode: OverlayAnchorMode, width?: number): OverlayPixelPos {
  const px = { x: el.offsetLeft, y: el.offsetTop };
  const w = width ?? (mode === 'center' ? el.offsetWidth : el.offsetWidth * panelScale());
  return { ...px, anchor: overlayAnchorFromPixel(px, w, innerWidth, innerHeight, mode) };
}

/** 提交拖拽（保存位置）。pointerup / blur / 丢失 up 的自愈路径统一走这里，幂等 */
function commitDrag(): void {
  if (!drag) return;
  const { el, key, anchor, pointerId, captureEl, moved } = drag;
  drag = null;
  releaseCapture(pointerId, captureEl);
  // 单击（位移不到门槛）：面板没挪过，什么都不写（IR2-F-14）
  if (!moved) return;
  // 主播遮罩按屏幕比例（0–1）记忆，分辨率无关；其余面板沿用像素坐标（量纲由类型区分，O-12）
  if (isRatioPosKey(key)) {
    const ratio: OverlayRatioPos = {
      x: Math.max(0, Math.min(1, el.offsetLeft / Math.max(1, innerWidth))),
      y: Math.max(0, Math.min(1, el.offsetTop / Math.max(1, innerHeight))),
    };
    pendingPos.set(el, { value: ratio, at: Date.now() });
    void ui.api.setSetting({ [key]: ratio } as Partial<AppSettings>);
    return;
  }
  // 像素位置键：像素 + 锚边比例一起写（D-7）；拖过的键不再参与旧像素迁移
  const pos = anchoredPos(el, anchor);
  migratedPosKeys.add(key);
  pendingPos.set(el, { value: pos, at: Date.now() });
  void ui.api.setSetting({ [key]: pos } as Partial<AppSettings>);
}

/** 提交拉伸（保存尺寸），与 commitDrag 同为统一出口 */
function commitResize(): void {
  if (!resize) return;
  const { el, key, hTouched, pointerId, captureEl } = resize;
  resize = null;
  releaseCapture(pointerId, captureEl);
  const w = overlayResizeWidth(el.offsetWidth, 0);
  const prev =
    key === 'overlaySizeDeck'
      ? liveState()?.settings.overlaySizeDeck
      : liveState()?.settings.overlaySizeOpp;
  const h = hTouched ? Math.max(160, el.offsetHeight) : (prev?.h ?? -1);
  // 位置按新宽重记锚点（D-7）：贴右的面板拉宽后若只改宽不改锚点，下一帧右缘回到旧锚点、
  // 整块往左一跳；现在松手时左缘在哪就记在哪
  const posKey = SIZE_POS_KEY[key];
  const pos = anchoredPos(el, 'edge', w * panelScale());
  migratedPosKeys.add(posKey);
  pendingSize.set(el, { value: { w, h }, at: Date.now() });
  pendingPos.set(el, { value: pos, at: Date.now() });
  void ui.api.setSetting({ [key]: { w, h }, [posKey]: pos } as Partial<AppSettings>);
}

/** 一条旧像素位置迁移任务（D-7）：键、它落位的元素、屏上实际宽、锚点口径 */
export interface LegacyPosJob {
  key: OverlayPixelPosKey;
  el: HTMLElement | null;
  width: number;
  mode: OverlayAnchorMode;
}

/**
 * 旧版绝对像素位置 → 锚边 + 比例的一次性迁移（D-7；判定在 shared/overlay.migrateOverlayPixelPos）。
 *
 * 调用方只在客户区可信时调（对局中 / 预览中、尺寸像样）：旧值按当前客户区解读。每键每会话至多
 * 回写一次；正被拖着 / 刚提交还没回显的元素跳过（那一帧的 state 还是旧的）。回写的对象里原
 * `x` / `y` 照留，回退到旧构建照旧按像素落位（R2 双向）。
 */
export function migrateLegacyPositions(s: AppSettings, jobs: readonly LegacyPosJob[]): void {
  if (ui.soloPanel) return;
  const patch: Partial<Record<OverlayPixelPosKey, OverlayPixelPos>> = {};
  for (const job of jobs) {
    if (migratedPosKeys.has(job.key)) continue;
    if (job.el && (isPointerHeld(job.el) || pendingPos.has(job.el))) continue;
    const next = migrateOverlayPixelPos(s[job.key], job.width, innerWidth, innerHeight, job.mode);
    if (!next) continue;
    migratedPosKeys.add(job.key);
    patch[job.key] = next;
  }
  if (Object.keys(patch).length) void ui.api.setSetting(patch as Partial<AppSettings>);
}

function commitPointerOps(): void {
  commitDrag();
  commitResize();
  // 拖动 / 拉伸收尾：避让区跟着收起（幂等，没在拖也照删）
  delete document.documentElement.dataset.dragging;
}

function updateIgnoreAt(x: number, y: number): void {
  lastPointer = { x, y };
  const el = document.elementFromPoint(x, y);
  setIgnore(!el?.closest(OVERLAY_IGNORE_CLOSEST_SEL));
}

/**
 * 锁定穿透态的「按住 Alt 看解释」（docs/12 §4.3：锁定后计数器解释 / 奥秘触发说明 /
 * 云端样本量完全不可见）。
 *
 * Tauri 宿主（D-12，WP-3A）：锁定时窗口整体穿透、webview 收不到任何鼠标事件；宿主轮询在
 * 按住 Alt 且光标压在面板矩形上时临时取消穿透，这里才收得到 mousemove。事件委托那条路
 * 要等 350ms，按住 Alt 就是「我现在就要看」，所以按坐标立即命中带 data-tip 的节点。
 * 松开 Alt 后宿主推 `overlay-peek: false`，由 overlay.ts 收起（那时这里已收不到事件）。
 * 未锁定时不接管：那时 hover 本来就能用，多一条路只会打架。
 */
function updateAltTip(altKey: boolean, x: number, y: number): void {
  if (ui.soloPanel) return;
  if (!liveState()?.settings.clickThroughLocked) return;
  if (altKey) showTipAtPoint(x, y);
  else hideTip();
}

function bindOverlayPointerChrome(): void {
  document.addEventListener('pointermove', (e) => {
    if (drag || resize) {
      // 左键已松开却仍处于拖拽态（如出窗时丢了 up 事件）：就地提交，面板不再黏住指针
      if ((e.buttons & 1) === 0) {
        commitPointerOps();
        return;
      }
    }
    if (drag) {
      if (!drag.moved) {
        const far =
          Math.abs(e.clientX - drag.startX) >= DRAG_THRESHOLD_PX ||
          Math.abs(e.clientY - drag.startY) >= DRAG_THRESHOLD_PX;
        // 门槛以内不挪面板：单击不抖、也不留 1–2px 的偏移等下一帧才被设置值拽回
        if (!far) return;
        drag.moved = true;
      }
      const { x, y } = overlayDragPos(
        e.clientX,
        e.clientY,
        drag.dx,
        drag.dy,
        innerWidth,
        innerHeight,
      );
      drag.el.style.left = `${x}px`;
      drag.el.style.top = `${y}px`;
      return;
    }
    if (resize) {
      const scale = panelScale();
      const dw = (e.clientX - resize.startX) / scale;
      const dh = (e.clientY - resize.startY) / scale;
      const w = overlayResizeWidth(resize.startW, dw);
      resize.el.style.width = `${w}px`;
      if (Math.abs(dh) >= 3) resize.hTouched = true;
      if (resize.hTouched) {
        const maxH = (innerHeight - resize.el.offsetTop) / scale;
        const h = Math.max(160, Math.min(resize.startH + dh, maxH));
        resize.el.style.height = `${h}px`;
        resize.el.style.maxHeight = 'none';
      }
      // 固定高度下拖拽时实时缩放内容，跟手
      if (resize.hTouched || resize.fixedH) fitBodyZoom(resize.el, true);
      return;
    }
    updateIgnoreAt(e.clientX, e.clientY);
    updateAltTip(e.altKey, e.clientX, e.clientY);
  });

  // 兜底：仅收到转发 mouse-move 的穿透场景下，穿透开关仍能切换（setIgnore 幂等去重）
  document.addEventListener('mousemove', (e) => {
    if (drag || resize) return;
    updateIgnoreAt(e.clientX, e.clientY);
    updateAltTip(e.altKey, e.clientX, e.clientY);
  });

  // up / cancel / 窗口失焦：统一提交，杜绝拖拽态残留
  document.addEventListener('pointerup', commitPointerOps);
  document.addEventListener('pointercancel', commitPointerOps);
  document.addEventListener('mouseup', commitPointerOps);
  window.addEventListener('blur', commitPointerOps);

  document.addEventListener('mouseleave', (e) => {
    // 按住左键出窗时指针捕获仍在跟踪，不提交；松开状态下出窗才收尾并恢复穿透
    if ((e.buttons & 1) === 0) commitPointerOps();
    if (!drag && !resize) setIgnore(true);
  });
}
