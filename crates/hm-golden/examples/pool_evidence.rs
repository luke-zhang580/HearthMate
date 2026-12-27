//! Read-only triage for the unresolved transformation and Discover pools.
//! Pass Power.log / HearthMate .log.gz files or their directories. Locations
//! are parser emission lines, never automatic proof of a pool or a pick.

use flate2::read::MultiGzDecoder;
use hm_core::events::{HandTransformCause, PowerEvent};
use hm_core::log::power::PowerLogParser;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

const TRANSFORMS: [&str; 4] = ["EDR_493", "WON_026", "WON_039", "WON_077"];

// Keep instances from different games separate, even within one Power.log.
#[derive(Default)]
struct Game {
    number: usize,
    mode: String,
    build: Option<i64>,
    heroes: BTreeMap<i64, String>,
    // EntityChoices publishes growing snapshots as each option arrives.
    choices: BTreeMap<i64, (usize, String)>,
}

impl Game {
    fn actor(&self, player: Option<i64>) -> String {
        let Some(player) = player else {
            return "player=? hero=?".into();
        };
        let hero = self.heroes.get(&player).map_or("?", String::as_str);
        format!("player={player} hero={hero}")
    }
}

fn lead(event: &PowerEvent, game: &Game) -> Option<String> {
    match event {
        PowerEvent::Discover {
            choice_id,
            player_id,
            source_card_id,
            source_entity_id,
            cards,
            ..
        } => {
            let source = source_card_id.as_deref();
            let kind = match source {
                Some("SCH_270") if cards.iter().any(|c| c.card_id == "TTN_071") => {
                    "studies-with-sif"
                }
                Some("SCH_270") => "studies-other-or-hidden",
                Some("GIL_116") => "keysmith",
                _ if cards.iter().any(|c| c.card_id == "SCH_270") => "studies-as-option",
                Some("TIME_857") => "alter-time-other",
                _ => return None,
            };
            // The parser can omit hidden options. Only report the visible
            // entities, never infer the full option count from this snapshot.
            let options = cards
                .iter()
                .filter(|c| !c.card_id.is_empty())
                .map(|c| format!("{}={}", c.entity_id, c.card_id))
                .collect::<Vec<_>>()
                .join(",");
            Some(format!(
                "{kind} choice={choice_id} card={} source={source_entity_id:?} {} options=[{options}]",
                source.unwrap_or("?"),
                game.actor(*player_id),
            ))
        }
        PowerEvent::HiddenHandTransform {
            entity_id,
            cause: Some(cause),
            ..
        } => match cause {
            HandTransformCause::Alarashi { source, .. } => Some(format!(
                "alarashi-effect source={source} entity={entity_id}"
            )),
            HandTransformCause::HandTrigger {
                imposter: Some(kind),
                ..
            } => Some(format!("imposter-effect {kind:?} entity={entity_id}")),
            _ => None,
        },
        PowerEvent::Reveal {
            entity_id,
            card_id,
            zone,
            identity_changed: Some(true),
            ..
        } if zone == "HAND" && TRANSFORMS.contains(&card_id.as_str()) => {
            Some(format!("hand-change face={card_id} entity={entity_id}"))
        }
        PowerEvent::Zone {
            entity_id,
            card_id,
            from,
            to,
            identity_changed,
            creator_dbf_id,
            synthesized_snapshot: false,
            ..
        } if TRANSFORMS.contains(&card_id.as_str()) && (from == "CREATED" || *identity_changed) => {
            Some(format!(
                "{} face={card_id} entity={entity_id} to={to} creator={creator_dbf_id:?}",
                if *identity_changed && (from == "HAND" || to == "HAND") {
                    "hand-change"
                } else {
                    "other-entry"
                }
            ))
        }
        PowerEvent::PowerBlockEnd {
            entity_id, card_id, ..
        } if matches!(card_id.as_str(), "GIL_116" | "SCH_270" | "EDR_493") => {
            Some(format!("power-end source={card_id} entity={entity_id}"))
        }
        _ => None,
    }
}

