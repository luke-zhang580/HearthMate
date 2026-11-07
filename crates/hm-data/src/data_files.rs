//! 宿主启动时读的数据文件：用户可编辑的配置文件与可再生的缓存，候选路径（用户目录优先、随包数据兜底）与读法。
//!
//! 读法：按字节读，杀毒扫描 / 网络盘的瞬时占用有限重试（[`crate::fs::read_text_file_with_retry`]）；非 UTF-8
//! 有损解码并标记——记事本另存 ANSI（GBK）后照样读得进来，用户可编辑的配置文件据此挂存档问题。
//! 文件不存在与读失败分开报：读失败（无权限、是目录、I/O 错误）不能当成「没有这个文件」，否则用户的覆盖文件
//! 静默失效，悄悄换成随包数据或缺省值。读到了却不是合法 JSON（手改写坏）同理，解析错误单独带出。

use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::fs::{is_not_found_error, read_text_file_with_retry, LossyText};

/// 衍生关系文件名：用户缓存在卡库缓存目录下，随包快照在随包数据目录下。
pub const RELATED_FILE: &str = "related-cards.json";
/// Firestone 参考包文件名：用户缓存在卡库缓存目录下，随包快照在随包数据目录下。
pub const FIRESTONE_PACK_FILE: &str = "firestone-pack.json";
/// 用户可编辑配置文件不是合法 JSON 时存档问题 `detail` 的前缀：`invalid-json: <文件名>: <解析错误原文>`。
pub const INVALID_JSON_DETAIL: &str = "invalid-json";

