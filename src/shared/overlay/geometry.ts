/**
 * 悬浮层几何：面板落位 / 尺寸 / 缩放、舞台矩形、条形高度、穿透白名单与节流备忘。
 * 无 DOM、无 node/electron —— 调用方负责把算出来的数写进 style / setBounds。
 */

/** 徽章数量或宿主高度变了才重测固定高度缩放；纯数字刷新（场攻）不重测 */
export function counterHostNeedsRefit(
  prev: { count: number; height: number },
  next: { count: number; height: number },
): boolean {
  return prev.count !== next.count || prev.height !== next.height;
}

/** 固定高度面板 body zoom 夹在 0.7–2.2 */
export function clampBodyZoom(v: number): number {
  return Math.max(0.7, Math.min(v, 2.2));
}

/**
 * 独立面板窗口的合法 `?panel=` 取值（单源：与 main/overlayPolicy.EXTRA_PANELS 逐字对齐，
 * 由 rendererShared.test 的一致性断言锁死；渲染层不能 import main，故在 shared 留一份）。
 */
export const SOLO_PANEL_NAMES = ['deck', 'opp', 'bg', 'arena'] as const;

export type SoloPanelName = (typeof SOLO_PANEL_NAMES)[number];

/**
 * `?panel=` 是否为受支持的独立面板窗口（P1-2）。
 * 之前渲染层只认 deck/opp，bg/arena 窗口拿不到 body.solo-panel，
 * 于是既没有 -webkit-app-region:drag 的可拖标题栏，也没清掉圆角/边框/投影。
 */
export function isSoloPanelName(panel: string | null | undefined): panel is SoloPanelName {
  return !!panel && (SOLO_PANEL_NAMES as readonly string[]).includes(panel);
}

/* ---- 跟屏探测（主进程 mainWindows.syncOverlayToHearthstoneDisplay）的退避口径 ---- */

/** 跟屏探测连续失败时的退避上限（5 min）：失败常态化时不再每分钟起一次 PowerShell */
const OVERLAY_DISPLAY_PROBE_MAX_TTL_MS = 300_000;

/**
 * 下一次允许跟屏探测的最小间隔（P2-34）。
 *
 * 探测体是 `powershell -Command "... Add-Type -TypeDefinition $sig ..."`：每次都要
 * CodeDom → csc.exe 现场编译一段 C#。原实现只在**成功**解析出窗口中心后才落节流水位，
 * 两条失败路径（execFile error / 中心解析不出来）直接 return，于是 lastSyncAt 永远是 0、
 * overlayDisplaySyncDue 无条件放行，调用点每 8 s 一次就等于每 8 s 起一个 powershell.exe。
 *
 * 修好的口径是：水位记「尝试时刻」，并对连续失败做指数退避（baseTtl → 2× → 4× …，
 * 封顶 OVERLAY_DISPLAY_PROBE_MAX_TTL_MS），成功即复位到 baseTtl。
 */
export function overlayDisplayProbeTtlMs(
  failStreak: number,
  baseTtlMs: number,
  maxTtlMs = OVERLAY_DISPLAY_PROBE_MAX_TTL_MS,
): number {
  const base = Math.max(0, baseTtlMs);
  const n = Math.max(0, Math.floor(failStreak));
  if (n === 0) return base;
  // 指数增长前先夹一次幂次，避免 2**大数 变成 Infinity
  const factor = 2 ** Math.min(n, 20);
  return Math.min(Math.max(base, maxTtlMs === 0 ? 0 : base * factor), Math.max(base, maxTtlMs));
}

/** overlay 面板坐标：负值走默认，夹进视口并留 60px 边 */
export function clampOverlayPanelPos(
  pos: { x: number; y: number },
  defX: number,
  defY: number,
  innerW: number,
  innerH: number,
  margin = 60,
): { x: number; y: number } {
  return {
    x: Math.max(0, Math.min(pos.x >= 0 ? pos.x : defX, innerW - margin)),
    y: Math.max(0, Math.min(pos.y >= 0 ? pos.y : defY, innerH - margin)),
  };
}

