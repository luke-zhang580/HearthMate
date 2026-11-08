//! 毒行跳过：日志里某一行让解析器**确定性** panic 时，不再无限次整段重放。
//!
//! 旧行为：日志轮询一拍 panic 后监督器退避（封顶 30 s、不限次数），换一个全新的
//! [`crate::watcher::LogWatcher`]，冷追赶从窗口内最早的 `CREATE_GAME` 重放——又撞上同一行、
//! 又 panic，追踪永久失效。
//!
//! 现在：引擎的四个逐行入口（Power / LoadingScreen / Decks / Arena）每处理一行先经
//! [`LineGuard::enter`](crate::line_guard::LineGuard::enter) 记下这一行的指纹（处理完整批经 [`LineGuard::leave`](crate::line_guard::LineGuard::leave) 清掉）。监督器接住
//! 一拍 panic 之后，日志轮询线程调 [`LineGuard::note_panic`](crate::line_guard::LineGuard::note_panic)：panic 落在某一行的处理里，就给这一行
//! 记一次；**同一行连续 [`POISON_STRIKES`](crate::line_guard::POISON_STRIKES) 次**判为毒行，此后 `enter` 对它返回 `false`、调用方跳过，
//! 重放从它之后照常继续。退避口径不变。
//!
//! 口径：
//!
//! - 指纹 = 文件 + 整行内容的哈希（不是偏移）：冷追赶重放与增量读读到的是同一行文本，偏移却分属
//!   两条读路；内容相同的另一行同样会 panic，一并跳过正是想要的；
//! - 「连续」：中间夹着别的行的 panic、或这一行之后被完整处理过一次（[`LineGuard::leave`](crate::line_guard::LineGuard::leave) 时它在
//!   这一批里），计数清零——偶发的、与行无关的 panic 不会把好行判成毒行；
//! - panic 不在行内（在途为空：整批行处理完之后把事件投给 Tracker / watcher 自己的读写）无法归因，
//!   只清连续计数，仍按旧口径退避重启；
//! - 毒行集合封顶 [`POISON_MAX`](crate::line_guard::POISON_MAX)，满了不再收新的（退回旧口径），防止异常日志把它撑大；
//! - 引擎槽不随日志循环重建，`reset_session` 也不清它：毒行与计数保留到进程退出，经
//!   `hs.logIngestIssues`（`lines-skipped`）进状态页「已跳过 N 行损坏日志」。

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

/// 同一行连续 panic 几次判为毒行。
pub const POISON_STRIKES: u32 = 3;
/// 毒行指纹上限。
pub const POISON_MAX: usize = 64;

/// 逐行入口所属的日志文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineSource {
    Power,
    Loading,
    Decks,
    Arena,
}

impl LineSource {
    /// 状态页顺序。
    pub const ALL: [LineSource; 4] = [
        LineSource::Power,
        LineSource::Loading,
        LineSource::Decks,
        LineSource::Arena,
    ];

