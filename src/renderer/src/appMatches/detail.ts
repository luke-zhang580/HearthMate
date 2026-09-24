/**
 * 战绩明细行：卡组名/格式/时间轴/操作按钮/双方出牌/笔记。
 */
import { t, fmt, tOr, displayDeckName } from '../shared/i18n.js';
import { btnLabel } from '../shared/dom.js';
import { tEnum } from '../shared/format.js';
import { toast, toastErr, toastOk, withButtonLoading } from '../ui/toast.js';
import { host, st, hooks } from './state.js';
import { matchRecordKey } from './filters.js';
import { renderPlayedList, renderMatchTimeline } from './replay.js';
import { makeBoardReplayButton, renderBoardReplaySection } from './boardReplay.js';
import { icon, makeButton, setButtonIcon } from './ui.js';
import { renderMatchMulligan } from './mulligan.js';

/** 笔记保存提示三态（§5.5 / §4.1）：保存中 `i-loading` / 已保存 `i-ok-f` / 失败 `i-err-f` + role=alert */
type NoteHintState = 'saving' | 'ok' | 'err' | 'none';

function setNoteHint(hint: HTMLElement, state: NoteHintState, text = ''): void {
  hint.replaceChildren();
  if (state === 'none') {
    hint.className = 'match-note-hint';
    hint.setAttribute('role', 'status');
    hint.setAttribute('aria-live', 'polite');
    return;
  }
  hint.className = `match-note-hint ${state === 'saving' ? 'info' : state}`;
  // 失败必须打断读屏（§4.1「成功与失败永远不能长得一样」）
  hint.setAttribute('role', state === 'err' ? 'alert' : 'status');
  hint.setAttribute('aria-live', state === 'err' ? 'assertive' : 'polite');
  hint.append(
    icon(
      state === 'saving' ? 'i-loading' : state === 'ok' ? 'i-ok-f' : 'i-err-f',
      state === 'saving' ? 'ic sm spin' : 'ic sm f',
    ),
  );
  const span = document.createElement('span');
  span.textContent = text;
  hint.append(span);
}

/** 明细行跨列数直接取表头列数：index.html 加减列不再需要同步常量（R-25） */
export function matchTableColCount(): number {
  return document.querySelectorAll('#matches-table thead th').length || 7;
}

