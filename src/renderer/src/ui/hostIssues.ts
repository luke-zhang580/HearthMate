/**
 * 宿主结构化问题的本地化文案（IR-E-05 / IR-E-08 / IR-H-10）。
 *
 * 宿主此前下发拼好的展示串：日志摄入是 watcher 英文串 + 解析器英文串 + 竞技场积压中文串
 * （全角分号）拼成的一句，内存侧车失败是英文常量 `sidecar error`，热键注册失败只给第一个失败的
 * 加速键——两种语言的界面都会出现混语言句子，或把错误挂错行。现在宿主给结构化字段
 * （`hs.logIngestIssues` / `hs.hotkeyRegisterFailures`），这里按 i18n 拼句；宿主的原文只进悬停提示。
 */
import { SETTING_ROWS } from '../../../shared/settingsMeta.js';
import type { HotkeyRegisterFailure, HsVM, IngestIssue } from '../../../shared/contract/index.js';
import { fmt, fmtPlural, t } from '../shared/i18n.js';

/** 一条日志摄入故障 → 本地化短句（原始诊断 `detail` 不进正文，见 {@link ingestTip}） */
function ingestIssueText(issue: IngestIssue): string {
  // 五句都带计数 {n}：走 fmtPlural，英文 n = 1 取 `.one`（「1 line」而不是「1 lines」，D1-10）
  const vars = { file: issue.file ?? '' };
  switch (issue.kind) {
    case 'catchup-skipped':
      return fmtPlural('status.ingest.catchupSkipped', issue.n, vars);
    case 'read-failing':
      return fmtPlural('status.ingest.readFailing', issue.n, vars);
    case 'parse-errors':
      return fmtPlural('status.ingest.parseErrors', issue.n, vars);
    case 'power-silent':
      return fmtPlural('status.ingest.powerSilent', issue.n, vars);
    case 'arena-dropped':
      return fmtPlural('status.ingest.arenaDropped', issue.n, vars);
  }
}

/**
 * 状态页「日志摄入」行的正文：有结构化问题就逐条本地化；只有诊断串（旧宿主）时给一句
 * 本地化的笼统说法，诊断串进悬停。都没有返回空串（行隐藏）。
 */
export function ingestText(hs: Pick<HsVM, 'logIngestIssues' | 'logIngestError'>): string {
  const issues = hs.logIngestIssues ?? [];
  if (issues.length) return issues.map(ingestIssueText).join(t('list.sepClause'));
  return hs.logIngestError ? t('status.ingest.unknown') : '';
}

/** 悬停提示：正文 + 宿主的原始诊断（英文诊断串 / 各条的 detail），便于反馈时照抄 */
export function ingestTip(
  shown: string,
  hs: Pick<HsVM, 'logIngestIssues' | 'logIngestError'>,
): string {
  const raw = hs.logIngestError ?? '';
  const details = (hs.logIngestIssues ?? [])
    .map((i) => i.detail ?? '')
    .filter((d) => d && !raw.includes(d));
  return [shown, raw, ...details].filter(Boolean).join('\n');
}

/**
 * 注册失败的热键清单（IR-E-08）。旧宿主只给 `hotkeyRegisterError`（第一个失败的加速键，
 * 口径上挂在「显示 / 隐藏悬浮层」那一行），退化成同样的一条。
 */
export function hotkeyFailuresOf(
  hs: Pick<HsVM, 'hotkeyRegisterFailures' | 'hotkeyRegisterError'> | undefined,
): HotkeyRegisterFailure[] {
  if (!hs) return [];
  if (hs.hotkeyRegisterFailures?.length) return hs.hotkeyRegisterFailures;
  return hs.hotkeyRegisterError
    ? [{ key: 'hotkeyToggleOverlay', accel: hs.hotkeyRegisterError }]
    : [];
}

/** 设置键 → 设置页那一行的控件 id（深链锚点）；登记面外的键回落到「显示 / 隐藏悬浮层」 */
export function hotkeyRowId(key: string | undefined): string {
  return SETTING_ROWS.find((row) => row.key === key)?.id ?? 'set-hotkey';
}

/**
 * 内存侧车读到的场景整型（`SceneMgr.Mode`）→ 场景名（IR-E-05：此前上屏裸场景号「场景 2」）。
 * 只收已有场景文案、编号确定的几档（与 hm-memory 的 `SCENE_DRAFT = 10` 同一张枚举表），
 * 其余照旧给编号。
 */
const MEM_SCENE_NAMES: Readonly<Record<number, string>> = {
  1: 'STARTUP',
  2: 'LOGIN',
  3: 'HUB',
  4: 'GAMEPLAY',
  5: 'COLLECTIONMANAGER',
  6: 'PACKOPENING',
  7: 'TOURNAMENT',
  8: 'FRIENDLY',
  10: 'DRAFT',
  13: 'ADVENTURE',
  16: 'BACON',
};

export function memSceneText(scene: number): string {
  const name = MEM_SCENE_NAMES[scene];
  return name ? t(`scene.${name}`) : fmt('status.memReader.scene', { n: scene });
}
