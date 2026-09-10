/**
 * IO 按钮：导出 CSV / 备份 / 分享图。
 */
import { t, fmt } from '../shared/i18n.js';
import { onAsync } from '../shared/dom.js';
import { host, st } from './state.js';
import { filteredMatches, matchFilterKey } from './filters.js';
import { buildShareImageDataUrl } from './share.js';

/** IO 按钮：导出 CSV / 备份 / 分享图。 */
export function bindMatchesIoButtons(): void {
  const setIoMsg = (ok: boolean, text: string) => {
    const msg = host.$('#matches-io-msg');
    msg.textContent = text;
    msg.className = ok ? 'hint ok' : 'hint';
  };

  onAsync(host.$('#btn-export-csv'), 'click', async () => {
    const btn = host.$('#btn-export-csv') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await host.api.exportMatchesCsv();
      if (res.ok && res.path) setIoMsg(true, fmt('matches.export.ok', { path: res.path }));
      else
        setIoMsg(false, t(res.error === 'cancel' ? 'matches.export.cancel' : 'matches.export.err'));
    } catch {
      setIoMsg(false, t('matches.export.err'));
    } finally {
      host.syncActionButtons();
    }
  });

  onAsync(host.$('#btn-backup'), 'click', async () => {
    const btn = host.$('#btn-backup') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const res = await host.api.backupData();
      if (res.ok && res.copied.length)
        setIoMsg(true, fmt('matches.backup.ok', { files: res.copied.join(', ') }));
      else if (res.ok) setIoMsg(false, t('matches.backup.empty'));
      else
        setIoMsg(false, t(res.error === 'cancel' ? 'matches.backup.cancel' : 'matches.backup.err'));
    } catch {
      setIoMsg(false, t('matches.backup.err'));
    } finally {
      // #btn-backup 不在 syncActionButtons 里：必须就地复位，否则本会话永久禁用（R-03）
      btn.disabled = false;
      host.syncActionButtons();
    }
  });

  onAsync(host.$('#btn-share-image'), 'click', async () => {
    const btn = host.$('#btn-share-image') as HTMLButtonElement;
    btn.disabled = true;
    try {
      const summary =
        st.matchesSummaryKey === matchFilterKey() ? (st.matchesSummary ?? undefined) : undefined;
      const dataURL = buildShareImageDataUrl(filteredMatches(), summary);
      const res = await host.api.saveShareImage(dataURL);
      if (res.ok && res.path) setIoMsg(true, fmt('matches.share.ok', { path: res.path }));
      else if (res.error === 'cancel') setIoMsg(false, t('matches.share.cancel'));
      else setIoMsg(false, t('matches.share.err'));
    } catch {
      setIoMsg(false, t('matches.share.err'));
    } finally {
      host.syncActionButtons();
    }
  });
}