// SETASIDE creations may not produce a Zone event. A same-face refresh
// may not count as an identity change. Keep either raw line for review.
fn raw_entity(line: &str) -> Option<String> {
    let (_, body) = line.split_once("GameState.DebugPrintPower() - ")?;
    let (body, face) = body.trim_start().rsplit_once(" CardID=")?;
    if !TRANSFORMS.contains(&face) {
        return None;
    }
    let (kind, id) = if let Some(id) = body.strip_prefix("FULL_ENTITY - Creating ID=") {
        ("created", id)
    } else {
        let entity = body.strip_prefix("CHANGE_ENTITY - Updating Entity=")?;
        let id = entity.rsplit_once(" id=").map_or(entity, |(_, tail)| tail);
        ("raw-change", id.split_whitespace().next()?)
    };
    let id = id.parse::<i64>().ok()?;
    Some(format!("{kind} face={face} entity={id}"))
}

fn scan(input: impl Read, mut emit: impl FnMut(usize, &Game, String)) -> io::Result<()> {
    let mut parser = PowerLogParser::new();
    let mut game = Game::default();
    let mut events = Vec::new();
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    let mut number = 0;
    while reader.read_until(b'\n', &mut line)? != 0 {
        number += 1;
        let text = String::from_utf8_lossy(&line);
        if let Some(note) = raw_entity(text.trim_end()) {
            emit(number, &game, note);
        }
        parser.handle_line_into(text.trim_end(), &mut events);
        line.clear();
        for event in events.drain(..) {
            match event {
                PowerEvent::GameStart { .. } => {
                    for (line, note) in std::mem::take(&mut game.choices).into_values() {
                        emit(line, &game, note);
                    }
                    game = Game {
                        number: game.number + 1,
                        ..Default::default()
                    };
                }
                PowerEvent::GameMeta {
                    build_number,
                    game_type,
                    format_type,
                    ..
                } => {
                    game.build = build_number.or(game.build);
                    game.mode = match game_type.as_deref() {
                        Some("GT_ARENA") => "arena".into(),
                        Some("GT_UNDERGROUND_ARENA") => "underground".into(),
                        Some("GT_RANKED" | "GT_CASUAL" | "GT_VS_FRIEND") => {
                            match format_type.as_deref() {
                                Some("FT_STANDARD") => "standard".into(),
                                Some("FT_WILD") => "wild".into(),
                                _ => "unknown".into(),
                            }
                        }
                        _ => "unknown".into(),
                    };
                }
                PowerEvent::Hero {
                    player_id,
                    hero_card_id,
                    card_class,
                }
                | PowerEvent::CurrentHero {
                    player_id,
                    hero_card_id,
                    card_class,
                    keep_prior_class: false,
                } => {
                    game.heroes.insert(
                        player_id,
                        format!("{hero_card_id}/{}", card_class.as_deref().unwrap_or("?")),
                    );
                }
                PowerEvent::Discover { choice_id, .. } => {
                    if let Some(note) = lead(&event, &game) {
                        game.choices.insert(choice_id, (number, note));
                    }
                }
                PowerEvent::DiscoverEnd {
                    choice_id: Some(id),
                    hidden_discover,
                } => {
                    if let Some((line, note)) = game.choices.remove(&id) {
                        emit(line, &game, note);
                    } else if let Some((player, source)) = hidden_discover {
                        if matches!(source.as_str(), "GIL_116" | "SCH_270" | "TIME_857") {
                            emit(
                                number,
                                &game,
                                format!(
                                    "hidden-choice choice={id} card={source} {}",
                                    game.actor(Some(player))
                                ),
                            );
                        }
                    }
                }
                _ => {
                    if let Some(note) = lead(&event, &game) {
                        emit(number, &game, note);
                    }
                }
            }
        }
    }
    for (line, note) in std::mem::take(&mut game.choices).into_values() {
        emit(line, &game, note);
    }
    if parser.parse_error_report().is_some() {
        return Err(io::Error::other("parser reported incomplete coverage"));
    }
    Ok(())
}

