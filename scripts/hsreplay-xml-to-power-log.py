#!/usr/bin/env python3
"""HSReplay XML -> Hearthstone Power.log (GameState.DebugPrintPower lines).

Used to build the real-shape Battlegrounds Duo fixture from HearthSim/hsreplay-test-data
(CC0) `hsreplaynet-tests/replays/battlegrounds_duos_trinkets.annotated.xml`.

Rules:
- Only GameState.* channels are produced (DebugPrintPower / DebugPrintGame /
  DebugPrintEntityChoices / DebugPrintEntitiesChosen), same as the real logs we have.
- Tag, block and enum names prefer the XML annotations. Decode the numeric tags
  that the tracker needs for basic game state and effect attribution.
- Entity refs: GameEntity -> `GameEntity`; player entities -> their name; others ->
  `[entityName=... id=... zone=... zonePos=... cardId=... player=...]` from tracked state.
- Timestamps: the latest `ts` seen on an element (block/choices), formatted HH:MM:SS.fffffff.
- SubSpell preserves its targets and nested game events. Options / SendOption are omitted.

Usage: hsreplay-xml-to-power-log.py <in.xml> <out.log> [--max-turn N]
"""
import argparse
import xml.etree.ElementTree as ET

ENUM_ATTRS = (
    "ZoneName", "CardTypeName", "StepName", "PlayStateName", "MulliganName", "StateName",
    "FactionName", "RaceName", "SpellSchoolName", "RarityName", "CardClassName",
)
GAME_TYPES = {
    1: "GT_VS_AI", 2: "GT_VS_FRIEND", 4: "GT_TUTORIAL", 5: "GT_ARENA",
    7: "GT_RANKED", 8: "GT_CASUAL", 16: "GT_TAVERNBRAWL",
    23: "GT_BATTLEGROUNDS", 24: "GT_BATTLEGROUNDS_FRIENDLY",
    37: "GT_BATTLEGROUNDS_DUO", 38: "GT_BATTLEGROUNDS_DUO_VS_AI",
    39: "GT_BATTLEGROUNDS_DUO_FRIENDLY", 42: "GT_UNDERGROUND_ARENA",
}
FORMAT_TYPES = {0: "FT_UNKNOWN", 1: "FT_WILD", 2: "FT_STANDARD", 3: "FT_CLASSIC", 4: "FT_TWIST"}
CHOICE_TYPES = {1: "MULLIGAN", 2: "GENERAL", 3: "TARGET"}
# See HearthSim/python-hearthstone, GameTag, BlockType and MetaDataType.
RAW_TAG_NAMES = {
    "2": "TAG_SCRIPT_DATA_NUM_1", "12": "PREMIUM", "17": "PLAYSTATE", "19": "STEP",
    "20": "TURN", "23": "CURRENT_PLAYER", "25": "RESOURCES_USED", "26": "RESOURCES",
    "27": "HERO_ENTITY", "44": "DAMAGE", "45": "HEALTH", "47": "ATK", "48": "COST",
    "49": "ZONE", "50": "CONTROLLER", "198": "NEXT_STEP", "202": "CARDTYPE", "204": "STATE",
    "263": "ZONE_POSITION", "292": "ARMOR", "313": "CREATOR", "386": "POWERED_UP",
    "1284": "CREATOR_DBID",
}
BLOCK_TYPES = {
    "1": "ATTACK", "3": "POWER", "5": "TRIGGER", "6": "DEATHS", "7": "PLAY",
    "8": "FATIGUE", "11": "GAME_RESET", "12": "MOVE_MINION",
}
META_TYPES = {"1": "DAMAGE", "2": "HEALING", "3": "JOUST", "7": "HISTORY_TARGET"}
STEPS = {str(index): label for index, label in enumerate((
    "INVALID", "BEGIN_FIRST", "BEGIN_SHUFFLE", "BEGIN_DRAW", "BEGIN_MULLIGAN",
    "MAIN_BEGIN", "MAIN_READY", "MAIN_RESOURCE", "MAIN_DRAW", "MAIN_START", "MAIN_ACTION",
    "MAIN_COMBAT", "MAIN_END", "MAIN_NEXT", "FINAL_WRAPUP", "FINAL_GAMEOVER", "MAIN_CLEANUP",
    "MAIN_START_TRIGGERS", "MAIN_SET_ACTION_STEP_TYPE", "MAIN_PRE_ACTION", "MAIN_POST_ACTION",
))}
RAW_TAG_VALUES = {
    "ZONE": {
        "0": "INVALID", "1": "PLAY", "2": "DECK", "3": "HAND", "4": "GRAVEYARD",
        "5": "REMOVEDFROMGAME", "6": "SETASIDE", "7": "SECRET",
    },
    "CARDTYPE": {
        "0": "INVALID", "1": "GAME", "2": "PLAYER", "3": "HERO", "4": "MINION",
        "5": "SPELL", "6": "ENCHANTMENT", "7": "WEAPON", "10": "HERO_POWER",
        "39": "LOCATION", "40": "BATTLEGROUND_QUEST_REWARD", "42": "BATTLEGROUND_SPELL",
        "43": "BATTLEGROUND_ANOMALY", "44": "BATTLEGROUND_TRINKET", "45": "PET",
    },
    "PLAYSTATE": {
        "0": "INVALID", "1": "PLAYING", "2": "WINNING", "3": "LOSING",
        "4": "WON", "5": "LOST", "6": "TIED", "7": "DISCONNECTED", "8": "CONCEDED",
    },
    "STATE": {"0": "INVALID", "1": "LOADING", "2": "RUNNING", "3": "COMPLETE"},
    "STEP": STEPS,
    "NEXT_STEP": STEPS,
}


