/**
 * 战棋随从 / 种族置顶（WP-4C，F1-05）：本局置顶的内存状态与「记住置顶」开关。
 *
 * - 缺省只在本局有效：置顶存在本模块内存里，离开战棋（`bg` 为空）即清空；
 * - 打开「记住置顶」后改存设置（`bgPinnedMinions` / `bgPinnedRaces`，跨局保留，R2 见 settings.rs）；
 *   关掉时当前这份留在本局，设置里的清空。
 *
 * 判定口径（根 id / 部落归一、商店高亮）是 shared/overlay/bg 的纯函数，这里只管状态。
 */
import { currentState as liveState } from '../shared/context.js';
import {
  BG_PINS_EMPTY,
  bgPinsEffective,
  bgPinsFp,
  bgPinsToggle,
  type BgPins,
} from '../../../shared/overlay.js';
import { host } from './state.js';

/** 本局置顶（未打开「记住」时生效） */
let sessionPins: BgPins = BG_PINS_EMPTY;

/** 设置可能缺省（部分用例的状态帧只带战棋段）：一律按可选字段读 */
function pinSettings(): Partial<AppSettings> | undefined {
  return (liveState() as { settings?: Partial<AppSettings> } | null | undefined)?.settings;
}

/** 「记住置顶」是否打开 */
export function bgPinsRemembered(): boolean {
  return pinSettings()?.bgPinsRemember === true;
}

/** 当前生效的置顶 */
export function currentBgPins(): BgPins {
  return bgPinsEffective(pinSettings(), sessionPins);
}

/** 置顶指纹（进主区与随从池的渲染指纹） */
export function currentBgPinsFp(): string {
  return bgPinsFp(currentBgPins(), bgPinsRemembered());
}

/** 上一帧看到的对局开始时刻（换局判据之一；追赶期缺省） */
let lastGameKey: number | undefined;

/**
 * 每帧调用：离开战棋（`bg` 为空）或换了一局（`matchStartedAt` 变了）时，本局置顶作废。
 * 记住的置顶在设置里，不受影响。
 */
export function syncBgPinsSession(hasBg: boolean, matchStartedAt: number | undefined): void {
  if (!hasBg) {
    sessionPins = BG_PINS_EMPTY;
    lastGameKey = undefined;
    return;
  }
  if (matchStartedAt == null) return;
  if (lastGameKey != null && lastGameKey !== matchStartedAt) sessionPins = BG_PINS_EMPTY;
  lastGameKey = matchStartedAt;
}

/** 点选置顶 / 取消置顶 */
export function toggleBgPin(kind: 'minion' | 'race', id: string): void {
  if (bgPinsRemembered()) {
    const next = bgPinsToggle(currentBgPins(), kind, id);
    void host.api.setSetting(
      kind === 'minion'
        ? { bgPinnedMinions: [...next.minions] }
        : { bgPinnedRaces: [...next.races] },
    );
  } else {
    sessionPins = bgPinsToggle(sessionPins, kind, id);
  }
  host.render();
}

/** 「记住置顶」开关 */
export function setBgPinsRemember(on: boolean): void {
  if (on) {
    void host.api.setSetting({
      bgPinsRemember: true,
      bgPinnedMinions: [...sessionPins.minions],
      bgPinnedRaces: [...sessionPins.races],
    });
  } else {
    // 关掉「记住」：当前这份留在本局，设置里的清空（不再跨局）
    sessionPins = currentBgPins();
    void host.api.setSetting({ bgPinsRemember: false, bgPinnedMinions: [], bgPinnedRaces: [] });
  }
  host.render();
}
