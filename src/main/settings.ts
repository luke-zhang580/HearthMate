import * as fs from 'node:fs';
import * as path from 'node:path';
import { defaultCounterModes } from './hs/specialCounters';
import {
  readJsonObjectSafe,
  writeJsonAtomic,
  writeJsonAtomicAsync,
  type JsonCorruptInfo,
} from './fsSafe';
import { CURRENT_SETTINGS_VERSION, migrateStoredSettings } from './settingsMigrate';
import { sanitizeStoredSettings } from './settingsSchema';
import { SKIN_SETTING_DEFAULTS } from '../shared/skin.js';
import type { AppSettings, StoreIssue } from './types';

export { CURRENT_SETTINGS_VERSION } from './settingsMigrate';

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
    /* 模块开关按下面的 `uiMode: 'normal'` 落，口径单源 shared/uiMode.uiModeShowPatch
       （uiMode.test.ts 逐键锁死两边一致）。此前这里 14 键全 true，而「普通模式关掉
       持续物 / 入场顺序 / 发现助手 / 机制计数器」只在用户点完引导第 5 步、或在设置页
       扳开关时才落——中间那段时间全新安装拿到的是「普通模式外壳 + 全部模块」：
       54 项机制计数器、入场顺序、发现助手、持续物全在，正是要治的那个「太复杂」。
       老用户不受影响：v2→v3 迁移落 expert，且他们文件里这些键本来就有值，
       `{ ...defaults, ...clean }` 里 clean 压过默认值。 */
    showOpponentPanel: true,
    showSecrets: true,
    showOppHandMarkers: true,
    showCounters: false,
    counterModes: defaultCounterModes(), // 全 auto = uiModeCounterModes('normal', …)
    showGrave: true,
    showTimer: true,
    showOppDeckGuess: true,
    // 已抽走的牌默认灰显留在原位（不是模块开关，不进 uiModeShowPatch）
    overlayShowDrawn: true,
    overlayDrawOdds: true,
    showEffects: false,
    showPlayOrder: false,
    showBgPanel: true,
    showBgSim: true,
    showDiscover: false,
    showSession: true, // 普通模式不动它（同时管状态页今日会话摘要），故不在补丁里
    autoDetectDeck: true,
    hsPath: '',
    overlayPosDeck: { x: -1, y: -1 },
    overlayPosOpp: { x: -1, y: -1 },
    overlayPosBg: { x: -1, y: -1 },
    overlayPosArena: { x: -1, y: -1 },
    overlayPosMulligan: { x: -1, y: -1 },
    overlayPosOppHandMarkers: { x: -1, y: -1 },
    overlaySizeDeck: { w: 280, h: -1 },
    overlaySizeOpp: { w: 280, h: -1 },
    /** O1：炉石切后台即隐藏悬浮层；主播模式 / 预览例外 */
    overlayHideWhenUnfocused: true,
    notifyTurnFlash: true,
    hotkeyToggleOverlay: 'Alt+H',
    /* 热键组（O5）：除整层开关外默认全空——全局热键会抢占系统按键，必须用户自己挑 */
    hotkeyToggleLock: '',
    hotkeyPanelDeck: '',
    hotkeyPanelOpp: '',
    hotkeyPanelBg: '',
    hotkeyPanelArena: '',
    hotkeyNextDeck: '',
    /**
     * 关窗最小化到托盘（2026-09-19 用户裁决：缺省由 false 改 true）。
     * 只改缺省：settings.json 是全量落盘，老用户盘上已有 `minimizeToTray: false`，
     * 读盘后原样生效，不写迁移去翻转它（settingsMigrate 里也刻意不加这一步）。
     * 关窗后能不能回来由托盘实例决定，不由本开关决定——见 mainWindowCloseShouldHide。
     */
    minimizeToTray: true,
    /** 启动时直接最小化到托盘（仅在 minimizeToTray 开启时有意义） */
    startMinimized: false,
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
    // A-18：远程 OBS 默认不连（密码派生鉴权材料会发往对端），需用户显式 opt-in
    obsAllowRemote: false,
    turnSound: false,
    turnSoundVolume: 0.5,
    twitchEnabled: false,
    twitchChannel: '',
    twitchNick: '',
    twitchOauth: '',
    httpOverlayEnabled: false,
    httpOverlayPort: 9666,
    /** 联网拉取 Firestone 公开环境统计（默认开启） */
    cloudStatsEnabled: true,
    /** 演示模式（D5）：默认关，内置样本 meta 不上屏 */
    metaDemoMode: false,
    /** 出网代理：默认跟随系统（Electron net.fetch 走 Chromium 网络栈） */
    proxyMode: 'system',
    proxyUrl: '',
    constructedRank: 'legend-diamond',
    constructedTime: 'last-patch',
    bgMmrSlice: 'mmr-100',
    bgTimeSlice: 'last-patch',
    /** 竞技场云统计时间窗（上游实测仅 last-patch / current-season 两档） */
    arenaTimeSlice: 'last-patch',
    /** 实验性只读内存侧车（默认开启） */
    memoryReaderEnabled: true,
    /** 主播模式（对手名遮罩 + 输出脱敏），默认关闭 */
    streamerMode: false,
    streamerMaskAlways: false,
    overlayPosStreamerMask: { x: -1, y: -1 },
    overlayPosStreamerMaskBg: { x: -1, y: -1 },
    /* 外观 / 皮肤（FINAL-SPEC v1.1 §7.5）：默认「石板」深色、单一蓝强调。
       出厂值单源在 shared/skin.SKIN_SETTING_DEFAULTS —— 设置页的「恢复默认外观」吃同一份 */
    ...SKIN_SETTING_DEFAULTS,
    /* 引导：全新安装从第 1 步开始；老用户由 v2→v3 迁移置 true / 'all'（§5.2 / §11-10） */
    onboardingDone: false,
    onboardingStep: 0,
    uiMode: 'normal',
    prevSettingsSnapshot: '{}',
    overlayHintsSeen: 0,
    lastSeenVersion: '',
    settingsVersion: CURRENT_SETTINGS_VERSION,
  };
}

