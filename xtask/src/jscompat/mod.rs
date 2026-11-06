//! 各生成 / 校验任务共用的「JS 语义」仿真层：`JSON.parse` / `JSON.stringify`、JS 正则、prettier 的 JSON 排版、
//! `node:path` / `node:fs` / `node:crypto` 小工具。生成物与报错文本要和已删的 JS 版逐字节一致，换成现成实现（如 serde_json）
//! 可能改变生成物字节，须连同生成物一起评估。

pub(crate) mod json;
pub(crate) mod jsre;
pub(crate) mod node;
pub(crate) mod prettier;
