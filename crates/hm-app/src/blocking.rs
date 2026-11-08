//! 阻塞池凭证：用类型守住「主线程回调只做投递」「进程探测的文件 IO 不占
//! tokio 工作线程」两条约束。
//!
//! [`OnBlockingPool`](crate::blocking::OnBlockingPool) 只有 [`spawn`](crate::blocking::spawn) 造得出来，只在它交给闭包的那一刻拿得到，且带不出这条线程
//! （`!Send`，也就进不了另一个 `spawn` 的闭包或返回值）。要求它作入参的函数——托盘两个开关的读改写
//! （写 settings.json / 凭据管理器）、热键动作、进程探测一拍的文件 IO——在事件循环主线程的回调里、
//! 或 tokio 工作线程上的 async 拍体里直接调就编译不过。

use std::marker::PhantomData;

/// 「此刻在阻塞池线程上」的凭证，见模块文档。
#[derive(Debug, Clone, Copy)]
pub struct OnBlockingPool {
    /// 私有字段：模块外造不出来；裸指针让它 `!Send` / `!Sync`。
    _not_send: PhantomData<*const ()>,
}

/// 把 `f` 投到阻塞池（[`tauri::async_runtime::spawn_blocking`]），在那条线程上把凭证交给它。
pub fn spawn<F, R>(f: F) -> tauri::async_runtime::JoinHandle<R>
where
    F: FnOnce(OnBlockingPool) -> R + Send + 'static,
    R: Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        f(OnBlockingPool {
            _not_send: PhantomData,
        })
    })
}
