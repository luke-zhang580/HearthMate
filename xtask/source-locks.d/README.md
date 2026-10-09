# 源码文本锁白名单（A10）

Rust 测试里读 `.rs` 源码、再对源码文本做断言的用例（「源码文本锁」）默认不许有：锁的是写法而不是行为，
重构一碰就红，又挡不住真正的回归。A10（r15，用户 10-09 裁定）把它们逐条清理成行为测试 / 类型约束 / 删除，
只留下少数确属安全 / 合规不变量的，登记在本目录。规则出处：
`/data/build/review-archive/hearthmate-2026-09-23/impl/r15/A10-POLICY.md`。

守卫是 `xtask/src/repo_locks.rs` 的 `source_text_locks_are_allowlisted`（随 `cargo test -p xtask` 跑）：

- `crates/**/*.rs` 里每一处源码文本锁所在的用例，`<文件>::<用例名>` 必须出现在本目录全部 `*.allow` 的并集里；
- 白名单里的每一条也必须仍对得上一处锁——删锁时同步删白名单，否则报「悬空」；
- 缺理由、理由为空、格式错、跨片段重复登记都算红。

## 片段文件格式

每个包写自己的 `<包名>.allow`（避免合并冲突），一行一条，按路径排序：

```
crates/hm-app/src/settings.rs::keyring_entries_are_built_in_one_place  # K：凭据只有一个构造点（按整个 crate 扫描）
```

- 键：相对仓库根的 `.rs` 路径（`/` 分隔、不以 `/` 开头）`::` 用例函数名，中间不含空白、`#`、`:`；
- 键后至少一个空格，再 `# <理由>`，理由不能为空；
- 空行、整行 `#` 注释忽略；
- 用例注释首行同时写「A10 白名单：<理由>」。

## 什么算一处锁（守卫的口径）

先把源码转成「代码视图」：注释（`//`、可嵌套的 `/* */`）与字符串 / 原始串（`r#"…"#`、`br`、`cr`）/ 字符字面量
（`'"'`、`'{'`、`'\''`）的内容抹成空格，所以注释、字符串里写的 `include_str!` 不算。在代码视图上：

1. `include_str!(…)` / `include_bytes!(…)` 的实参里有以 `.rs` 结尾的字符串字面量；
2. `read_to_string(…)` 的实参里有以 `.rs` 结尾的字面量，或它所在的最内层函数体里有 `.rs` 结尾 / 恰为 `"rs"`
   的字面量（路径经变量传、按扩展名扫目录）；
3. 本文件的「读文件助手」被以 `.rs` 字面量调用：函数体里含 `read_to_string` 的 `fn`，或
   `let 名 = (move)? |…|` 到语句末含 `read_to_string` 的闭包。

归属到哪个用例：

- 最内层函数本身是用例（`#[test]`、`#[tokio::test]` 之类、`#[wasm_bindgen_test]`；`#[cfg(test)]` 不算）→ 就是它；
- 是内嵌在别的函数里的助手 → 按外层函数算（各用例里同名的内嵌 `fn body` 不会串到兄弟用例）；
- 是顶层助手 → 按本文件里调用它的函数逐层上溯到用例；
- 不在函数里（模块级 `const` / `static SRC: &str = include_str!(…)`）→ 本文件里整词引用该名的函数上溯到用例；
- 上溯不到 → 记助手 / 常量自己的名字（同样要登记或删掉）。

## 准入：只有这几类可以登记

| 类 | 条件 | 理由写法 |
| --- | --- | --- |
| **K 保留** | 守安全 / 合规不变量，且无法用行为测试或类型表达：CSP（无 eval / `new Function` / 字符串 setTimeout / unsafe-inline）、panic hook 在 wasm 中止后不再回调 Rust、不写机器绝对路径、IPC 能力最小化的结构性约束、禁 `unsafe` 等 | `K：<不变量>` |
| **K2 crate 级 lint** | 扫描整个 crate / 目录、不写死某个函数某段写法的规约检查（所有命令 async、i18n 字面键都存在、锁中毒不放弃等） | `K2 crate 级 lint：<规约>` |
| **W DOM 接线（待冒烟替代）** | 只在真 DOM 里才能验证、且有回归史的接线，原生测试写不出行为断言；后续由 hm-browser 冒烟场景替代后删除 | `W 待 hm-browser 场景替代：<场景一句话>` |

其余一律不登记：锁的是可观察行为 → 改行为测试（B）；锁的是「必须走某个类型 / 接口」→ 用类型签名、
trait bound、私有构造让违规编不过（T）；锁的是写法 / 结构而没有行为风险 → 删除（D）。拿不准 K 还是 D 的按 B 做。

新的规约检查优先写成 xtask 里的 crate 级 lint（不进白名单），例如 `repo_locks.rs` 里的
`hm_app_intervals_skip_missed_ticks_explicitly`、`hm_app_hotkey_plugin_calls_stay_in_the_plugin_backend`、
`hm_app_main_thread_callbacks_enter_through_guard_main`。
