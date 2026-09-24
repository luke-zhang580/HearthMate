// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 展示口径对拍向量（C1-11）：Rust 实现算出的期望值；src/test/contractVectors.test.ts 用同一组输入跑 TS 复刻逐条比对。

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
    ]
  ]
};
