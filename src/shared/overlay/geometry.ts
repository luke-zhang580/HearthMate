/**
 * 悬浮层几何：面板落位 / 尺寸 / 缩放、舞台矩形、条形高度、穿透白名单与节流备忘。
 * 无 DOM、无 node / 宿主 API —— 调用方负责把算出来的数写进 style / 窗口几何 IPC。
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

/** UI-06：自动基准缩放的参照客户区高（1080p = 1） */
export const OVERLAY_BASE_REF_H = 1080;

/**
 * 自动基准缩放（UI-06，WP-3A）：面板随客户区高度等比缩放，夹在 0.8–2。
 *
 * 面板此前是固定 px，而舞台 / 手牌标记 / 奥秘候选都按 vh 走——4K 下面板只占屏宽 7%，旁边的
 * 舞台却是满尺寸。炉石的 UI 按客户区高度缩放，面板跟着同一个量走才与游戏画面成比例。
 * `innerH` 已是 DIP：Windows 的 DPI 缩放同时放大游戏 UI 与面板，比值与 DPI 无关，不再另乘。
 */
export function overlayBaseScale(innerH: number): number {
  if (!Number.isFinite(innerH) || innerH <= 0) return 1;
  return Math.max(0.8, Math.min(2, innerH / OVERLAY_BASE_REF_H));
}

/**
 * 面板实际缩放 = 自动基准 × 用户「悬浮层大小」（UI-06）。取三位小数：它进 `transform` 与
 * 缩放指纹，浮点尾巴会让每帧都像「变了」。
 */
