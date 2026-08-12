const { execSync } = require('child_process');
const fs = require('fs');

let app = execSync('git show 4c8a2fc:src/renderer/src/app.ts', { encoding: 'utf8' });
const needle =
  "$('#btn-clear-manual').addEventListener('click', () => void window.api.clearDeck());\n\n  ($('#set-lang')";
const insert =
  "$('#btn-clear-manual').addEventListener('click', () => void window.api.clearDeck());\n\n" +
  "  $('#btn-import-opp').addEventListener('click', async () => {\n" +
  "    const ta = $('#opp-deck-import') as HTMLTextAreaElement;\n" +
  '    const res = await window.api.importOppDeck(ta.value);\n' +
  "    const msg = $('#opp-import-msg');\n" +
  "    msg.textContent = res.ok ? t('oppdeck.ok') : t('oppdeck.err');\n" +
  "    msg.className = res.ok ? 'ok' : 'err';\n" +
  "    if (res.ok) ta.value = '';\n" +
  '  });\n' +
  "  $('#btn-clear-opp').addEventListener('click', () => void window.api.clearOppDeck());\n\n" +
  "  ($('#set-lang')";
if (!app.includes(needle)) {
  console.error('needle missing in app.ts');
  process.exit(1);
}
if (!app.includes('importOppDeck')) app = app.replace(needle, insert);
fs.writeFileSync('src/renderer/src/app.ts', app);
console.log('app.ts patched', app.includes('importOppDeck'));

function patchLocale(path, zh) {
  let text = execSync('git show 4c8a2fc:' + path, { encoding: 'utf8' });
  if (zh) {
    text = text.replace(
      '"deck.hand": "手牌 {n} 张",',
      '"deck.hand": "手牌 {n} 张",\n\n' +
        '  "oppdeck.title": "对手卡组（可选）",\n' +
        '  "oppdeck.placeholder": "粘贴对手预组/已知套路的卡组码（AAEB…）或整段分享文本",\n' +
        '  "btn.importOpp": "导入对手卡组",\n' +
        '  "btn.clearOpp": "清除对手卡组",\n' +
        '  "oppdeck.ok": "对手卡组已导入",\n' +
        '  "oppdeck.err": "无法识别对手卡组码，请检查后重试",',
    );
    text = text.replace(
      '"overlay.played": "已使用的牌",',
      '"overlay.played": "已使用的牌",\n  "overlay.oppDeckGuess": "牌库（推算）",',
    );
  } else {
    text = text.replace(
      '"deck.hand": "{n} in hand",',
      '"deck.hand": "{n} in hand",\n\n' +
        '  "oppdeck.title": "Opponent deck (optional)",\n' +
        '  "oppdeck.placeholder": "Paste an opponent preset/known deck code (AAEB…) or the full share text",\n' +
        '  "btn.importOpp": "Import opponent deck",\n' +
        '  "btn.clearOpp": "Clear opponent deck",\n' +
        '  "oppdeck.ok": "Opponent deck imported",\n' +
        '  "oppdeck.err": "Could not parse that opponent deck code, please check and retry",',
    );
    text = text.replace(
      '"overlay.played": "Cards played",',
      '"overlay.played": "Cards played",\n  "overlay.oppDeckGuess": "Deck (estimated)",',
    );
  }
  fs.writeFileSync(path, text);
  const j = JSON.parse(text);
  console.log(path, j['oppdeck.title'], j['overlay.oppDeckGuess']);
}

patchLocale('locales/zh-CN.json', true);
patchLocale('locales/en-US.json', false);