/** settings.json 存在但 I/O 读失败时拒绝一切落盘的错误标识（防默认值覆盖用户设置） */
export const SETTINGS_LOAD_FAILED = 'settings load failed; refusing to overwrite settings.json';

/**
 * 高频几何写入的合并窗口（M6）：面板拖动 / 缩放期间只在停手后写一次。
 * 比悬浮层自身 250ms 的位置上报节拍长一档，一次拖动合成一次写盘。
 */
export const SETTINGS_WRITE_DEBOUNCE_MS = 400;

export class SettingsStore {
  private data: AppSettings;
  /** 待写的合并结果（M6）：setDeferred 置位，flush / set / 定时器落盘后清 */
  private deferredPending = false;
  private deferredTimer: ReturnType<typeof setTimeout> | null = null;
  /** 最近一次成功/原始磁盘形态；codec 暂不可用时必须原样保留。 */
  private persistedSecrets: Partial<Record<(typeof SECRET_KEYS)[number], string>> = {};
  private dirtySecrets = new Set<(typeof SECRET_KEYS)[number]>();
  /** 未来版本文件里 sanitize 会丢掉的未知键；保存时原样写回，避免降级破坏。 */
  private futureUnknown: Record<string, unknown> = {};
  /**
   * 文件存在但读取遭遇 I/O 故障（权限锁定/杀软占用等）：本次会话内存中按默认值
   * 运行，但禁止任何写盘——否则暂时性读失败会被当成旧版设置迁移，默认值连同
   * 空密钥立即覆盖原文件，用户设置与 Twitch token 永久丢失。
   */
  private loadFailed = false;
  private loadFailedAt: number | undefined;
  /** 坏档已备份或备份失败；备份失败时与 loadFailed 同时置位，禁止覆盖原文件。 */
  private corruptInfo: JsonCorruptInfo | undefined;
  private corruptAt: number | undefined;
  /**
   * 构造期那次「机会主义回写」（首装 / 迁移 / 密钥加密迁移）失败的原因（P2-18）。
   * 内存里的设置此刻完全正确、磁盘上的旧文件也原封没动，所以不该让应用起不来；
   * 记下原因交给状态页提示（与 QualityStore 的 persist-failed 同口径）。
   * 后续显式 set() 写成功后必须清掉，否则状态页会一直显示已恢复的旧故障（A06）。
   */
  private initialSaveError: string | undefined;
  private initialSaveErrorAt: number | undefined;