export function renderMatchDetailRow(m: MatchRecord): HTMLTableRowElement {
  const tr = document.createElement('tr');
  tr.className = 'match-detail-row';
  const recordKey = matchRecordKey(m);
  tr.dataset.matchKey = recordKey;
  const td = document.createElement('td');
  td.colSpan = matchTableColCount();
  td.className = 'match-detail';

  // 卡组名（竞技场空名 → 模式名）；无名字且非竞技场则不占行
  const deckLabel = displayDeckName(m.deckName, m.gameType);
  if (deckLabel) {
    const deckLine = document.createElement('div');
    deckLine.className = 'match-deck-name';
    deckLine.textContent = deckLabel;
    td.append(deckLine);
  }

  // 格式（标准/狂野/经典/扭曲）；旧记录缺 formatType 或未知格式时不占行
  if (m.formatType && m.formatType !== 'FT_UNKNOWN') {
    // matchFormatKnown
    const ftLine = document.createElement('div');
    ftLine.className = 'match-format-line';
    // 「标签：值」走 locale 模板（UI-16）：英文是半角冒号 + 空格，不能写死全角冒号
    ftLine.textContent = fmt('matches.detailField', {
      label: tOr('matches.format', 'Format'),
      value: tEnum('ft', m.formatType),
    });
    td.append(ftLine);
  }
  if (m.coinPlay === 'play' || m.coinPlay === 'coin') {
    const coinLine = document.createElement('div');
    coinLine.className = 'match-format-line';
    coinLine.textContent = fmt('matches.detailField', {
      label: t('matches.coinPlay'),
      value: t(m.coinPlay === 'play' ? 'matches.filter.play' : 'matches.filter.coin'),
    });
    td.append(coinLine);
  }

  // 本局留牌对比（F1-02，WP-4B）：起手留 / 换 + 调度时的云端建议；旧记录没有就不占行
  const mulligan = renderMatchMulligan(m.mulligan);
  if (mulligan) td.append(mulligan);

  const timeline = renderMatchTimeline(m.timeline, recordKey);
  if (timeline) td.append(timeline);

  const actions = document.createElement('div');
  actions.className = 'btn-row';
  if (m.oppPlayed?.length) {
    const importOpp = makeButton(t('matches.importOppDeck'), { className: 'btn secondary' });
    const importFailed = () => {
      setButtonIcon(importOpp, null);
      btnLabel(importOpp).textContent = t('matches.importOppFail');
      toastErr(t('matches.importOppFail'));
    };
    importOpp.addEventListener('click', () => {
      const key = matchRecordKey(m);
      void withButtonLoading(importOpp, () => host.api.importOppFromMatch(key)).then(
        (res) => {
          if (!res.ok) {
            importFailed();
            return;
          }
          // 成功态：i-ok-f + 文案（经 btnLabel 写，不抹掉兄弟 svg）
          setButtonIcon(importOpp, 'i-ok-f');
          btnLabel(importOpp).textContent = t('matches.importOppOk');
          toastOk(t('toast.imported'));
        },
        () => {
          importFailed();
        },
      );
    });
    actions.append(importOpp);
  }
  const exportReplay = makeButton(t('matches.exportReplay'), {
    className: 'btn secondary',
    icon: 'i-download',
  });
  exportReplay.addEventListener('click', () => {
    // 成功 / 取消 / 失败都给反馈（R-07）；按钮只进 loading 态，结果走 toast（§4.3）
    const preserveRealNames =
      document.querySelector<HTMLInputElement>('#matches-preserve-real-names')?.checked === true;
    void withButtonLoading(exportReplay, () =>
      host.api.exportMatchReplay(matchRecordKey(m), preserveRealNames),
    )
      .then((res) => {
        if (res.ok) toastOk(t('matches.exportReplayOk'));
        else if (res.error === 'cancel') toast('info', t('matches.exportReplayCancel'));
        else toastErr(t('matches.exportReplayFail'));
      })
      .catch(() => {
        toastErr(t('matches.exportReplayFail'));
      });
  });
  actions.append(exportReplay);
  // 逐回合复盘（WP-4E / F1-10）：只有带来源键的战绩才可能存过本局 Power.log 片段
  if (m.sourceKey) actions.append(makeBoardReplayButton(recordKey));
  td.append(actions);
  const boardReplay = renderBoardReplaySection(recordKey);
  if (boardReplay) td.append(boardReplay);

  const grid = document.createElement('div');
  grid.className = 'match-detail-grid';

  // ≥1100 三列（我打出的牌 | 对手打出的牌 | 笔记）：三个直接子列都带 .match-detail-col
  const myCol = document.createElement('div');
  myCol.className = 'match-detail-col match-played-col';
  const myTitle = document.createElement('h3');
  myTitle.textContent = t('matches.myPlayed');
  myCol.append(myTitle, renderPlayedList(m.myPlayed));

  const oppCol = document.createElement('div');
  oppCol.className = 'match-detail-col match-played-col';
  const oppTitle = document.createElement('h3');
  oppTitle.textContent = t('matches.oppPlayed');
  oppCol.append(oppTitle, renderPlayedList(m.oppPlayed));

  const noteCol = document.createElement('div');
  noteCol.className = 'match-detail-col match-note-wrap';
  const noteTitle = document.createElement('h3');
  noteTitle.textContent = t('matches.note');
  const ta = document.createElement('textarea');
  ta.className = 'match-note';
  ta.rows = 4;
  ta.placeholder = t('matches.notePlaceholder');
  ta.value = m.note ?? '';
  const hint = document.createElement('span');
  setNoteHint(hint, 'none');
  // IR-E-09：归档是只追加的文件，笔记写不进去——只读并说明原因，不挂保存（旧实现照常可编辑，
  // 失焦必「保存失败」）。导入对手卡组 / 导出回放是只读操作，宿主会到归档里取这一条，照常可用。
  if (m.archived) {
    ta.readOnly = true;
    ta.placeholder = '';
    hint.className = 'match-note-hint info';
    hint.textContent = t('matches.noteArchivedReadonly');
  }
  // 提示序号：连续两次 blur 时旧的成功/失败不许覆盖新的（1.6s 自动收起也按序号判）
  let hintSeq = 0;
  ta.addEventListener('blur', () => {
    if (m.archived) return;
    const value = ta.value;
    const seq = ++hintSeq;
    setNoteHint(hint, 'saving', t('settings.saving'));
    // 乐观更新缓存：保存期间若触发重建，新建的行也能拿到最新草稿而非旧值
    const rec = st.matchesCache.find((record) => matchRecordKey(record) === recordKey);
    const prevNote = rec?.note;
    if (rec) rec.note = value;
    void (async () => {
      try {
        const ok = await host.api.setMatchNote(recordKey, value);
        if (!ok) throw new Error('save failed');
      } catch {
        if (rec) rec.note = prevNote;
        if (seq === hintSeq) setNoteHint(hint, 'err', t('matches.noteSaveFailed'));
        return;
      }
      if (seq !== hintSeq) return;
      setNoteHint(hint, 'ok', t('matches.noteSaved'));
      window.setTimeout(() => {
        if (seq === hintSeq) setNoteHint(hint, 'none');
      }, 1600);
      // 同步摘要行的笔记标记
      const summary = [...document.querySelectorAll<HTMLTableRowElement>('tr.match-row')].find(
        (row) => row.dataset.matchKey === recordKey,
      );
      const mark = summary?.querySelector('.match-note-mark');
      const has = !!value.trim();
      summary?.classList.toggle('has-note', has);
      if (mark) (mark as HTMLElement).style.display = has ? '' : 'none';
      // 编辑期间被跳过的重建在此兜底补上（fp 未变则直接跳过，不打断保存提示）
      hooks.renderMatches();
    })();
  });
  // 明细内点击不触发行折叠
  td.addEventListener('click', (e) => e.stopPropagation());
  noteCol.append(noteTitle, ta, hint);

  grid.append(myCol, oppCol, noteCol);
  td.append(grid);
  tr.append(td);
  return tr;
}
