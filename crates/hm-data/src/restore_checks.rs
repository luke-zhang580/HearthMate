//! 恢复前校验（审阅 A01）的逐行判定器组装：[`body_checkers`] 把战绩 / 卡组库读取器自己的逐行解析器装进
//! [`BodyCheckers`]，交给 [`crate::fs::restore::prepare_restore`] 透传到 `fs::backup_verify`。
//!
//! # 为什么单列一个顶层模块
//!
//! A01 要求日志 / 归档的正文校验与读取器**同口径**（同一行，读取器跳过的校验也算坏行），最直接的写法是
//! `fs::backup_verify` 直接调 `matches` / `decklib` 的解析器；但这两个存储模块本身依赖 `fs`（原子写、
//! 带重试的读），`fs` 反过来引用就成了模块环（`cargo xtask mod-cycles`）。所以 `fs` 只定义注入点
//! [`BodyCheckers`]，生产组装放在这里：本模块只有出边（→ `fs` / `matches` / `decklib`），hm-data 里的
//! 生产代码不依赖它（调用方是 hm-app 的 `restore-data`），不会成环。

use crate::fs::backup_verify::BodyCheckers;

/// 生产用的逐行判定器：与 `replay_wal`（战绩 / 卡组库 WAL）、`parse_match_archive_lines`（归档）逐行同口径。
#[must_use]
pub fn body_checkers() -> BodyCheckers {
    BodyCheckers {
        match_wal_line: crate::matches::store::wal_line_is_valid,
        deck_wal_line: crate::decklib::deck_wal_line_is_valid,
        archive_line: |raw| crate::matches::archive::parse_match_archive_line(raw).is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::body_checkers;

    /// 三个判定器各给一条合法行、一条坏行：结论符合预期，且与直接调读取器的解析器一致。
    #[test]
    fn checkers_agree_with_readers() {
        let checkers = body_checkers();
        let now = 1_700_000_000_000_i64;
        for (line, ok) in [
            (r#"{"op":"append","rec":{"ts":1,"result":"WON"}}"#, true),
            (r#"{"op":"append","rec":{"ts":1}}"#, false),
        ] {
            assert_eq!((checkers.match_wal_line)(line), ok, "{line}");
            assert_eq!(
                (checkers.match_wal_line)(line),
                crate::matches::store::wal_line_is_valid(line),
                "{line}"
            );
        }
        for (line, ok) in [
            (r#"{"op":"remove","id":"d1"}"#, true),
            (r#"{"op":"rem"#, false),
        ] {
            assert_eq!((checkers.deck_wal_line)(line, now), ok, "{line}");
            assert_eq!(
                (checkers.deck_wal_line)(line, now),
                crate::decklib::deck_wal_line_is_valid(line, now),
                "{line}"
            );
        }
        for (line, ok) in [
            (r#"{"ts":1,"result":"WON"}"#, true),
            (r#"{"ts":1,"result":"DRAW"}"#, false),
        ] {
            assert_eq!((checkers.archive_line)(line.as_bytes()), ok, "{line}");
            assert_eq!(
                (checkers.archive_line)(line.as_bytes()),
                crate::matches::archive::parse_match_archive_line(line.as_bytes()).is_some(),
                "{line}"
            );
        }
    }
}
