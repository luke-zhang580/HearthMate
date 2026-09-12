/**
 * 战绩明细行：卡组名/格式/时间轴/操作按钮/双方出牌/笔记。
 */
import { t, tOr, displayDeckName } from '../shared/i18n.js';
import { btnLabel } from '../shared/dom.js';
import { tEnum } from '../shared/format.js';
import { host, st, hooks } from './state.js';
import { matchRecordKey } from './filters.js';
import { renderPlayedList, renderMatchTimeline } from './replay.js';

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
    ftLine.textContent = `${tOr('matches.format', 'Format')}：${tEnum('ft', m.formatType)}`;
    td.append(ftLine);
  }
  if (m.coinPlay === 'play' || m.coinPlay === 'coin') {
    const coinLine = document.createElement('div');
    coinLine.className = 'match-format-line';
    coinLine.textContent = `${t('matches.coinPlay')}：${t(
      m.coinPlay === 'play' ? 'matches.filter.play' : 'matches.filter.coin',
    )}`;
    td.append(coinLine);
  }

  const timeline = renderMatchTimeline(m.timeline, recordKey);
  if (timeline) td.append(timeline);

  const actions = document.createElement('div');
  actions.className = 'btn-row';
  if (m.oppPlayed?.length) {
    const importOpp = document.createElement('button');
    importOpp.type = 'button';
    importOpp.className = 'btn';
    btnLabel(importOpp).textContent = t('matches.importOppDeck');
    importOpp.addEventListener('click', () => {
      const key = matchRecordKey(m);
      host.api.importOppFromMatch(key).then(
        (res) => {
          btnLabel(importOpp).textContent = res.ok
            ? t('matches.importOppOk')
            : t('matches.importOppFail');
        },
        () => {
          btnLabel(importOpp).textContent = t('matches.importOppFail');
        },
      );
    });
    actions.append(importOpp);
  }
  const exportReplay = document.createElement('button');
  exportReplay.type = 'button';
  exportReplay.className = 'btn';
  btnLabel(exportReplay).textContent = t('matches.exportReplay');
  exportReplay.addEventListener('click', () => {
    // 成功 / 取消 / 失败都在按钮上给反馈（原先无任何反馈；R-07）
    exportReplay.disabled = true;
    host.api
      .exportMatchReplay(matchRecordKey(m))
      .then((res) => {
        btnLabel(exportReplay).textContent = res.ok
          ? t('matches.exportReplayOk')
          : res.error === 'cancel'
            ? t('matches.exportReplayCancel')
            : t('matches.exportReplayFail');
      })
      .catch(() => {
        btnLabel(exportReplay).textContent = t('matches.exportReplayFail');
      })
      .finally(() => {
        exportReplay.disabled = false;
      });
  });
  actions.append(exportReplay);
  if (m.bgLastCombat && (m.bgLastCombat.mine.length || m.bgLastCombat.opp.length)) {
    const copyBoard = document.createElement('button');
    copyBoard.type = 'button';
    copyBoard.className = 'btn';
    btnLabel(copyBoard).textContent = t('matches.copyBoard');
    copyBoard.addEventListener('click', () => {
      const json = JSON.stringify({ v: 1, ...m.bgLastCombat });
      void navigator.clipboard.writeText(json).then(
        () => {
          btnLabel(copyBoard).textContent = t('matches.copyBoardOk');
        },
        () => {
          btnLabel(copyBoard).textContent = t('matches.copyBoardFail');
        },
      );
    });
    actions.append(copyBoard);
  }
  td.append(actions);

  const grid = document.createElement('div');
  grid.className = 'match-detail-grid';

  const myCol = document.createElement('div');
  const myTitle = document.createElement('h3');
  myTitle.textContent = t('matches.myPlayed');
  myCol.append(myTitle, renderPlayedList(m.myPlayed));

  const oppCol = document.createElement('div');
  const oppTitle = document.createElement('h3');
  oppTitle.textContent = t('matches.oppPlayed');
  oppCol.append(oppTitle, renderPlayedList(m.oppPlayed));

  const noteCol = document.createElement('div');
  noteCol.className = 'match-note-wrap';
  const noteTitle = document.createElement('h3');
  noteTitle.textContent = t('matches.note');
  const ta = document.createElement('textarea');
  ta.className = 'match-note';
  ta.rows = 4;
  ta.placeholder = t('matches.notePlaceholder');
  ta.value = m.note ?? '';
  const hint = document.createElement('span');
  hint.className = 'match-note-hint';
  hint.setAttribute('role', 'status');
  hint.setAttribute('aria-live', 'polite');
  ta.addEventListener('blur', () => {
    const value = ta.value;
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
        hint.setAttribute('role', 'alert');
        hint.textContent = t('matches.noteSaveFailed');
        return;
      }
      hint.setAttribute('role', 'status');
      hint.textContent = t('matches.noteSaved');
      window.setTimeout(() => {
        if (hint.textContent === t('matches.noteSaved')) hint.textContent = '';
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
