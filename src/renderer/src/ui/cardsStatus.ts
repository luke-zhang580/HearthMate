import { formatByteCount } from '../../../shared/format.js';
import type { CardsDbVM } from '../../../shared/contract/index.js';

type Translate = (key: string) => string;
type Interpolate = (key: string, vars: Record<string, string | number>) => string;

/** 卡库下载在途：真实字节 + 可计算时的百分比。 */
export function cardsDownloadingText(
  db: CardsDbVM,
  lang: string | undefined,
  t: Translate,
  fmt: Interpolate,
): string {
  const received = db.downloadedBytes;
  if (received == null || !Number.isFinite(received)) return t('cards.downloading');
  const receivedText = formatByteCount(received, lang);
  const total = db.totalBytes;
  if (total == null || !Number.isFinite(total) || total <= 0) {
    return fmt('cards.downloadingBytes', { received: receivedText });
  }
  const percent = Math.min(100, Math.max(0, Math.floor((received / total) * 100)));
  return fmt('cards.downloadingProgress', {
    received: receivedText,
    total: formatByteCount(total, lang),
    percent,
  });
}