  constructor(
    private file: string,
    defaults: AppSettings,
    private secretCodec?: SettingsSecretCodec,
  ) {
    // 损坏文件自动备份为 .corrupt-* 并回退默认值（readJsonObjectSafe 语义）；
    // 先按版本迁移，再净化：认识的键校验，不认识的键默认丢弃。
    // 未来版本例外：未知键进 futureUnknown，保存时合并回去且不降 settingsVersion。
    // 文件不存在（全新安装）不算读失败；onReadError 只在存在却读不动时触发。
    // 全新安装不跑迁移（M-25），但仍要把默认值落一次盘，后续启动才有版本号可读。
    const fresh = !fs.existsSync(file);
    const loaded = readJsonObjectSafe<Record<string, unknown>>(
      file,
      {},
      () => {
        this.loadFailed = true;
        this.loadFailedAt = Date.now();
      },
      {
        onCorrupt: (info) => {
          this.corruptInfo = info;
          this.corruptAt = Date.now();
          // 没有成功备份时内存是默认值，原文件仍在：后续 set() 必须拒写，否则覆盖唯一原档。
          if (!info.backup) {
            this.loadFailed = true;
            this.loadFailedAt = this.corruptAt;
          }
        },
      },
    );
    const migrated = migrateStoredSettings(loaded);
    const clean = sanitizeStoredSettings(migrated.data);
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
    this.data = { ...defaults, ...clean, settingsVersion: migrated.version };
    if (migrated.future) this.futureUnknown = migrated.leftover;
    if ((fresh || migrateSecrets || migrated.migrated) && !this.loadFailed) {
      // best-effort：磁盘写不动（盘满 / 只读 userData / 杀软拦住 rename）时降级运行，
      // 而不是把异常抛出构造函数——那条链路会一路冒到 whenReady().catch → app.exit(1)，
      // 让用户每次重启都重跑同一次迁移、被永久锁在启动界面外（P2-18）。
      try {
        this.save();
      } catch (error) {
        this.initialSaveError = error instanceof Error ? error.message : String(error);
        this.initialSaveErrorAt = Date.now();
        console.warn('[settings] initial save failed; running from memory:', this.initialSaveError);
      }
    }
    if (this.loadFailed)
      console.warn('[settings] read failed; running on defaults, writes disabled');
  }

  get all(): AppSettings {
    return this.data;
  }

  /**
   * 构造期回写失败的原因；成功 / 未发生回写时 undefined（P2-18）。
   * 状态页据此提示「设置无法保存到磁盘」——用户显式 set() 那条路径仍然抛错并回滚。
   */
  get persistError(): string | undefined {
    return this.initialSaveError;
  }

  /** 文件存在但读失败：本次会话拒写，状态页走 read-error。 */
  get readFailed(): boolean {
    return this.loadFailed;
  }

  /**
   * 读失败 / 构造期回写失败。时间戳在故障发生时固定，恢复成功后对应项消失。
   */
  issues(): StoreIssue[] {
    const out: StoreIssue[] = [];
    if (this.corruptInfo) {
      out.push({
        store: 'settings',
        kind: 'corrupt',
        ts: this.corruptAt ?? 0,
        ...(this.corruptInfo.backup ? { backup: path.basename(this.corruptInfo.backup) } : {}),
      });
    }
    if (this.loadFailed) {
      out.push({
        store: 'settings',
        kind: 'read-error',
        ts: this.loadFailedAt ?? 0,
        detail: SETTINGS_LOAD_FAILED,
      });
    }
    if (this.initialSaveError) {
      out.push({
        store: 'settings',
        kind: 'persist-failed',
        ts: this.initialSaveErrorAt ?? 0,
        detail: this.initialSaveError,
      });
    }
    return out;
  }

  /**
   * 高频几何写入的合并入口（M6）。
   *
   * 悬浮层每次拖动 / 缩放面板都会打一次 set-setting，旧实现每次都同步写盘 + 3 次 fsync。
   * 这里只改内存并排一次防抖的**异步**原子写：丢掉最后一次面板位置无所谓，卡住主线程
   * 才是真问题。落盘失败不抛（调用方是定时器/拖动事件，抛了也没人接），记进 persistError
   * 供状态页提示。显式 set() 与 flush() 会先把待写的合并进去，顺序不会乱。
   */
  setDeferred(patch: Partial<AppSettings>): AppSettings {
    if (this.loadFailed) return this.data;
    this.data = { ...this.data, ...patch, settingsVersion: this.data.settingsVersion };
    this.deferredPending = true;
    if (this.deferredTimer) return this.data;
    this.deferredTimer = setTimeout(() => {
      this.deferredTimer = null;
      void this.flushDeferredAsync();
    }, SETTINGS_WRITE_DEBOUNCE_MS);
    this.deferredTimer.unref?.();
    return this.data;
  }