fn inputs(path: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_file() {
        files.push(path.to_owned());
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if kind.is_dir() && name.starts_with("Hearthstone_") {
            inputs(&entry.path(), files)?;
        } else if kind.is_file() && (name == "Power.log" || name.ends_with(".log.gz")) {
            files.push(entry.path());
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut files = Vec::new();
    for arg in std::env::args_os().skip(1) {
        inputs(Path::new(&arg), &mut files)?;
    }
    files.sort();
    files.dedup();
    if files.is_empty() {
        return Err(io::Error::other(
            "expected Power.log or HearthMate replay inputs",
        ));
    }
    let mut failures = 0;
    for (index, path) in files.iter().enumerate() {
        let file = File::open(path)?;
        let reader: Box<dyn Read> = if path.extension().is_some_and(|ext| ext == "gz") {
            Box::new(MultiGzDecoder::new(file))
        } else {
            Box::new(file)
        };
        if let Err(error) = scan(reader, |line, game, note| {
            println!(
                "file={} game={} line={line} build={:?} mode={} {note}",
                index + 1,
                game.number,
                game.build,
                game.mode
            );
        }) {
            failures += 1;
            eprintln!("file={} {error}", index + 1);
        }
    }
    println!("inputs={} incomplete={failures}", files.len());
    if failures > 0 {
        return Err(io::Error::other("some inputs were incomplete"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    fn member(lines: &str) -> Vec<u8> {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
        for line in lines.lines() {
            writeln!(gzip, "D 10:00:00.0000000 GameState.DebugPrint{line}").expect("gzip line");
        }
        gzip.finish().expect("gzip member")
    }

    #[test]
    fn a_card_offered_by_alter_time_is_not_a_studies_cast() {
        let mut bytes = member("Power() - CREATE_GAME
Power() - GameEntity EntityID=1
Power() - Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
Power() - Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
Game() - PlayerID=1, PlayerName=Alice#111
Game() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER
EntityChoices() - id=8 Player=Alice#111 TaskList=454 ChoiceType=GENERAL CountMin=1 CountMax=1
EntityChoices() - Source=[entityName=Card id=151 zone=PLAY zonePos=0 cardId=TIME_857 player=1]
EntityChoices() - Entities[0]=[entityName=Card id=155 zone=SETASIDE zonePos=0 cardId=SCH_270 player=1]");
        bytes.extend(member("EntityChoices() - Entities[1]=[entityName=Card id=156 zone=SETASIDE zonePos=0 cardId=SCH_235 player=1]
EntityChoices() - Entities[2]=[entityName=Card id=157 zone=SETASIDE zonePos=0 cardId=GDB_479 player=1]
EntitiesChosen() - id=8 Player=Alice#111 EntitiesCount=1
EntitiesChosen() - Entities[0]=156
Power() - TAG_CHANGE Entity=1 tag=TURN value=4"));
        let mut notes = Vec::new();
        scan(MultiGzDecoder::new(&bytes[..]), |_, _, note| {
            notes.push(note)
        })
        .expect("read split choice");
        assert_eq!(
            notes,
            ["studies-as-option choice=8 card=TIME_857 source=Some(151) player=1 hero=? options=[155=SCH_270,156=SCH_235,157=GDB_479]"]
        );
    }

    #[test]
    fn hidden_choices_do_not_borrow_the_later_reveal() {
        // b15_player_identity_theft: each option is hidden during the choice.
        let bytes = member(
            "Power() - CREATE_GAME
Power() - GameEntity EntityID=1
Power() - Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
Power() - Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
Game() - PlayerID=1, PlayerName=UNKNOWN HUMAN PLAYER
Game() - PlayerID=2, PlayerName=Alice#111
EntityChoices() - id=5 Player=2 TaskList=177 ChoiceType=GENERAL CountMin=1 CountMax=1
EntityChoices() - Source=[entityName=Card id=67 zone=PLAY zonePos=0 cardId=TIME_857 player=1]
EntityChoices() - Entities[0]=[entityName=UNKNOWN id=118 zone=SETASIDE zonePos=0 cardId= player=1]
EntitiesChosen() - id=5 Player=2 EntitiesCount=1
EntitiesChosen() - Entities[0]=118
EntityChoices() - id=6 Player=2 TaskList=178 ChoiceType=GENERAL CountMin=1 CountMax=1
EntityChoices() - Source=[entityName=Card id=67 zone=PLAY zonePos=0 cardId=TIME_857 player=1]
EntityChoices() - Entities[0]=[entityName=UNKNOWN id=120 zone=SETASIDE zonePos=0 cardId= player=1]
EntitiesChosen() - id=6 Player=2 EntitiesCount=1
EntitiesChosen() - Entities[0]=120
Power() - SHOW_ENTITY - Updating Entity=118 CardID=TTN_485
Power() - SHOW_ENTITY - Updating Entity=120 CardID=TTN_485",
        );
        let mut notes = Vec::new();
        scan(MultiGzDecoder::new(&bytes[..]), |_, _, note| {
            notes.push(note)
        })
        .expect("read hidden choices");
        assert_eq!(
            notes,
            [
                "hidden-choice choice=5 card=TIME_857 player=1 hero=?",
                "hidden-choice choice=6 card=TIME_857 player=1 hero=?",
            ]
        );
    }

    #[test]
    fn a_reused_choice_id_does_not_join_two_games() {
        let mut bytes = Vec::new();
        for option in ["SCH_235", "TTN_071"] {
            bytes.extend(member(&format!("Power() - CREATE_GAME
Power() - GameEntity EntityID=1
Power() - Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
Power() - Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
Game() - PlayerID=1, PlayerName=Alice#111
Game() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER
EntityChoices() - id=8 Player=Alice#111 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1
EntityChoices() - Source=[entityName=Card id=151 zone=PLAY zonePos=0 cardId=SCH_270 player=1]
EntityChoices() - Entities[0]=[entityName=Card id=155 zone=SETASIDE zonePos=0 cardId={option} player=1]
Power() - TAG_CHANGE Entity=1 tag=TURN value=4")));
        }
        let mut notes = Vec::new();
        scan(MultiGzDecoder::new(&bytes[..]), |_, game, note| {
            notes.push((game.number, note))
        })
        .expect("read two games");
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].0, 1);
        assert!(notes[0].1.starts_with("studies-other-or-hidden "));
        assert_eq!(notes[1].0, 2);
        assert!(notes[1].1.starts_with("studies-with-sif "));
    }

    #[test]
    fn a_new_entity_is_not_a_hand_transformation() {
        let bytes = member(
            "Power() - FULL_ENTITY - Creating ID=259 CardID=EDR_493
Power() -     tag=ZONE value=SETASIDE",
        );
        let mut notes = Vec::new();
        scan(MultiGzDecoder::new(&bytes[..]), |_, _, note| {
            notes.push(note)
        })
        .expect("read creation");
        assert_eq!(notes, ["created face=EDR_493 entity=259"]);
    }

    #[test]
    fn same_face_refresh_is_only_a_lead() {
        let line = "GameState.DebugPrintPower() - CHANGE_ENTITY - Updating Entity=[entityName=Card id=80 zone=HAND zonePos=3 cardId=WON_026 player=2] CardID=WON_026";
        assert_eq!(
            raw_entity(line).as_deref(),
            Some("raw-change face=WON_026 entity=80")
        );
        assert!(raw_entity(&line.replace("CHANGE_ENTITY", "SHOW_ENTITY")).is_none());
    }
}
