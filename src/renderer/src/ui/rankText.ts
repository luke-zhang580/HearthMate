/**
 * 段位文案（D1-20 / D2-10）：按 locale 拼「钻石 5」「Legend #1234」。
 *
 * 宿主下发的 `hs.memReader.rank` 是 Rust `format_rank` 拼好的中文诊断串（「标准段5★3 / 狂野传奇#1234」），
 * 英文界面原样上屏；段位折线末点此前也只会标传说名次。两处改用结构化的 RankMedal / RankDetail
 * 经本模块格式化，`rank` 串只留作诊断。
 */
import { rankMedalParts } from '../../../shared/matches.js';
import type { RankDetail, RankMedal } from '../../../shared/contract/index.js';
import { t } from '../shared/i18n.js';

/** 单个段位：`钻石 5` / `传说 #1234`；读不出段位返回空串 */
export function rankText(rank: RankMedal | undefined): string {
  const parts = rankMedalParts(rank);
  if (!parts) return '';
  if ('legend' in parts) return `${t('slice.legend')} #${parts.legend}`;
  return `${t(`rank.${parts.tier}`)} ${parts.n}`;
}

/** 标准 / 狂野两档：`标准 钻石 5 / 狂野 传说 #1234`；两档都读不出返回空串 */
export function rankDetailText(detail: RankDetail | undefined): string {
  if (!detail) return '';
  const out: string[] = [];
  for (const [ft, medal] of [
    ['FT_STANDARD', detail.standard],
    ['FT_WILD', detail.wild],
  ] as const) {
    const text = rankText(medal);
    if (text) out.push(`${t(`ft.${ft}`)} ${text}`);
  }
  return out.join(' / ');
}
