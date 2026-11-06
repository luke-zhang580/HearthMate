# hm-core 测试夹具

| 文件                       | 内容                                                                      | 谁读                                                            | 怎么更新                                                                                         |
| -------------------------- | ------------------------------------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| `appstate.sample.json`     | 契约往返用的 `AppState` 饱和样本                                          | `tests/contract_roundtrip.rs`、hm-ui 若干单测（`include_str!`） | `cargo xtask gen-contract-fixture`                                                               |
| `reference-data-race.json` | `@firestone-hs/reference-data` 的 `Race` 枚举（`TAG_RACE` 整型 ↔ 种族名） | `tests/bg_tribes_reference.rs`                                  | 见下文，手工刷新                                                                                 |

## reference-data-race.json

**为什么有这份夹具**：战棋部落的 `TAG_RACE` 整型（`src/bg/tribes.rs` 的 `BG_TAG_RACE_INT`）是手写的，
必须与 Firestone 的 `@firestone-hs/reference-data` 里 `Race` 枚举逐值一致（B-17 / CR-16）。
这条对拍原先由 TS 用例 `src/test/bgTribes.test.ts` 直接 import npm 包完成；仓库去 npm 之后包就没了，
于是把枚举原样固化在这里，由 Rust 用例读（r15 台账 G52 / G53）。

**出处**：

- 包：`@firestone-hs/reference-data` **3.0.211**（与去 npm 前 `package.json` 钉的版本相同）；
- 文件：包内 `dist/enums/race.js`（tsc 编出的数字枚举，CRLF 行尾），sha256 记在夹具的 `source.sha256`；
- 包地址：`https://registry.npmjs.org/@firestone-hs/reference-data/-/reference-data-3.0.211.tgz`，
  `package-lock.json` 记的 integrity 为
  `sha512-6uylO+T4gVLuaOOkFBnvGUSX9YTpMcDcVzC56InEYIgC5HuYp2m8aOtLrG+SpZvfUDT91RsXVGHa/adLfqg/LQ==`。

**什么时候刷新**：游戏加了新的战棋部落（`BG_TRIBE_RACES` 要加名字），或 Firestone 发布了新的
reference-data、`Race` 枚举有变化时。**不会自动更新**：夹具不刷新，对拍就一直停在旧版本上。

**怎么刷新**（不需要 node；`<版本>` 换成要升到的版本号）：

```sh
mkdir -p /tmp/refdata && cd /tmp/refdata
curl -fsSLO https://registry.npmjs.org/@firestone-hs/reference-data/-/reference-data-<版本>.tgz
tar -xzf reference-data-<版本>.tgz          # 解出 package/
cd <仓库根>
HM_REFDATA_RACE_JS=/tmp/refdata/package/dist/enums/race.js \
  cargo test -p hm-core --test bg_tribes_reference refresh_fixture_from_race_js
cargo test -p hm-core --test bg_tribes_reference   # 不带变量整跑一遍
```

刷新器（同一测试文件里的 `refresh_fixture_from_race_js`）按 `race.js` 重写本夹具：版本取同包
`package/package.json`，另记 `race.js` 的 sha256；行形认不出时直接失败，不会写出半张表。之后：

1. 用 `git diff` 看枚举变了什么；
2. 新部落有了整型：补进 `src/bg/tribes.rs` 的 `BG_TAG_RACE_INT`，并从 `BG_TRIBES_WITHOUT_RACE_INT` 里删掉；
3. 仓库里还有 `package.json` 时（去 npm 之前），把它钉的 reference-data 版本改成同一个——
   `fixture_version_matches_the_pinned_npm_package` 会比对两边版本。

夹具不要手改：`refresh_fixture_from_race_js` 会按刷新器的排版重渲染一遍，与仓库里的文件逐字节比对。
