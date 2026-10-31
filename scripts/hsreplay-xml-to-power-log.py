#!/usr/bin/env python3
"""HSReplay annotated XML -> Hearthstone Power.log (GameState.DebugPrintPower lines).

Used to build the real-shape Battlegrounds Duo fixture from HearthSim/hsreplay-test-data
(CC0) `hsreplaynet-tests/replays/battlegrounds_duos_trinkets.annotated.xml`.

Rules:
- Only GameState.* channels are produced (DebugPrintPower / DebugPrintGame /
  DebugPrintEntityChoices / DebugPrintEntitiesChosen), same as the real logs we have.
- Tag names come from `GameTagName`, else the numeric tag. Enum values use the XML
  annotation (`ZoneName`, `CardTypeName`, `StepName`, ...) when present, else the number.
- Entity refs: GameEntity -> `GameEntity`; player entities -> their name; others ->
  `[entityName=... id=... zone=... zonePos=... cardId=... player=...]` from tracked state.
- Timestamps: the latest `ts` seen on an element (block/choices), formatted HH:MM:SS.fffffff.
- Options / SendOption / SubSpell are not converted (the tracker ignores them).

Usage: hsreplay_xml_to_power_log.py <in.xml> <out.log> [--max-turn N]
"""
import sys
import xml.etree.ElementTree as ET

ENUM_ATTRS = (
    "ZoneName", "CardTypeName", "StepName", "PlayStateName", "MulliganName", "StateName",
    "FactionName", "RaceName", "SpellSchoolName", "RarityName", "CardClassName",
)
GAME_TYPES = {23: "GT_BATTLEGROUNDS", 24: "GT_BATTLEGROUNDS_FRIENDLY", 37: "GT_BATTLEGROUNDS_DUO",
              38: "GT_BATTLEGROUNDS_DUO_VS_AI", 39: "GT_BATTLEGROUNDS_DUO_FRIENDLY"}
FORMAT_TYPES = {0: "FT_UNKNOWN", 1: "FT_WILD", 2: "FT_STANDARD"}
CHOICE_TYPES = {1: "MULLIGAN", 2: "GENERAL"}