class Conv:
    def __init__(self, max_turn):
        self.out = []
        self.ts = "00:00:00.0000000"
        self.ents = {}  # id -> {card, name, tags}
        self.players = {}  # entity id -> name
        self.player_meta = []
        self.game_entity = None
        self.max_turn = max_turn
        self.stop = False
        self.game_turn = 0
        self.subspell_target_idx = 0

    def emit(self, depth, payload, channel="GameState.DebugPrintPower()"):
        self.out.append(f"D {self.ts} {channel} - {'    ' * depth}{payload}")

    def set_ts(self, el):
        ts = el.get("ts")
        if ts:
            # 2024-09-10T21:36:22.403848+00:00 -> 21:36:22.4038480
            t = ts.split("T", 1)[1].split("+", 1)[0].split("-", 1)[0].removesuffix("Z")
            hms, _, frac = t.partition(".")
            self.ts = f"{hms}.{(frac + '0000000')[:7]}"

    def tag_name(self, el):
        tag = el.get("tag")
        return el.get("GameTagName") or RAW_TAG_NAMES.get(tag, tag)

    def tag_value(self, el):
        for a in ENUM_ATTRS:
            v = el.get(a)
            if v:
                return v
        value = el.get("value")
        return RAW_TAG_VALUES.get(self.tag_name(el), {}).get(value, value)

    def ent(self, eid):
        return self.ents.setdefault(eid, {"card": "", "name": "", "tags": {}})

    def ref(self, eid):
        if eid is None:
            return "0"
        eid = int(eid)
        if eid == self.game_entity:
            return "GameEntity"
        if eid in self.players:
            return self.players[eid]
        e = self.ents.get(eid)
        if e is None:
            return str(eid)
        t = e["tags"]
        name = e["name"] or ("UNKNOWN ENTITY [cardType=INVALID]" if not e["card"] else e["card"])
        return (f"[entityName={name} id={eid} zone={t.get('ZONE', 'INVALID')} "
                f"zonePos={t.get('ZONE_POSITION', '0')} cardId={e['card']} "
                f"player={t.get('CONTROLLER', '0')}]")

    def apply(self, eid, name, value):
        self.ent(eid)["tags"][name] = value

    def tags_block(self, el, eid, depth):
        for t in el.findall("Tag"):
            n, v = self.tag_name(t), self.tag_value(t)
            self.emit(depth, f"tag={n} value={v}")
            self.apply(eid, n, v)

    def walk(self, el, depth):
        for child in el:
            if self.stop:
                return
            self.node(child, depth)

    def node(self, el, depth):
        tag = el.tag
        self.set_ts(el)
        if tag == "GameEntity":
            eid = int(el.get("id"))
            self.game_entity = eid
            self.emit(depth, f"GameEntity EntityID={eid}")
            self.tags_block(el, eid, depth + 1)
        elif tag == "Player":
            eid = int(el.get("id"))
            self.players[eid] = el.get("name")
            self.player_meta.append((el.get("playerID"), el.get("name")))
            self.emit(depth, f"Player EntityID={eid} PlayerID={el.get('playerID') or '0'} "
                             f"GameAccountId=[hi={el.get('accountHi') or '0'} lo={el.get('accountLo') or '0'}]")
            self.tags_block(el, eid, depth + 1)
        elif tag == "FullEntity":
            eid = int(el.get("id"))
            e = self.ent(eid)
            e["card"] = el.get("cardID") or ""
            e["name"] = el.get("EntityName") or ""
            self.emit(depth, f"FULL_ENTITY - Creating ID={eid} CardID={e['card']}")
            self.tags_block(el, eid, depth + 1)
        elif tag in ("ShowEntity", "ChangeEntity"):
            eid = int(el.get("entity"))
            kind = "SHOW_ENTITY" if tag == "ShowEntity" else "CHANGE_ENTITY"
            card_id = el.get("cardID") or ""
            self.emit(depth, f"{kind} - Updating Entity={self.ref(eid)} CardID={card_id}")
            e = self.ent(eid)
            e["card"] = card_id or e["card"]
            if el.get("EntityName"):
                e["name"] = el.get("EntityName")
            self.tags_block(el, eid, depth + 1)
        elif tag == "HideEntity":
            eid = int(el.get("entity"))
            zone = el.get("ZoneName") or el.get("zone") or "INVALID"
            zone = RAW_TAG_VALUES["ZONE"].get(zone, zone)
            self.emit(depth, f"HIDE_ENTITY - Entity={self.ref(eid)} tag=ZONE value={zone}")
            self.apply(eid, "ZONE", zone)
        elif tag == "TagChange":
            eid = int(el.get("entity"))
            n, v = self.tag_name(el), self.tag_value(el)
            self.emit(depth, f"TAG_CHANGE Entity={self.ref(eid)} tag={n} value={v} ")
            self.apply(eid, n, v)
            if eid == self.game_entity and n == "TURN":
                self.game_turn = int(el.get("value") or 0)
                if self.max_turn and self.game_turn > self.max_turn:
                    self.stop = True
        elif tag == "Block":
            eid = el.get("entity")
            target = el.get("target")
            tk = el.get("TriggerKeywordName") or "TAG_NOT_SET"
            raw_type = el.get("type")
            block_type = el.get("BlockTypeName") or BLOCK_TYPES.get(raw_type, raw_type)
            self.emit(depth, f"BLOCK_START BlockType={block_type} "
                             f"Entity={self.ref(eid)} EffectCardId={el.get('effectCardId', '')} "
                             f"EffectIndex={el.get('effectIndex', '-1')} "
                             f"Target={self.ref(target) if target and target != '0' else '0'} "
                             f"SubOption={el.get('subOption', '-1')} TriggerKeyword={tk}")
            self.walk(el, depth + 1)
            if not self.stop:
                self.emit(depth, "BLOCK_END")
        elif tag == "MetaData":
            infos = el.findall("Info")
            meta = el.get("MetaName") or el.get("meta")
            info_count = el.get("infoCount", str(len(infos)))
            data = el.get("data")
            data_str = "0" if data is None else data
            self.emit(depth, f"META_DATA - Meta={META_TYPES.get(meta, meta)} "
                             f"Data={data_str} InfoCount={info_count}")
            for idx, i in enumerate(infos):
                info_idx = i.get("index")
                if info_idx is None:
                    info_idx = str(idx)
                self.emit(depth + 3, f"Info[{info_idx}] = {self.ref(i.get('entity'))}")
        elif tag == "SubSpell":
            source = el.get("source") or "0"
            self.emit(depth, f"SUB_SPELL_START - SpellPrefabGUID={el.get('spellPrefabGuid', '')} "
                             f"Source={source} TargetCount={el.get('targetCount', '0')}")
            prev_target_idx = self.subspell_target_idx
            self.subspell_target_idx = 0
            self.walk(el, depth + 1)
            self.subspell_target_idx = prev_target_idx
            if not self.stop:
                self.emit(depth, "SUB_SPELL_END")
        elif tag == "SubSpellTarget":
            target_idx = el.get("index")
            if target_idx is None:
                target_idx = str(self.subspell_target_idx)
            self.subspell_target_idx += 1
            self.emit(depth, f"Targets[{target_idx}] = {self.ref(el.get('entity'))}")
        elif tag == "Choices":
            ch = "GameState.DebugPrintEntityChoices()"
            raw_ctype = el.get("type")
            ctype = CHOICE_TYPES.get(int(raw_ctype), raw_ctype) if raw_ctype and raw_ctype.isdecimal() else raw_ctype
            player_ref = el.get("player") or el.get("entity")
            self.out.append(f"D {self.ts} {ch} - id={el.get('id')} Player={self.ref(player_ref)} "
                            f"TaskList={el.get('taskList', '')} ChoiceType={ctype} "
                            f"CountMin={el.get('min')} CountMax={el.get('max')}")
            self.out.append(f"D {self.ts} {ch} -   Source={self.ref(el.get('source'))}")
            for index, c in enumerate(el.findall("Choice")):
                self.out.append(f"D {self.ts} {ch} -   Entities[{c.get('index', index)}]={self.ref(c.get('entity'))}")
        elif tag == "SendChoices":
            ch = "GameState.SendChoices()"
            raw_ctype = el.get("type")
            ctype = CHOICE_TYPES.get(int(raw_ctype), raw_ctype) if raw_ctype and raw_ctype.isdecimal() else raw_ctype
            self.out.append(f"D {self.ts} {ch} - id={el.get('id')} ChoiceType={ctype}")
            for index, c in enumerate(el.findall("Choice")):
                self.out.append(f"D {self.ts} {ch} -   m_chosenEntities[{c.get('index', index)}]={self.ref(c.get('entity'))}")
        elif tag == "ChosenEntities":
            ch = "GameState.DebugPrintEntitiesChosen()"
            chosen = el.findall("Choice")
            player_ref = el.get("player") or el.get("entity")
            self.out.append(f"D {self.ts} {ch} - id={el.get('id')} Player={self.ref(player_ref)} "
                            f"EntitiesCount={len(chosen)}")
            for index, c in enumerate(chosen):
                self.out.append(f"D {self.ts} {ch} -   Entities[{c.get('index', index)}]={self.ref(c.get('entity'))}")
        # Options / SendOption / SendChoices: not converted

    def run(self, root, build):
        game = root.find("Game")
        if game is None:
            raise ValueError("HSReplay XML is missing a <Game> element")
        self.set_ts(game)
        self.player_meta = []
        self.emit(0, "CREATE_GAME")
        # the header (GameEntity + Players) sits at depth 1, like CREATE_GAME blocks
        children = list(game)
        i = 0
        while i < len(children) and children[i].tag in ("GameEntity", "Player"):
            self.node(children[i], 1)
            i += 1
        gi = "GameState.DebugPrintGame()"
        metadata = (
            ("BuildNumber", build, {}),
            ("GameType", game.get("type"), GAME_TYPES),
            ("FormatType", game.get("format"), FORMAT_TYPES),
            ("ScenarioID", game.get("scenarioID"), {}),
        )
        for label, raw, names in metadata:
            if raw is not None:
                value = names.get(int(raw), raw) if names and raw.isdecimal() else raw
                self.out.append(f"D {self.ts} {gi} - {label}={value}")
        for pid, name in self.player_meta:
            self.out.append(f"D {self.ts} {gi} - PlayerID={pid}, PlayerName={name}")
        for child in children[i:]:
            if self.stop:
                break
            self.node(child, 0)


def main():
    parser = argparse.ArgumentParser(
        description="Convert HSReplay XML into Hearthstone GameState Power.log lines."
    )
    parser.add_argument("src", help="Input HSReplay XML path")
    parser.add_argument("dst", help="Output Power.log path")
    parser.add_argument("--max-turn", type=int, default=0, help="Stop after game TURN > N (0 = full)")
    args = parser.parse_args()
    root = ET.parse(args.src).getroot()
    conv = Conv(args.max_turn)
    conv.run(root, root.get("build"))
    with open(args.dst, "w", encoding="utf-8", newline="\r\n") as fh:
        fh.write("\n".join(conv.out) + "\n")
    print(f"{len(conv.out)} lines, last game TURN {conv.game_turn}")


if __name__ == "__main__":
    main()
