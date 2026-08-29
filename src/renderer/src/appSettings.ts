/**
 * 主窗设置页。
 */
import { currentState } from './shared/context.js';
import { onAsync } from './shared/dom.js';
import { t, tOr } from './shared/i18n.js';
import { contentFp as contentFpWith } from './shared/schedule.js';
import {
  maybeRefetchMatches,
  onStreamerMatchesOptimistic,
  onStreamerMatchesRollback,
} from './appMatches.js';

export interface AppSettingsHost {
  $(sel: string): HTMLElement;
  api: MainApi;
  scheduleRender(): void;
  getHttpOverlayUrl(): string | null;
  setHttpOverlayUrl(url: string | null): void;
  clearHttpOverlayUrlKey(): void;
  maskedHttpOverlayUrl(url: string): string;
  syncCounterModesUi(s: AppSettings): void;
  replaceState(next: AppState): void;
}

let ui: AppSettingsHost;
let lastSettingsFp = '';

export function initAppSettings(h: AppSettingsHost): void {
  ui = h;
}

function liveState(): AppState | null {
  return currentState();
}

function contentFp(slice: unknown): string {
  return contentFpWith(slice, () => `err:${Date.now()}`);
}

/* ---------- 设置页 ---------- */
export function renderSettings(): void {
  if (!liveState()) return;
  const fp = contentFp({
    lang: liveState()!.lang,
    settings: liveState()!.settings,
    httpReady: liveState()!.hs.httpOverlayReady ?? null,
    httpUrl: ui.getHttpOverlayUrl(),
    updateSrc: liveState()!.hs.updateSourceConfigured ?? null,
  });
  if (fp === lastSettingsFp) return;
  lastSettingsFp = fp;
  const s = liveState()!.settings;
  const setIfIdle = (el: HTMLInputElement | HTMLSelectElement, value: string) => {
    if (document.activeElement !== el) el.value = value;
  };
  /** 滑条 + 百分比标签成对回写：拖动中（滑条持焦）两者一起跳过，
      避免 bindRange input 里写入的本地预览标签被旧 settings 覆盖回旧值 */
  const setRangeIfIdle = (inputSel: string, labelSel: string, value: string, label: string) => {
    const el = ui.$(inputSel) as HTMLInputElement;
    if (document.activeElement === el) return;
    el.value = value;
    ui.$(labelSel).textContent = label;
  };
  setIfIdle(ui.$('#set-lang') as HTMLSelectElement, s.lang);
  (ui.$('#set-overlay') as HTMLInputElement).checked = s.overlayEnabled;
  (ui.$('#set-extra-windows') as HTMLInputElement).checked = s.extraWindows;
  (ui.$('#set-showopp') as HTMLInputElement).checked = s.showOpponentPanel;
  (ui.$('#set-autodetect') as HTMLInputElement).checked = s.autoDetectDeck;
  (ui.$('#set-clickthrough') as HTMLInputElement).checked = s.clickThroughLocked;
  (ui.$('#set-show-secrets') as HTMLInputElement).checked = s.showSecrets;
  (ui.$('#set-show-opphand') as HTMLInputElement).checked = s.showOppHand;
  (ui.$('#set-show-handmarks') as HTMLInputElement).checked = s.showOppHandMarks;
  (ui.$('#set-show-counters') as HTMLInputElement).checked = s.showCounters;
  ui.syncCounterModesUi(s);
  (ui.$('#set-show-grave') as HTMLInputElement).checked = s.showGrave;
  (ui.$('#set-show-timer') as HTMLInputElement).checked = s.showTimer;
  (ui.$('#set-show-oppdeckguess') as HTMLInputElement).checked = s.showOppDeckGuess;
  (ui.$('#set-show-effects') as HTMLInputElement).checked = s.showEffects;
  (ui.$('#set-show-playorder') as HTMLInputElement).checked = s.showPlayOrder;
  (ui.$('#set-show-bg') as HTMLInputElement).checked = s.showBgPanel;
  (ui.$('#set-show-bgsim') as HTMLInputElement).checked = s.showBgSim !== false;
  (ui.$('#set-notify-turn') as HTMLInputElement).checked = s.notifyTurnFlash;
  (ui.$('#set-turn-sound') as HTMLInputElement).checked = s.turnSound;
  setRangeIfIdle(
    '#set-turn-volume',
    '#set-turn-volume-v',
    String(s.turnSoundVolume ?? 0.5),
    `${Math.round((s.turnSoundVolume ?? 0.5) * 100)}%`,
  );
  (ui.$('#set-tray') as HTMLInputElement).checked = s.minimizeToTray;
  (ui.$('#set-autolaunch') as HTMLInputElement).checked = s.autoLaunch;
  (ui.$('#set-clipboard') as HTMLInputElement).checked = s.clipboardWatch;
  // 更新源未配置时禁用更新检查开关并给出提示
  const updEl = ui.$('#set-updates') as HTMLInputElement;
  updEl.checked = s.checkUpdates;
  const updateSrcOk = !!liveState()!.hs.updateSourceConfigured;
  updEl.disabled = !updateSrcOk;
  const updHint = ui.$('#set-updates-nosource');
  updHint.classList.toggle('hidden', updateSrcOk);
  if (!updateSrcOk) {
    updHint.textContent = tOr(
      'settings.checkUpdates.noSource',
      'Update source not configured; this feature is unavailable',
    );
  }
  // 好友对战计入战绩（默认 true）
  (ui.$('#set-record-friendly') as HTMLInputElement).checked = s.recordFriendlyMatches !== false;
  ui.$('#set-record-friendly-label').textContent = tOr(
    'settings.recordFriendly',
    'Count friendly matches in stats',
  );
  ui.$('#set-record-friendly-hint').textContent = tOr(
    'settings.recordFriendlyHint',
    'When off, matches against friends are no longer recorded in stats',
  );
  (ui.$('#set-streamer-mode') as HTMLInputElement).checked = !!s.streamerMode;
  (ui.$('#set-streamer-mask-always') as HTMLInputElement).checked = !!s.streamerMaskAlways;
  (ui.$('#set-obs-enabled') as HTMLInputElement).checked = s.obsEnabled;
  (ui.$('#set-twitch') as HTMLInputElement).checked = !!s.twitchEnabled;
  (ui.$('#set-http-overlay') as HTMLInputElement).checked = !!s.httpOverlayEnabled;
  (ui.$('#set-cloud-stats') as HTMLInputElement).checked = !!s.cloudStatsEnabled;
  setIfIdle(
    ui.$('#set-constructed-rank') as HTMLSelectElement,
    s.constructedRank ?? 'legend-diamond',
  );
  setIfIdle(ui.$('#set-constructed-time') as HTMLSelectElement, s.constructedTime ?? 'last-patch');
  setIfIdle(ui.$('#set-bg-time') as HTMLSelectElement, s.bgTimeSlice ?? 'last-patch');
  (ui.$('#set-memory-reader') as HTMLInputElement).checked = !!s.memoryReaderEnabled;
  setIfIdle(ui.$('#set-hotkey') as HTMLInputElement, s.hotkeyToggleOverlay);
  setRangeIfIdle(
    '#set-scale',
    '#set-scale-v',
    String(s.overlayScale),
    `${Math.round(s.overlayScale * 100)}%`,
  );
  setRangeIfIdle(
    '#set-opacity',
    '#set-opacity-v',
    String(s.overlayOpacity),
    `${Math.round(s.overlayOpacity * 100)}%`,
  );
  setRangeIfIdle(
    '#set-font-scale',
    '#set-font-scale-v',
    String(s.overlayFontScale),
    `${Math.round(s.overlayFontScale * 100)}%`,
  );
  setIfIdle(ui.$('#set-hspath') as HTMLInputElement, s.hsPath);
  setIfIdle(ui.$('#set-obs-url') as HTMLInputElement, s.obsUrl);
  setIfIdle(ui.$('#set-obs-password') as HTMLInputElement, s.obsPassword);
  setIfIdle(ui.$('#set-twitch-channel') as HTMLInputElement, s.twitchChannel ?? '');
  setIfIdle(ui.$('#set-twitch-nick') as HTMLInputElement, s.twitchNick ?? '');
  setIfIdle(ui.$('#set-twitch-oauth') as HTMLInputElement, s.twitchOauth ?? '');
  setIfIdle(ui.$('#set-http-overlay-port') as HTMLInputElement, String(s.httpOverlayPort ?? 9666));
  const urlEl = ui.$('#set-http-overlay-url');
  if (s.httpOverlayEnabled && !liveState()!.hs.httpOverlayReady) {
    urlEl.textContent = t('status.httpOverlay.failed');
    urlEl.className = 'v err';
  } else if (s.httpOverlayEnabled && ui.getHttpOverlayUrl()) {
    urlEl.textContent = ui.maskedHttpOverlayUrl(ui.getHttpOverlayUrl()!);
    urlEl.className = 'v ok';
  } else {
    // 未启用，或就绪但地址拉取中/失败：显示空占位
    urlEl.textContent = '—';
    urlEl.className = 'v';
  }
  (ui.$('#btn-http-overlay-copy') as HTMLButtonElement).disabled = !ui.getHttpOverlayUrl();
  (ui.$('#btn-http-overlay-rotate') as HTMLButtonElement).disabled = !ui.getHttpOverlayUrl();
}