  /** 把待写的合并结果异步落盘；失败只记账 */
  private async flushDeferredAsync(): Promise<void> {
    if (!this.deferredPending || this.loadFailed) return;
    this.deferredPending = false;
    try {
      const { body, nextSecrets } = this.persistPayload();
      await writeJsonAtomicAsync(this.file, body, 2, { fsync: false });
      this.commitSecrets(nextSecrets);
      this.initialSaveError = undefined;
      this.initialSaveErrorAt = undefined;
    } catch (error) {
      this.initialSaveError = error instanceof Error ? error.message : String(error);
      this.initialSaveErrorAt = Date.now();
      console.warn('[settings] deferred save failed', this.initialSaveError);
    }
  }

  /** 退出 / 备份前把待写的合并结果同步落盘；无待写时是空操作 */
  flush(): void {
    if (this.deferredTimer) {
      clearTimeout(this.deferredTimer);
      this.deferredTimer = null;
    }
    if (!this.deferredPending) return;
    this.deferredPending = false;
    try {
      this.save();
    } catch (error) {
      console.warn('[settings] flush failed', error instanceof Error ? error.message : error);
    }
  }

  set(patch: Partial<AppSettings>): AppSettings {
    // 先把待写的合并进本次落盘：否则「拖完面板立刻改语言」会让语言那次写覆盖掉面板位置
    if (this.deferredTimer) {
      clearTimeout(this.deferredTimer);
      this.deferredTimer = null;
    }
    this.deferredPending = false;
    const previousData = this.data;
    const previousDirty = new Set(this.dirtySecrets);
    for (const key of SECRET_KEYS) {
      if (Object.prototype.hasOwnProperty.call(patch, key)) this.dirtySecrets.add(key);
    }
    this.data = { ...this.data, ...patch, settingsVersion: this.data.settingsVersion };
    try {
      this.save();
    } catch (error) {
      this.data = previousData;
      this.dirtySecrets = previousDirty;
      throw error;
    }
    this.initialSaveError = undefined;
    this.initialSaveErrorAt = undefined;
    return this.data;
  }

  private save(): void {
    // 读失败会话内一律拒写：set() 会回滚内存态并把错误抛给调用方
    //（IPC 层经 settings.saveFailed 提示用户），原文件保持原样等待下次启动恢复。
    if (this.loadFailed) throw new Error(SETTINGS_LOAD_FAILED);
    const { body, nextSecrets } = this.persistPayload();
    // M6：设置不再 fsync（rename 仍是原子的，崩溃最坏回到上一份完整设置）；
    // 战绩 / 竞技场这类不可再生的记录仍走默认的 fsync 路径。
    writeJsonAtomic(this.file, body, 2, { fsync: false });
    this.commitSecrets(nextSecrets);
  }

  /** 组装落盘内容（密钥加密后的副本），同步/异步两条路径共用 */
  private persistPayload(): {
    body: Record<string, unknown>;
    nextSecrets: Partial<Record<(typeof SECRET_KEYS)[number], string>>;
  } {
    const persisted: AppSettings = { ...this.data };
    const nextSecrets: Partial<Record<(typeof SECRET_KEYS)[number], string>> = {};
    if (this.secretCodec) {
      for (const key of SECRET_KEYS) {
        const value = persisted[key];
        if (!value) {
          // decrypt 暂失败产生的运行时空值不等于用户主动清空。
          persisted[key] = this.dirtySecrets.has(key) ? '' : (this.persistedSecrets[key] ?? '');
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
    return { body: { ...this.futureUnknown, ...persisted }, nextSecrets };
  }

  private commitSecrets(nextSecrets: Partial<Record<(typeof SECRET_KEYS)[number], string>>): void {
    for (const key of SECRET_KEYS) {
      if (nextSecrets[key] !== undefined) this.persistedSecrets[key] = nextSecrets[key];
      this.dirtySecrets.delete(key);
    }
  }
}
