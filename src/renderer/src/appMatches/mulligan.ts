/**
 * 留牌统计（F1-02，WP-4B）：战绩页的「留牌统计」卡 + 展开行里本局的「留牌对比」。
 *
 * - 统计卡读 get-match-summary 的 `mulligan`（服务端全量，与其余汇总同一遍筛选，口径见
 *   hm-data matches/insights.rs）：按「卡组 × 对阵职业」选一组，逐张列起手次数、留牌率、
 *   留下 / 换掉时胜率、与云端建议一致；分出胜负的局数不到样本下限的行灰显并写「样本不足」；
 * - 留牌对比读单局 `MatchRecord.mulligan`：起手逐张「留 / 换」+ 调度时的云端建议 + 换入的牌。
 *
 * 组的选择是本页的临时状态（不进筛选键、不重新拉取），换组只重画表体。
 */
import type {
  MatchMulligan,
  MulliganGroupStat,
  MulliganSummary,
} from '../../../shared/contract/index.js';
import {
  mulliganAdviceAgreement,
  mulliganDecisions,
  mulliganDrawn,
  pctOrNull,
} from '../../../shared/matchInsights.js';
import { t, fmt } from '../shared/i18n.js';
import { tEnum } from '../shared/format.js';
import { setTip } from '../ui/tip.js';
import { q } from './ui.js';

/** 当前选中的组（`deckKey|oppClass`，全部对手记 `*`）；组不在新数据里时回到第一组 */
let selectedGroup = '';
/** 上一次画卡用的摘要：换组时直接重画表体 */
let lastSummary: MulliganSummary | null = null;

function groupKey(g: MulliganGroupStat): string {
  return `${g.deckKey}|${g.oppClass ?? '*'}`;
}

function deckLabel(g: MulliganGroupStat): string {
  if (g.deckName) return g.deckName;
  if (g.deckKey === '_') return t('matches.mulligan.noDeck');
  return g.myClass ? tEnum('class', g.myClass) : t('misc.unknown');
}

function oppLabel(g: MulliganGroupStat): string {
  if (g.oppClass == null) return t('matches.mulligan.allOpp');
  return g.oppClass === '_' ? t('misc.unknown') : tEnum('class', g.oppClass);
}

function pctText(num: number, den: number): string {
  const p = pctOrNull(num, den);
  return p == null ? '—' : `${p}%`;
}

/** 「样本不足」标记：○ + 文字（形状通道，§3.8） */
function lowSampleMark(minSample: number): HTMLElement {
  const span = document.createElement('span');
  span.className = 'shape pre sample mulligan-low-sample';
  span.textContent = t('matches.mulligan.lowSample');
  setTip(span, fmt('matches.mulligan.lowSampleTip', { n: minSample }));
  return span;
}

function renderGroupLine(host: HTMLElement, g: MulliganGroupStat, minSample: number): void {
  host.replaceChildren();
  const parts = [
    fmt('matches.mulligan.groupLine', { games: g.games, rate: pctText(g.wins, g.decided) }),
  ];
  parts.push(
    g.adviceN > 0
      ? fmt('matches.mulligan.adviceLine', {
          rate: pctText(g.adviceAgree, g.adviceN),
          agree: g.adviceAgree,
          n: g.adviceN,
        })
      : t('matches.mulligan.noAdvice'),
  );
  const text = document.createElement('span');
  text.textContent = parts.join(' · ');
  host.append(text);
  if (!g.reliable) host.append(' ', lowSampleMark(minSample));
}

function renderGroupTable(body: HTMLElement, g: MulliganGroupStat, minSample: number): void {
  body.replaceChildren();
  for (const c of g.cards) {
    const tr = document.createElement('tr');
    tr.dataset.cardId = c.cardId;
    if (!c.reliable) tr.classList.add('mulligan-row-low');
    const nameTd = document.createElement('td');
    const name = document.createElement('span');
    name.textContent = c.name || c.cardId;
    nameTd.append(name);
    if (!c.reliable) nameTd.append(' ', lowSampleMark(minSample));
    setTip(nameTd, c.name || c.cardId);
    const num = (text: string, tip?: string): HTMLTableCellElement => {
      const td = document.createElement('td');
      td.className = 'num';
      td.textContent = text;
      if (tip) setTip(td, tip);
      return td;
    };
    tr.append(
      nameTd,
      num(String(c.offered)),
      num(pctText(c.kept, c.offered), `${c.kept}/${c.offered}`),
      num(pctText(c.keptWins, c.keptDecided), `${c.keptWins}/${c.keptDecided}`),
      num(pctText(c.replacedWins, c.replacedDecided), `${c.replacedWins}/${c.replacedDecided}`),
      num(
        c.adviceN > 0 ? pctText(c.adviceAgree, c.adviceN) : '—',
        c.adviceN > 0 ? `${c.adviceAgree}/${c.adviceN}` : undefined,
      ),
    );
    body.append(tr);
  }
}

