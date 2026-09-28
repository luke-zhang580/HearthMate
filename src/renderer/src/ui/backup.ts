/**
 * 备份 / 恢复 / 打开备份目录（IR2-G-05）：设置页「数据与备份」一行与状态页结论条「更多」共用这一份
 * 动作，反馈口径只有一套。战绩页页头的「备份数据」按钮已按用户裁决去掉（备份只留设置页）。
 *
 * 此前「备份」只在战绩页页头、成功时只写一串文件名（不知道存在哪）；「恢复」藏在状态页「更多」里，
 * 与「备份」同一枚上传图标。现在设置页那一行三个按钮并排（普通 / 专家两种形态都在），
 * 备份成功说出落在哪个目录、toast 直接带「打开备份目录」。
 */
import { fmt, fmtPlural, t } from '../shared/i18n.js';
import { userErrText } from './errText.js';
import { toast, toastErr, withButtonLoading } from './toast.js';

type BackupApi = Pick<MainApi, 'backupData' | 'openBackupsDir' | 'restoreData'>;

/** 行内结果槽（可选）；没有就只走 toast */
type BackupReport = (kind: 'ok' | 'info' | 'err', text: string) => void;

/** 打开 `userData/backups`；失败走错误 toast */
export async function openBackupsFolder(api: BackupApi): Promise<void> {
  try {
    const res = await api.openBackupsDir();
    if (!res.ok) toastErr(t('status.openBackupsFailed'));
  } catch {
    toastErr(t('status.openBackupsFailed'));
  }
}

/**
 * 立即备份。成功文案带落地目录与文件数（`matches.backup.ok`），toast 带「打开备份目录」；
 * 宿主回包的 `path` 就是这次发布的备份目录（`ipc/data.rs` `run_backup_with`）。
 * 自身吞掉一切异常：调用方不必再包 try。
 */
export async function runBackupData(
  api: BackupApi,
  btn: HTMLButtonElement | null,
  report?: BackupReport,
): Promise<void> {
  const say = (kind: 'ok' | 'info' | 'err', text: string): void => report?.(kind, text);
  try {
    const res = await withButtonLoading(btn, () => api.backupData());
    if (res.ok && res.copied.length) {
      const text = fmtPlural('matches.backup.ok', res.copied.length, { path: res.path || '—' });
      say('ok', text);
      toast('ok', text, {
        action: { label: t('btn.openBackups'), onClick: () => void openBackupsFolder(api) },
      });
    } else if (res.ok) {
      say('info', t('matches.backup.empty'));
      toast('info', t('matches.backup.empty'));
    } else if (res.error === 'cancel') {
      say('info', t('matches.backup.cancel'));
      toast('info', t('matches.backup.cancel'));
    } else {
      say('err', t('matches.backup.err'));
      toastErr(t('matches.backup.err'));
    }
  } catch {
    say('err', t('matches.backup.err'));
    toastErr(t('matches.backup.err'));
  }
}

/**
 * 从备份恢复（M8 / CR-44）：主进程选目录、确认、只暂存并写标记，随即自动重启；
 * 下次启动在任何 store 打开前换入（内存旧态的退出 flush 不会盖掉恢复结果）。
 */
export async function runRestoreData(api: BackupApi, btn: HTMLButtonElement | null): Promise<void> {
  await withButtonLoading(btn, async () => {
    try {
      const res = await api.restoreData();
      if (res.ok) toast('ok', fmtPlural('status.restoreDone', res.restored?.length ?? 0));
      else if (res.error === 'empty') toastErr(t('status.restoreEmpty'));
      else if (res.error !== 'cancel') toastErr(t('status.restoreFailed'));
    } catch (err) {
      // IR2-E-35 残留（r8）：IPC 异常原文（`EBUSY: resource busy or locked, rename matches.json`）此前原样进 toast；
      // 换成短因（权限 / 占用 / 磁盘…），认不出的系统串给通用说法
      const why = err instanceof Error && err.message ? userErrText(err.message, t) : '';
      toastErr(why ? fmt('status.restoreFailedWhy', { err: why }) : t('status.restoreFailed'));
    }
  });
}