/** 设置页：语言、data-setting 驱动的声明式绑定、HTTP 浏览器源与复位按钮 */
export function bindSettingsEvents(): void {
  // 启动期断言：每个 data-setting 必须命中设置 schema 已知键（拼错即抛，防静默失效）
  if (liveState()) assertDataSettingsKnown(liveState()!.settings);

  // 语言不是 AppSettings 补丁键，走专用 setLang IPC，不进 data-setting 循环
  (ui.$('#set-lang') as HTMLSelectElement).addEventListener('change', (e) => {
    void ui.api.setLang((e.target as HTMLSelectElement).value);
  });
  bindDataSettings();

  onAsync(ui.$('#btn-http-overlay-copy'), 'click', async () => {
    const url = ui.getHttpOverlayUrl();
    if (!url) return;
    try {
      await navigator.clipboard.writeText(url);
    } catch {
      /* 剪贴板失败时不暴露 token 到 DOM */
    }
  });
  onAsync(ui.$('#btn-http-overlay-rotate'), 'click', async () => {
    if (!ui.getHttpOverlayUrl() || !confirm(t('settings.httpOverlay.rotateConfirm'))) return;
    const button = ui.$('#btn-http-overlay-rotate') as HTMLButtonElement;
    button.disabled = true;
    try {
      const result = await ui.api.rotateHttpOverlayToken();
      if (result.ok) {
        ui.setHttpOverlayUrl(result.url ?? null);
        ui.clearHttpOverlayUrlKey();
        ui.scheduleRender();
      }
    } finally {
      button.disabled = !ui.getHttpOverlayUrl();
    }
  });

  ui.$('#btn-reset-overlay').addEventListener('click', () => {
    void ui.api.setSetting({
      overlayPosDeck: { x: -1, y: -1 },
      overlayPosOpp: { x: -1, y: -1 },
      overlayPosBg: { x: -1, y: -1 },
      overlayPosArena: { x: -1, y: -1 },
      overlayPosHandMarks: { x: -1, y: -1 },
      overlayPosStreamerMask: { x: -1, y: -1 },
      overlayPosStreamerMaskBg: { x: -1, y: -1 },
      overlaySizeDeck: { w: 280, h: -1 },
      overlaySizeOpp: { w: 280, h: -1 },
    });
  });
}