function renderSelected(): void {
  const summary = lastSummary;
  const line = q('#matches-mulligan-summary');
  const body = q('#matches-mulligan-body');
  if (!summary || !line || !body) return;
  const g = summary.groups.find((x) => groupKey(x) === selectedGroup) ?? summary.groups[0];
  if (!g) return;
  renderGroupLine(line, g, summary.minSample);
  renderGroupTable(body, g, summary.minSample);
}

/** 留牌统计卡：摘要没有 `mulligan`（筛选范围里没有带调度记录的对局）时整卡隐藏 */
export function renderMulliganStats(summary: MatchSummary | undefined): void {
  const card = q('#matches-mulligan');
  if (!card) return;
  const data = summary?.mulligan;
  if (!data || !data.groups.length) {
    card.classList.add('hidden');
    lastSummary = null;
    return;
  }
  card.classList.remove('hidden');
  lastSummary = data;
  const sel = q<HTMLSelectElement>('#matches-mulligan-group');
  if (sel) {
    if (!data.groups.some((g) => groupKey(g) === selectedGroup)) {
      selectedGroup = groupKey(data.groups[0]!);
    }
    sel.replaceChildren();
    for (const g of data.groups) {
      const opt = document.createElement('option');
      opt.value = groupKey(g);
      opt.textContent = fmt('matches.mulligan.groupOption', {
        deck: deckLabel(g),
        opp: oppLabel(g),
        n: g.games,
      });
      sel.append(opt);
    }
    sel.value = selectedGroup;
    // 监听挂一次：记在节点上（整页重建 / 测试换 DOM 时新节点会重新挂）
    if (sel.dataset.bound !== '1') {
      sel.dataset.bound = '1';
      sel.addEventListener('change', () => {
        selectedGroup = sel.value;
        renderSelected();
      });
    }
  }
  renderSelected();
}

/** 展开行里的「留牌对比」：起手逐张留 / 换 + 调度时的建议 + 换入；没有调度记录返回 null */
export function renderMatchMulligan(m: MatchMulligan | undefined): HTMLElement | null {
  if (!m || !m.initial.length) return null;
  const wrap = document.createElement('div');
  wrap.className = 'match-mulligan';
  const title = document.createElement('h3');
  title.textContent = t('matches.mulligan.detailTitle');
  wrap.append(title);

  const list = document.createElement('ul');
  list.className = 'match-mulligan-list';
  for (const d of mulliganDecisions(m)) {
    const li = document.createElement('li');
    li.className = d.kept ? 'mull-kept' : 'mull-replaced';
    const name = document.createElement('span');
    name.className = 'mull-card';
    name.textContent = d.name || d.cardId;
    const verdict = document.createElement('span');
    verdict.className = d.kept ? 'chip ok' : 'chip';
    verdict.textContent = t(d.kept ? 'matches.mulligan.kept' : 'matches.mulligan.replaced');
    li.append(name, verdict);
    if (d.advice) {
      const advice = document.createElement('span');
      // 与建议一致 info、不一致 warn、中性（均可）不上色
      advice.className = d.agree === undefined ? 'chip' : d.agree ? 'chip info' : 'chip warn';
      advice.textContent = t(
        d.advice === 'keep'
          ? 'overlay.mullAdvKeep'
          : d.advice === 'swap'
            ? 'overlay.mullAdvSwap'
            : 'overlay.mullAdvMid',
      );
      li.append(advice);
    }
    list.append(li);
  }
  wrap.append(list);

  const drawn = mulliganDrawn(m);
  const meta: string[] = [];
  if (drawn.length) {
    meta.push(
      fmt('matches.detailField', {
        label: t('matches.mulligan.drawn'),
        value: drawn.map((c) => c.name || c.cardId).join(' / '),
      }),
    );
  }
  const { agree, n } = mulliganAdviceAgreement(m);
  if (n > 0) meta.push(fmt('matches.mulligan.detailAdvice', { agree, n }));
  if (meta.length) {
    const line = document.createElement('p');
    line.className = 'hint';
    line.textContent = meta.join(' · ');
    wrap.append(line);
  }
  return wrap;
}
