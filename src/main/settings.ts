import { defaultCounterModes } from './hs/specialCounters';
import { readJsonObjectSafe, writeJsonAtomic } from './fsSafe';
import { sanitizeStoredSettings } from './settingsSchema';
import type { AppSettings } from './types';

export const ENCRYPTED_SECRET_PREFIX = 'safeStorage:v1:';

export function wrapEncryptedSecret(ciphertextB64: string): string {
  return `${ENCRYPTED_SECRET_PREFIX}${ciphertextB64}`;
}

export function unwrapEncryptedSecret(value: string): string | undefined {
  if (!value.startsWith(ENCRYPTED_SECRET_PREFIX)) return undefined;
  return value.slice(ENCRYPTED_SECRET_PREFIX.length);
}

export function secretDecryptReady(
  available: boolean,
  payload: string | undefined,
): payload is string {
  return available && payload !== undefined;
}

export function secretEncryptAvailable(available: boolean): boolean {
  return available;
}
export interface SettingsSecretCodec {
  encrypt(value: string): string | undefined;
  decrypt(value: string): string | undefined;
}
const SECRET_KEYS = ['obsPassword', 'twitchOauth'] as const;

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
    counterModes: defaultCounterModes(),
    showGrave: true,
    showTimer: true,
    showOppDeckGuess: true,
    showEffects: true,
    showPlayOrder: true,
    showBgPanel: true,
    showBgSim: true,
    showDiscover: true,
    showSession: true,
    autoDetectDeck: true,
    hsPath: '',
    overlayPosDeck: { x: -1, y: -1 },
    overlayPosOpp: { x: -1, y: -1 },
    overlayPosBg: { x: -1, y: -1 },
    overlayPosArena: { x: -1, y: -1 },
    overlayPosHandMarks: { x: -1, y: -1 },
    overlaySizeDeck: { w: 280, h: -1 },
    overlaySizeOpp: { w: 280, h: -1 },
    notifyTurnFlash: true,
    hotkeyToggleOverlay: 'Alt+H',
    minimizeToTray: false,
    autoLaunch: false,
    clipboardWatch: false,
    checkUpdates: false,
    recordFriendlyMatches: true,
    extraWindows: false,
    extraWinDeckBounds: { x: -1, y: -1, w: 300, h: 600 },
    extraWinOppBounds: { x: -1, y: -1, w: 300, h: 600 },
    extraWinBgBounds: { x: -1, y: -1, w: 300, h: 600 },
    extraWinArenaBounds: { x: -1, y: -1, w: 300, h: 600 },
    obsEnabled: false,
    obsUrl: 'ws://127.0.0.1:4455',
    obsPassword: '',
    turnSound: false,
    turnSoundVolume: 0.5,
    twitchEnabled: false,
    twitchChannel: '',
    twitchNick: '',
    twitchOauth: '',
    httpOverlayEnabled: false,
    httpOverlayPort: 9666,
    /** 联网拉取 Firestone 公开环境统计（默认关闭） */
    cloudStatsEnabled: false,
    constructedRank: 'legend-diamond',
    constructedTime: 'last-patch',
    bgMmrSlice: 'mmr-100',
    bgTimeSlice: 'last-patch',
    /** 竞技场云统计时间窗（上游实测仅 last-patch / current-season 两档） */
    arenaTimeSlice: 'last-patch',
    /** 实验性只读内存侧车（默认关闭） */
    memoryReaderEnabled: false,
    /** 主播模式（对手名遮罩 + 输出脱敏），默认关闭 */
    streamerMode: false,
    streamerMaskAlways: false,
    overlayPosStreamerMask: { x: -1, y: -1 },
    overlayPosStreamerMaskBg: { x: -1, y: -1 },
  };
}

export class SettingsStore {
  private data: AppSettings;
  /** 最近一次成功/原始磁盘形态；codec 暂不可用时必须原样保留。 */
  private persistedSecrets: Partial<Record<(typeof SECRET_KEYS)[number], string>> = {};
  private dirtySecrets = new Set<(typeof SECRET_KEYS)[number]>();

  constructor(
    private file: string,
    defaults: AppSettings,
    private secretCodec?: SettingsSecretCodec,
  ) {
    // 损坏文件自动备份为 .corrupt-* 并回退默认值（readJsonObjectSafe 语义）；
    // 磁盘上不认识的键直接丢弃，避免被篡改的 settings.json 把脏键带进 state 广播
    const loaded = readJsonObjectSafe<Record<string, unknown>>(file, {});
    const clean = sanitizeStoredSettings(loaded);
    let migrateSecrets = false;
    for (const key of SECRET_KEYS) {
      const value = clean[key];
      if (typeof value !== 'string' || !value) continue;
      this.persistedSecrets[key] = value;
      if (value.startsWith(ENCRYPTED_SECRET_PREFIX)) {
        clean[key] = this.secretCodec?.decrypt(value) ?? '';
      } else if (this.secretCodec) {
        migrateSecrets = true;
      }
    }
    this.data = { ...defaults, ...clean };
    if (migrateSecrets) this.save();
  }

  get all(): AppSettings {
    return this.data;
  }

  set(patch: Partial<AppSettings>): AppSettings {
    const previousData = this.data;
    const previousDirty = new Set(this.dirtySecrets);
    for (const key of SECRET_KEYS) {
      if (Object.prototype.hasOwnProperty.call(patch, key)) this.dirtySecrets.add(key);
    }
    this.data = { ...this.data, ...patch };
    try {
      this.save();
    } catch (error) {
      this.data = previousData;
      this.dirtySecrets = previousDirty;
      throw error;
    }
    return this.data;
  }

  private save(): void {
    const persisted: AppSettings = { ...this.data };
    const nextSecrets: Partial<Record<(typeof SECRET_KEYS)[number], string>> = {};
    if (this.secretCodec) {
      for (const key of SECRET_KEYS) {
        const value = persisted[key];
        if (!value) {
          // decrypt 暂失败产生的运行时空值不等于用户主动清空。
          persisted[key] = this.dirtySecrets.has(key)
            ? ''
            : (this.persistedSecrets[key] ?? '');
        } else {
          const encrypted = this.secretCodec.encrypt(value);
          if (encrypted === undefined && this.dirtySecrets.has(key)) {
            throw new Error('secret encryption unavailable');
          }
          persisted[key] = encrypted ?? this.persistedSecrets[key] ?? '';
        }
        nextSecrets[key] = persisted[key];
      }
    }
    writeJsonAtomic(this.file, persisted, 2);
    for (const key of SECRET_KEYS) {
      if (nextSecrets[key] !== undefined) this.persistedSecrets[key] = nextSecrets[key];
      this.dirtySecrets.delete(key);
    }
  }
}