/** data-setting 写回：键已过启动断言，值类型由主进程 settingsSchema 校验兜底 */
export function writeSetting(key: string, value: unknown): void {
  void ui.api.setSetting({ [key]: value } as Partial<AppSettings>);
}

/** 启动期断言：拼错的 data-setting 直接抛错，绝不静默失效（P2-17） */
export function assertDataSettingsKnown(settings: AppSettings): void {
  const known = new Set(Object.keys(settings));
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (!known.has(key)) {
      throw new Error(
        `[settings] data-setting 键「${key}」不在设置 schema 中（元素 #${el.id || '?'}）`,
      );
    }
  });
}

/**
 * data-setting 驱动的设置绑定（P2-17）：控件类型决定绑定方式——
 * checkbox 直写布尔、range 本地预览+去抖提交、select 直写、
 * password 走密钥保存流程、number 解析失败回退 data-setting-default、
 * 其余文本 trim 后写入。streamerMode 例外：隐私 fail-close 路径见 bindPrivacyEvents。
 */
export function bindDataSettings(): void {
  document.querySelectorAll<HTMLElement>('[data-setting]').forEach((el) => {
    const key = el.dataset.setting ?? '';
    if (key === 'streamerMode') return;
    if (el instanceof HTMLSelectElement) {
      el.addEventListener('change', () => writeSetting(key, el.value));
      return;
    }
    if (!(el instanceof HTMLInputElement)) return;
    switch (el.type) {
      case 'checkbox':
        el.addEventListener('change', () => writeSetting(key, el.checked));
        return;
      case 'range':
        bindRangeInput(el, key);
        return;
      case 'password':
        bindSecretInput(el, key);
        return;
      case 'number':
        el.addEventListener('change', () => {
          const n = parseInt(el.value, 10);
          writeSetting(
            key,
            Number.isFinite(n) ? n : parseInt(el.dataset.settingDefault ?? '0', 10),
          );
        });
        return;
      default:
        el.addEventListener('change', () => writeSetting(key, el.value.trim()));
    }
  });
}

