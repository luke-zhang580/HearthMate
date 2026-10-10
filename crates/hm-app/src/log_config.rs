//! `log.config` 自检与最小行内修正（`archive/electron-ts:src/main/hs/logConfig.ts` 的 Rust 对位）。
//!
//! 确保 `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 打开了我们需要的四个日志开关。
//! 该文件被修改后需要**重启炉石客户端**才会生效；炉石退出时又会重写它，
//! 所以「改过 → 提示重启」的结论要能重算（通道 `recheck-log-config`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `logConfigPath` | [`log_config_path`] |
//! | `editLogConfigText` | [`edit_log_config_text`] |
//! | `ensureLogConfig` | [`ensure_log_config`] |
//! | `clipLogConfigError` | [`clip_log_config_error`] |
//! | `LOG_CONFIG_NO_LOCALAPPDATA` | [`LOG_CONFIG_NO_LOCALAPPDATA`] |
//!
//! 纯逻辑（文本修正、编码、F2-01 判定）在 [`hm_domain::log_config_text`]（WP-2C W1 / P1-2），这里经 `pub use`
//! 原路径转出；本文件只剩读改写文件的 IO 与探测。

// `apply_hs_log_config` / `apply_log_config_result`（锁内落账，要 `Ctx`）已搬到 `crate::context`（WP-2C B7），
// 旧路径保留，调用方后续改调 context。
pub use crate::context::{apply_hs_log_config, apply_log_config_result};

// 纯逻辑下沉到 hm-domain（WP-2C W1 / P1-2），旧路径不变。
pub use hm_domain::log_config_text::{
    clip_log_config_error, decode_log_config, edit_log_config_text, encode_log_config,
    hs_logs_silent, log_config_path, log_config_restart_pending, required_log_config_text,
    ConfigEncoding, HsLaunch, LogConfigWrite, SessionLogs, HS_LOGS_SILENT_GRACE_MS,
    LOG_CONFIG_NO_LOCALAPPDATA,
};

/// 读改写一遍（TS `ensureLogConfig`）。
///
/// 读字节（EIO / EACCES / EBUSY 等有限重试，TS `readTextFileWithRetry`）→ 按编码解码
/// （[`decode_log_config`]）→ 行内修正 → 按原编码写回（B1-12）。
///
/// # Errors
///
/// 读取失败（非「文件不存在」）直接返回 `Err`（L-05）：绝不能把读不到当空文件，
/// 否则用户原有的 `[Zone]` `[FullScreenFX]` 等 section 会被「补齐」成只剩我们要的四个。
pub fn ensure_log_config(local_app_data: &str) -> std::io::Result<(String, bool)> {
    let file = log_config_path(local_app_data);
    let (text, encoding) = match hm_data::fs::read_bytes_with_retry(std::path::Path::new(&file)) {
        Ok(bytes) => decode_log_config(&bytes),
        // ENOENT = 首次生成；其它错误（EACCES / EIO / EISDIR）必须中止
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (String::new(), ConfigEncoding::Utf8 { bom: false })
        }
        Err(e) => return Err(e),
    };
    let (edited, changed) = edit_log_config_text(&text);
    if changed {
        hm_data::fs::write_file_atomic(
            std::path::Path::new(&file),
            &encode_log_config(&edited, encoding),
            hm_data::fs::AtomicWriteOptions::fast(),
        )
        .map_err(hm_data::fs::FsError::into_io)?;
    }
    Ok((file, changed))
}

/// 一次 `log.config` 自检的 IO 结论（C1-06）：[`run_hs_log_config`] 在 `Ctx` 锁**外**跑出，
/// 再由 [`apply_hs_log_config`] 落进 [`Ctx`](crate::context::Ctx)（纯内存）。旧入口在 `Ctx` 锁内读改写炉石的配置文件。
#[derive(Debug)]
pub enum HsLogConfigRun {
    /// `--smoke`：冒烟不该改用户的炉石配置
    Skipped,
    /// 读不到 `%LOCALAPPDATA%`（非 Windows 开发宿主必然走这条）
    NoLocalAppData,
    /// 读改写的结论（`(路径, 是否真的改写了)`）
    Done(std::io::Result<(String, bool)>),
}

/// 启动期、`recheck-log-config` 与「炉石刚退出」共用的那条路径的 IO 一半
/// （TS `bootEnv.ensureHsLogConfig`）。**做文件 IO：在 `Ctx` 锁外调**（C1-06）。
#[must_use]
pub fn run_hs_log_config(smoke: bool) -> HsLogConfigRun {
    if smoke {
        return HsLogConfigRun::Skipped;
    }
    let Some(local) = local_app_data() else {
        return HsLogConfigRun::NoLocalAppData;
    };
    HsLogConfigRun::Done(ensure_log_config(&local))
}