export function overlayPanelWidth(w: number, fallback = 280): number {
  return w > 0 ? w : fallback;
}

/** 固定高度：不低于 160，不超过视口剩余 / scale */
export function overlayPanelFixedHeight(
  requestedH: number,
  top: number,
  innerH: number,
  scale: number,
  minH = 160,
): number {
  const maxH = (innerH - top) / (scale || 1);
  return Math.max(minH, Math.min(requestedH, maxH));
}

export function overlayPanelZoomKey(opts: {
  explicitH: boolean;
  fontScale: number;
  overlayScale: number;
  width: string;
  height: string;
  innerW: number;
  innerH: number;
}): string {
  return `${opts.explicitH ? 1 : 0}|${opts.fontScale}|${opts.overlayScale}|${opts.width}|${opts.height}|${opts.innerW}x${opts.innerH}`;
}

/** 遮罩贴片：合法 0–1 比例用 pos，否则默认 */
export function maskTileRatio(
  pos: { x: number; y: number } | undefined,
  def: { x: number; y: number },
): { x: number; y: number } {
  const xr = pos && pos.x >= 0 && pos.x <= 1 ? pos.x : def.x;
  const yr = pos && pos.y >= 0 && pos.y <= 1 ? pos.y : def.y;
  return { x: xr, y: yr };
}

export function maskTilePixel(ratio: number, inner: number, margin: number): number {
  return Math.max(0, Math.min(Math.round(ratio * inner), inner - margin));
}

/** 竞技场三选一评分舞台的宽高比（Firestone 140vh × 100vh） */
const ARENA_DRAFT_STAGE_W_PER_H = 1.4;

/**
 * 竞技场三选一评分舞台几何（P2-30）。
 *
 * 原先纯 CSS：`width:140vh; max-width:100vw; left:50%; transform:translateX(-50%)`。
 * `max-width:100vw` 在视口宽高比 < 1.4 时把 140vh 夹成 100vw，
 * 而内部 13vh/55vh/80vh 三列区仍按未夹取的 140vh 坐标系算 → 评分块整体右移
 * (1.4H − W)/2。这里改由 JS 写死像素宽高，舞台永远是 1.4H × H，
 * 不再被视口宽度夹取；默认位置与原 `left:50%` 等价（可为负，即两侧溢出屏幕，
 * 由 body 的 overflow:hidden 裁掉，正是 Firestone 的原始口径）。
 */
export function arenaDraftStageRect(
  innerW: number,
  innerH: number,
): { width: number; height: number; defaultX: number; defaultY: number } {
  const h = Math.max(1, innerH);
  const w = Math.max(1, innerW);
  const width = Math.round(h * ARENA_DRAFT_STAGE_W_PER_H);
  return { width, height: h, defaultX: Math.round((w - width) / 2), defaultY: 0 };
}

/**
 * 评分舞台落位（P2-30）：坐标为 -1 的哨兵走 arenaDraftStageRect 的居中默认值
 * （可为负——舞台按设计溢出窗口两侧），用户拖过则夹进视口内至少留 60px 可抓。
 */
export function arenaDraftStagePos(
  pos: { x: number; y: number } | null | undefined,
  rect: { defaultX: number; defaultY: number },
  innerW: number,
  innerH: number,
  margin = 60,
): { x: number; y: number } {
  return {
    x: pos && pos.x >= 0 ? Math.max(0, Math.min(pos.x, innerW - margin)) : rect.defaultX,
    y: pos && pos.y >= 0 ? Math.max(0, Math.min(pos.y, innerH - margin)) : rect.defaultY,
  };
}

export function curveBarHeightPct(count: number, max: number): number {
  return Math.round((count / Math.max(1, max)) * 100);
}

/** 卡组分析 8 桶标签：0–6 原样，7 为 7+ */
export function curveBarLabel(i: number): string {
  return i === 7 ? '7+' : String(i);
}

export function measureContentSpan(
  firstTop: number,
  lastTop: number,
  lastH: number,
  pad: number,
): number {
  return lastTop + lastH - firstTop + pad;
}

