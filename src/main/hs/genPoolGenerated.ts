/**
 * 由 scripts/build-genpool.mjs 根据 HearthstoneJSON cards.collectible.json 生成。
 * 只收录能用声明式过滤器表示的 Discover / 随机生成池。不要手改。
 */
import type { GenPoolFilter } from './outFinder';

export const GENERATED_GENPOOL: Record<string, GenPoolFilter> = {
  AT_007: { anyClass: true, type: 'SPELL' }, // Spellslinger
  AT_010: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Ram Wrangler
  AT_018: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Confessor Paletress
  AT_033: { source: 'oppClass', classOnly: true }, // Burgle
  AT_061: { poolClasses: ['HUNTER'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Lock and Load
  AT_062: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Ball of Spiders
  AT_076: { anyClass: true, race: 'MURLOC', type: 'MINION' }, // Murloc Knight
  AT_118: { poolClasses: ['PALADIN'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Grand Crusader
  AT_127: { anyClass: true, type: 'SPELL' }, // Nexus-Champion Saraad
  AV_107: { cost: 8, type: 'MINION' }, // Glaciate
  AV_264: { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' }, // Sigil of Reckoning
  AV_317: { source: 'died', mechanic: 'DEATHRATTLE', type: 'MINION' }, // Tamsin's Phylactery
  AV_333: { source: 'died', race: 'BEAST', type: 'MINION' }, // Revive Pet
  AV_710: { excludePlayerClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Reconnaissance
  BAR_022: { classOnly: true, type: 'SPELL' }, // Peon
  BAR_030: {
    any: [
      { race: 'BEAST', type: 'MINION' },
      { mechanic: 'SECRET', type: 'SPELL' },
      { types: ['WEAPON'] },
    ],
  }, // Pack Kodo
  BAR_037: { source: 'deck', race: 'BEAST', type: 'MINION' }, // Warsong Wrangler
  BAR_065: { type: 'SPELL' }, // Venomous Scorpid
  BAR_081: { source: 'oppDeck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Southsea Scoundrel
  BAR_541: { type: 'SPELL' }, // Runed Orb
  BOT_243: { mechanic: 'DEATHRATTLE', type: 'MINION' }, // Myra Rotspring
  BOT_267: { source: 'hand', anyClass: true, maxCost: 2, type: 'MINION' }, // Piloted Reaper
  BOT_299: { race: 'MECHANICAL', type: 'MINION' }, // Omega Assembly
  BOT_401: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Weaponized Piñata
  BOT_402: { mechanic: 'SECRET', type: 'SPELL' }, // Secret Plan
  BOT_419: { type: 'SPELL' }, // Dendrologist
  BOT_438: { anyClass: true, race: 'MECHANICAL', type: 'MINION' }, // Cybertech Chip
  BOT_533: { anyClass: true, race: 'ELEMENTAL', type: 'MINION' }, // Menacing Nimbus
  BOT_539: { minCost: 5, type: 'SPELL' }, // Arcane Dynamo
  BRM_017: { source: 'died', anyClass: true, type: 'MINION' }, // Resurrect
  BT_003: { anyClass: true, cost: 4, type: 'MINION' }, // Netherwind Portal
  BT_018: { anyClass: true, race: 'MURLOC', type: 'MINION' }, // Underlight Angling Rod
  BT_021: { poolClasses: ['MAGE'], type: 'MINION' }, // Font of Power
  BT_022: { type: 'SPELL' }, // Apexis Smuggler
  BT_100: { anyClass: true, cost: 3, type: 'MINION' }, // Serpentshrine Portal
  BT_115: { type: 'SPELL' }, // Marshspawn
  BT_133: { anyClass: true, cost: 8, type: 'MINION' }, // Marsh Hydra
  BT_188: { excludePlayerClass: true, mechanic: 'SECRET', type: 'SPELL' }, // Shadowjeweler Hanar
  BT_252: { type: 'SPELL' }, // Renew
  BT_291: { anyClass: true, cost: 5, type: 'MINION' }, // Apexis Blast
  BT_321: { race: 'DEMON', type: 'MINION' }, // Netherwalker
  BT_481: { anyClass: true, cost: 0, type: 'MINION' }, // Nethrandamus
  BT_509: { source: 'hand', anyClass: true, race: 'DEMON', type: 'MINION' }, // Fel Summoner
  CATA_009: { type: 'SPELL' }, // Death's Advance
  CATA_471: { anyClass: true, cost: 4, type: 'MINION' }, // Talanji's Last Stand
  CATA_474: { anyClass: true, spellSchool: 'HOLY', type: 'SPELL' }, // Spearheart Sentry
  CATA_484: { anyClass: true, cost: 1, type: 'SPELL' }, // Winterspring Whelp
  CATA_499: { anyClass: true, cost: 1, type: 'MINION' }, // Disposable Acolytes
  CATA_556: { anyClass: true, maxCost: 3, race: 'DRAGON', type: 'MINION' }, // Carrier Whelp
  CATA_591: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Commander Geddon
  CATA_610: { source: 'hand', anyClass: true, type: 'MINION' }, // Lo'Gosh's Last Stand
  CATA_614: { classOnly: true, type: 'SPELL' }, // Shadowed Informant
  CATA_723: { anyClass: true, cost: 4, type: 'MINION' }, // Drakeadon Mongrel
  CFM_321: { types: ['MINION', 'SPELL', 'WEAPON'], poolClasses: ['HUNTER', 'PALADIN', 'WARRIOR'] }, // Grimestreet Informant
  CFM_649: { types: ['MINION', 'SPELL', 'WEAPON'], poolClasses: ['MAGE', 'PRIEST', 'WARLOCK'] }, // Kabal Courier
  CFM_663: { anyClass: true, race: 'DEMON', type: 'MINION' }, // Kabal Trafficker
  CFM_852: { types: ['MINION', 'SPELL', 'WEAPON'], poolClasses: ['DRUID', 'ROGUE', 'SHAMAN'] }, // Lotus Agents
  CFM_940: { mechanic: 'TAUNT', type: 'MINION' }, // I Know a Guy
  CS3_028: { source: 'deck', type: 'SPELL' }, // Thrive in the Shadows
  DAL_049: { anyClass: true, race: 'MURLOC', type: 'MINION' }, // Underbelly Angler
  DAL_141: { anyClass: true, mechanic: 'SECRET', type: 'SPELL' }, // Desperate Measures
  DAL_163: { poolClasses: ['MAGE'], type: 'MINION' }, // Messenger Raven
  DAL_173: { source: 'deck', anyClass: true, type: 'MINION' }, // Darkest Hour
  DAL_352: { poolClasses: ['DRUID'], type: 'MINION' }, // Crystalsong Portal
  DAL_355: { poolClasses: ['DRUID'], type: 'SPELL' }, // Lifeweaver
  DAL_371: { type: 'SPELL' }, // Marked Shot
  DAL_377: { source: 'died', mechanic: 'DEATHRATTLE', type: 'MINION' }, // Nine Lives
  DAL_416: { excludePlayerClass: true, type: 'SPELL' }, // Hench-Clan Burglar
  DAL_553: { anyClass: true, cost: 6, type: 'MINION' }, // Big Bad Archmage
  DAL_578: { cost: 6, type: 'MINION' }, // Power of Creation
  DAL_587: { poolClasses: ['HUNTER'], type: 'SPELL' }, // Shimmerfly
  DAL_603: { poolClasses: ['MAGE'], type: 'SPELL' }, // Mana Cyclone
  DAL_608: { maxCost: 3, type: 'SPELL' }, // Magic Trick
  DAL_609: { type: 'SPELL' }, // Kalecgos
  DAL_736: { types: ['MINION', 'SPELL', 'WEAPON'] }, // Archivist Elysiana
  DAL_774: { anyClass: true, cost: 3, race: 'BEAST', type: 'MINION' }, // Exotic Mountseller
  DEEP_005: { anyClass: true, maxCost: 3, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Obsidian Revenant
  DEEP_026: { source: 'deck', type: 'MINION' }, // Pendant of Earth
  DEEP_031: { anyClass: true, cost: 6, type: 'MINION' }, // Chaos Creation
  DINO_131: { source: 'deck', anyClass: true, race: 'BEAST', type: 'MINION' }, // Possessed Animancer
  DINO_415: { minCost: 5, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Story of Umbra
  DINO_422: { anyClass: true, cost: 3, race: 'BEAST', type: 'MINION' }, // Ankylodon
  DINO_426: { cost: 3, type: 'MINION' }, // Ritual of Life
  DINO_431: { anyClass: true, minCost: 5, mechanic: 'TAUNT', type: 'MINION' }, // Atlasaurus
  DMF_088: { mechanic: 'SECRET', type: 'SPELL' }, // Rinling's Rifle
  DMF_122: { mechanic: 'SECRET', type: 'SPELL' }, // Mystery Winner
  DMF_186: { anyClass: true, cost: 4, type: 'MINION' }, // Auspicious Spirits
  DMF_187: { type: 'SPELL' }, // Palm Reading
  DMF_195: { type: 'SPELL' }, // Snack Run
  DMF_707: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Magicfin
  DMF_732: { anyClass: true, cost: 8, type: 'MINION' }, // Cenarion Ward
  DRG_024: { anyClass: true, race: 'PIRATE', type: 'MINION' }, // Sky Raider
  DRG_028: { excludePlayerClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Dragon's Hoard
  DRG_075: { classOnly: true, cost: 1, type: 'SPELL' }, // Cobalt Spellkin
  DRG_102: { race: 'DRAGON', type: 'MINION' }, // Azure Explorer
  DRG_106: { type: 'SPELL' }, // Arcane Breath
  DRG_229: { race: 'DRAGON', type: 'MINION' }, // Bronze Explorer
  DRG_254: { race: 'DRAGON', type: 'MINION' }, // Primordial Explorer
  DRG_313: { race: 'DRAGON', type: 'MINION' }, // Emerald Explorer
  DRG_320: { anyClass: true, race: 'DRAGON', type: 'MINION' }, // Ysera, Unleashed
  DS1_184: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Tracking
  EDR_060: { anyClass: true, cost: 5, type: 'MINION' }, // Ward of Earth
  EDR_264: { anyClass: true, cost: 2, type: 'MINION' }, // Aegis of Light
  EDR_270: { spellSchool: 'NATURE', type: 'SPELL' }, // Horn of Plenty
  EDR_455: { source: 'died', race: 'DRAGON', type: 'MINION' }, // Succumb to Madness
  EDR_461: { anyClass: true, cost: 3, type: 'MINION' }, // Ritual of the New Moon
  EDR_462: { anyClass: true, race: 'DRAGON', type: 'MINION' }, // Selenic Drake
  EDR_463: { anyClass: true, cost: 2, type: 'MINION' }, // Twilight Influence
  EDR_517: { type: 'SPELL' }, // Q'onzu
  EDR_530: { anyClass: true, spellSchool: 'NATURE', type: 'SPELL' }, // Daydreaming Pixie
  EDR_781: { anyClass: true, cost: 2, type: 'MINION' }, // Harbinger of the Blighted
  EDR_811: { race: 'UNDEAD', type: 'MINION' }, // Rite of Atrocity
  EDR_856: { source: 'deck', type: 'MINION' }, // Nightmare Lord Xavius
  EDR_872: {
    branches: [
      { label: 'spell', filter: { poolClasses: ['MAGE'], type: 'SPELL' } },
      { label: 'spell', filter: { poolClasses: ['DRUID'], type: 'SPELL' } },
    ],
  }, // Spark of Life
  EDR_999: { anyClass: true, race: 'MURLOC', type: 'MINION' }, // Gnawing Greenfin
  END_005: { anyClass: true, cost: 4, type: 'MINION' }, // Bygone Echoes
  END_015: { anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Triennium Rex
  END_020: { anyClass: true, cost: 1, type: 'MINION' }, // Eternal Toil
  END_029: { anyClass: true, spellSchool: 'SHADOW', type: 'SPELL' }, // Voodoo Totem
  ETC_077: { anyClass: true, mechanic: 'COMBO', types: ['MINION', 'SPELL', 'WEAPON'] }, // Disc Jockey
  ETC_083: { race: 'DEMON', type: 'MINION' }, // Demonic Dynamics
  ETC_206: { type: 'SPELL' }, // Infinitize the Maxitude
  ETC_326: { rarity: 'LEGENDARY', type: 'MINION' }, // Paparazzi
  ETC_359: { source: 'deck', type: 'SPELL' }, // Flowrider
  ETC_367: { poolClasses: ['SHAMAN'], type: 'SPELL' }, // Melomania
  ETC_394: { spellSchool: 'FEL', type: 'SPELL' }, // Taste of Chaos
  ETC_506: { cost: 5, type: 'MINION' }, // Harmonic Disco
  ETC_540: { anyClass: true, spellSchool: 'FIRE', type: 'SPELL' }, // Pyrotechnician
  ETC_832: { anyClass: true, cost: 1, race: 'BEAST', type: 'MINION' }, // Jungle Jammer
  EX1_180: { poolClasses: ['MAGE'], type: 'SPELL' }, // Tome of Intellect
  EX1_181: { anyClass: true, race: 'DEMON', type: 'MINION' }, // Call of the Void
  EX1_182: { excludePlayerClass: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Pilfer
  EX1_188: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Barrens Stablehand
  EX1_189: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Brightwing
  EX1_320: { anyClass: true, race: 'DEMON', type: 'MINION' }, // Bane of Doom
  FIR_927: { cost: 5, types: ['MINION', 'SPELL', 'WEAPON'] }, // Emberscarred Whelp
  FIR_952: { spellSchool: 'FEL', type: 'SPELL' }, // Scorchreaver
  FP1_011: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Webspinner
  GDB_123: { anyClass: true, race: 'DEMON', type: 'MINION' }, // Abduction Ray
  GDB_132: { race: 'DEMON', type: 'MINION' }, // Relentless Wrathguard
  GDB_133: { type: 'SPELL' }, // Pocket Dimension
  GDB_442: { anyClass: true, cost: 3, type: 'MINION' }, // K'ure, the Light Beyond
  GDB_443: { source: 'deck', type: 'SPELL' }, // Cosmonaut
  GDB_478: { cost: 3, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Assimilating Blight
  GDB_844: { minCost: 5, race: 'BEAST', type: 'MINION' }, // Detailed Notes
  GDB_846: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Exarch Naielle
  GDB_862: { anyClass: true, spellSchool: 'HOLY', type: 'SPELL' }, // Galactic Crusader
  GDB_864: { anyClass: true, cost: 1, type: 'MINION' }, // First Contact
  GDB_873: { mechanic: 'COMBO', type: 'MINION' }, // Lucky Comet
  GDB_874: { type: 'SPELL' }, // Astrobiologist
  GDB_883: { anyClass: true, cost: 2, type: 'MINION' }, // Distress Signal
  GIL_116: { mechanic: 'SECRET', type: 'SPELL' }, // Arcane Keysmith
  GIL_212: { anyClass: true, cost: 1, type: 'MINION' }, // Ravencaller
  GIL_531: { poolClasses: ['SHAMAN'], type: 'SPELL' }, // Witch's Apprentice
  GIL_543: { race: 'DEMON', type: 'MINION' }, // Dark Possession
  GIL_571: { source: 'died', anyClass: true, race: 'BEAST', type: 'MINION' }, // Witching Hour
  GIL_586: { anyClass: true, race: 'ELEMENTAL', type: 'MINION' }, // Earthen Might
  GIL_664: { anyClass: true, cost: 2, type: 'MINION' }, // Vex Crow
  GIL_677: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Face Collector
  GIL_696: { source: 'oppClass', classOnly: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Pick Pocket
  GIL_816: { anyClass: true, race: 'DRAGON', type: 'MINION' }, // Swamp Dragon Egg
  GIL_819: { poolClasses: ['SHAMAN'], type: 'SPELL' }, // Witch's Cauldron
  GIL_827: { source: 'oppClass', classOnly: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Blink Fox
  GIL_836: { mechanic: 'BATTLECRY', type: 'MINION' }, // Blazing Invocation
  GVG_003: { anyClass: true, type: 'MINION' }, // Unstable Portal
  GVG_096: { anyClass: true, cost: 2, type: 'MINION' }, // Piloted Shredder
  GVG_105: { anyClass: true, cost: 4, type: 'MINION' }, // Piloted Sky Golem
  GVG_114: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Sneed's Old Shredder
  GVG_117: { anyClass: true, race: 'MECHANICAL', type: 'MINION' }, // Gazlowe
  GVG_123: { anyClass: true, spellSchool: 'FIRE', type: 'SPELL' }, // Soot Spewer
  ICC_027: { anyClass: true, race: 'DRAGON', type: 'MINION' }, // Bone Drake
  ICC_098: { source: 'died', anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Tomb Lurker
  ICC_213: { source: 'died', type: 'MINION' }, // Eternal Servitude
  ICC_405: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Rotface
  ICC_702: { anyClass: true, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Shallow Gravedigger
  ICC_825: { source: 'died', anyClass: true, race: 'BEAST', type: 'MINION' }, // Abominable Bowman
  JAIL_123: { minCost: 5, type: 'SPELL' }, // Breakout Architect
  JAIL_125: { anyClass: true, spellSchool: 'FROST', type: 'SPELL' }, // Cold Snap
  JAIL_200: { anyClass: true, cost: 4, type: 'MINION' }, // Infest the Scullery
  JAIL_201: { poolClasses: ['DRUID'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Secret Ingredient
  JAIL_321: { anyClass: true, mechanic: 'SECRET', type: 'SPELL' }, // Tricksy Improviser
  JAIL_328: { poolClasses: ['PALADIN'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Scarlet Bruiser
  JAIL_407: { anyClass: true, mechanic: 'BATTLECRY', type: 'MINION' }, // Vanessa the Ringleader
  JAIL_451: { cost: 5, type: 'MINION' }, // Blood Clone
  JAIL_460: { anyClass: true, types: ['WEAPON'] }, // Concealing Confection
  JAIL_474: { anyClass: true, cost: 8, type: 'MINION' }, // Jade Guardians
  JAIL_706: { anyClass: true, cost: 4, type: 'SPELL' }, // Thief's Tools
  JAIL_732: { anyClass: true, cost: 1, race: 'DEMON', type: 'MINION' }, // Void Soul
  JAIL_734: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Hellraiser
  JAIL_806: { anyClass: true, minCost: 5, type: 'SPELL' }, // Hexmarshal
  JAIL_875: { poolClasses: ['DRUID'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Staff of Trickery
  JAIL_876: { anyClass: true, cost: 4, type: 'MINION' }, // Dig for Freedom
  JAIL_878: { anyClass: true, cost: 1, mechanic: 'DEATHRATTLE', type: 'MINION' }, // Guard Dog
  JAIL_879: { anyClass: true, cost: 5, race: 'BEAST', type: 'MINION' }, // Beast Tripwire
  JAIL_906: { source: 'deck', anyClass: true, race: 'DEMON', type: 'MINION' }, // Moragg
  JAIL_912: { anyClass: true, cost: 6, type: 'MINION' }, // Soothsayer
  JAIL_987: { poolClasses: ['SHAMAN'], type: 'MINION' }, // Low Security Wing
  JAIL_EVENT_100: { type: 'MINION' }, // Watfin
  JAM_003: { anyClass: true, cost: 3, type: 'MINION' }, // Hidden Meaning
  KAR_009: { poolClasses: ['MAGE'], type: 'SPELL' }, // Babbling Book
  KAR_057: { type: 'SPELL' }, // Ivory Knight
  KAR_062: { race: 'DRAGON', type: 'MINION' }, // Netherspite Historian
  KAR_069: { excludePlayerClass: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Swashburglar
  KAR_073: { anyClass: true, cost: 1, type: 'MINION' }, // Maelstrom Portal
  KAR_075: { anyClass: true, cost: 6, type: 'MINION' }, // Moonglade Portal
  KAR_076: { anyClass: true, cost: 6, type: 'MINION' }, // Firelands Portal
  KAR_077: { anyClass: true, cost: 2, type: 'MINION' }, // Silvermoon Portal
  KAR_091: { anyClass: true, cost: 4, type: 'MINION' }, // Ironforge Portal
  KAR_204: { source: 'died', anyClass: true, type: 'MINION' }, // Onyx Bishop
  LEG_CS3_028: { source: 'deck', type: 'SPELL' }, // Thrive in the Shadows
  LOE_003: { type: 'SPELL' }, // Ethereal Conjurer
  LOE_006: { mechanic: 'DEATHRATTLE', types: ['MINION', 'SPELL', 'WEAPON'] }, // Museum Curator
  LOE_023: { cost: 1, types: ['MINION', 'SPELL', 'WEAPON'] }, // Dark Peddler
  LOE_029: { cost: 3, types: ['MINION', 'SPELL', 'WEAPON'] }, // Jeweled Scarab
  LOE_039: { race: 'MECHANICAL', type: 'MINION' }, // Gorillabot A-3
  LOE_047: { race: 'BEAST', type: 'MINION' }, // Tomb Spider
  LOE_050: { anyClass: true, cost: 1, type: 'MINION' }, // Mounted Raptor
  LOE_115: {
    branches: [
      { label: 'minion', filter: { type: 'MINION' } },
      { label: 'spell', filter: { type: 'SPELL' } },
    ],
  }, // Raven Idol
  LOOT_106: { anyClass: true, type: 'SPELL' }, // Deck of Wonders
  LOOT_394: { anyClass: true, cost: 1, type: 'MINION' }, // Shrieking Shroom
  LOOT_506: { type: 'SPELL' }, // The Runespear
  MAW_011: { source: 'died', mechanic: 'DEATHRATTLE', type: 'MINION' }, // Defense Attorney Nathanos
  MAW_018: { excludePlayerClass: true }, // Perjury
  MEND_042: { anyClass: true, cost: 8, type: 'MINION' }, // Lifebloom
  MEND_045: { anyClass: true, race: 'DRAGON', type: 'MINION' }, // Seeding Dragon
  MIS_006: { race: 'UNDEAD', type: 'MINION' }, // Toysnatching Geist
  MIS_314: { anyClass: true, cost: 1, type: 'MINION' }, // Building-Block Golem
  NX2_003: { race: 'ELEMENTAL', type: 'MINION' }, // Whirlweaver
  NX2_015: { source: 'deck', race: 'BEAST', type: 'MINION' }, // Faithful Companions
  NX2_025: { anyClass: true, mechanic: 'OUTCAST', types: ['MINION', 'SPELL', 'WEAPON'] }, // Calamity's Grasp
  NX2_029: { mechanic: 'TAUNT', type: 'MINION' }, // Training Session
  NX2_044: { cost: 1, types: ['MINION', 'SPELL', 'WEAPON'] }, // Suspicious Peddler
  OG_045: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Infest
  OG_072: { mechanic: 'DEATHRATTLE', types: ['MINION', 'SPELL', 'WEAPON'] }, // Journey Below
  OG_207: { anyClass: true, cost: 3, type: 'MINION' }, // Faceless Summoner
  OG_311: { poolClasses: ['PALADIN'], type: 'MINION' }, // A Light in the Darkness
  OG_330: { source: 'oppClass', classOnly: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Undercity Huckster
  ONY_022: { spellSchool: 'HOLY', type: 'SPELL' }, // Battle Vicar
  ONY_029: { race: 'DRAGON', type: 'MINION' }, // Drakefire Amulet
  ONY_030: { anyClass: true, cost: 1, type: 'MINION' }, // SI:7 Smuggler
  ONY_032: { excludePlayerClass: true, type: 'SPELL' }, // Tooth of Nefarian
  REV_000: { type: 'SPELL' }, // Suspicious Alchemist
  REV_002: { rarity: 'LEGENDARY', type: 'MINION' }, // Suspicious Usher
  REV_006: { types: ['WEAPON'] }, // Suspicious Pirate
  REV_308: { anyClass: true, cost: 2, type: 'MINION' }, // Maze Guide
  REV_313: { type: 'SPELL' }, // Planted Evidence
  REV_945: { excludePlayerClass: true, mechanic: 'SECRET', type: 'SPELL' }, // Sketchy Stranger
  REV_947: { poolClasses: ['PALADIN'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Muckborn Servant
  RLK_210: { anyClass: true, mechanic: 'OUTCAST', types: ['MINION', 'SPELL', 'WEAPON'] }, // Wretched Exile
  RLK_221: { anyClass: true, cost: 3, type: 'MINION' }, // Crystal Broker
  RLK_546: { maxCost: 3, type: 'SPELL' }, // Vast Wisdom
  RLK_547: { anyClass: true, type: 'SPELL' }, // Prismatic Elemental
  RLK_817: { source: 'deck', type: 'SPELL' }, // Arcane Quiver
  RLK_834: { type: 'SPELL' }, // Nerubian Vizier
  RLK_914: { anyClass: true, spellSchool: 'SHADOW', type: 'SPELL' }, // Umbral Geist
  RLK_917: { race: 'DRAGON', type: 'MINION' }, // Flight of the Bronze
  SCH_158: { race: 'DEMON', type: 'MINION' }, // Demonic Studies
  SCH_160: { classOnly: true, cost: 1, type: 'SPELL' }, // Wandmaker
  SCH_233: { race: 'DRAGON', type: 'MINION' }, // Draconic Studies
  SCH_237: { mechanic: 'RUSH', type: 'MINION' }, // Athletic Studies
  SCH_244: { anyClass: true, cost: 3, race: 'BEAST', type: 'MINION' }, // Teacher's Pet
  SCH_245: { type: 'SPELL' }, // Steward of Scrolls
  SCH_270: { mechanic: 'SPELLPOWER', type: 'MINION' }, // Primordial Studies
  SCH_300: { mechanic: 'DEATHRATTLE', type: 'MINION' }, // Carrion Studies
  SCH_333: { type: 'SPELL' }, // Nature Studies
  SCH_350: { poolClasses: ['MAGE'], type: 'SPELL' }, // Wand Thief
  SCH_351: { anyClass: true, cost: 5, type: 'MINION' }, // Jandice Barov
  SCH_507: { minCost: 1, type: 'SPELL' }, // Instructor Fireheart
  SCH_537: { anyClass: true, maxCost: 3, type: 'SPELL' }, // Trick Totem
  SCH_711: { anyClass: true, cost: 7, type: 'MINION' }, // Plagued Protodrake
  SW_006: { anyClass: true, cost: 3, type: 'MINION' }, // Stubborn Suspect
  SW_035: { cost: 1, type: 'MINION' }, // Charged Call
  SW_049: {
    any: [
      { mechanic: 'SECRET', type: 'SPELL' },
      { types: ['WEAPON'] },
      { mechanic: 'DIVINE_SHIELD', type: 'MINION' },
    ],
  }, // Blessed Goods
  SW_059: { race: 'MECHANICAL', type: 'MINION' }, // Deeprun Engineer
  SW_400: { type: 'SPELL' }, // Entrapped Sorceress
  SW_433: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Seek Guidance
  SW_440: { mechanic: 'DEATHRATTLE', type: 'MINION' }, // Call of the Grave
  TID_931: { excludePlayerClass: true, minCost: 5, type: 'SPELL' }, // Jackpot!
  TIME_000: { anyClass: true, type: 'MINION' }, // Semi-Stable Portal
  TIME_102: { anyClass: true, cost: 8, type: 'MINION' }, // Circadiamancer
  TIME_436: { anyClass: true, minCost: 5, race: 'DRAGON', type: 'MINION' }, // Past Conflux
  TIME_448: { type: 'MINION' }, // Solitude
  TIME_602: { anyClass: true, cost: 3, race: 'BEAST', type: 'MINION' }, // Wormhole
  TIME_612: { type: 'SPELL' }, // Blood Draw
  TIME_613: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Cryofrozen Champion
  TIME_701: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Waveshaping
  TIME_712: { anyClass: true, cost: 8, type: 'MINION' }, // Dethrone
  TIME_730: { race: 'BEAST', type: 'MINION' }, // Kaldorei Cultivator
  TIME_870: { source: 'deck', anyClass: true, type: 'MINION' }, // Gladiatorial Combat
  TIME_EVENT_997: { anyClass: true, cost: 3, type: 'MINION' }, // Welcome Home!
  TIME_EVENT_999: { anyClass: true, type: 'SPELL' }, // Sands of Time
  TLC_334: { anyClass: true, minCost: 8, type: 'SPELL' }, // Relic of Kings
  TLC_434: { race: 'UNDEAD', type: 'MINION' }, // Paleomancy
  TLC_442: { race: 'MURLOC', type: 'MINION' }, // Submerged Map
  TLC_460: { types: ['MINION', 'SPELL', 'WEAPON'] }, // The Forbidden Sequence
  TLC_477: { anyClass: true, cost: 4, type: 'MINION' }, // Threshrider's Blessing
  TLC_479: { anyClass: true, spellSchool: 'FEL', race: 'BEAST', type: 'SPELL' }, // Deathrot Maw
  TLC_514: { rarity: 'LEGENDARY', type: 'MINION' }, // Merchant of Legend
  TLC_515: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Cultist Map
  TLC_516: { excludePlayerClass: true, types: ['WEAPON'] }, // Neferset Weaponsmith
  TLC_815: { anyClass: true, cost: 4, type: 'MINION' }, // Gravedawn Voidbulb
  TLC_900: { spellSchool: 'FEL', type: 'SPELL' }, // Hive Map
  TOY_006: { cost: 2, types: ['MINION', 'SPELL', 'WEAPON'] }, // Scarab Keychain
  TOY_037: { mechanic: 'SECRET', type: 'SPELL' }, // Hidden Objects
  TOY_046: { cost: 4, type: 'MINION' }, // Incredible Value
  TOY_054: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Card Grader
  TOY_514: { excludePlayerClass: true, type: 'SPELL' }, // Thistle Tea Set
  TOY_519: { anyClass: true, cost: 4, type: 'MINION' }, // Everything Must Go!
  TOY_652: { race: 'DEMON', type: 'MINION' }, // Window Shopper
  TOY_808: { anyClass: true, cost: 6, type: 'MINION' }, // Crafter's Aura
  TOY_851: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Bottomless Toy Chest
  TRL_058: { type: 'SPELL' }, // Haunting Visions
  TRL_096: { types: ['MINION', 'SPELL', 'WEAPON'] }, // Griftah
  TRL_156: { excludePlayerClass: true, types: ['WEAPON'] }, // Stolen Steel
  TRL_255: { source: 'hand', anyClass: true, race: 'BEAST', type: 'MINION' }, // Stampeding Roar
  TRL_305: { cost: 6, type: 'MINION' }, // A New Challenger...
  TRL_317: { poolClasses: ['MAGE'], type: 'SPELL' }, // Blast Wave
  TRL_339: { source: 'deck', type: 'MINION' }, // Master's Call
  TRL_349: { type: 'SPELL' }, // Bloodscalp Strategist
  TRL_523: { type: 'SPELL' }, // Firetree Witchdoctor
  TSC_052: { maxCost: 3, type: 'SPELL' }, // School Teacher
  TSC_643: { type: 'SPELL' }, // Spellcoiler
  TSC_645: { anyClass: true, maxCost: 3, race: 'MECHANICAL', type: 'MINION' }, // Stormcoil Mothership
  TSC_772: {
    any: [
      { spellSchool: 'FIRE', type: 'SPELL' },
      { spellSchool: 'FROST', type: 'SPELL' },
      { spellSchool: 'NATURE', type: 'SPELL' },
    ],
  }, // Azsharan Scroll
  TTN_039: { anyClass: true, spellSchool: 'HOLY', type: 'SPELL' }, // Watcher of the Sun
  TTN_076: { type: 'SPELL' }, // Mechagnome Guide
  TTN_477: { anyClass: true, type: 'SPELL' }, // Molten Rune
  TTN_487: { source: 'deck', type: 'MINION' }, // Loken, Jailer of Yogg-Saron
  TTN_700: { anyClass: true, cost: 8, type: 'MINION' }, // Containment Unit
  TTN_714: { anyClass: true, types: ['WEAPON'] }, // Runefueled Golem
  TTN_715: { anyClass: true, race: 'DRAGON', type: 'MINION' }, // Time-Lost Protodrake
  TTN_716: { anyClass: true, mechanic: 'MAGNETIC', race: 'MECHANICAL', type: 'MINION' }, // Flame Behemoth
  TTN_728: { source: 'deck', race: 'MECHANICAL', type: 'MINION' }, // Pit Stop
  TTN_735: { source: 'deck', type: 'SPELL' }, // Northern Navigation
  TTN_845: { maxCost: 3, type: 'SPELL' }, // Runic Adornment
  TTN_925: { excludePlayerClass: true, maxCost: 3, type: 'SPELL' }, // Kaja'mite Creation
  ULD_167: { anyClass: true, cost: 3, type: 'MINION' }, // Diseased Vulture
  ULD_186: { anyClass: true, mechanic: 'REBORN', type: 'MINION' }, // Pharaoh Cat
  ULD_188: { cost: 4, types: ['MINION', 'SPELL', 'WEAPON'] }, // Golden Scarab
  ULD_195: { mechanic: 'TAUNT', type: 'MINION' }, // Frightened Flunky
  ULD_231: { anyClass: true, mechanic: 'COMBO', types: ['MINION', 'SPELL', 'WEAPON'] }, // Whirlkick Master
  ULD_236: { source: 'deck', type: 'SPELL' }, // Tortollan Pilgrim
  ULD_268: { source: 'died', anyClass: true, type: 'MINION' }, // Psychopomp
  ULD_282: { anyClass: true, cost: 1, type: 'MINION' }, // Jar Dealer
  ULD_309: { types: ['MINION', 'SPELL', 'WEAPON'] }, // Dwarven Archaeologist
  ULD_327: { excludePlayerClass: true, type: 'MINION' }, // Bazaar Mugger
  ULD_329: { poolClasses: ['MAGE'], type: 'MINION' }, // Dune Sculptor
  ULD_727: { source: 'died', type: 'MINION' }, // Body Wrapper
  UNG_072: { mechanic: 'TAUNT', type: 'MINION' }, // Stonehill Defender
  UNG_088: { type: 'SPELL' }, // Tortollan Primalist
  UNG_816: { race: 'ELEMENTAL', type: 'MINION' }, // Servant of Kalimos
  UNG_835: { type: 'SPELL' }, // Chittering Tunneler
  UNG_846: { poolClasses: ['MAGE'], type: 'SPELL' }, // Shimmering Tempest
  UNG_854: { minCost: 8, type: 'MINION' }, // Free From Amber
  UNG_856: { source: 'oppClass', classOnly: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Spore Hallucination
  UNG_912: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Jeweled Macaw
  UNG_916: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Stampede
  UNG_922: { types: ['MINION', 'SPELL', 'WEAPON'] }, // Explore Un'Goro
  UNG_937: { race: 'MURLOC', type: 'MINION' }, // Primalfin Lookout
  UNG_941: { type: 'SPELL' }, // Primordial Glyph
  UNG_963: { poolClasses: ['PRIEST'], type: 'SPELL' }, // Lyra the Sunshard
  VAC_301: { anyClass: true, cost: 5, type: 'MINION' }, // Razzle-Dazzler
  VAC_335: { excludePlayerClass: true, cost: 1, type: 'SPELL' }, // Petty Theft
  VAC_408: { source: 'deck', type: 'MINION' }, // Birdwatching
  VAC_424: { anyClass: true, cost: 2, type: 'MINION' }, // Raylla, Sand Sculptor
  VAC_430: { race: 'PIRATE', type: 'MINION' }, // Bloodsail Recruiter
  VAC_438: { anyClass: true, types: ['LOCATION'] }, // Travel Agent
  VAC_517: { mechanic: 'TAUNT', type: 'MINION' }, // Hiking Trail
  VAC_522: { maxCost: 3, type: 'SPELL' }, // Tide Pools
  WC_803: { source: 'deck', type: 'SPELL' }, // Cleric of An'she
  WON_021: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Ball of Spiders
  WON_023: { poolClasses: ['HUNTER'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Lock and Load
  WON_033: { anyClass: true, spellSchool: 'FIRE', type: 'SPELL' }, // Soot Spewer
  WON_045: { type: 'SPELL' }, // Ivory Knight
  WON_056: { mechanic: 'DEATHRATTLE', types: ['MINION', 'SPELL', 'WEAPON'] }, // Museum Curator
  WON_057: { source: 'died', anyClass: true, type: 'MINION' }, // Onyx Bishop
  WON_063: { anyClass: true, rarity: 'LEGENDARY', type: 'MINION' }, // Confessor Paletress
  WON_066: { race: 'DRAGON', type: 'MINION' }, // Murozond, Thief of Time
  WON_071: { source: 'oppClass', classOnly: true }, // Burgle
  WON_096: { cost: 1, types: ['MINION', 'SPELL', 'WEAPON'] }, // Dark Peddler
  WON_116: { mechanic: 'TAUNT', type: 'MINION' }, // Ivory Rook
  WON_130: { types: ['MINION', 'SPELL', 'WEAPON'], poolClasses: ['MAGE', 'PRIEST', 'WARLOCK'] }, // Kabal Courier
  WON_143: { anyClass: true, cost: 1, type: 'MINION' }, // Infinite Amalgam
  WON_309: { anyClass: true, cost: 2, type: 'MINION' }, // Silvermoon Portal
  WON_317: { source: 'oppClass', classOnly: true, types: ['MINION', 'SPELL', 'WEAPON'] }, // Undercity Huckster
  WON_323: { anyClass: true, race: 'DEMON', type: 'MINION' }, // Bane of Doom
  WON_331: { types: ['MINION', 'SPELL', 'WEAPON'], poolClasses: ['HUNTER', 'PALADIN', 'WARRIOR'] }, // Grimestreet Informant
  WON_332: { types: ['MINION', 'SPELL', 'WEAPON'], poolClasses: ['DRUID', 'ROGUE', 'SHAMAN'] }, // Lotus Agents
  WON_333: { poolClasses: ['PALADIN'], type: 'MINION' }, // A Light in the Darkness
  WON_337: { anyClass: true, cost: 4, type: 'MINION' }, // Ironforge Portal
  WON_344: { anyClass: true, type: 'SPELL' }, // Spellslinger
  WON_350: { mechanic: 'TAUNT', type: 'MINION' }, // I Know a Guy
  WORK_001: { maxCost: 5, type: 'MINION' }, // Trust Fall
  WORK_010: { anyClass: true, cost: 8, type: 'MINION' }, // Travel Security
  WORK_070: { source: 'deck', types: ['MINION', 'SPELL', 'WEAPON'] }, // Soul Searching
  WW_080: { type: 'SPELL' }, // Amphibious Elixir
  WW_333: { anyClass: true, race: 'MURLOC', type: 'MINION' }, // Howdyfin
  WW_358: { race: 'UNDEAD', type: 'MINION' }, // Farm Hand
  WW_379: { anyClass: true, mechanic: 'QUICKDRAW', types: ['MINION', 'SPELL', 'WEAPON'] }, // Flint Firearm
  WW_384: { source: 'deck', type: 'SPELL' }, // Benevolent Banker
  WW_404: { race: 'NAGA', type: 'MINION' }, // Oasis Outlaws
  WW_411: { excludePlayerClass: true, mechanic: 'QUICKDRAW', types: ['MINION', 'SPELL', 'WEAPON'] }, // Stick Up
  WW_427: { anyClass: true, cost: 10, type: 'MINION' }, // Sunset Volley
  WW_433: { anyClass: true, cost: 3, type: 'MINION' }, // Linedance Partner
  WW_812: { anyClass: true, maxCost: 3, race: 'BEAST', type: 'MINION' }, // Saddle Up!
  WW_818: { cost: 2, type: 'MINION' }, // Cactus Construct
  YOD_004: { anyClass: true, race: 'MECHANICAL', type: 'MINION' }, // Chopshop Copter
  YOD_013: { source: 'deck', type: 'SPELL' }, // Cleric of Scales
  YOD_015: { cost: 2, type: 'MINION' }, // Dark Prophecy
  YOD_018: { mechanic: 'BATTLECRY', type: 'MINION' }, // Waxmancy
  YOD_025: { poolClasses: ['WARLOCK'], types: ['MINION', 'SPELL', 'WEAPON'] }, // Twisted Knowledge
  YOG_410: { excludePlayerClass: true, race: 'MECHANICAL', type: 'MINION' }, // Assembly Line
  YOG_507: { type: 'SPELL' }, // Void Scripture
  YOG_511: { types: ['WEAPON'] }, // Runes of Darkness
  YOG_514: { anyClass: true, cost: 1, type: 'SPELL' }, // Chaotic Tendril
  YOG_520: { poolClasses: ['PRIEST'], type: 'SPELL', spellSchool: 'SHADOW' }, // Soulburner Varia
  YOP_001: { mechanic: 'OUTCAST', types: ['MINION', 'SPELL', 'WEAPON'] }, // Illidari Studies
  YOP_028: { anyClass: true, race: 'BEAST', type: 'MINION' }, // Saddlemaster
};
