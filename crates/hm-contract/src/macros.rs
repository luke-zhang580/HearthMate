//! 契约结构体的共同派生规则；宿主与 WASM 共享同一序列化形状。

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