/** 滑条：input 只做本地预览（相邻 <em> 百分比标签），change/去抖后才持久化，不再每帧打 IPC */
export function bindRangeInput(el: HTMLInputElement, key: string): void {
  const label = el.nextElementSibling as HTMLElement | null;
  let timer: number | null = null;
  const commit = () => {
    timer = null;
    writeSetting(key, parseFloat(el.value));
  };
  el.addEventListener('input', () => {
    if (label) label.textContent = `${Math.round(parseFloat(el.value) * 100)}%`;
    if (timer != null) window.clearTimeout(timer);
    timer = window.setTimeout(commit, 200);
  });
  el.addEventListener('change', () => {
    if (timer != null) window.clearTimeout(timer);
    commit();
  });
}

/** 密钥输入（OBS 密码 / Twitch OAuth）：成功后回显掩码，失败保留原值并提示 */
export function bindSecretInput(input: HTMLInputElement, key: string): void {
  onAsync(input, 'change', async () => {
    input.setCustomValidity('');
    try {
      const res = await ui.api.setSetting({ [key]: input.value } as Partial<AppSettings>);
      if (!res.ok) throw new Error(res.error ?? 'write');
      input.value = '••••••';
    } catch {
      input.setCustomValidity(
        tOr(
          'settings.secretSaveFailed',
          'Failed to save the secret; previous value unchanged, please retry',
        ),
      );
      input.reportValidity();
    }
  });
}

/** 隐私域：主播模式开关。开启必须本地 fail-close——先清 DOM/缓存，再等主进程持久化与脱敏快照 */
export function bindPrivacyEvents(): void {
  const input = ui.$('#set-streamer-mode') as HTMLInputElement;
  input.addEventListener('change', () => {
    const checked = input.checked;
    const cur = liveState();
    if (!checked || !cur) {
      writeSetting('streamerMode', checked);
      return;
    }
    const before = cur;
    const opponent = t('mask.opponent');
    let bgIndex = 0;
    ui.replaceState({
      ...cur,
      settings: { ...cur.settings, streamerMode: true },
      opp: cur.opp.name ? { ...cur.opp, name: opponent } : cur.opp,
      bg: cur.bg
        ? {
            ...cur.bg,
            heroes: cur.bg.heroes.map((hero) => {
              if (!/#\d+/.test(hero.name)) return hero;
              bgIndex++;
              return {
                ...hero,
                name: t('mask.opponentN').split('{n}').join(String(bgIndex)),
              };
            }),
          }
        : null,
    });
    onStreamerMatchesOptimistic();
    ui.scheduleRender();
    const rollback = () => {
      input.checked = false;
      const now = liveState();
      if (!now) return;
      ui.replaceState({
        ...now,
        settings: { ...now.settings, streamerMode: false },
        opp: before.opp.name ? { ...now.opp, name: before.opp.name } : now.opp,
        bg: now.bg
          ? {
              ...now.bg,
              heroes: now.bg.heroes.map((hero) => {
                const original = before.bg?.heroes.find(
                  (candidate) =>
                    candidate.heroCardId === hero.heroCardId && candidate.isMine === hero.isMine,
                );
                return { ...hero, name: original?.name ?? hero.name };
              }),
            }
          : null,
      });
      onStreamerMatchesRollback();
      ui.scheduleRender();
      void maybeRefetchMatches(true);
    };
    void ui.api
      .setSetting({ streamerMode: true })
      .then((result) => {
        if (!result.ok) rollback();
      })
      .catch(rollback);
  });
}