/**
 * 战棋名次分布柱的绘图轨道高度（px），与 main.css `.bg-place-wall{height:60px}` 配套：
 * 40 柱 + 2 间距 + 一行 11px/1.45 名次标签 ≈ 58。
 */
const BG_PLACE_WALL_TRACK_PX = 40;

/**
 * 名次分布柱高（P2-27）。原实现写的是百分比高度，而父列在 `align-items:flex-end`
 * 下高度是内容驱动的 auto，百分比对 auto 包含块退化为 auto，八根柱子一律塌成
 * min-height:2px、完全不传达信息。改成按轨道像素算，不依赖包含块高度解析。
 */
export function bgPlaceBarHeightPx(
  count: number,
  max: number,
  trackPx = BG_PLACE_WALL_TRACK_PX,
): number {
  const m = Math.max(1, max);
  const n = Math.max(0, count);
  return Math.max(2, Math.round((n / m) * Math.max(2, trackPx)));
}

export function overlayFontPx(scale: number | undefined, base = 13): number {
  return Math.round(base * (scale ?? 1));
}

export function overlayResizeWidth(startW: number, dw: number, minW = 220, maxW = 420): number {
  return Math.max(minW, Math.min(startW + dw, maxW));
}

export function overlayDragPos(
  clientX: number,
  clientY: number,
  dx: number,
  dy: number,
  innerW: number,
  innerH: number,
  margin = 60,
): { x: number; y: number } {
  return {
    x: Math.max(0, Math.min(clientX - dx, innerW - margin)),
    y: Math.max(0, Math.min(clientY - dy, innerH - margin)),
  };
}

export function bodyZoomFromMeasure(avail: number, natural: number): number {
  return clampBodyZoom(avail / natural);
}

export function bodyZoomNeedsFix(now: number, avail: number, slop = 2): boolean {
  return now > 0 && Math.abs(now - avail) > slop;
}

/**
 * 可交互命中：面板内，或池浏览器挂在 #card-pop 上的控件；固定态提示条可点击关闭（O-10）。
 * `.secret-cands .row` 是贴屏奥秘浮窗里的候选行——宿主整块仍 pointer-events:none
 * （不能吞掉战场中央的游戏点击），只有行本身要能被点到（左键排除 / 右键大图）。
 */
export const OVERLAY_IGNORE_CLOSEST_SEL =
  '.panel, .arena-draft-handle, .mulligan-handle, .secret-cands .row, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip, .pop-pin-hint, .pop-rel-card';

/** O-08：进度条改 transform: scaleX，填充比例 0–1（pct 0–100） */
export function turnProgressScale(pct: number): number {
  const p = Number.isFinite(pct) ? pct : 0;
  return Math.max(0, Math.min(1, p / 100));
}

/**
 * O-22：穿透状态去重——clickThroughLocked 翻转时上次已发值失效，必须重发；
 * 否则只在最终值变化时发。返回下一份记忆与是否发送。
 */
export interface IgnoreSendMemo {
  lastSent: boolean | null;
  lastLocked: boolean | null;
}

export function nextIgnoreSend(
  memo: IgnoreSendMemo,
  locked: boolean,
  ignore: boolean,
): { send: boolean; value: boolean; memo: IgnoreSendMemo } {
  const value = locked ? true : ignore;
  const lockFlipped = memo.lastLocked !== null && memo.lastLocked !== locked;
  const send = lockFlipped || memo.lastSent !== value;
  return { send, value, memo: { lastSent: send ? value : memo.lastSent, lastLocked: locked } };
}

/**
 * O-12：主播遮罩位置必须是 0–1 比例；像素值误入（>1）不再静默回退默认而是报告非法，
 * 渲染层据此告警一次。{-1,-1} 是「用默认」哨兵，视为合法。
 */
export function ratioPosState(
  pos: { x: number; y: number } | undefined | null,
): 'default' | 'ratio' | 'invalid' {
  if (!pos) return 'default';
  if (pos.x < 0 || pos.y < 0) return 'default';
  if (pos.x <= 1 && pos.y <= 1) return 'ratio';
  return 'invalid';
}
