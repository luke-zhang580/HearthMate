import * as fs from 'node:fs';
import * as path from 'node:path';
import type { AppSettings } from './types';

export function defaultSettings(osLocale: string): AppSettings {
  return {
    lang: osLocale.toLowerCase().startsWith('zh') ? 'zh-CN' : 'en-US',
    overlayEnabled: true,
    overlayPreview: false,
    overlayScale: 1,
    overlayOpacity: 0.94,
    overlayFontScale: 1,
    clickThroughLocked: false,
    showOpponentPanel: true,
    showSecrets: true,
    showOppHand: true,
    showOppHandMarks: true,
    showCounters: true,
    showGrave: true,
    showTimer: true,
    showOppDeckGuess: true,
    showEffects: true,
    showBgPanel: true,
    showBgSim: true,
    autoDetectDeck: true,
    hsPath: '',
    overlayPosDeck: { x: -1, y: -1 },
    overlayPosOpp: { x: -1, y: -1 },
    overlayPosBg: { x: -1, y: -1 },
    overlayPosHandMarks: { x: -1, y: -1 },
    overlaySizeDeck: { w: 280, h: -1 },
    overlaySizeOpp: { w: 280, h: -1 },
    notifyTurnFlash: true,
    hotkeyToggleOverlay: 'Alt+H',
    minimizeToTray: false,
    autoLaunch: false,
    clipboardWatch: false,
    checkUpdates: false,
    extraWindows: false,
    extraWinDeckBounds: { x: -1, y: -1, w: 300, h: 600 },
    extraWinOppBounds: { x: -1, y: -1, w: 300, h: 600 },
    obsEnabled: false,
    obsUrl: 'ws://127.0.0.1:4455',
    obsPassword: '',
    turnSound: false,
    turnSoundVolume: 0.5,
    twitchEnabled: false,
    twitchChannel: '',
    twitchOauth: '',
    httpOverlayEnabled: false,
    httpOverlayPort: 9666,
    /** 联网拉取 Firestone 公开环境统计（默认关闭） */
    cloudStatsEnabled: false,
    /** 实验性只读内存侧车（默认关闭） */
    memoryReaderEnabled: false,
  };
}

export class SettingsStore {
  private data: AppSettings;

  constructor(private file: string, defaults: AppSettings) {
    this.data = defaults;
    try {
      if (fs.existsSync(file)) {
        this.data = { ...defaults, ...JSON.parse(fs.readFileSync(file, 'utf8')) };
      }
    } catch {
      // 配置损坏时回退默认值
    }
  }

  get all(): AppSettings {
    return this.data;
  }

  set(patch: Partial<AppSettings>): AppSettings {
    this.data = { ...this.data, ...patch };
    this.save();
    return this.data;
  }

  private save(): void {
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    fs.writeFileSync(this.file, JSON.stringify(this.data, null, 2));
  }
}
