/** 独立面板最小尺寸，与 BrowserWindow minWidth/minHeight 对齐 */
export const EXTRA_WIN_MIN_WIDTH = 240;
export const EXTRA_WIN_MIN_HEIGHT = 300;
/** 设置里未存宽高时的缺省尺寸 */
export const EXTRA_PANEL_DEFAULT_WIDTH = 300;
export const EXTRA_PANEL_DEFAULT_HEIGHT = 600;

export interface WorkArea {
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * 把请求宽高夹进工作区，并保证窗口左上角仍落在工作区内。
 * 显示选择（主屏居中 / DisplayMatching）仍由调用方完成。
 */
export function fitBoundsToWorkArea(
  x: number,
  y: number,
  requestedWidth: number,
  requestedHeight: number,
  wa: WorkArea,
  minWidth = EXTRA_WIN_MIN_WIDTH,
  minHeight = EXTRA_WIN_MIN_HEIGHT,
): { x: number; y: number; width: number; height: number } {
  const width = Math.min(Math.max(minWidth, requestedWidth), Math.max(0, wa.width));
  const height = Math.min(Math.max(minHeight, requestedHeight), Math.max(0, wa.height));
  return {
    x: Math.max(wa.x, Math.min(x, wa.x + wa.width - width)),
    y: Math.max(wa.y, Math.min(y, wa.y + wa.height - height)),
    width,
    height,
  };
}

export interface ExtraPanelSavedBounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * 独立面板 bounds：x=y=-1 时在给定工作区居中并加横向偏移；否则夹进该工作区。
 * 选屏（主屏 / DisplayMatching）仍由调用方完成。
 */
export function extraPanelRequestedSize(
  saved: { w: number; h: number },
  defaults: { width?: number; height?: number } = {},
): { width: number; height: number } {
  return {
    width: Math.max(
      EXTRA_WIN_MIN_WIDTH,
      saved.w > 0 ? saved.w : (defaults.width ?? EXTRA_PANEL_DEFAULT_WIDTH),
    ),
    height: Math.max(
      EXTRA_WIN_MIN_HEIGHT,
      saved.h > 0 ? saved.h : (defaults.height ?? EXTRA_PANEL_DEFAULT_HEIGHT),
    ),
  };
}

export function extraPanelSavedIsSentinel(saved: { x: number; y: number }): boolean {
  return saved.x === -1 && saved.y === -1;
}

export function resolveExtraPanelBounds(
  saved: ExtraPanelSavedBounds,
  offsetX: number,
  workArea: WorkArea,
  defaults: { width?: number; height?: number } = {},
): { x: number; y: number; width: number; height: number } {
  const { width: requestedWidth, height: requestedHeight } = extraPanelRequestedSize(
    saved,
    defaults,
  );
  if (extraPanelSavedIsSentinel(saved)) {
    const fitted = fitBoundsToWorkArea(
      workArea.x,
      workArea.y,
      requestedWidth,
      requestedHeight,
      workArea,
    );
    const x = workArea.x + Math.floor((workArea.width - fitted.width) / 2) + offsetX;
    const y = workArea.y + Math.floor((workArea.height - fitted.height) / 2);
    return fitBoundsToWorkArea(x, y, fitted.width, fitted.height, workArea);
  }
  return fitBoundsToWorkArea(saved.x, saved.y, requestedWidth, requestedHeight, workArea);
}

export function overlayBoundsMatchWorkArea(
  current: { x: number; y: number; width: number; height: number },
  wa: { x: number; y: number; width: number; height: number },
): boolean {
  return (
    current.x === wa.x &&
    current.y === wa.y &&
    current.width === wa.width &&
    current.height === wa.height
  );
}

/** 炉石主窗口中心 JSON（PowerShell ConvertTo-Json）；非法则不跟屏 */
export function parseHsWindowCenter(raw: string): { x: number; y: number } | undefined {
  try {
    const point = JSON.parse(raw.trim()) as { x?: unknown; y?: unknown };
    const x = Number(point.x);
    const y = Number(point.y);
    if (!Number.isFinite(x) || !Number.isFinite(y)) return undefined;
    return { x, y };
  } catch {
    return undefined;
  }
}

export function hsWindowCenterKnown(
  center: { x: number; y: number } | null | undefined,
): center is { x: number; y: number } {
  return !!center;
}

export const EXTRA_PANEL_BOUNDS_SAVE_MS = 500;

/** BrowserWindow.getBounds → 设置里的 x/y/w/h */
export function extraPanelBoundsPatch(bounds: {
  x: number;
  y: number;
  width: number;
  height: number;
}): { x: number; y: number; w: number; h: number } {
  return { x: bounds.x, y: bounds.y, w: bounds.width, h: bounds.height };
}

/** 双屏独立面板相对主屏中心的横向偏移 */
export function extraPanelOffsetX(panel: 'deck' | 'opp' | 'bg' | 'arena'): number {
  if (panel === 'opp') return 170;
  if (panel === 'bg') return -340;
  if (panel === 'arena') return 340;
  return -170;
}
