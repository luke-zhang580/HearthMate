/**
 * 离线回放工具：把一份真实的 Power.log（可选配 Decks.log）喂给解析器，
 * 打印识别出的每一局结果和最后一局的卡组状态，用于验证解析正确性。
 *
 * 用法：node dist/main/tools/replay.js <Power.log> [--decks Decks.log] [--cards 缓存目录] [--locale zhCN]
 */
import * as fs from 'node:fs';
import { CardsDb } from '../cards';
import { defaultSettings } from '../settings';
import { Tracker } from '../tracker';
import { loadReplayCardsDb } from './replayCards';

function flag(args: string[], name: string): string | undefined {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
}

async function main(): Promise<void> {
  const args = process.argv.slice(2);
  const powerFile = args.find(
    (a) => !a.startsWith('--') && !args.includes(`--${a}`) && fs.existsSync(a),
  );
  if (!powerFile) {
    console.error(
      'usage: node replay.js <Power.log> [--decks Decks.log] [--cards cacheDir] [--locale zhCN]',
    );
    process.exit(1);
  }
  const cardsDir = flag(args, '--cards');
  const locale = flag(args, '--locale') ?? 'zhCN';

  const db = new CardsDb(cardsDir ?? process.cwd());
  const mode = await loadReplayCardsDb(db, cardsDir, locale);
  if (mode === 'cache') {
    console.log(`cards db: ${db.count} cards (${locale})`);
  } else if (mode === 'legacy') {
    console.log(`cards db: ${db.count} cards (legacy cache in ${cardsDir})`);
  } else {
    console.log('cards db: none (card names will show as ids)');
  }

  const s = defaultSettings('zh-CN');
  const tracker = new Tracker(db, () => s);
  let games = 0;
  tracker.onMatch = (m) => {
    games++;
    console.log(
      `[game ${games}] ${m.gameType ?? '?'} ${m.formatType ?? ''} result=${m.result} my=${m.myClass ?? '?'}(${m.myName ?? '?'}) opp=${m.oppClass ?? '?'}(${m.oppName ?? '?'}) turns=${m.turns} deck="${m.deckName ?? ''}"`,
    );
  };

  const decksFile = flag(args, '--decks');
  if (decksFile && fs.existsSync(decksFile)) {
    tracker.feedDecks(fs.readFileSync(decksFile, 'utf8').split(/\r?\n/).filter(Boolean));
    console.log(`decks log: last queued deck = ${tracker.decks.lastQueued?.code ?? 'none'}`);
  }

  const t0 = Date.now();
  const lines = fs.readFileSync(powerFile, 'utf8').split(/\r?\n/).filter(Boolean);
  tracker.feedPower(lines, false);
  console.log(
    `\nparsed ${lines.length} lines in ${Date.now() - t0}ms, detected ${games} finished game(s)`,
  );

  const deck = tracker.deckVM();
  if (deck) {
    console.log(
      `\nlast game deck: "${deck.name}" source=${deck.source} remaining=${deck.totalRemaining} hand=${deck.handSize}`,
    );
    for (const c of deck.cards) {
      console.log(`  [${String(c.cost).padStart(2)}] ${c.name}  ${c.remaining}/${c.initial}`);
    }
    if (deck.createdCards.length) {
      console.log('  -- created --');
      for (const c of deck.createdCards)
        console.log(`  [${String(c.cost).padStart(2)}] ${c.name} x${c.count}`);
    }
  }
  const opp = tracker.oppVM();
  if (opp.played.length) {
    console.log(`\nopponent (${opp.klass ?? '?'} ${opp.name ?? ''}) played:`);
    for (const c of opp.played)
      console.log(`  [${String(c.cost).padStart(2)}] ${c.name} x${c.count}`);
  }
}

void main();