    /// 日志文件名（进 `IngestIssue.file`）。
    #[must_use]
    pub fn file(self) -> &'static str {
        match self {
            LineSource::Power => "Power.log",
            LineSource::Loading => "LoadingScreen.log",
            LineSource::Decks => "Decks.log",
            LineSource::Arena => "Arena.log",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// 一行的指纹（文件 + 内容）。
fn fingerprint(src: LineSource, line: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    line.hash(&mut h);
    h.finish()
}

/// 毒行记账（挂在 [`crate::engine::Engine`] 上，见模块头）。
#[derive(Debug, Default)]
pub struct LineGuard {
    /// 正在处理的那一行（指纹 + 文件）；整批处理完清掉
    in_flight: Option<(u64, LineSource)>,
    /// 上一次可归因 panic 的那一行与连续次数
    last: Option<(u64, u32)>,
    /// 本批里处理到了 `last` 那一行（批尾仍未 panic = 它这次过了，连续计数作废）
    passed_last: bool,
    poisoned: HashSet<u64>,
    /// 各文件判为毒行的行数（[`LineSource::ALL`] 序）
    skipped: [u32; 4],
    /// 测试注入：处理到内容等于它的行时 panic（模拟解析器在某一行上的确定性 panic）
    #[cfg(test)]
    trap: Option<String>,
}

impl LineGuard {
    /// 逐行入口：毒行返回 `false`（调用方跳过这一行）；否则记下在途指纹，返回 `true`。
    pub fn enter(&mut self, src: LineSource, line: &str) -> bool {
        let fp = fingerprint(src, line);
        if self.poisoned.contains(&fp) {
            return false;
        }
        if self.last.is_some_and(|(prev, _)| prev == fp) {
            self.passed_last = true;
        }
        self.in_flight = Some((fp, src));
        #[cfg(test)]
        if self.trap.as_deref() == Some(line) {
            panic!("C5 测试注入：解析器在这一行上确定性 panic");
        }
        true
    }

    /// 一批行处理完（没有 panic）：清在途；上次 panic 的那一行若在这批里，说明它这次过了。
    pub fn leave(&mut self) {
        self.in_flight = None;
        if std::mem::take(&mut self.passed_last) {
            self.last = None;
        }
    }

    /// 日志轮询一拍 panic、监督器接住之后调。返回 `Some(文件)` 表示这一次把某行判为毒行。
    pub fn note_panic(&mut self) -> Option<LineSource> {
        self.passed_last = false;
        let Some((fp, src)) = self.in_flight.take() else {
            // 不在行内：无法归因，也打断「同一行连续」
            self.last = None;
            return None;
        };
        let strikes = match self.last {
            Some((prev, n)) if prev == fp => n.saturating_add(1),
            _ => 1,
        };
        if strikes < POISON_STRIKES || self.poisoned.len() >= POISON_MAX {
            self.last = Some((fp, strikes));
            return None;
        }
        self.last = None;
        self.poisoned.insert(fp);
        self.skipped[src.index()] = self.skipped[src.index()].saturating_add(1);
        Some(src)
    }

    /// 各文件已判为毒行、此后一律跳过的行数（只列非零的）。
    pub fn skipped(&self) -> impl Iterator<Item = (LineSource, u32)> + '_ {
        LineSource::ALL
            .into_iter()
            .map(|s| (s, self.skipped[s.index()]))
            .filter(|(_, n)| *n > 0)
    }

    /// 测试注入点（见 `trap` 字段）。
    #[cfg(test)]
    pub fn set_trap_for_test(&mut self, line: &str) {
        self.trap = Some(line.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::{LineGuard, LineSource, POISON_STRIKES};

    /// 模拟一拍：逐行 `enter`，注入的行上 panic；返回是否 panic 了。
    fn feed(g: &mut LineGuard, lines: &[&str]) -> bool {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for l in lines {
                g.enter(LineSource::Power, l);
            }
            g.leave();
        }));
        r.is_err()
    }

    /// C5：同一行连续 3 次 panic 才判毒行；之后 `enter` 拒绝它，别的行照常放行。
    #[test]
    fn same_line_three_strikes_then_skipped() {
        let mut g = LineGuard::default();
        g.set_trap_for_test("bad");
        for strike in 1..=POISON_STRIKES {
            assert!(feed(&mut g, &["a", "bad", "b"]), "第 {strike} 次应 panic");
            let judged = g.note_panic();
            assert_eq!(judged.is_some(), strike == POISON_STRIKES, "第 {strike} 次");
        }
        assert!(
            !feed(&mut g, &["a", "bad", "b"]),
            "毒行跳过后整批照常处理完"
        );
        assert!(!g.enter(LineSource::Power, "bad"));
        assert!(g.enter(LineSource::Power, "b"));
        assert_eq!(
            g.skipped().collect::<Vec<_>>(),
            vec![(LineSource::Power, 1)]
        );
    }

    /// 不在行内的 panic 与别的行上的 panic 都打断「连续」；那一行被完整处理过一次也作废计数。
    #[test]
    fn strikes_reset_when_not_consecutive() {
        let mut g = LineGuard::default();
        g.set_trap_for_test("bad");
        assert!(feed(&mut g, &["bad"]));
        assert!(g.note_panic().is_none());
        // 批尾之外的 panic（在途为空）
        assert!(g.note_panic().is_none());
        assert!(feed(&mut g, &["bad"]));
        assert!(g.note_panic().is_none());
        assert!(feed(&mut g, &["bad"]));
        assert!(g.note_panic().is_none(), "中间被打断过，只算连续 2 次");
        // 这一行这次过了（陷阱撤掉）：计数作废，再 panic 从 1 数起
        g.trap = None;
        assert!(!feed(&mut g, &["bad"]));
        g.set_trap_for_test("bad");
        for _ in 1..POISON_STRIKES {
            assert!(feed(&mut g, &["bad"]));
            assert!(g.note_panic().is_none());
        }
        assert!(feed(&mut g, &["bad"]));
        assert_eq!(g.note_panic(), Some(LineSource::Power));
        // 撤掉注入（否则 `enter` 在 catch_unwind 之外照样 panic，gate @0e4dc802 红在这里）
        g.trap = None;
        assert!(
            g.enter(LineSource::Decks, "bad"),
            "指纹分文件：别的文件里的同文本不受牵连"
        );
    }
}