class Conv:
    def __init__(self, max_turn):
        self.out = []
        self.ts = "00:00:00.0000000"
        self.ents = {}  # id -> {card, name, tags}
        self.players = {}  # entity id -> name
        self.game_entity = None
        self.max_turn = max_turn
        self.stop = False
        self.game_turn = 0

    def emit(self, depth, payload, channel="GameState.DebugPrintPower()"):
        self.out.append(f"D {self.ts} {channel} - {'    ' * depth}{payload}")

    def set_ts(self, el):
        ts = el.get("ts")
        if ts:
            # 2024-09-10T21:36:22.403848+00:00 -> 21:36:22.4038480
            t = ts.split("T", 1)[1].split("+", 1)[0]
            hms, _, frac = t.partition(".")
            self.ts = f"{hms}.{(frac + '0000000')[:7]}"

    def tag_name(self, el):
        return el.get("GameTagName") or el.get("tag")

    def tag_value(self, el):
        for a in ENUM_ATTRS:
            v = el.get(a)
            if v:
                return v
        return el.get("value")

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
            self.emit(depth, f"Player EntityID={eid} PlayerID={el.get('playerID')} "
                             f"GameAccountId=[hi={el.get('accountHi')} lo={el.get('accountLo')}]")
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
            self.emit(depth, f"{kind} - Updating Entity={self.ref(eid)} CardID={el.get('cardID')}")
            e = self.ent(eid)
            e["card"] = el.get("cardID") or e["card"]
            if el.get("EntityName"):
                e["name"] = el.get("EntityName")
            self.tags_block(el, eid, depth + 1)
        elif tag == "HideEntity":
            eid = int(el.get("entity"))
            zone = el.get("ZoneName") or el.get("zone")
            self.emit(depth, f"HIDE_ENTITY - Entity={self.ref(eid)} tag=ZONE value={zone}")
            self.apply(eid, "ZONE", zone)
        elif tag == "TagChange":
            eid = int(el.get("entity"))
            n, v = self.tag_name(el), self.tag_value(el)
            self.emit(depth, f"TAG_CHANGE Entity={self.ref(eid)} tag={n} value={v} ")
            self.apply(eid, n, v)
            if eid == self.game_entity and n == "TURN":
                self.game_turn = int(el.get("value"))
                if self.max_turn and self.game_turn > self.max_turn:
                    self.stop = True
        elif tag == "Block":
            eid = el.get("entity")
            target = el.get("target")
            tk = el.get("TriggerKeywordName") or "TAG_NOT_SET"
            self.emit(depth, f"BLOCK_START BlockType={el.get('BlockTypeName') or el.get('type')} "
                             f"Entity={self.ref(eid)} EffectCardId={el.get('effectCardId', '')} "
                             f"EffectIndex={el.get('effectIndex', '-1')} "
                             f"Target={self.ref(target) if target and target != '0' else '0'} "
                             f"SubOption={el.get('subOption', '-1')} TriggerKeyword={tk}")
            self.walk(el, depth + 1)
            if not self.stop:
                self.emit(depth, "BLOCK_END")
        elif tag == "MetaData":
            infos = el.findall("Info")
            self.emit(depth, f"META_DATA - Meta={el.get('MetaName') or el.get('meta')} "
                             f"Data={el.get('data')} InfoCount={el.get('infoCount')}")
            for i in infos:
                self.emit(depth + 3, f"Info[{i.get('index')}] = {self.ref(i.get('entity'))}")
        elif tag == "Choices":
            ch = "GameState.DebugPrintEntityChoices()"
            ctype = CHOICE_TYPES.get(int(el.get("type")), el.get("type"))
            self.out.append(f"D {self.ts} {ch} - id={el.get('id')} Player={self.ref(el.get('entity'))} "
                            f"TaskList={el.get('taskList', '')} ChoiceType={ctype} "
                            f"CountMin={el.get('min')} CountMax={el.get('max')}")
            self.out.append(f"D {self.ts} {ch} -   Source={self.ref(el.get('source'))}")
            for c in el.findall("Choice"):
                self.out.append(f"D {self.ts} {ch} -   Entities[{c.get('index')}]={self.ref(c.get('entity'))}")
        elif tag == "ChosenEntities":
            ch = "GameState.DebugPrintEntitiesChosen()"
            chosen = el.findall("Choice")
            self.out.append(f"D {self.ts} {ch} - id={el.get('id')} Player={self.ref(el.get('entity'))} "
                            f"EntitiesCount={len(chosen)}")
            for c in chosen:
                self.out.append(f"D {self.ts} {ch} -   Entities[{c.get('index')}]={self.ref(c.get('entity'))}")
        # Options / SendOption / SendChoices / SubSpell: not converted

    def run(self, root, build):
        game = root.find("Game")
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
        gt = GAME_TYPES.get(int(game.get("type")), game.get("type"))
        ft = FORMAT_TYPES.get(int(game.get("format")), game.get("format"))
        self.out.append(f"D {self.ts} {gi} - BuildNumber={build}")
        self.out.append(f"D {self.ts} {gi} - GameType={gt}")
        self.out.append(f"D {self.ts} {gi} - FormatType={ft}")
        self.out.append(f"D {self.ts} {gi} - ScenarioID={game.get('scenarioID')}")
        for pid, name in self.player_meta:
            self.out.append(f"D {self.ts} {gi} - PlayerID={pid}, PlayerName={name}")
        for child in children[i:]:
            if self.stop:
                break
            self.node(child, 0)


def main():
    src, dst = sys.argv[1], sys.argv[2]
    max_turn = 0
    if "--max-turn" in sys.argv:
        max_turn = int(sys.argv[sys.argv.index("--max-turn") + 1])
    root = ET.parse(src).getroot()
    conv = Conv(max_turn)
    conv.run(root, root.get("build"))
    with open(dst, "w", encoding="utf-8", newline="\r\n") as fh:
        fh.write("\n".join(conv.out) + "\n")
    print(f"{len(conv.out)} lines, last game TURN {conv.game_turn}")


if __name__ == "__main__":
    main()
