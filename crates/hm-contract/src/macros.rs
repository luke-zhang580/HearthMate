//! 契约结构体的共同派生规则（宿主与 WASM 共享同一序列化形状），以及各 crate 测试共用的仓库根宏
//! [`repo_root!`](crate::repo_root)。

/// 契约结构体共用的 derive 组合（字段名一律 camelCase）。
macro_rules! contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 同上，但**不**派生 `Default`——用于手写 `Default`（照抄 TS 出厂值）的类型。
macro_rules! contract_custom_default {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

pub(crate) use {contract, contract_custom_default};

/// 仓库根（`PathBuf`）：`CARGO_MANIFEST_DIR`（各 crate 都在 `crates/<名>/`）向上两级。测试读仓库里的
/// locales、规则表、夹具、样式表都从这里起；放在依赖图最底下的本 crate，各 crate 的测试都够得着，
/// 没人展开时不产生任何代码。
///
/// 先取运行期的 `CARGO_MANIFEST_DIR`（cargo 跑测试时设置，指向当前这份检出），取不到再用调用方编译期的
/// `env!`。写成宏是为了让 `env!` 在调用方展开：多个 worktree 共用一个 cargo 目标目录时，工作区成员的产物
/// 按相对工作区根的路径算哈希，各 worktree 的同名库哈希也相同，按 mtime 判新鲜度会把别的 worktree 编出来
/// 的库当成自己的——写在库函数里的 `env!` 固化的是那个 worktree 的路径，读到的就不是本树的文件。
#[macro_export]
macro_rules! repo_root {
    () => {
        ::std::path::PathBuf::from(
            ::std::env::var_os("CARGO_MANIFEST_DIR")
                .filter(|dir| !dir.is_empty())
                .unwrap_or_else(|| ::std::env!("CARGO_MANIFEST_DIR").into()),
        )
        .join("..")
        .join("..")
    };
}
