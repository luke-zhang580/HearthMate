//! 锁毒化口径：持锁线程 panic 过的锁不放弃，照常取回内部值继续用（不清毒化标记）。

use std::sync::{LockResult, Mutex, MutexGuard, PoisonError};

/// 从取锁结果（`Mutex::lock`、`RwLock::read` / `write`）里取守卫。
pub(crate) fn recover<G>(result: LockResult<G>) -> G {
    result.unwrap_or_else(PoisonError::into_inner)
}

/// [`recover`] 的 `Mutex` 简写。
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    recover(mutex.lock())
}
