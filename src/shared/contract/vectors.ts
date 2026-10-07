// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 展示口径对拍向量（C1-11）：Rust 实现算出的期望值；src/test/contractVectors.test.ts 用同一组输入跑 TS 复刻逐条比对。
// 末尾四组是 Rust 单源登记表（r7-wasm0a）：计数器 id / 出厂模块开关 / IPC 入参名 / 契约类型名，由 TS 用例读来对拍。

export const CONTRACT_VECTORS = {
  "matchRateFromWl": [
    [
      0,
      0,
      0
    ],
    [
      3,
      1,
      75
    ],
    [
      1,
      2,
      33
    ],
    [
      2,
      1,
      67
    ],
    [
      1,
      1,
      50
    ],
    [
      5,
      3,
      63
    ],
    [
      1,
      6,
      14
    ],
    [
      7,
      2,
      78
    ],
    [
      2,
      5,
      29
    ]
  ],
  "matchWlOf": [
    {
      "results": [],
      "out": {
        "w": 0,
        "l": 0,
        "tied": 0,
        "decided": 0,
        "total": 0,
        "rate": 0
      }
    },
    {
      "results": [
        "WON",
        "LOST",
        "TIED",
        "WON"
      ],
      "out": {
        "w": 2,
        "l": 1,
        "tied": 1,
        "decided": 3,
        "total": 4,
        "rate": 67
      }
    },
    {
      "results": [
        "LOST",
        "LOST",
        "WON"
      ],
      "out": {
        "w": 1,
        "l": 2,
        "tied": 0,
        "decided": 3,
        "total": 3,
        "rate": 33
      }
    },
    {
      "results": [
        "WON",
        "UNKNOWN"
      ],
      "out": {
        "w": 1,
        "l": 0,
        "tied": 0,
        "decided": 1,
        "total": 2,
        "rate": 100
      }
    }
  ],
  "matchDurationBucket": [
    [
      0,
      "short"
    ],
    [
      299,
      "short"
    ],
    [
      300,
      "mid"
    ],
    [
      900,
      "mid"
    ],
    [
      901,
      "long"
    ],
    [
      3600,
      "long"
    ]
  ],
  "matchMonthKey": [
    [
      945259200000,
      "1999-12"
    ],
    [
      1700049600000,
      "2023-11"
    ],
    [
      1705320000000,
      "2024-01"
    ],
    [
      1789473600000,
      "2026-09"
    ]
  ],
  "matchOppNameHits": [
    [
      "Foo#1234",
      "foo",
      true
    ],
    [
      "Foo#1234",
      "1234",
      true
    ],
    [
      "Foo#1234",
      "bar",
      false
    ],
    [
      "Foo#1234",
      "  FOO#12  ",
      true
    ],
    [
      null,
      "x",
      false
    ],
    [
      null,
      "",
      true
    ],
    [
      "Bar",
      "   ",
      true
    ]
  ],
  "isBattlegroundsType": [
    [
      "GT_BATTLEGROUNDS",
      true
    ],
    [
      "GT_BATTLEGROUNDS_DUO_FRIENDLY",
      true
    ],
    [
      "GT_RANKED",
      false
    ],
    [
      "",
      false
    ],
    [
      null,
      false
    ]
  ],
  "stripSetPrefix": [
    [
      "CORE_CS2_029",
      "CS2_029"
    ],
    [
      "VAN_EX1_001",
      "EX1_001"
    ],
    [
      "core_EX1_002",
      "EX1_002"
    ],
    [
      "CS2_029",
      "CS2_029"
    ],
    [
      "CORE",
      "CORE"
    ],
    [
      "",
      ""
    ]
  ],
  "cardIdLookupKeys": [
    [
      "CORE_CS2_029",
      [
        "CORE_CS2_029",
        "CS2_029",
        "VAN_CS2_029"
      ]
    ],
    [
      "VAN_EX1_001",
      [
        "VAN_EX1_001",
        "EX1_001",
        "CORE_EX1_001"
      ]
    ],
    [
      "core_EX1_002",
      [
        "core_EX1_002",
        "EX1_002",
        "CORE_EX1_002",
        "VAN_EX1_002"
      ]
    ],
    [
      "CS2_029",
      [
        "CS2_029",
        "CORE_CS2_029",
        "VAN_CS2_029"
      ]
    ],
    [
      "CORE",
      [
        "CORE",
        "CORE_CORE",
        "VAN_CORE"
      ]
    ],
    [
      "",
      []
    ]
  ],
  "isTheCoin": [
    [
      "GAME_005",
      true
    ],
    [
      "CORE_GAME_005",
      true
    ],
    [
      "REV_COIN2",
      true
    ],
    [
      "TLC_COIN1",
      true
    ],
    [
      "JAIL_EVENT_COIN",
      true
    ],
    [
      "GAME_005e",
      false
    ],
    [
      "CS2_029",
      false
    ],
    [
      "",
      false
    ]
  ],
  "arenaRunFormat": [
    [
      null,
      3,
      1,
      "normal"
    ],
    [
      null,
      5,
      2,
      "normal"
    ],
    [
      null,
      6,
      0,
      "underground"
    ],
    [
      null,
      2,
      3,
      "underground"
    ],
    [
      "normal",
      7,
      0,
      "normal"
    ],
    [
      "underground",
      1,
      1,
      "underground"
    ]
  ],
  "arenaHighWinsThreshold": [
    [
      "normal",
      5
    ],
    [
      "underground",
      10
    ]
  ],
  "cardArtUpstreamUrls": [
    [
      "CS2_029",
      "tile",
      null,
      null,
      null,
      [
        "https://art.hearthstonejson.com/v1/tiles/CS2_029.png"
      ]
    ],
    [
      "CS2_029",
      "render",
      0,
      "zhCN",
      256,
      [
        "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/CS2_029.png"
      ]
    ],
    [
      "EX1_145",
      "render",
      0,
      "enUS",
      512,
      [
        "https://art.hearthstonejson.com/v1/render/latest/enUS/512x/EX1_145.png"
      ]
    ],
    [
      "EX1_145",
      "render",
      1,
      "zhCN",
      512,
      [
        "https://static.firestoneapp.com/cards/zhCN/512/EX1_145_golden.png",
        "https://static.firestoneapp.com/cards/zhCN/256/EX1_145_golden.png",
        "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/EX1_145.png"
      ]
    ],
    [
      "EX1_145",
      "render",
      2,
      "enUS",
      256,
      [
        "https://static.firestoneapp.com/cards/enUS/512/EX1_145_diamond.png",
        "https://static.firestoneapp.com/cards/enUS/256/EX1_145_diamond.png",
        "https://art.hearthstonejson.com/v1/render/latest/enUS/256x/EX1_145.png"
      ]
    ],
    [
      "EX1_145",
      "render",
      3,
      "zhCN",
      512,
      [
        "https://static.firestoneapp.com/cards/zhCN/512/EX1_145_signature.png",
        "https://static.firestoneapp.com/cards/zhCN/256/EX1_145_signature.png",
        "https://art.hearthstonejson.com/v1/render/latest/zhCN/512x/EX1_145.png"
      ]
    ],
    [
      "EX1_145",
      "render",
      9,
      "frFR",
      128,
      [
        "https://art.hearthstonejson.com/v1/render/latest/zhCN/256x/EX1_145.png"
      ]
    ],
    [
      "CS2_029",
      "tile",
      1,
      "enUS",
      512,
      [
        "https://art.hearthstonejson.com/v1/tiles/CS2_029.png"
      ]
    ],
    [
      "  CS2_029  ",
      "render",
      1,
      "enUS",
      512,
      [
        "https://static.firestoneapp.com/cards/enUS/512/CS2_029_golden.png",
        "https://static.firestoneapp.com/cards/enUS/256/CS2_029_golden.png",
        "https://art.hearthstonejson.com/v1/render/latest/enUS/512x/CS2_029.png"
      ]
    ],
    [
      "bad id",
      "tile",
      null,
      null,
      null,
      []
    ]
  ],
  "cardArtCacheKey": [
    [
      "CS2_029",
      "tile",
      null,
      null,
      null,
      "tile/CS2_029"
    ],
    [
      "CS2_029",
      "render",
      0,
      "zhCN",
      256,
      "render/zhCN/256/CS2_029"
    ],
    [
      "EX1_145",
      "render",
      0,
      "enUS",
      512,
      "render/enUS/512/EX1_145"
    ],
    [
      "EX1_145",
      "render",
      1,
      "zhCN",
      512,
      "render/zhCN/512/EX1_145_golden"
    ],
    [
      "EX1_145",
      "render",
      2,
      "enUS",
      256,
      "render/enUS/256/EX1_145_diamond"
    ],
    [
      "EX1_145",
      "render",
      3,
      "zhCN",
      512,
      "render/zhCN/512/EX1_145_signature"
    ],
    [
      "EX1_145",
      "render",
      9,
      "frFR",
      128,
      "render/zhCN/256/EX1_145"
    ],
    [
      "CS2_029",
      "tile",
      1,
      "enUS",
      512,
      "tile/CS2_029"
    ],
    [
      "  CS2_029  ",
      "render",
      1,
      "enUS",
      512,
      "render/enUS/512/CS2_029_golden"
    ],
    [
      "bad id",
      "tile",
      null,
      null,
      null,
      null
    ]
  ],
  "hsPathShapeValid": [
    [
      "",
      true
    ],
    [
      "   ",
      true
    ],
    [
      "C:\\Games\\Hearthstone",
      true
    ],
    [
      "c:/Games/Hearthstone",
      true
    ],
    [
      "D:\\",
      true
    ],
    [
      "  E:\\Hearthstone  ",
      true
    ],
    [
      "\\\\server\\share\\Hearthstone",
      false
    ],
    [
      "//server/share",
      false
    ],
    [
      "\\\\?\\C:\\Hearthstone",
      false
    ],
    [
      "C:Games",
      false
    ],
    [
      "Games\\Hearthstone",
      false
    ],
    [
      "/usr/games/hs",
      false
    ],
    [
      "C:\\bad\u0000path",
      false
    ],
    [
      "1:\\x",
      false
    ]
  ],
  "manaCurveBucket": [
    [
      -1.0,
      0
    ],
    [
      0.0,
      0
    ],
    [
      0.5,
      0
    ],
    [
      1.0,
      1
    ],
    [
      3.0,
      3
    ],
    [
      6.9,
      6
    ],
    [
      7.0,
      7
    ],
    [
      12.0,
      7
    ]
  ],
  "uiModeShowPatch": [
    [
      "normal",
      [
        [
          "showOpponentPanel",
          true
        ],
        [
          "showSecrets",
          true
        ],
        [
          "showOppHandMarkers",
          true
        ],
        [
          "showCounters",
          false
        ],
        [
          "showGrave",
          true
        ],
        [
          "showTimer",
          true
        ],
        [
          "showOppDeckGuess",
          true
        ],
        [
          "showEffects",
          false
        ],
        [
          "showPlayOrder",
          false
        ],
        [
          "showBgPanel",
          true
        ],
        [
          "showDiscover",
          false
        ]
      ]
    ],
    [
      "expert",
      [
        [
          "showOpponentPanel",
          true
        ],
        [
          "showSecrets",
          true
        ],
        [
          "showOppHandMarkers",
          true
        ],
        [
          "showCounters",
          true
        ],
        [
          "showGrave",
          true
        ],
        [
          "showTimer",
          true
        ],
        [
          "showOppDeckGuess",
          true
        ],
        [
          "showEffects",
          true
        ],
        [
          "showPlayOrder",
          true
        ],
        [
          "showBgPanel",
          true
        ],
        [
          "showDiscover",
          true
        ],
        [
          "showSession",
          true
        ]
      ]
    ]
  ],
  "uiModeCounterModes": [
    [
      "normal",
      "auto",
      [
        [
          "fatigue",
          "auto",
          "auto"
        ],
        [
          "drawn",
          "auto",
          "auto"
        ],
        [
          "ceaseless",
          "auto",
          "auto"
        ],
        [
          "discovers",
          "auto",
          "auto"
        ],
        [
          "dragonsInHand",
          "auto",
          "auto"
        ]
      ]
    ],
    [
      "normal",
      "never",
      [
        [
          "fatigue",
          "auto",
          "auto"
        ],
        [
          "drawn",
          "auto",
          "auto"
        ],
        [
          "ceaseless",
          "auto",
          "auto"
        ],
        [
          "discovers",
          "auto",
          "auto"
        ],
        [
          "dragonsInHand",
          "auto",
          "auto"
        ]
      ]
    ],
    [
      "expert",
      "auto",
      [
        [
          "fatigue",
          "always",
          "always"
        ],
        [
          "drawn",
          "always",
          "always"
        ],
        [
          "ceaseless",
          "always",
          "auto"
        ],
        [
          "discovers",
          "always",
          "auto"
        ],
        [
          "dragonsInHand",
          "always",
          "auto"
        ]
      ]
    ],
    [
      "expert",
      "never",
      [
        [
          "fatigue",
          "never",
          "never"
        ],
        [
          "drawn",
          "never",
          "never"
        ],
        [
          "ceaseless",
          "never",
          "auto"
        ],
        [
          "discovers",
          "never",
          "auto"
        ],
        [
          "dragonsInHand",
          "never",
          "auto"
        ]
      ]
    ]
  ],
  "counterSections": [
    [
      "fatigue",
      "resource",
      true
    ],
    [
      "died",
      "match",
      true
    ],
    [
      "drawn",
      "match",
      true
    ],
    [
      "played",
      "turn",
      true
    ],
    [
      "atk",
      "turn",
      true
    ],
    [
      "schools",
      "match",
      true
    ],
    [
      "corpses",
      "resource",
      true
    ],
    [
      "corpsesSpent",
      "resource",
      true
    ],
    [
      "excavate",
      "card",
      true
    ],
    [
      "dragons",
      "tribe",
      true
    ],
    [
      "maxResources",
      "resource",
      true
    ],
    [
      "overload",
      "resource",
      true
    ],
    [
      "spells",
      "turn",
      true
    ],
    [
      "elementals",
      "tribe",
      true
    ],
    [
      "heroPower",
      "match",
      true
    ],
    [
      "menagerie",
      "tribe",
      true
    ],
    [
      "classPlayed",
      "match",
      true
    ],
    [
      "cthun",
      "card",
      true
    ],
    [
      "jade",
      "card",
      true
    ],
    [
      "galakrond",
      "card",
      true
    ],
    [
      "cthunShattered",
      "card",
      true
    ],
    [
      "pogo",
      "card",
      true
    ],
    [
      "watchPost",
      "card",
      true
    ],
    [
      "libram",
      "card",
      true
    ],
    [
      "relic",
      "card",
      true
    ],
    [
      "abyssalCurse",
      "card",
      true
    ],
    [
      "imbue",
      "card",
      true
    ],
    [
      "starship",
      "card",
      true
    ],
    [
      "secrets",
      "match",
      true
    ],
    [
      "holy",
      "match",
      true
    ],
    [
      "starshipPieces",
      "card",
      true
    ],
    [
      "spellsPlayed",
      "match",
      true
    ],
    [
      "combo",
      "match",
      true
    ],
    [
      "otherClass",
      "match",
      true
    ],
    [
      "shuffled",
      "match",
      true
    ],
    [
      "discovers",
      "match",
      false
    ],
    [
      "heroAttacks",
      "match",
      true
    ],
    [
      "elementalStreak",
      "tribe",
      true
    ],
    [
      "locationsUsed",
      "match",
      true
    ],
    [
      "damageOnTurn",
      "match",
      true
    ],
    [
      "dragonsSummoned",
      "tribe",
      true
    ],
    [
      "piratesSummoned",
      "tribe",
      true
    ],
    [
      "treants",
      "tribe",
      true
    ],
    [
      "treantsDead",
      "tribe",
      true
    ],
    [
      "earthenGolem",
      "tribe",
      true
    ],
    [
      "volatileSkeleton",
      "card",
      true
    ],
    [
      "elwynnBoar",
      "card",
      true
    ],
    [
      "chaoticTendril",
      "card",
      true
    ],
    [
      "ceaseless",
      "card",
      false
    ],
    [
      "dragonsInHand",
      "tribe",
      false
    ],
    [
      "notInDeck",
      "match",
      true
    ],
    [
      "overloadGame",
      "resource",
      true
    ],
    [
      "spellMana",
      "resource",
      true
    ],
    [
      "libramReduction",
      "card",
      true
    ],
    [
      "herald",
      "card",
      true
    ],
    [
      "kindred",
      "tribe",
      true
    ],
    [
      "rafaam",
      "card",
      true
    ]
  ],
  "settingsUiRows": [
    {
      "id": "set-skin-base",
      "key": "skinBase",
      "group": "appearance",
      "labelKey": "skin.base",
      "col": false,
      "deps": [],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "seg",
        "options": [
          {
            "value": "dark",
            "labelKey": "skin.baseDark"
          },
          {
            "value": "light",
            "labelKey": "skin.baseLight"
          },
          {
            "value": "auto",
            "labelKey": "skin.baseAuto"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "both",
      "normalLabelKey": "settings.group.appearance"
    },
    {
      "id": "set-skin-bg-mode",
      "key": "skinBgMode",
      "group": "appearance",
      "labelKey": "skin.bgMode",
      "col": false,
      "deps": [],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "seg",
        "options": [
          {
            "value": "color",
            "labelKey": "skin.color"
          },
          {
            "value": "image",
            "labelKey": "skin.image"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-bg-color",
      "key": "skinBgColor",
      "group": "appearance",
      "labelKey": "skin.color",
      "col": false,
      "deps": [
        "dep-skin-color"
      ],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "color",
        "resetId": "btn-skin-bg-color-reset",
        "resetColor": "#151517",
        "resetAriaKey": "a11y.resetBgColor",
        "hexId": "skin-bg-hex",
        "dots": []
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-bg-image-row",
      "key": "skinBgImage",
      "group": "appearance",
      "labelKey": "skin.image",
      "col": false,
      "deps": [
        "dep-skin-image"
      ],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "image",
        "pick": {
          "id": "btn-skin-bg-pick",
          "labelKey": "skin.pick",
          "icon": "i-image",
          "variant": "secondary"
        },
        "thumbId": "skin-bg-thumb",
        "remove": {
          "id": "btn-skin-bg-remove",
          "labelKey": "skin.remove",
          "icon": "i-trash",
          "variant": "ghost"
        }
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-bg-mask",
      "key": "skinBgMask",
      "group": "appearance",
      "labelKey": "skin.mask",
      "col": false,
      "deps": [
        "dep-skin-image"
      ],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "range",
        "min": 0.3,
        "max": 0.9,
        "step": 0.05
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-bg-blur",
      "key": "skinBgBlur",
      "group": "appearance",
      "labelKey": "skin.blur",
      "col": false,
      "deps": [
        "dep-skin-image"
      ],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "range",
        "min": 0.0,
        "max": 20.0,
        "step": 1.0
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-bg-fit",
      "key": "skinBgFit",
      "group": "appearance",
      "labelKey": "skin.fit",
      "col": false,
      "deps": [
        "dep-skin-image"
      ],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "cover",
            "labelKey": "skin.fitCover"
          },
          {
            "value": "contain",
            "labelKey": "skin.fitContain"
          },
          {
            "value": "tile",
            "labelKey": "skin.fitTile"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-accent",
      "key": "skinAccent",
      "group": "appearance",
      "labelKey": "skin.accent",
      "col": false,
      "deps": [],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "color",
        "resetId": "btn-skin-accent-reset",
        "resetColor": "#3b8de0",
        "resetAriaKey": "a11y.resetAccent",
        "dots": [
          {
            "color": "#3b8de0",
            "ariaKey": "a11y.accentBlue"
          },
          {
            "color": "#30b0c7",
            "ariaKey": "a11y.accentCyan"
          },
          {
            "color": "#2fa3a0",
            "ariaKey": "a11y.accentTeal"
          },
          {
            "color": "#e0a13a",
            "ariaKey": "a11y.accentAmber"
          },
          {
            "color": "#d94f9a",
            "ariaKey": "a11y.accentMagenta"
          },
          {
            "color": "#6a7fe0",
            "ariaKey": "a11y.accentIndigo"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-class-scheme",
      "key": "skinClassScheme",
      "group": "appearance",
      "labelKey": "skin.classScheme",
      "col": false,
      "deps": [],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "wow",
            "labelKey": "skin.classScheme.wow"
          },
          {
            "value": "frame",
            "labelKey": "skin.classScheme.frame"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-skin-semantic-scheme",
      "key": "skinSemanticScheme",
      "group": "appearance",
      "labelKey": "skin.semanticScheme",
      "col": false,
      "deps": [],
      "tag": "div",
      "newIn": "0.9.1",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "default",
            "labelKey": "skin.semanticScheme.default"
          },
          {
            "value": "deuteranopia",
            "labelKey": "skin.semanticScheme.deuteranopia"
          },
          {
            "value": "tritanopia",
            "labelKey": "skin.semanticScheme.tritanopia"
          },
          {
            "value": "high-contrast",
            "labelKey": "skin.semanticScheme.highContrast"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-overlay",
      "key": "overlayEnabled",
      "group": "overlay",
      "labelKey": "settings.overlayEnabled",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-opacity",
      "key": "overlayOpacity",
      "group": "overlay",
      "labelKey": "settings.overlayOpacity",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "range",
        "min": 0.4,
        "max": 1.0,
        "step": 0.02
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-scale",
      "key": "overlayScale",
      "group": "overlay",
      "labelKey": "settings.overlayScale",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "range",
        "min": 0.7,
        "max": 1.6,
        "step": 0.05
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-font-scale",
      "key": "overlayFontScale",
      "group": "overlay",
      "labelKey": "settings.fontScale",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "range",
        "min": 0.85,
        "max": 1.3,
        "step": 0.05
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-extra-windows",
      "key": "extraWindows",
      "group": "overlay",
      "labelKey": "settings.extraWindows",
      "hintKey": "settings.extraWindowsHint",
      "hintTipKey": "settings.extraWindowsHintMore",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-showopp",
      "key": "showOpponentPanel",
      "group": "overlay",
      "labelKey": "settings.showOpp",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-clickthrough",
      "key": "clickThroughLocked",
      "group": "overlay",
      "labelKey": "settings.clickThrough",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-hotkey",
      "key": "hotkeyToggleOverlay",
      "group": "overlay",
      "labelKey": "settings.hotkey",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-hotkey-lock",
      "key": "hotkeyToggleLock",
      "group": "overlay",
      "labelKey": "settings.hotkeyLock",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear-lock",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hotkey-panel-deck",
      "key": "hotkeyPanelDeck",
      "group": "overlay",
      "labelKey": "settings.hotkeyPanelDeck",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear-panel-deck",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hotkey-panel-opp",
      "key": "hotkeyPanelOpp",
      "group": "overlay",
      "labelKey": "settings.hotkeyPanelOpp",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear-panel-opp",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hotkey-panel-bg",
      "key": "hotkeyPanelBg",
      "group": "overlay",
      "labelKey": "settings.hotkeyPanelBg",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear-panel-bg",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hotkey-panel-arena",
      "key": "hotkeyPanelArena",
      "group": "overlay",
      "labelKey": "settings.hotkeyPanelArena",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear-panel-arena",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hotkey-next-deck",
      "key": "hotkeyNextDeck",
      "group": "overlay",
      "labelKey": "settings.hotkeyNextDeck",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "keywordsKey": "settings.hotkey.keywords",
      "control": {
        "kind": "hotkey",
        "clearId": "btn-hotkey-clear-next-deck",
        "clearLabelKey": "settings.hotkeyClear",
        "placeholderKey": "settings.hotkeyUnset"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hide-unfocused",
      "key": "overlayHideWhenUnfocused",
      "group": "overlay",
      "labelKey": "settings.overlayHideWhenUnfocused",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-notify-turn",
      "key": "notifyTurnFlash",
      "group": "overlay",
      "labelKey": "settings.notifyTurnFlash",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-turn-sound",
      "key": "turnSound",
      "group": "overlay",
      "labelKey": "settings.turnSound",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-turn-volume",
      "key": "turnSoundVolume",
      "group": "overlay",
      "labelKey": "settings.turnSoundVolume",
      "col": false,
      "deps": [
        "dep-turn-sound",
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "range",
        "min": 0.1,
        "max": 1.0,
        "step": 0.05
      },
      "before": [],
      "after": [
        {
          "kind": "hint",
          "labelKey": "settings.hint2"
        }
      ],
      "mode": "expertOnly"
    },
    {
      "id": "set-detail-level",
      "group": "overlay",
      "labelKey": "settings.overlayDensity",
      "hintKey": "settings.overlayDensityHint",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "div",
      "control": {
        "kind": "detailLevel",
        "keys": [
          "showOpponentPanel",
          "showSecrets",
          "showOppHandMarkers",
          "showCounters",
          "showGrave",
          "showTimer",
          "showOppDeckGuess",
          "showEffects",
          "showPlayOrder",
          "showBgPanel",
          "showDiscover"
        ],
        "levels": [
          {
            "value": "lite",
            "labelKey": "settings.overlayDensity.lite",
            "on": [
              "showGrave",
              "showBgPanel",
              "showOppHandMarkers"
            ]
          },
          {
            "value": "standard",
            "labelKey": "settings.overlayDensity.standard",
            "on": [
              "showOpponentPanel",
              "showSecrets",
              "showOppHandMarkers",
              "showGrave",
              "showTimer",
              "showOppDeckGuess",
              "showBgPanel"
            ]
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "normalOnly"
    },
    {
      "id": "set-show-counters",
      "key": "showCounters",
      "group": "modules",
      "labelKey": "settings.showCounters",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [
        {
          "kind": "sectionTitle",
          "labelKey": "settings.modules.deckPanel"
        },
        {
          "kind": "hint",
          "labelKey": "settings.hint3"
        }
      ],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-grave",
      "key": "showGrave",
      "group": "modules",
      "labelKey": "settings.showGrave",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-timer",
      "key": "showTimer",
      "group": "modules",
      "labelKey": "settings.showTimer",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-effects",
      "key": "showEffects",
      "group": "modules",
      "labelKey": "settings.showEffects",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-playorder",
      "key": "showPlayOrder",
      "group": "modules",
      "labelKey": "settings.showPlayOrder",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-discover",
      "key": "showDiscover",
      "group": "modules",
      "labelKey": "settings.showDiscover",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-session",
      "key": "showSession",
      "group": "modules",
      "labelKey": "settings.showSession",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-secrets",
      "key": "showSecrets",
      "group": "modules",
      "labelKey": "settings.showSecrets",
      "hintKey": "settings.hint4",
      "hintClass": "hint",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [
        {
          "kind": "sectionTitle",
          "labelKey": "settings.modules.oppBg"
        }
      ],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-opp-hand-markers",
      "key": "showOppHandMarkers",
      "group": "modules",
      "labelKey": "settings.showOppHandMarkers",
      "hintKey": "settings.showOppHandMarkersHint",
      "hintClass": "hint",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-oppdeckguess",
      "key": "showOppDeckGuess",
      "group": "modules",
      "labelKey": "settings.showOppDeckGuess",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-overlay-show-drawn",
      "key": "overlayShowDrawn",
      "group": "modules",
      "labelKey": "settings.overlayShowDrawn",
      "hintKey": "settings.overlayShowDrawnHint",
      "hintClass": "hint",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-overlay-draw-odds",
      "key": "overlayDrawOdds",
      "group": "modules",
      "labelKey": "settings.overlayDrawOdds",
      "hintKey": "settings.overlayDrawOddsHint",
      "hintClass": "hint",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-show-bg",
      "key": "showBgPanel",
      "group": "modules",
      "labelKey": "settings.showBgPanel",
      "col": false,
      "deps": [
        "dep-overlay"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-lang",
      "key": "lang",
      "group": "system",
      "labelKey": "settings.language",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "lang",
        "options": [
          {
            "value": "zh-CN",
            "label": "简体中文"
          },
          {
            "value": "en-US",
            "label": "English"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-autodetect",
      "key": "autoDetectDeck",
      "group": "system",
      "labelKey": "settings.autoDetect",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-hspath",
      "key": "hsPath",
      "group": "system",
      "labelKey": "settings.hsPath",
      "col": true,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "text",
        "autocompleteOff": false,
        "browse": {
          "id": "btn-hspath-browse",
          "labelKey": "settings.hsPath.browse",
          "icon": "i-folder",
          "variant": "secondary"
        }
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-tray",
      "key": "minimizeToTray",
      "group": "system",
      "labelKey": "settings.tray",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-start-minimized",
      "key": "startMinimized",
      "group": "system",
      "labelKey": "settings.startMinimized",
      "hintKey": "settings.startMinimizedHint",
      "col": false,
      "deps": [
        "dep-tray"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-autolaunch",
      "key": "autoLaunch",
      "group": "system",
      "labelKey": "settings.autoLaunch",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-clipboard",
      "key": "clipboardWatch",
      "group": "system",
      "labelKey": "settings.clipboardWatch",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-updates",
      "key": "checkUpdates",
      "group": "system",
      "labelKey": "settings.checkUpdates",
      "hintId": "set-updates-nosource",
      "hintClass": "hint hidden",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both",
      "normalWhen": "updateSourceConfigured"
    },
    {
      "id": "set-proxy-mode",
      "key": "proxyMode",
      "group": "system",
      "labelKey": "settings.proxyMode",
      "hintKey": "settings.proxyHint",
      "hintTipKey": "settings.proxyHintMore",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "system",
            "labelKey": "settings.proxyMode.system"
          },
          {
            "value": "direct",
            "labelKey": "settings.proxyMode.direct"
          },
          {
            "value": "manual",
            "labelKey": "settings.proxyMode.manual"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-proxy-url",
      "key": "proxyUrl",
      "group": "system",
      "labelKey": "settings.proxyUrl",
      "col": true,
      "deps": [
        "dep-proxy-manual"
      ],
      "tag": "label",
      "control": {
        "kind": "text",
        "placeholder": "http://127.0.0.1:7890",
        "autocompleteOff": false
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-cn-cards-fallback",
      "key": "cnCardsFallback",
      "group": "system",
      "labelKey": "settings.cnCardsFallback",
      "hintKey": "settings.cnCardsFallback.tip",
      "hintClass": "hint",
      "hintTipKey": "settings.cnCardsFallback.tipMore",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-cloud-stats",
      "key": "cloudStatsEnabled",
      "group": "system",
      "labelKey": "settings.cloudStats",
      "hintKey": "settings.cloudStatsHint",
      "col": false,
      "deps": [],
      "tag": "label",
      "keywordsKey": "settings.cloudStats.keywords",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-constructed-rank",
      "key": "constructedRank",
      "group": "system",
      "labelKey": "settings.constructedRank",
      "col": false,
      "deps": [
        "dep-cloud"
      ],
      "tag": "label",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "legend-diamond",
            "labelKey": "slice.legend-diamond"
          },
          {
            "value": "legend",
            "labelKey": "slice.legend"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-constructed-time",
      "key": "constructedTime",
      "group": "system",
      "labelKey": "settings.constructedTime",
      "col": false,
      "deps": [
        "dep-cloud"
      ],
      "tag": "label",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "last-patch",
            "labelKey": "slice.last-patch"
          },
          {
            "value": "past-seven",
            "labelKey": "slice.past-seven"
          },
          {
            "value": "past-three",
            "labelKey": "slice.past-three"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-bg-time",
      "key": "bgTimeSlice",
      "group": "system",
      "labelKey": "settings.bgTimeSlice",
      "hintKey": "settings.bgTimeSliceHint",
      "col": false,
      "deps": [
        "dep-cloud"
      ],
      "tag": "label",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "last-patch",
            "labelKey": "slice.last-patch"
          },
          {
            "value": "past-seven",
            "labelKey": "slice.past-seven"
          },
          {
            "value": "past-three",
            "labelKey": "slice.past-three"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-arena-time",
      "key": "arenaTimeSlice",
      "group": "system",
      "labelKey": "settings.arenaTimeSlice",
      "hintKey": "settings.arenaTimeSliceHint",
      "col": false,
      "deps": [
        "dep-cloud"
      ],
      "tag": "label",
      "control": {
        "kind": "select",
        "options": [
          {
            "value": "last-patch",
            "labelKey": "slice.last-patch"
          },
          {
            "value": "current-season",
            "labelKey": "slice.current-season"
          },
          {
            "value": "past-3",
            "labelKey": "slice.past-3"
          },
          {
            "value": "past-7",
            "labelKey": "slice.past-7"
          },
          {
            "value": "past-20",
            "labelKey": "slice.past-20"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-memory-reader",
      "key": "memoryReaderEnabled",
      "group": "system",
      "labelKey": "settings.memoryReader",
      "hintKey": "settings.memoryReaderHint",
      "hintTipKey": "settings.memoryReaderHintMore",
      "col": false,
      "deps": [],
      "tag": "label",
      "badgeKey": "settings.experimental",
      "keywordsKey": "settings.memoryReader.keywords",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-expert-active",
      "group": "system",
      "labelKey": "settings.expertActive",
      "col": false,
      "deps": [],
      "tag": "div",
      "control": {
        "kind": "expertActive",
        "summaryKey": "settings.expertActive.hint",
        "view": {
          "id": "btn-expert-active-view",
          "labelKey": "settings.expertActive.view",
          "variant": "secondary"
        },
        "entries": [
          {
            "key": "extraWindows",
            "factory": false,
            "anchor": "set-extra-windows"
          },
          {
            "key": "overlayHideWhenUnfocused",
            "factory": true,
            "anchor": "set-hide-unfocused"
          },
          {
            "key": "streamerMode",
            "factory": false,
            "anchor": "set-streamer-mode"
          },
          {
            "key": "streamerMaskAlways",
            "factory": false,
            "anchor": "set-streamer-mask-always"
          },
          {
            "key": "recordFriendlyMatches",
            "factory": true,
            "anchor": "set-record-friendly"
          },
          {
            "key": "autoDetectDeck",
            "factory": true,
            "anchor": "set-autodetect"
          },
          {
            "key": "clipboardWatch",
            "factory": false,
            "anchor": "set-clipboard"
          },
          {
            "key": "turnSound",
            "factory": false,
            "anchor": "set-turn-sound"
          },
          {
            "key": "obsEnabled",
            "factory": false,
            "anchor": "set-obs-enabled"
          },
          {
            "key": "twitchEnabled",
            "factory": false,
            "anchor": "set-twitch"
          },
          {
            "key": "httpOverlayEnabled",
            "factory": false,
            "anchor": "set-http-overlay"
          },
          {
            "key": "showEffects",
            "factory": false,
            "anchor": "set-show-effects"
          },
          {
            "key": "showPlayOrder",
            "factory": false,
            "anchor": "set-show-playorder"
          },
          {
            "key": "showDiscover",
            "factory": false,
            "anchor": "set-show-discover"
          },
          {
            "key": "showCounters",
            "factory": false,
            "anchor": "set-show-counters"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "normalOnly",
      "normalWhen": "expertActive"
    },
    {
      "id": "set-ui-mode",
      "key": "uiMode",
      "group": "system",
      "labelKey": "settings.uiMode",
      "hintKey": "settings.uiModeHint",
      "hintTipKey": "settings.uiModeHintMore",
      "col": false,
      "deps": [],
      "tag": "div",
      "control": {
        "kind": "uiMode"
      },
      "before": [
        {
          "kind": "sectionTitle",
          "labelKey": "settings.group.guide"
        }
      ],
      "after": [],
      "mode": "both"
    },
    {
      "id": "set-streamer-mode",
      "key": "streamerMode",
      "group": "streamer",
      "labelKey": "settings.streamerMode",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [
        {
          "kind": "hint",
          "labelKey": "settings.streamerModeHint1"
        },
        {
          "kind": "hint",
          "labelKey": "settings.streamerModeHint2"
        },
        {
          "kind": "hint",
          "labelKey": "settings.streamerModeHint3"
        }
      ],
      "mode": "expertOnly"
    },
    {
      "id": "set-streamer-mask-always",
      "key": "streamerMaskAlways",
      "group": "streamer",
      "labelKey": "settings.streamerMaskAlways",
      "col": false,
      "deps": [
        "dep-streamer"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-obs-enabled",
      "key": "obsEnabled",
      "group": "streamer",
      "labelKey": "settings.obsEnabled",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-obs-url",
      "key": "obsUrl",
      "group": "streamer",
      "labelKey": "settings.obsUrl",
      "hintKey": "settings.obsHint",
      "hintTipKey": "settings.obsHintMore",
      "col": true,
      "deps": [
        "dep-obs"
      ],
      "tag": "label",
      "control": {
        "kind": "text",
        "placeholder": "ws://127.0.0.1:4455",
        "autocompleteOff": false
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-obs-password",
      "key": "obsPassword",
      "group": "streamer",
      "labelKey": "settings.obsPassword",
      "col": true,
      "deps": [
        "dep-obs"
      ],
      "tag": "label",
      "control": {
        "kind": "secret",
        "eyeId": "btn-obs-password-eye",
        "eyeAriaKey": "a11y.toggleSecret",
        "autocompleteOff": false
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-obs-allow-remote",
      "key": "obsAllowRemote",
      "group": "streamer",
      "labelKey": "settings.obsAllowRemote",
      "hintKey": "settings.obsAllowRemoteHint",
      "hintTipKey": "settings.obsAllowRemoteHintMore",
      "col": false,
      "deps": [
        "dep-obs"
      ],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-twitch",
      "key": "twitchEnabled",
      "group": "streamer",
      "labelKey": "settings.streamer.twitchEnabled",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-twitch-channel",
      "key": "twitchChannel",
      "group": "streamer",
      "labelKey": "settings.streamer.twitchChannel",
      "col": true,
      "deps": [
        "dep-twitch"
      ],
      "tag": "label",
      "control": {
        "kind": "text",
        "autocompleteOff": false
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-twitch-nick",
      "key": "twitchNick",
      "group": "streamer",
      "labelKey": "settings.streamer.twitchNick",
      "hintKey": "settings.streamer.twitchNickHint",
      "col": true,
      "deps": [
        "dep-twitch"
      ],
      "tag": "label",
      "control": {
        "kind": "text",
        "autocompleteOff": false
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-twitch-oauth",
      "key": "twitchOauth",
      "group": "streamer",
      "labelKey": "settings.streamer.twitchOauth",
      "hintKey": "settings.streamer.twitchOauthHint",
      "hintTipKey": "settings.streamer.twitchOauthHintMore",
      "col": true,
      "deps": [
        "dep-twitch"
      ],
      "tag": "label",
      "control": {
        "kind": "secret",
        "eyeId": "btn-twitch-oauth-eye",
        "eyeAriaKey": "a11y.toggleToken",
        "autocompleteOff": true
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-http-overlay",
      "key": "httpOverlayEnabled",
      "group": "streamer",
      "labelKey": "settings.streamer.httpOverlayEnabled",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-http-overlay-port",
      "key": "httpOverlayPort",
      "group": "streamer",
      "labelKey": "settings.streamer.httpOverlayPort",
      "col": true,
      "deps": [
        "dep-http"
      ],
      "tag": "label",
      "control": {
        "kind": "number",
        "min": 1024.0,
        "max": 65535.0,
        "step": 1.0,
        "defaultValue": 9666.0
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-record-friendly",
      "key": "recordFriendlyMatches",
      "group": "data",
      "labelId": "set-record-friendly-label",
      "hintId": "set-record-friendly-hint",
      "hintClass": "hint",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-meta-demo-mode",
      "key": "metaDemoMode",
      "group": "data",
      "labelKey": "settings.metaDemoMode",
      "hintKey": "settings.metaDemoMode.tip",
      "hintClass": "hint",
      "col": false,
      "deps": [],
      "tag": "label",
      "control": {
        "kind": "switch"
      },
      "before": [],
      "after": [],
      "mode": "expertOnly"
    },
    {
      "id": "set-data-backup-row",
      "group": "data",
      "labelKey": "settings.dataBackup",
      "hintKey": "settings.dataBackupHint",
      "col": false,
      "deps": [],
      "tag": "div",
      "control": {
        "kind": "actions",
        "buttons": [
          {
            "id": "btn-settings-backup",
            "labelKey": "btn.backup",
            "icon": "i-download",
            "variant": "secondary"
          },
          {
            "id": "btn-settings-restore",
            "labelKey": "btn.restoreData",
            "icon": "i-upload",
            "variant": "secondary"
          },
          {
            "id": "btn-settings-open-backups",
            "labelKey": "btn.openBackups",
            "icon": "i-folder",
            "variant": "ghost"
          }
        ]
      },
      "before": [],
      "after": [],
      "mode": "both"
    }
  ],
  "builderConstants": [
    [
      "DECK_STANDARD_SIZE",
      30
    ],
    [
      "DECK_MAX_SIZE",
      40
    ],
    [
      "BUILDER_FORMAT_WILD",
      1
    ],
    [
      "BUILDER_FORMAT_STANDARD",
      2
    ]
  ],
  "builderDraftProblems": [
    {
      "klass": "",
      "cards": [],
      "problems": [
        "noClass",
        "empty"
      ],
      "encodeProblem": "empty",
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [],
      "problems": [
        "empty"
      ],
      "encodeProblem": "empty",
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 10,
          "cardClass": "MAGE"
        },
        {
          "dbfId": 2,
          "count": 10,
          "cardClass": "NEUTRAL"
        },
        {
          "dbfId": 3,
          "count": 10
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": " mage ",
      "cards": [
        {
          "dbfId": 1,
          "count": 10,
          "cardClass": "MAGE"
        },
        {
          "dbfId": 2,
          "count": 10,
          "cardClass": "NEUTRAL"
        },
        {
          "dbfId": 3,
          "count": 10
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": "   ",
      "cards": [
        {
          "dbfId": 1,
          "count": 10,
          "cardClass": "MAGE"
        },
        {
          "dbfId": 2,
          "count": 10,
          "cardClass": "NEUTRAL"
        },
        {
          "dbfId": 3,
          "count": 10
        }
      ],
      "problems": [
        "noClass"
      ],
      "encodeProblem": null,
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 10,
          "cardClass": "ROGUE"
        },
        {
          "dbfId": 2,
          "count": 10
        },
        {
          "dbfId": 3,
          "count": 10
        }
      ],
      "problems": [
        "classConflict"
      ],
      "encodeProblem": null,
      "canEncode": true,
      "legal": false
    },
    {
      "klass": "DEATHKNIGHT",
      "cards": [
        {
          "dbfId": 1,
          "count": 2,
          "cardClass": "HUNTER",
          "classes": [
            "DEATHKNIGHT",
            "HUNTER"
          ]
        },
        {
          "dbfId": 2,
          "count": 28
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 2,
          "cardClass": "HUNTER",
          "classes": [
            "DEATHKNIGHT",
            "HUNTER"
          ]
        },
        {
          "dbfId": 2,
          "count": 28
        }
      ],
      "problems": [
        "classConflict"
      ],
      "encodeProblem": null,
      "canEncode": true,
      "legal": false
    },
    {
      "klass": "Mage",
      "cards": [
        {
          "dbfId": 1,
          "count": 2,
          "cardClass": "HUNTER",
          "classes": [
            "mage",
            "hunter"
          ]
        },
        {
          "dbfId": 2,
          "count": 28
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 30,
          "cardClass": "ROGUE",
          "classes": []
        }
      ],
      "problems": [
        "classConflict"
      ],
      "encodeProblem": null,
      "canEncode": true,
      "legal": false
    },
    {
      "klass": "PRIEST",
      "cards": [
        {
          "dbfId": 1,
          "count": 2,
          "classes": [
            "NEUTRAL"
          ]
        },
        {
          "dbfId": 2,
          "count": 28
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 2,
          "cardClass": ""
        },
        {
          "dbfId": 2,
          "count": 28
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 2
        }
      ],
      "problems": [
        "incomplete"
      ],
      "encodeProblem": null,
      "canEncode": true,
      "legal": false
    },
    {
      "klass": "WARRIOR",
      "cards": [
        {
          "dbfId": 1,
          "count": 2,
          "cardClass": "MAGE"
        }
      ],
      "problems": [
        "classConflict",
        "incomplete"
      ],
      "encodeProblem": null,
      "canEncode": true,
      "legal": false
    },
    {
      "klass": "",
      "cards": [
        {
          "dbfId": 1,
          "count": 0,
          "cardClass": "ROGUE"
        }
      ],
      "problems": [
        "noClass",
        "badCount"
      ],
      "encodeProblem": "badCount",
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": -3,
          "count": 1
        }
      ],
      "problems": [
        "badCount",
        "incomplete"
      ],
      "encodeProblem": "badCount",
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 41
        }
      ],
      "problems": [
        "badCount"
      ],
      "encodeProblem": "badCount",
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 21
        },
        {
          "dbfId": 2,
          "count": 20
        }
      ],
      "problems": [
        "tooMany"
      ],
      "encodeProblem": "tooMany",
      "canEncode": false,
      "legal": false
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 20
        },
        {
          "dbfId": 2,
          "count": 20
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    },
    {
      "klass": "MAGE",
      "cards": [
        {
          "dbfId": 1,
          "count": 31
        }
      ],
      "problems": [],
      "encodeProblem": null,
      "canEncode": true,
      "legal": true
    }
  ],
  "builderDraftProblemsByKinds": [
    [
      40,
      1,
      "MAGE",
      []
    ],
    [
      41,
      1,
      "MAGE",
      [
        "tooMany"
      ]
    ],
    [
      120,
      1,
      "MAGE",
      [
        "tooMany"
      ]
    ],
    [
      121,
      1,
      "MAGE",
      [
        "tooManyKinds"
      ]
    ],
    [
      121,
      0,
      "",
      [
        "noClass",
        "tooManyKinds"
      ]
    ],
    [
      15,
      2,
      "MAGE",
      []
    ],
    [
      29,
      1,
      "PRIEST",
      [
        "incomplete"
      ]
    ],
    [
      0,
      1,
      "MAGE",
      [
        "empty"
      ]
    ]
  ],
  "builderCanAdd": [
    {
      "cards": [],
      "dbfId": 1,
      "rarity": null,
      "verdict": "ok"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 1
        }
      ],
      "dbfId": 1,
      "rarity": "LEGENDARY",
      "verdict": "copies"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 1
        }
      ],
      "dbfId": 1,
      "rarity": "legendary",
      "verdict": "copies"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 1
        }
      ],
      "dbfId": 1,
      "rarity": "EPIC",
      "verdict": "ok"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 2
        }
      ],
      "dbfId": 1,
      "rarity": null,
      "verdict": "copies"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 2
        }
      ],
      "dbfId": 2,
      "rarity": null,
      "verdict": "ok"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 20
        },
        {
          "dbfId": 2,
          "count": 20
        }
      ],
      "dbfId": 3,
      "rarity": null,
      "verdict": "full"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 20
        },
        {
          "dbfId": 2,
          "count": 20
        }
      ],
      "dbfId": 1,
      "rarity": "LEGENDARY",
      "verdict": "full"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 20
        },
        {
          "dbfId": 2,
          "count": 19
        }
      ],
      "dbfId": 3,
      "rarity": null,
      "verdict": "ok"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 1
        },
        {
          "dbfId": 1,
          "count": 1
        }
      ],
      "dbfId": 1,
      "rarity": null,
      "verdict": "ok"
    },
    {
      "cards": [
        {
          "dbfId": 1,
          "count": 1
        }
      ],
      "dbfId": 1,
      "rarity": "",
      "verdict": "ok"
    }
  ],
  "builderMaxCopies": [
    [
      null,
      2
    ],
    [
      "LEGENDARY",
      1
    ],
    [
      "legendary",
      1
    ],
    [
      "Legendary",
      1
    ],
    [
      "EPIC",
      2
    ],
    [
      "FREE",
      2
    ],
    [
      "",
      2
    ]
  ],
  "builderCapFor": [
    [
      0,
      30
    ],
    [
      1,
      30
    ],
    [
      29,
      30
    ],
    [
      30,
      30
    ],
    [
      31,
      40
    ],
    [
      40,
      40
    ],
    [
      41,
      40
    ]
  ],
  "builderStandardSetsStaleVisible": [
    [
      2,
      true,
      true
    ],
    [
      2,
      false,
      false
    ],
    [
      2,
      null,
      false
    ],
    [
      1,
      true,
      false
    ],
    [
      1,
      false,
      false
    ],
    [
      1,
      null,
      false
    ],
    [
      0,
      true,
      false
    ]
  ],
  "specialCounterIds": [
    "fatigue",
    "died",
    "drawn",
    "played",
    "atk",
    "schools",
    "corpses",
    "corpsesSpent",
    "excavate",
    "dragons",
    "maxResources",
    "overload",
    "spells",
    "elementals",
    "heroPower",
    "menagerie",
    "classPlayed",
    "cthun",
    "jade",
    "galakrond",
    "cthunShattered",
    "pogo",
    "watchPost",
    "libram",
    "relic",
    "abyssalCurse",
    "imbue",
    "starship",
    "secrets",
    "holy",
    "starshipPieces",
    "spellsPlayed",
    "combo",
    "otherClass",
    "shuffled",
    "discovers",
    "heroAttacks",
    "elementalStreak",
    "locationsUsed",
    "damageOnTurn",
    "dragonsSummoned",
    "piratesSummoned",
    "treants",
    "treantsDead",
    "earthenGolem",
    "volatileSkeleton",
    "elwynnBoar",
    "chaoticTendril",
    "ceaseless",
    "dragonsInHand",
    "notInDeck",
    "overloadGame",
    "spellMana",
    "libramReduction",
    "herald",
    "kindred",
    "rafaam"
  ],
  "defaultShowSettings": [
    [
      "showOpponentPanel",
      true
    ],
    [
      "showSecrets",
      true
    ],
    [
      "showOppHandMarkers",
      true
    ],
    [
      "showCounters",
      false
    ],
    [
      "showGrave",
      true
    ],
    [
      "showTimer",
      true
    ],
    [
      "showOppDeckGuess",
      true
    ],
    [
      "showEffects",
      false
    ],
    [
      "showPlayOrder",
      false
    ],
    [
      "showBgPanel",
      true
    ],
    [
      "showDiscover",
      false
    ],
    [
      "showSession",
      true
    ]
  ],
  "ipcArgNames": [
    [
      "get-state",
      []
    ],
    [
      "renderer-ready",
      []
    ],
    [
      "set-lang",
      [
        "lang"
      ]
    ],
    [
      "set-setting",
      [
        "patch"
      ]
    ],
    [
      "import-deck",
      [
        "text"
      ]
    ],
    [
      "clear-deck",
      []
    ],
    [
      "import-opp-deck",
      [
        "text"
      ]
    ],
    [
      "clear-opp-deck",
      []
    ],
    [
      "refresh-cards",
      []
    ],
    [
      "get-match-page",
      [
        "query"
      ]
    ],
    [
      "get-match-summary",
      [
        "query"
      ]
    ],
    [
      "get-archive-summary",
      []
    ],
    [
      "get-arena-runs",
      []
    ],
    [
      "set-arena-mode",
      [
        "payload"
      ]
    ],
    [
      "set-match-note",
      [
        "payload"
      ]
    ],
    [
      "deck-lib-list",
      []
    ],
    [
      "analyze-deck",
      [
        "code"
      ]
    ],
    [
      "deck-lib-save",
      [
        "payload"
      ]
    ],
    [
      "deck-lib-update",
      [
        "payload"
      ]
    ],
    [
      "deck-lib-delete",
      [
        "id"
      ]
    ],
    [
      "deck-lib-save-current",
      []
    ],
    [
      "overlay-set-ignore",
      [
        "payload"
      ]
    ],
    [
      "open-logs-dir",
      []
    ],
    [
      "open-backups-dir",
      []
    ],
    [
      "recheck-log-config",
      []
    ],
    [
      "get-card-details",
      [
        "cardId",
        "premium"
      ]
    ],
    [
      "toggle-secret",
      [
        "cardId"
      ]
    ],
    [
      "get-http-overlay-url",
      []
    ],
    [
      "rotate-http-overlay-token",
      []
    ],
    [
      "export-matches-csv",
      [
        "opts"
      ]
    ],
    [
      "backup-data",
      []
    ],
    [
      "export-diagnostics",
      []
    ],
    [
      "restore-data",
      [
        "opts"
      ]
    ],
    [
      "clear-matches",
      []
    ],
    [
      "save-share-image",
      [
        "dataUrl"
      ]
    ],
    [
      "encode-deck",
      [
        "payload"
      ]
    ],
    [
      "decode-deck",
      [
        "text"
      ]
    ],
    [
      "import-opp-from-match",
      [
        "key"
      ]
    ],
    [
      "export-match-replay",
      [
        "payload"
      ]
    ],
    [
      "search-cards",
      [
        "query"
      ]
    ],
    [
      "hero-dbf-for-class",
      [
        "cardClass"
      ]
    ],
    [
      "get-deck-stats",
      [
        "payload"
      ]
    ],
    [
      "skin-pick-image",
      []
    ],
    [
      "skin-remove-image",
      []
    ],
    [
      "skin-export",
      [
        "payload"
      ]
    ],
    [
      "skin-import",
      []
    ],
    [
      "skin-preset-list",
      []
    ],
    [
      "skin-preset-save",
      [
        "payload"
      ]
    ],
    [
      "skin-preset-rename",
      [
        "payload"
      ]
    ],
    [
      "skin-preset-delete",
      [
        "id"
      ]
    ],
    [
      "skin-preset-select",
      [
        "id"
      ]
    ],
    [
      "focus-main",
      [
        "target"
      ]
    ],
    [
      "overlay-hint-shown",
      []
    ],
    [
      "overlay-notify",
      [
        "notice"
      ]
    ],
    [
      "renderer-log",
      [
        "payload"
      ]
    ],
    [
      "pick-hs-install-dir",
      []
    ],
    [
      "get-about-info",
      []
    ],
    [
      "open-app-dir",
      [
        "kind"
      ]
    ],
    [
      "get-archetype-matrix",
      [
        "query"
      ]
    ],
    [
      "refresh-archetypes",
      [
        "payload"
      ]
    ],
    [
      "get-match-replay",
      [
        "key"
      ]
    ],
    [
      "get-meta-decks",
      [
        "query"
      ]
    ],
    [
      "deck-lib-next",
      []
    ],
    [
      "subscribe-state-stream",
      [
        "onFrame"
      ]
    ],
    [
      "set-ui-mode",
      [
        "payload"
      ]
    ],
    [
      "restore-prev-settings",
      [
        "payload"
      ]
    ],
    [
      "get-settings-ui-schema",
      []
    ],
    [
      "bg-pin",
      [
        "payload"
      ]
    ]
  ],
  "contractTypeNames": [
    "AboutInfo",
    "AffectKind",
    "AppSettings",
    "AppState",
    "ArchetypeCellVM",
    "ArchetypeDiffReport",
    "ArchetypeLibraryInfo",
    "ArchetypeMatrix",
    "ArchetypeMatrixDeck",
    "ArchetypeMatrixRow",
    "ArchetypeOrigin",
    "ArchetypeRefreshApplied",
    "ArchetypeRefreshReport",
    "ArchetypeRefreshReverted",
    "ArchiveSummaryReply",
    "ArenaDeckEntry",
    "ArenaDeckFrameStat",
    "ArenaDraftListKind",
    "ArenaDraftListVM",
    "ArenaDraftRedraftRowVM",
    "ArenaDraftRedraftVM",
    "ArenaDraftRowVM",
    "ArenaDraftStageKind",
    "ArenaDraftStageVM",
    "ArenaDraftStatVM",
    "ArenaDraftVM",
    "ArenaDraftWidgetVM",
    "ArenaMode",
    "ArenaModeSetResult",
    "ArenaOfferCard",
    "ArenaOfferSource",
    "ArenaOfferVM",
    "ArenaPackageHintVM",
    "ArenaPick",
    "ArenaRecordTone",
    "ArenaRedraftCardVM",
    "ArenaRedraftVM",
    "ArenaRefCard",
    "ArenaRun",
    "ArenaRunRow",
    "ArenaRunSideboardRow",
    "ArenaRunTally",
    "ArenaSeasonModeVM",
    "ArenaSeasonVM",
    "ArenaSideboardEntry",
    "ArenaStatContext",
    "ArenaStatTone",
    "ArenaStatsMode",
    "ArenaTimeSlice",
    "ArenaWrKind",
    "BackupDataReply",
    "BgBoardCardVM",
    "BgBoardSnapVM",
    "BgCardRefVM",
    "BgCombatColumnVM",
    "BgCombatSide",
    "BgDuoBoardVM",
    "BgDuoBoardsVM",
    "BgEnvVM",
    "BgHeroBoardVM",
    "BgHeroCloudVM",
    "BgHeroPickRowVM",
    "BgHeroPickVM",
    "BgHeroRowVM",
    "BgHeroTierVM",
    "BgHeroVM",
    "BgHpCurvePointVM",
    "BgHpCurveVM",
    "BgKvRowVM",
    "BgKvTipVM",
    "BgLastCombatVM",
    "BgMmrSlice",
    "BgOfferCandidateVM",
    "BgOfferKind",
    "BgOfferPanelVM",
    "BgOfferRowVM",
    "BgOfferVM",
    "BgOppMmrVM",
    "BgPanelVM",
    "BgPinKind",
    "BgPinOp",
    "BgPinReply",
    "BgPinRequest",
    "BgPinsVM",
    "BgPlaceHeadlineVM",
    "BgPlaceTone",
    "BgPlaceVM",
    "BgPoolMinionVM",
    "BgPoolPanelVM",
    "BgPoolPinnedVM",
    "BgPoolRemainingDoubt",
    "BgPoolTierVM",
    "BgPoolVM",
    "BgRaceChipVM",
    "BgRecentBoardVM",
    "BgSessionLineVM",
    "BgSessionMetricVM",
    "BgShopChipVM",
    "BgSubChipKind",
    "BgSubChipVM",
    "BgTierUpVM",
    "BgTimeSlice",
    "BgTribesVM",
    "BgVM",
    "BoardKeywordMark",
    "BoardMinionVM",
    "BoardVM",
    "CardBuffVM",
    "CardDetailVM",
    "CardLiteVM",
    "CardMetaVM",
    "CardVM",
    "CardsDbFirestone",
    "CardsDbRelatedError",
    "CardsDbSource",
    "CardsDbStatus",
    "CardsDbVM",
    "CatchupPhase",
    "CatchupVM",
    "ClearMatchesReply",
    "CloudArchetypeStat",
    "CloudArenaClassRow",
    "CloudArenaClassesVM",
    "CloudConstructedVM",
    "CloudSource",
    "CloudVM",
    "CoinPlay",
    "ConstructedRankSlice",
    "ConstructedTimeSlice",
    "CounterBadgeTone",
    "CounterBadgeVM",
    "CounterModeOverride",
    "CounterSide",
    "CounterSideModes",
    "CounterVis",
    "CountersVM",
    "CreatedCardVM",
    "DeckAnalysis",
    "DeckAnalysisRarity",
    "DeckAnalysisSideboard",
    "DeckAnalysisTypes",
    "DeckKnownCardVM",
    "DeckKnownSource",
    "DeckPanelVM",
    "DeckPosition",
    "DeckPositionNamed",
    "DeckRecord",
    "DeckRunes",
    "DeckSideboardCard",
    "DeckSource",
    "DeckStats",
    "DeckStatsReply",
    "DeckVM",
    "DecodeDeckReply",
    "DecodedDeckCard",
    "DiagnosticsExportReply",
    "DipRect",
    "DiscoverCardVM",
    "DiscoverVM",
    "DraftAddition",
    "DraftAdditionCard",
    "DraftSkipReason",
    "DraftSkipped",
    "DraftSlice",
    "DrawOddsVM",
    "DrawWithinVM",
    "DynamicRelatedBranchVM",
    "DynamicRelatedKind",
    "DynamicRelatedVM",
    "EffectKind",
    "EffectVM",
    "EffectsVM",
    "EncodeDeckReply",
    "ExtraWinBounds",
    "GameVM",
    "GraveCardVM",
    "GraveKind",
    "GravePoolBadgeVM",
    "GravePoolCardVM",
    "GravePoolKey",
    "GravePoolsVM",
    "GraveVM",
    "HandCostDelta",
    "HeroDbfReply",
    "HotkeyFailureReason",
    "HotkeyRegisterFailure",
    "HsVM",
    "HsWindowMode",
    "HsWindowVM",
    "IngestIssue",
    "IngestIssueKind",
    "IpcApplied",
    "IpcOpenResult",
    "IpcResult",
    "IpcSavedPath",
    "Lang",
    "LoopHealthEntryVM",
    "LoopHealthVM",
    "MatchBarRowsVM",
    "MatchBgBucketStatsVM",
    "MatchBgCombat",
    "MatchBgCombatMinion",
    "MatchBgHeroRowVM",
    "MatchBgOfferPick",
    "MatchBgOnlyMetricsVM",
    "MatchBgRatingSeriesVM",
    "MatchBgStatsVM",
    "MatchMonthBarVM",
    "MatchMonthTrendVM",
    "MatchMulligan",
    "MatchMulliganCard",
    "MatchMulliganViewVM",
    "MatchOppArchetype",
    "MatchPageReply",
    "MatchPageRow",
    "MatchPlayedCard",
    "MatchRankPointVM",
    "MatchRankSeriesVM",
    "MatchRatingCurveVM",
    "MatchRatingPointVM",
    "MatchRatingStatsVM",
    "MatchRecord",
    "MatchReplayReply",
    "MatchReplayVM",
    "MatchShareBgHeroVM",
    "MatchShareCardVM",
    "MatchSide",
    "MatchSummary",
    "MatchSummaryBg",
    "MatchSummaryBgHero",
    "MatchSummaryBucket",
    "MatchSummaryFacets",
    "MatchSummaryScope",
    "MatchTimelinePlay",
    "MemReaderVM",
    "MetaDeckVM",
    "MetaDecksReply",
    "MetaDecksVM",
    "MetaNoteKind",
    "MetaNotesVM",
    "MetaStatEntry",
    "MetaStatSource",
    "MetaStatSourceEntry",
    "MissingLocal",
    "MulliganAdvice",
    "MulliganCardStat",
    "MulliganDecisionVM",
    "MulliganGroupStat",
    "MulliganStageCardVM",
    "MulliganStageVM",
    "MulliganSummary",
    "NetHealthVM",
    "OnboardStepVM",
    "OnboardingVM",
    "OppArchetypeVM",
    "OppCardVM",
    "OppGuessCardVM",
    "OppHandCardVM",
    "OppHandMarkerBadge",
    "OppHandMarkerChipVM",
    "OppHandMarkersVM",
    "OppHandOrigin",
    "OppHandSource",
    "OppHandTurnKind",
    "OppHandTurnLabelVM",
    "OppHistoryVM",
    "OppPanelSectionsVM",
    "OppPanelVM",
    "OppSecretsVM",
    "OppSubChipKind",
    "OppSubChipVM",
    "OppSummonedVM",
    "OppVM",
    "OracleKind",
    "OverlayAnchor",
    "OverlayAnchorEdge",
    "OverlayFoldKey",
    "OverlayPanelsVM",
    "OverlayPhase",
    "OverlayPixelPos",
    "OverlayPixelPosKey",
    "OverlayPos",
    "OverlayRatioPos",
    "OverlayRatioPosKey",
    "OverlayScene",
    "OverlaySize",
    "OverlaySoloVM",
    "OverlayVM",
    "OwnHandCardVM",
    "OwnHandSourceKind",
    "PanelAlertVM",
    "PendingMatchWritesVM",
    "PickHsInstallDirReply",
    "PlaceTone",
    "PoolSource",
    "PossibleCardVM",
    "ProxyMode",
    "RankDetail",
    "RankLabelVM",
    "RankMedal",
    "RankTier",
    "RecheckLogConfigReply",
    "ReplayBgVM",
    "ReplayCardVM",
    "ReplaySideVM",
    "ReplayTurnVM",
    "RestoreDataReply",
    "RestoreNoticeKind",
    "RestoreNoticeVM",
    "RestorePrevSettingsReply",
    "RestorePrevSettingsRequest",
    "RotateHttpOverlayTokenReply",
    "SavedDeck",
    "SearchCardRow",
    "SearchCardsReply",
    "SecretCardVM",
    "SecretIssueKind",
    "SecretVM",
    "SessionBgBucket",
    "SessionPillRowVM",
    "SessionPillVM",
    "SessionRecapVM",
    "SetUiModeReply",
    "SetUiModeRequest",
    "SettingAside",
    "SettingButton",
    "SettingButtonVariant",
    "SettingColorDot",
    "SettingControl",
    "SettingDepRule",
    "SettingDetailLevel",
    "SettingExpertActiveEntry",
    "SettingGroup",
    "SettingGroupSchema",
    "SettingLangOption",
    "SettingNormalWhen",
    "SettingNoteTone",
    "SettingOption",
    "SettingRowMode",
    "SettingRowSchema",
    "SettingRowTag",
    "SettingsSnapshotKind",
    "SettingsUiSchema",
    "SideboardGroupVM",
    "SkinBase",
    "SkinBgFit",
    "SkinBgMode",
    "SkinClassScheme",
    "SkinFrameVM",
    "SkinHostsVM",
    "SkinImportReply",
    "SkinPickImageReply",
    "SkinPresetListReply",
    "SkinPresetRenameReply",
    "SkinPresetSelectionReply",
    "SkinSemanticScheme",
    "SkinTone",
    "SkinVM",
    "SpecialCounterId",
    "SpellSchoolCountVM",
    "StaleLocal",
    "StateStreamSubscribed",
    "StatusActionKind",
    "StatusActionVM",
    "StatusGroup",
    "StatusGroupHealthVM",
    "StatusHealthKind",
    "StatusHealthRowVM",
    "StatusHealthVM",
    "StatusHeroVM",
    "StatusPageGroupVM",
    "StatusPageRowVM",
    "StatusPageVM",
    "StatusPillVM",
    "StatusPreviewVM",
    "StatusRowKind",
    "StatusSessionMetricVM",
    "StatusSessionVM",
    "StatusToastVM",
    "StatusTone",
    "StatusVM",
    "StoreIssue",
    "StoreIssueKind",
    "StoreKind",
    "StreakResult",
    "StreakVM",
    "TrackedMechanic",
    "TrendTickVM",
    "UiMode",
    "UiModeSource",
    "UiText",
    "UiTextFormat",
    "UnknownCoreCard",
    "UnsupportedMode",
    "UserSkinPreset",
    "WlBarRowVM",
    "WrTone"
  ]
};
