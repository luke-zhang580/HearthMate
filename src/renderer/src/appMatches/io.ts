/**
 * IO 按钮：导出 CSV / 备份 / 分享图。
 * 结果一律走 toast（§4.3 四通道），`#matches-io-msg` 行内双写保留（详细路径留在页面上）。
 */
import { t, fmt } from '../shared/i18n.js';
import { onAsync } from '../shared/dom.js';
import { toast, toastErr, toastOk, withButtonLoading } from '../ui/toast.js';
import { host, st } from './state.js';
import {
  filteredMatches,
  includeArchivedSelected,
  matchFilterKey,
  matchFilterQuery,
} from './filters.js';
import { buildShareImageDataUrl } from './share.js';
import { icon, q } from './ui.js';
import { setTip } from '../ui/tip.js';

/**
 * 行内提示（§4.3 Inline）：16px 状态图标 + 12px 文字，成功与失败视觉必不同。
 * 只写 `#matches-io-msg`，缺节点就跳过。
 *
 * IR-E2-04：结果路径这类不可断行的长词会把 56px 定高的页头撑破，CSS 侧已经把它收成
 * 单行省略——这里补一份完整文本的 tooltip，省略号裁掉的部分仍然可读。
 */
export function setIoMsg(kind: 'ok' | 'err' | 'info' | 'none', text: string): void {
  const msg = q('#matches-io-msg');
  if (!msg) return;
  msg.replaceChildren();
  if (kind === 'none' || !text) {
    msg.className = 'hint';
    setTip(msg, '');
    return;
  }
  msg.className = `form-msg ${kind}`;
  msg.append(icon(kind === 'ok' ? 'i-ok-f' : kind === 'err' ? 'i-err-f' : 'i-info-f', 'ic sm f'));
  const span = document.createElement('span');
  span.textContent = text;
  msg.append(span);
  setTip(msg, text);
}

/** IO 按钮：导出 CSV / 备份 / 分享图。 */
export function bindMatchesIoButtons(): void {
  onAsync(q('#btn-export-csv'), 'click', async () => {
    const btn = q<HTMLButtonElement>('#btn-export-csv');
    try {
      // 与分享图同口径：导出的就是页面上看到的那一份，而不是无视筛选的全量
      const filter = matchFilterQuery();
      const filtered = Object.values(filter).some(Boolean);
      // 范围跟着战绩页走（D4）：页面上看得到归档，导出件里就有归档
      const includeArchived = includeArchivedSelected();
      const preserveRealNames =
        q<HTMLInputElement>('#matches-preserve-real-names')?.checked === true;
      const res = await withButtonLoading(btn, () =>
        host.api.exportMatchesCsv({ filter, includeArchived, preserveRealNames }),
      );
      if (res.ok && res.path) {
        // 带筛选时换一条文案：否则「导出了 12 行」看着像丢数据
        setIoMsg(
          'ok',
          fmt(filtered ? 'matches.export.okFiltered' : 'matches.export.ok', { path: res.path }),
        );
        toastOk(t('toast.exported'));
      } else if (res.error === 'cancel') {
        setIoMsg('info', t('matches.export.cancel'));
        toast('info', t('matches.export.cancel'));
      } else {
        setIoMsg('err', t('matches.export.err'));
        toastErr(t('matches.export.err'));
      }
    } catch {
      setIoMsg('err', t('matches.export.err'));
      toastErr(t('matches.export.err'));
    } finally {
      host.syncActionButtons();
    }
  });

  onAsync(q('#btn-backup'), 'click', async () => {
    const btn = q<HTMLButtonElement>('#btn-backup');
    try {
      const res = await withButtonLoading(btn, () => host.api.backupData());
      if (res.ok && res.copied.length) {
        setIoMsg('ok', fmt('matches.backup.ok', { files: res.copied.join(', ') }));
        toastOk(t('toast.backedUp'));
      } else if (res.ok) {
        setIoMsg('info', t('matches.backup.empty'));
        toast('info', t('matches.backup.empty'));
      } else if (res.error === 'cancel') {
        setIoMsg('info', t('matches.backup.cancel'));
        toast('info', t('matches.backup.cancel'));
      } else {
        setIoMsg('err', t('matches.backup.err'));
        toastErr(t('matches.backup.err'));
      }
    } catch {
      setIoMsg('err', t('matches.backup.err'));
      toastErr(t('matches.backup.err'));
    } finally {
      // #btn-backup 不在 syncActionButtons 里：withButtonLoading 已就地复位，
      // 这里只负责让别的按钮跟上（R-03）
      host.syncActionButtons();
    }
  });

  onAsync(q('#btn-share-image'), 'click', async () => {
    const btn = q<HTMLButtonElement>('#btn-share-image');
    try {
      const summary =
        st.matchesSummaryKey === matchFilterKey() ? (st.matchesSummary ?? undefined) : undefined;
      const res = await withButtonLoading(btn, () =>
        host.api.saveShareImage(buildShareImageDataUrl(filteredMatches(), summary)),
      );
      if (res.ok && res.path) {
        setIoMsg('ok', fmt('matches.share.ok', { path: res.path }));
        toastOk(t('toast.shared'));
      } else if (res.error === 'cancel') {
        setIoMsg('info', t('matches.share.cancel'));
        toast('info', t('matches.share.cancel'));
      } else {
        setIoMsg('err', t('matches.share.err'));
        toastErr(t('matches.share.err'));
      }
    } catch {
      setIoMsg('err', t('matches.share.err'));
      toastErr(t('matches.share.err'));
    } finally {
      host.syncActionButtons();
    }
  });
}
