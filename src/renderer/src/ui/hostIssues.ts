/**
 * 宿主结构化问题的本地化文案（IR-E-05 / IR-E-08 / IR-H-10 / IR2-J-12）。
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
  // 六句都带计数 {n}：走 fmtPlural，英文 n = 1 取 `.one`（「1 line」而不是「1 lines」，D1-10）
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
    case 'lines-skipped':
      return fmtPlural('status.ingest.linesSkipped', issue.n, vars);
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

/** 设置键 → 那一行的标签（「切换悬浮层全局热键」「显隐：对手面板」…）；认不出的键原样返回 */
function hotkeyRowLabel(key: string | undefined): string {
  const labelKey = SETTING_ROWS.find((row) => row.key === key)?.labelKey;
  return labelKey ? t(labelKey) : (key ?? '');
}

/** 宿主判定为「与本应用另一项热键同一组合」的失败（IR2-J-12） */
function isDuplicateHotkey(f: HotkeyRegisterFailure): boolean {
  return f.reason === 'duplicate';
}

/**
 * 状态页热键行的正文（IR2-J-12）：系统拒绝注册的（多为被其它程序占用）与本应用内重复的分开说——
 * 此前一律「可能被其它程序占用」，自家两项撞了同一组合，用户去找别的程序。
 */
export function hotkeyStatusText(failures: readonly HotkeyRegisterFailure[]): string {
  const accels = (list: readonly HotkeyRegisterFailure[]): string =>
    list.map((f) => f.accel).join(t('list.sep'));
  const dup = failures.filter(isDuplicateHotkey);
  const other = failures.filter((f) => !isDuplicateHotkey(f));
  const parts: string[] = [];
  if (other.length) parts.push(fmt('status.hotkeyRegisterFailed', { accel: accels(other) }));
  if (dup.length) parts.push(fmt('status.hotkeyDuplicate', { accel: accels(dup) }));
  return parts.join(t('list.sepClause'));
}

/**
 * 设置页某一行热键的错误文案：重复的点名先占用这个组合的那一行（与录制时的就地预检同一句
 * `settings.hotkeyDuplicate`），其余按「注册失败（可能被其它程序占用）」说。
 */
export function hotkeyRowErrorText(f: HotkeyRegisterFailure): string {
  if (isDuplicateHotkey(f))
    return fmt('settings.hotkeyDuplicate', {
      accel: f.accel,
      name: hotkeyRowLabel(f.conflictsWith),
    });
  return fmt('status.hotkeyRegisterFailed', { accel: f.accel });
}
