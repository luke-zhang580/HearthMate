/**
 * settings.json 版本化迁移。
 * 加载：按版本依次跑迁移函数，再交给 sanitize。
 * 保存：由 SettingsStore 写入当前版本（未来版本文件不降级）。
 */
import { SETTING_SCHEMA } from './settingsSchema';

/** 当前写入磁盘的版本。v1 = 历史无 settingsVersion 字段的文件。 */
export const CURRENT_SETTINGS_VERSION = 3;
export const LEGACY_SETTINGS_VERSION = 1;

type SettingsMigration = (raw: Record<string, unknown>) => Record<string, unknown>;

/**
 * fromVersion → 产出 fromVersion+1 的迁移函数。
 * 升到 v4 时在此登记 3: migrateV3toV4（空位）。
 *
 * 缺省值变化**不配迁移**：settings.json 是全量落盘，盘上写着什么就是什么，
 * 新缺省只对没有该键的文件（全新安装 / 新增键）生效。2026-09-19 把
 * `minimizeToTray` 缺省翻到 true 时刻意没加 v3→v4——老用户盘上的 false
 * 是他们当前的实际行为，升级不该替他们改掉。
 */
export const SETTINGS_MIGRATIONS: Record<number, SettingsMigration> = {
  1: migrateV1toV2,
  2: migrateV2toV3,
};

/**
 * v1→v2：全量落盘无法区分「用户主动关」与「旧默认写入」，
 * 一次性把云统计与内存侧车重置为新默认 true。
 */
export function migrateV1toV2(raw: Record<string, unknown>): Record<string, unknown> {
  return {
    ...raw,
    cloudStatsEnabled: true,
    memoryReaderEnabled: true,
  };
}

/**
 * v2→v3：UI 升级引入就绪旅程与「普通 / 专家」模式。
 * 老用户升级**不得**被改现状：标记引导已完成，并落到 `expert`——
 * 他们习惯的就是现在这套完整界面，不该在升级后被悄悄砍简。
 * 默认 `normal` 只对全新安装生效（settings.defaultSettings）。
 */
export function migrateV2toV3(raw: Record<string, unknown>): Record<string, unknown> {
  return {
    ...raw,
    onboardingDone: true,
    uiMode: 'expert',
  };
}

export function readSettingsVersion(raw: Record<string, unknown>): number {
  const v = raw.settingsVersion;
  if (typeof v === 'number' && Number.isInteger(v) && v >= 1) return v;
  // 全新安装（文件不存在 → 空对象）没有历史可迁：直接当前版本，不跑 v1→v2 翻转（M-25）。
  if (Object.keys(raw).length === 0) return CURRENT_SETTINGS_VERSION;
  // 键缺失 = 历史 v1 文件；键存在但格式非法（字符串/小数/负数=手改或损坏）
  // 按当前版本处理：不跑带副作用的迁移（如 v1→v2 强制翻转开关），宁可少迁不误迁。
  if (v === undefined) return LEGACY_SETTINGS_VERSION;
  return CURRENT_SETTINGS_VERSION;
}

export function collectUnknownSettings(raw: Record<string, unknown>): Record<string, unknown> {
  const leftover: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(raw)) {
    if (key === 'settingsVersion') continue;
    if (!Object.prototype.hasOwnProperty.call(SETTING_SCHEMA, key)) leftover[key] = value;
  }
  return leftover;
}

interface SettingsMigrateResult {
  data: Record<string, unknown>;
  version: number;
  /** 发生了迁移，调用方应回写磁盘 */
  migrated: boolean;
  /** 磁盘版本高于当前：不跑迁移、不降版本、保留未知键 */
  future: boolean;
  leftover: Record<string, unknown>;
  /**
   * 迁移表缺步（v(n)→v(n+1) 没登记）：停在能到达的最高版本，不抛（M-25）。
   * 调用方不回写、版本号保持原样，下次启动（修好迁移表后）再补跑。
   */
  error?: string;
}

export function migrateStoredSettings(raw: Record<string, unknown>): SettingsMigrateResult {
  const version = readSettingsVersion(raw);
  if (version > CURRENT_SETTINGS_VERSION) {
    return {
      data: { ...raw },
      version,
      migrated: false,
      future: true,
      leftover: collectUnknownSettings(raw),
    };
  }
  let data = { ...raw };
  let current = version;
  while (current < CURRENT_SETTINGS_VERSION) {
    const step = SETTINGS_MIGRATIONS[current];
    if (!step) {
      // 缺步不是用户数据的错：不能让构造点（onAppReady）因此炸掉成僵尸进程（M-02）。
      const error = `settings migration missing: v${current} → v${current + 1}`;
      console.warn('[settings]', error);
      data.settingsVersion = current;
      return { data, version: current, migrated: false, future: false, leftover: {}, error };
    }
    data = step(data);
    current += 1;
  }
  data.settingsVersion = CURRENT_SETTINGS_VERSION;
  return {
    data,
    version: CURRENT_SETTINGS_VERSION,
    migrated: version < CURRENT_SETTINGS_VERSION,
    future: false,
    leftover: {},
  };
}