/// `%LOCALAPPDATA%`；读不到（非 Windows 开发宿主）为 `None`。
#[must_use]
pub fn local_app_data() -> Option<String> {
    std::env::var("LOCALAPPDATA").ok().filter(|s| !s.is_empty())
}

/// 按日志根目录探测最新会话目录里的两份日志（进程探测那一拍调，锁外做）。
#[must_use]
pub fn probe_session_logs(logs_dir: &str) -> SessionLogs {
    let root = std::path::Path::new(logs_dir);
    if logs_dir.trim().is_empty() || !root.is_dir() {
        return SessionLogs::NoLogsDir;
    }
    match crate::watcher::find_newest_session_dir(root) {
        None => SessionLogs::NoSession,
        Some(dir) => SessionLogs::Session {
            power: dir.join("Power.log").is_file(),
            loading: dir.join("LoadingScreen.log").is_file(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        decode_log_config, edit_log_config_text, encode_log_config, ensure_log_config,
        log_config_path, ConfigEncoding,
    };

    /// 在临时目录里摆一份 `log.config`（路径拼法同生产：`<LOCALAPPDATA>\Blizzard\Hearthstone\log.config`）。
    fn staged(bytes: &[u8]) -> (tempfile::TempDir, String, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("临时目录");
        let local = dir.path().join("local").to_string_lossy().into_owned();
        let file = std::path::PathBuf::from(log_config_path(&local));
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).expect("建目录");
        }
        std::fs::write(&file, bytes).expect("写 log.config");
        (dir, local, file)
    }

    /// B1-12 ②：带 BOM 的文件首个 section 头也要认出来（JS `trim()` 剥 U+FEFF），
    /// 不得在文件尾再追加一份 `[Power]`。
    #[test]
    fn bom_prefixed_section_header_is_recognised() {
        let src = "\u{feff}[Power]\nLogLevel=1\nFilePrinting=true\nConsolePrinting=false\nScreenPrinting=false\nVerbose=true\n";
        let (out, _) = edit_log_config_text(src);
        assert_eq!(out.matches("[Power]").count(), 1, "{out}");
        // 读写一圈：BOM 原样保留、仍只有一份
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(src.trim_start_matches('\u{feff}').as_bytes());
        let (_tmp, local, file) = staged(&bytes);
        let (_, changed) = ensure_log_config(&local).expect("修正");
        assert!(changed, "缺另外三段");
        let written = std::fs::read(&file).expect("读回");
        assert!(written.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM 保留");
        let text = String::from_utf8(written[3..].to_vec()).expect("UTF-8");
        assert_eq!(text.matches("[Power]").count(), 1);
        assert!(text.contains("[Arena]"));
    }

    /// B1-12 ①：记事本 ANSI（GBK）写的中文注释——旧实现 `read_to_string` 直接报错、
    /// 永远「日志配置失败」。现在照补四段，注释字节一个不动。
    #[test]
    fn ansi_file_with_gbk_comment_is_fixed_and_preserved() {
        // 「# 炉石日志」的 GBK 编码
        let comment: &[u8] = &[b'#', b' ', 0xC2, 0xAF, 0xCA, 0xAF, 0xC8, 0xD5, 0xD6, 0xBE];
        let mut bytes = comment.to_vec();
        bytes.extend_from_slice(b"\r\n[Power]\r\nLogLevel=0\r\n");
        let (_tmp, local, file) = staged(&bytes);
        let (_, changed) = ensure_log_config(&local).expect("非 UTF-8 也要能修");
        assert!(changed);
        let written = std::fs::read(&file).expect("读回");
        assert!(written.starts_with(comment), "GBK 注释原样保留");
        let (text, enc) = decode_log_config(&written);
        assert_eq!(enc, ConfigEncoding::Bytes);
        assert!(text.contains("\r\nLogLevel=1\r\n"), "{text:?}");
        for s in ["[Power]", "[Decks]", "[LoadingScreen]", "[Arena]"] {
            assert_eq!(text.matches(s).count(), 1, "{s}");
        }
    }

    /// B1-12：记事本「Unicode」（UTF-16LE + BOM）读得懂，并按原编码写回。
    #[test]
    fn utf16_file_round_trips_in_its_own_encoding() {
        let src = "[Power]\r\nLogLevel=1\r\n";
        let bytes = encode_log_config(src, ConfigEncoding::Utf16Le);
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        assert_eq!(
            decode_log_config(&bytes),
            (src.to_string(), ConfigEncoding::Utf16Le)
        );
        let be = encode_log_config(src, ConfigEncoding::Utf16Be);
        assert_eq!(decode_log_config(&be).0, src);
        let (_tmp, local, file) = staged(&bytes);
        let (_, changed) = ensure_log_config(&local).expect("修正");
        assert!(changed);
        let (text, enc) = decode_log_config(&std::fs::read(&file).expect("读回"));
        assert_eq!(enc, ConfigEncoding::Utf16Le);
        assert!(text.contains("[LoadingScreen]"));
    }
}