/// 读一个文本文件：`Ok(None)` 是文件不存在。不是 UTF-8 时有损解码，并记一条 warn（进诊断包）。
///
/// # Errors
/// 文件在却读不了（无权限、是目录、I/O 错误）时返回重试耗尽后的最后一次 I/O 错误。
pub fn read_text(path: &Path) -> io::Result<Option<LossyText>> {
    match read_text_file_with_retry(path) {
        Ok(read) => {
            if read.lossy {
                tracing::warn!(
                    "[data-files] {} 不是 UTF-8 编码（记事本另存 ANSI？），已按有损解码读取",
                    path.display()
                );
            }
            Ok(Some(read))
        }
        Err(e) if is_not_found_error(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// 一个 JSON 文件这一次的读盘结论。
#[derive(Debug, Default)]
pub struct JsonFile {
    /// 读到且是合法 JSON 才有值。
    pub value: Option<Value>,
    /// 按有损解码读入（与 JSON 是否合法无关）。
    pub lossy: bool,
    /// 读到了却不是合法 JSON 时的解析错误原文（带行列）。
    pub invalid: Option<String>,
    /// 文件在却读不了时的错误；文件不存在时为 `None`。
    pub error: Option<io::Error>,
}

/// 读一个 JSON 文件（读法同 [`read_text`]）。读不了、不是合法 JSON（手改写坏了）时各记一条 warn，`value` 为 `None`，
/// 原因分别在 `error` / `invalid` 里。
#[must_use]
pub fn read_json(path: &Path) -> JsonFile {
    let read = match read_text(path) {
        Ok(Some(read)) => read,
        Ok(None) => return JsonFile::default(),
        Err(error) => {
            tracing::warn!("[data-files] {} 读取失败：{error}", path.display());
            return JsonFile {
                error: Some(error),
                ..JsonFile::default()
            };
        }
    };
    let (value, invalid) = match serde_json::from_str::<Value>(&read.text) {
        Ok(value) => (Some(value), None),
        Err(e) => {
            tracing::warn!("[data-files] {} 不是合法 JSON，已忽略：{e}", path.display());
            (None, Some(e.to_string()))
        }
    };
    JsonFile {
        value,
        lossy: read.lossy,
        invalid,
        error: None,
    }
}

/// 用户目录优先、随包数据兜底地读同名 JSON 的结果。
#[derive(Debug, Default)]
pub struct UserThenBundled {
    /// 合法的候选，用户目录在前：`(路径文本, JSON)`。
    pub rows: Vec<(String, Value)>,
    /// 用户目录那一份按有损解码读入（随包快照不算用户的问题）。
    pub user_lossy: bool,
    /// 用户目录那一份读到了却不是合法 JSON：解析错误原文。
    pub user_invalid: Option<String>,
    /// 用户目录那一份在却读不了。
    pub user_error: Option<io::Error>,
}

/// 用户目录优先、随包数据兜底地读同名 JSON（TS `userThenBundledJson`）。
#[must_use]
pub fn user_then_bundled(user_dir: &Path, bundled_dir: &Path, file_name: &str) -> UserThenBundled {
    let user_path = user_dir.join(file_name);
    let bundled_path = bundled_dir.join(file_name);
    let user = read_json(&user_path);
    let bundled = read_json(&bundled_path);
    let rows = [(user_path, user.value), (bundled_path, bundled.value)]
        .into_iter()
        .filter_map(|(path, json)| Some((path.to_string_lossy().into_owned(), json?)))
        .collect();
    UserThenBundled {
        rows,
        user_lossy: user.lossy,
        user_invalid: user.invalid,
        user_error: user.error,
    }
}

/// 衍生关系候选（TS `relatedCardsJsonPaths`）：用户缓存、随包快照，各带文件修改时刻（epoch 毫秒，取不到为 0）。
#[must_use]
pub fn related_candidates(cards_cache: &Path, bundled_dir: &Path) -> Vec<(Value, i64)> {
    [
        cards_cache.join(RELATED_FILE),
        bundled_dir.join(RELATED_FILE),
    ]
    .into_iter()
    .filter_map(|path| Some((read_json(&path).value?, modified_ms(&path))))
    .collect()
}

/// Firestone 参考包候选：用户缓存、随包快照。
#[must_use]
pub fn firestone_pack_candidates(cards_cache: &Path, bundled_dir: &Path) -> Vec<Value> {
    [
        cards_cache.join(FIRESTONE_PACK_FILE),
        bundled_dir.join(FIRESTONE_PACK_FILE),
    ]
    .into_iter()
    .filter_map(|path| read_json(&path).value)
    .collect()
}

/// 同名文件在用户目录与随包数据目录两处的签名（TS 的「路径 + mtime + size」）：任一份变了签名就变。
/// 取不到元数据的那一份按大小 0、修改时刻 0 记。
#[must_use]
pub fn sources_signature(user_dir: &Path, bundled_dir: &Path, file_name: &str) -> String {
    let mut out = String::new();
    for path in [user_dir.join(file_name), bundled_dir.join(file_name)] {
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        out.push_str(&format!(
            "{}|{size}|{};",
            path.to_string_lossy(),
            modified_ms(&path)
        ));
    }
    out
}

/// 文件修改时刻（epoch 毫秒）；取不到为 0。
fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{read_json, read_text, user_then_bundled};

    /// 不存在与读不了分开报：同名目录读不出来（Windows 上是拒绝访问，别的平台是「是目录」），不能当成没有这个文件。
    #[test]
    fn missing_and_unreadable_files_are_told_apart() {
        let dir = tempfile::tempdir().expect("临时目录");
        let missing = dir.path().join("missing.json");
        assert!(matches!(read_text(&missing), Ok(None)));
        let json = read_json(&missing);
        assert!(json.value.is_none() && json.error.is_none() && !json.lossy);
        assert!(json.invalid.is_none());

        let unreadable = dir.path().join("dir.json");
        std::fs::create_dir(&unreadable).expect("占位目录");
        assert!(read_text(&unreadable).is_err());
        let json = read_json(&unreadable);
        assert!(json.value.is_none() && json.invalid.is_none());
        assert!(json.error.is_some(), "读不了要带出错误");
    }

    #[test]
    fn lossy_and_invalid_json_are_flagged_separately() {
        let dir = tempfile::tempdir().expect("临时目录");
        let lossy = dir.path().join("lossy.json");
        std::fs::write(&lossy, b"{\"n\":\"\xd5\xc5\"}").expect("写文件");
        let json = read_json(&lossy);
        assert!(json.lossy && json.value.is_some() && json.error.is_none());
        assert!(json.invalid.is_none());

        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{").expect("写文件");
        let json = read_json(&broken);
        assert!(json.value.is_none() && !json.lossy && json.error.is_none());
        let invalid = json.invalid.expect("不是合法 JSON 要带出解析错误");
        assert!(invalid.contains("line 1"), "{invalid}");
    }

    #[test]
    fn user_copy_comes_first_and_its_read_error_is_kept() {
        let user = tempfile::tempdir().expect("用户目录");
        let bundled = tempfile::tempdir().expect("随包目录");
        std::fs::write(bundled.path().join("x.json"), "{\"from\":\"bundled\"}").expect("写随包");
        std::fs::write(user.path().join("x.json"), "{\"from\":\"user\"}").expect("写用户");
        let read = user_then_bundled(user.path(), bundled.path(), "x.json");
        let from: Vec<_> = read.rows.iter().map(|(_, v)| v["from"].clone()).collect();
        assert_eq!(from, ["user", "bundled"]);
        assert!(read.user_error.is_none() && !read.user_lossy && read.user_invalid.is_none());

        std::fs::write(user.path().join("x.json"), "{\"from\":").expect("写坏用户文件");
        let read = user_then_bundled(user.path(), bundled.path(), "x.json");
        let from: Vec<_> = read.rows.iter().map(|(_, v)| v["from"].clone()).collect();
        assert_eq!(from, ["bundled"], "写坏的用户文件不入选，随包照用");
        assert!(read.user_invalid.is_some(), "写坏要带出解析错误");
        assert!(read.user_error.is_none() && !read.user_lossy);

        std::fs::remove_file(user.path().join("x.json")).expect("删用户文件");
        std::fs::create_dir(user.path().join("x.json")).expect("占位目录");
        let read = user_then_bundled(user.path(), bundled.path(), "x.json");
        assert_eq!(read.rows.len(), 1, "读不了的用户文件不入选，随包照用");
        assert!(read.user_error.is_some() && read.user_invalid.is_none());
    }
}
