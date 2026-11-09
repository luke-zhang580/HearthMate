//! 测试字典读取：只由测试模块按路径引入，不进入产品依赖图。
use std::path::Path;

use serde_json::{Map, Value};

/// 解析完整扁平字典对象；调用方需要预处理或输入守卫时先在原读取入口完成。
pub fn parse(text: &str) -> Map<String, Value> {
    serde_json::from_str(text).expect("locales 是 JSON 对象")
}

/// 从调用方给出的仓库根读取一份字典；失败保留具体路径。
pub fn load(root: &Path, lang: &str) -> Map<String, Value> {
    let path = root.join("locales").join(format!("{lang}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("读 {} 失败：{error}", path.display()));
    parse(&text)
}