export function overlayEffectiveScale(userScale: number | undefined, innerH: number): number {
  const u = userScale !== undefined && Number.isFinite(userScale) && userScale > 0 ? userScale : 1;
  return Math.round(overlayBaseScale(innerH) * u * 1000) / 1000;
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

/* ---- 对手手牌标记层（WP-2；Firestone opponent-card-infos 逐字口径） ---- */

/**
 * Firestone `opponent-card-infos` 扇形落位表（原始整数 × 0.2 → vh）。
 * 索引是**手牌数组下标**（0 起，数组已按 ZONE_POSITION 排好），手牌数钳到 1–12。
 * 34e2bb7 连表一起删掉，这里按 spec-common 的逐字抄本复原。
 */
const HAND_ARC_LEFT_RAW: Record<number, readonly number[]> = {
  1: [-31],
  2: [-58, -4],
  3: [-75, -25, 23],
  4: [-95, -52, -7, 39],
  5: [-99, -65, -29, 6, 42],
  6: [-103, -75, -45, -15, 17, 45],
  7: [-106, -81, -56, -29, -3, 22, 46],
  8: [-104, -84, -62, -40, -17, 6, 28, 48],
  9: [-106, -87, -69, -49, -30, -10, 9, 29, 49],
  10: [-108, -90, -74, -56, -39, -21, -3, 15, 33, 50],
  11: [-109, -92, -76, -60, -44, -28, -13, 3, 20, 35, 50],
  12: [-109, -95, -80, -66, -51, -37, -22, -7, 9, 23, 38, 53],
};

const HAND_ARC_TOP_RAW: Record<number, readonly number[]> = {
  1: [29],
  2: [28, 29],
  3: [28, 28, 28],
  4: [14, 24, 29, 25],
  5: [15, 23, 30, 27, 21],
  6: [10, 21, 27, 31, 29, 23],
  7: [11, 21, 28, 31, 30, 26, 19],
  8: [9, 19, 25, 29, 31, 30, 26, 19],
  9: [3, 14, 23, 29, 31, 30, 28, 23, 15],
  10: [5, 14, 21, 26, 31, 32, 31, 29, 23, 16],
  11: [7, 15, 22, 28, 32, 34, 34, 32, 28, 23, 19],
  12: [3, 11, 18, 25, 29, 32, 33, 33, 31, 28, 23, 18],
};

/** 原始整数 → vh 的换算系数（Firestone 逐字） */
const HAND_ARC_VH_SCALE = 0.2;

/** 落位表覆盖的最大手牌数；超出按比例映射回 12 张表 */
export const HAND_ARC_MAX_N = 12;

/**
 * 第 index 张对手手牌相对舞台中线的 vh 偏移（Firestone 同口径）。
 *
 * `handSize > 12`（惊魂到家 / 无面操纵者一类的爆手牌）在 Firestone 没有表，
 * 这里按比例把下标映射回 12 张表：两端仍贴着扇形两端，中间均匀落。
 * 参数不合法（handSize<=0 或 index<0）时给一个位于中线的保底点，不抛。
 */
export function handArcOffsetVh(
  handSize: number,
  index: number,
): { leftVh: number; topVh: number } {
  if (handSize <= 0 || index < 0) return { leftVh: 0, topVh: 5.8 };
  const tableN = Math.max(1, Math.min(HAND_ARC_MAX_N, handSize));
  const leftTable = HAND_ARC_LEFT_RAW[tableN]!;
  const topTable = HAND_ARC_TOP_RAW[tableN]!;
  let i = index;
  if (handSize > HAND_ARC_MAX_N) {
    i = Math.round((index / Math.max(1, handSize - 1)) * (tableN - 1));
  }
  i = Math.max(0, Math.min(leftTable.length - 1, i));
  const round1 = (n: number): number => Math.round(n * 10) / 10;
  return {
    leftVh: round1(leftTable[i]! * HAND_ARC_VH_SCALE),
    topVh: round1(topTable[i]! * HAND_ARC_VH_SCALE),
  };
}

/**
 * 对手手牌标记舞台的矩形（Firestone `opponent-hand-widget`）。
 *
 * 宽 = min(W, H)（正方形条）、高 = 0.1×H、水平居中 —— 上表的 vh 偏移正是在
 * 这个坐标系下与游戏手牌扇形对齐的。34e2bb7 把整块删掉的第一条理由是
 * 「按屏幕宽绝对定位」；这里改成：悬浮层窗口本身就是炉石**客户区**
 * （hm-app policy.overlay_target_bounds），于是 vh = 客户区高度的 1%，
 * 标记落位与分辨率、窗口化与否都无关。
 *
 * 缺省原点取窗口水平中线（`0.5(W−H)`）。spec-common 记下的 Firestone 缺省是
 * 客户区宽度的 0.53 处（≈ +0.03W），两者差 ≈58px @1080p —— 那份数字标了
 * 「待真机校准」，本机没有炉石，故先取中线这个中性缺省，差额交给拖柄。
 */
export function handMarkersStageRect(
  innerW: number,
  innerH: number,
): { width: number; height: number; defaultX: number; defaultY: number } {
  const h = Math.max(1, innerH);
  const w = Math.max(1, innerW);
  const width = Math.min(w, h);
  return {
    width,
    height: Math.round(h * 0.1),
    defaultX: Math.max(0, Math.round(0.5 * (w - h))),
    defaultY: 0,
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
 * `.secret-cands-list` 是贴屏奥秘浮窗里那层可滚动的候选列表——宿主整块仍
 * pointer-events:none（不能吞掉战场中央的游戏点击），只有这层要能被点到与滚动
 * （左键排除 / 右键大图 / 滚轮翻候选）。选到容器而不是逐行 `.secret-cands .row`：
 * 命中走 closest()，祖先在表里即可；而矩形上报按命中节点逐个上报，
 * 十几张候选就是十几个矩形，容器只占一个（64 矩形预算）。
 *
 * `.ohm-chips .ohm-chip` / `.ohm-handle` 同理：对手手牌标记层的舞台是一条横跨客户区
 * 上缘的透明带，整块可命中会把游戏里点对手手牌 / 英雄的操作全吞掉，只有胶囊本身与
 * 拖柄要能被点到。舞台宿主刻意**不挂 `.panel`**——Tauri 侧按矩形做命中测试，
 * 一个 `.panel` 就等于把整条带报成点击黑洞。
 */
export const OVERLAY_IGNORE_CLOSEST_SEL =
  '.panel, .arena-draft-handle, .mulligan-handle, .ohm-handle, .secret-cands-list, .ohm-chips .ohm-chip, .mulligan-card-stats, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip, .pop-pin-hint, .pop-rel-card';

/**
 * 悬浮层的悬停容器与它们的可达性（WP-3A · D1-02）。overlay.ts 按这张表挂 `bindHoverContainer`。
 *
 * 每一项都要说清楚指针怎么落到锚点（`[data-card-id]`）上：`hit` 是锚点所在的可命中块——
 * 它必须在 {@link OVERLAY_IGNORE_CLOSEST_SEL} 里（Rust 按它上报的矩形做命中测试，不在表里
 * 光标压上去也照样穿透），且 CSS 可命中（舞台类整块 `pointer-events: none`，只有 `hit` 这一小块
 * 放开）。`reach: 'memory'` 预留给「只靠内存侧车的游戏内悬停」的容器：那种容器不许假装能被指针悬停。
 *
 * 调度舞台此前把 `#mulligan-options` 登记成悬停容器，而评分块继承了舞台的 `pointer-events: none`、
 * 也不在命中白名单里——一条永远触发不了的死绑定（D1-02）。现在只放开 `.mulligan-card-stats`
 * 这一小块（评分格叠在展示牌上方，不压牌面，真机复核见交付报告）。
 */
export const OVERLAY_HOVER_CONTAINERS: readonly {
  container: string;
  hit: string;
  reach: 'pointer' | 'memory';
}[] = [
  { container: '#deck-body', hit: '.panel', reach: 'pointer' },
  { container: '#opp-body', hit: '.panel', reach: 'pointer' },
  { container: '#mulligan-options', hit: '.mulligan-card-stats', reach: 'pointer' },
  { container: '#bg-body', hit: '.panel', reach: 'pointer' },
  { container: '#arena-draft-body', hit: '.panel', reach: 'pointer' },
  { container: '#opp-hand-markers', hit: '.ohm-chips .ohm-chip', reach: 'pointer' },
];

/**
 * 三枚舞台拖柄（WP-3A · D-8）。它们只服务「校准落位」，校准在解锁态做：锁定态淡出
 * （CSS `html[data-locked='true']`），也**不上报命中矩形**——否则直播画面上留着圆点、
 * 屏上留着 22px 的不穿透点，锁定态按住 Alt 时还会被当成可交互区。
 */
export const OVERLAY_DRAG_HANDLE_SELS: readonly string[] = [
  '.arena-draft-handle',
  '.mulligan-handle',
  '.ohm-handle',
];

/**
 * 命中矩形上报用的选择器（WP-3A · D-8）：未锁定 = 整张白名单；锁定 = 去掉拖柄。
 * 锁定态的矩形只在「按住 Alt 临时交互」时被宿主拿来做命中测试（D-12）。
 */
export function overlayRectSelector(locked: boolean): string {
  if (!locked) return OVERLAY_IGNORE_CLOSEST_SEL;
  return OVERLAY_IGNORE_CLOSEST_SEL.split(',')
    .map((sel) => sel.trim())
    .filter((sel) => sel && !OVERLAY_DRAG_HANDLE_SELS.includes(sel))
    .join(', ');
}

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
