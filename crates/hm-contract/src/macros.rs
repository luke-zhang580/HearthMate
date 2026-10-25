//! 契约结构体的共同派生规则；宿主与 WASM 共享同一序列化形状。

/// 契约结构体共用的 derive 组合。
///
/// `ts-export` feature 打开时额外派生 `ts_rs::TS`，由 hm-app 的契约测试在内存中
/// 渲染声明并检查类型名、可空字段和依赖完整性；
/// 平时不开，免得把 syn/quote 拉进依赖图。
macro_rules! contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        // ts-rs 默认把 `Option<T>` 渲染成 `T | null`；契约里绝大多数 Option 都带
        // `skip_serializing_if`，对应 TS 的 `f?: T`，所以统一按可选字段导出。
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// 同上，但**不**派生 `Default`——用于手写 `Default`（照抄 TS 出厂值）的类型。
macro_rules! contract_custom_default {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

pub(crate) use {contract, contract_custom_default};
