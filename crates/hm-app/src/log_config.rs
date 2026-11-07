//! `log.config` 自检与最小行内修正（`archive/electron-ts:src/main/hs/logConfig.ts` 的 Rust 对位）。
//!
//! 确保 `%LOCALAPPDATA%\Blizzard\Hearthstone\log.config` 打开了我们需要的四个日志开关。
//! 该文件被修改后需要**重启炉石客户端**才会生效；炉石退出时又会重写它，
//! 所以「改过 → 提示重启」的结论要能重算（通道 `recheck-log-config`）。
//!
//! 日志大小上限不在这里：游戏只从安装目录的 `client.config` 读它（[`ensure_client_config`]）。安装目录还不知道时
//! 不写，知道了（或换了）再写；写不进去不提权，记日志、状态页报一行。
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

// `apply_hs_log_config` / `apply_log_config_result`（锁内落账，要 `Ctx`）在 `crate::context`（WP-2C B7）；
// W3 / P3-2b 起旧路径垫片已删，调用方一律直引 context。

// 纯逻辑下沉到 hm-domain（WP-2C W1 / P1-2），旧路径不变。
pub use hm_domain::log_config_text::{
    clip_log_config_error, decode_log_config, edit_log_config_text, encode_log_config,
    hs_logs_silent, log_config_path, log_config_restart_pending, required_log_config_text,
    ConfigEncoding, HsLaunch, LogConfigWrite, SessionLogs, HS_LOGS_SILENT_GRACE_MS,
    LOG_CONFIG_NO_LOCALAPPDATA,
};

use hm_domain::log_config_text::{edit_client_config_text, remove_legacy_log_section};

/// 读改写一遍（TS `ensureLogConfig`）。
///
/// 读字节（EIO / EACCES / EBUSY 等有限重试，TS `readTextFileWithRetry`）→ 按编码解码
/// （[`decode_log_config`]）→ 删掉出自本程序的 `[Log]` 节（[`remove_legacy_log_section`]）→ 行内修正 →
/// 按原编码写回（B1-12）。
///
/// 返回 `(路径, 四个日志开关是否有改动)`。只删 `[Log]` 节也写盘，但不算改动：炉石不读那一节，不必为它重启。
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
    let (cleaned, removed) = remove_legacy_log_section(&text);
    let (edited, changed) = edit_log_config_text(&cleaned);
    if changed || removed {
        hm_data::fs::write_file_atomic(
            std::path::Path::new(&file),
            &encode_log_config(&edited, encoding),
            hm_data::fs::AtomicWriteOptions::fast(),
        )
        .map_err(hm_data::fs::FsError::into_io)?;
    }
    Ok((file, changed))
}

/// 炉石安装目录下放日志大小上限的那份配置。
const CLIENT_CONFIG_FILE: &str = "client.config";

/// 读改写安装目录的 `client.config`：`[Log]` 节的 `FileSizeLimit.Int` 设成 `-1`（[`edit_client_config_text`]）。
///
/// 读字节（有限重试）→ 按编码解码 → 行内修正 → 已是 `-1` 不写盘，否则按原编码原子写回；文件不存在就新建。
/// 返回 `(路径, 是否真的改写了)`。
///
/// 不提权：只读文件不去掉只读属性、目录没有写权限就失败，交给调用方记日志、在状态页报一行。
///
/// # Errors
///
/// 安装目录不在（不替它建目录）、读失败（非「文件不存在」：读不到不能当空文件覆盖用户原有的配置）、
/// 文件是只读的或写失败。错误文本带动作与路径。
pub fn ensure_client_config(install_dir: &str) -> std::io::Result<(String, bool)> {
    use std::io::{Error, ErrorKind};
    let dir = std::path::Path::new(install_dir);
    let file = dir.join(CLIENT_CONFIG_FILE);
    let shown = file.to_string_lossy().into_owned();
    if !dir.is_dir() {
        return Err(Error::new(
            ErrorKind::NotFound,
            format!("安装目录 {install_dir} 不存在"),
        ));
    }
    let (text, encoding) = match hm_data::fs::read_bytes_with_retry(&file) {
        Ok(bytes) => decode_log_config(&bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            (String::new(), ConfigEncoding::Utf8 { bom: false })
        }
        Err(e) => return Err(Error::new(e.kind(), format!("read {shown} 失败：{e}"))),
    };
    let (edited, changed) = edit_client_config_text(&text);
    if !changed {
        return Ok((shown, false));
    }
    // 原子写是「临时文件 + 改名」：不先看只读属性，改名可能直接盖掉用户设成只读的文件
    if std::fs::metadata(&file).is_ok_and(|m| m.permissions().readonly()) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!("{shown} 是只读文件"),
        ));
    }
    hm_data::fs::write_file_atomic(
        &file,
        &encode_log_config(&edited, encoding),
        hm_data::fs::AtomicWriteOptions::fast(),
    )
    .map_err(|e| {
        let message = e.to_string();
        Error::new(e.into_io().kind(), message)
    })?;
    Ok((shown, true))
}

/// 一次安装目录 `client.config` 读改写的 IO 结论：[`run_client_config`] 在 `Ctx` 锁外跑出，
/// 再由 [`apply_client_config`](crate::context::apply_client_config) 落进 `ShellState`（纯内存）。
#[derive(Debug)]
pub enum ClientConfigRun {
    /// `--smoke`：冒烟不该改用户的炉石配置
    Skipped,
    /// 还不知道安装目录：不写、不报错，等知道了再写
    NoInstallDir,
    /// 对这个安装目录做了一遍读改写（结论同 [`ensure_client_config`]）
    Done {
        install_dir: String,
        result: std::io::Result<(String, bool)>,
    },
}

/// 安装目录 `client.config` 的那一半 IO（进程探测一拍、`recheck-log-config` 调）；结论记日志。
/// **做文件 IO：在 `Ctx` 锁外调**。
#[must_use]
pub fn run_client_config(smoke: bool, install_dir: &str) -> ClientConfigRun {
    if smoke {
        return ClientConfigRun::Skipped;
    }
    if install_dir.trim().is_empty() {
        return ClientConfigRun::NoInstallDir;
    }
    let result = ensure_client_config(install_dir);
    match &result {
        Ok((path, true)) => {
            tracing::info!("[log-config] 已在 {path} 写入日志大小上限 FileSizeLimit.Int=-1");
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("[log-config] 写不进安装目录的 client.config（不提权）：{e}"),
    }
    ClientConfigRun::Done {
        install_dir: install_dir.to_string(),
        result,
    }
}

/// 一次 `log.config` 自检的 IO 结论（C1-06）：[`run_hs_log_config`] 在 `Ctx` 锁**外**跑出，
/// 再由 [`apply_hs_log_config`](crate::context::apply_hs_log_config) 落进 [`Ctx`](crate::context::ShellState)（纯内存）。旧入口在 `Ctx` 锁内读改写炉石的配置文件。
#[derive(Debug)]
pub enum HsLogConfigRun {
    /// `--smoke`：冒烟不该改用户的炉石配置
    Skipped,
    /// 读不到 `%LOCALAPPDATA%`（非 Windows 开发宿主必然走这条）
    NoLocalAppData,
    /// 读改写的结论（同 [`ensure_log_config`]：`(路径, 四个日志开关是否有改动)`）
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
    match crate::hs_path::find_newest_session_dir(root) {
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
        decode_log_config, edit_log_config_text, encode_log_config, ensure_client_config,
        ensure_log_config, log_config_path, required_log_config_text, run_client_config,
        ClientConfigRun, ConfigEncoding,
    };
    use crate::test_support::set_readonly;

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

    /// `log.config` 里出自本程序的 `[Log]` 节删掉（写盘），四个开关都对时不算改动——不挂「需要重启」；开关也不对时
    /// 照旧修正、算改动；用户自己的 `[Log]` 节原样保留、不写盘。
    #[test]
    fn legacy_log_section_is_removed_without_a_restart_prompt() {
        let fresh = required_log_config_text();
        let legacy = format!("{fresh}\r\n[Log]\r\nFileSizeLimit.Int=1048576\r\n");
        let (_tmp, local, file) = staged(legacy.as_bytes());
        assert!(
            !ensure_log_config(&local).expect("修正").1,
            "只删旧 [Log] 节：炉石不必重启"
        );
        assert_eq!(std::fs::read_to_string(&file).expect("读回"), fresh);
        let broken = legacy.replacen("LogLevel=1", "LogLevel=0", 1);
        let (_tmp, local, file) = staged(broken.as_bytes());
        assert!(
            ensure_log_config(&local).expect("修正").1,
            "开关改了：要重启"
        );
        assert_eq!(std::fs::read_to_string(&file).expect("读回"), fresh);
        let mine = format!("{fresh}\r\n[Log]\r\nFileSizeLimit.Int=-1\r\n");
        let (_tmp, local, file) = staged(mine.as_bytes());
        assert!(!ensure_log_config(&local).expect("修正").1);
        assert_eq!(std::fs::read_to_string(&file).expect("读回"), mine);
    }

    /// 临时目录里的安装目录 → 写出只有 `[Log]` 一节的 `client.config`；已是 `-1` 再跑不写盘（只读也照样成功）。
    #[test]
    fn client_config_is_written_into_the_install_dir() {
        let dir = tempfile::tempdir().expect("临时目录");
        let install = dir.path().to_string_lossy().into_owned();
        let file = dir.path().join("client.config");
        let (path, changed) = ensure_client_config(&install).expect("写入");
        assert!(changed);
        assert_eq!(std::path::PathBuf::from(path), file);
        assert_eq!(
            std::fs::read(&file).expect("读回"),
            b"[Log]\r\nFileSizeLimit.Int=-1\r\n"
        );
        set_readonly(&file, true);
        let again = ensure_client_config(&install);
        set_readonly(&file, false);
        assert!(!again.expect("已是 -1：不写盘").1);
    }

    /// 已有的 `client.config`：其余内容、编码（UTF-16）与行尾原样，只补 `[Log]` 那一节。
    #[test]
    fn client_config_keeps_existing_content_and_encoding() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("client.config");
        let src = "[Aurora]\r\nEnv.Override=1\r\n";
        std::fs::write(&file, encode_log_config(src, ConfigEncoding::Utf16Le)).expect("写");
        assert!(
            ensure_client_config(&dir.path().to_string_lossy())
                .expect("写入")
                .1
        );
        assert_eq!(
            decode_log_config(&std::fs::read(&file).expect("读回")),
            (
                format!("{src}\r\n[Log]\r\nFileSizeLimit.Int=-1\r\n"),
                ConfigEncoding::Utf16Le
            )
        );
    }

    /// 只读的 `client.config`：不提权、不去掉只读属性——报错（带路径），内容与只读属性都原样。
    #[test]
    fn read_only_client_config_is_reported_not_forced() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("client.config");
        std::fs::write(&file, b"[Log]\r\nFileSizeLimit.Int=10240\r\n").expect("写");
        set_readonly(&file, true);
        let result = ensure_client_config(&dir.path().to_string_lossy());
        let still_readonly = std::fs::metadata(&file)
            .expect("读属性")
            .permissions()
            .readonly();
        set_readonly(&file, false);
        let err = result.expect_err("只读要报错");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("client.config"), "{err}");
        assert!(still_readonly, "只读属性原样");
        assert_eq!(
            std::fs::read(&file).expect("读回"),
            b"[Log]\r\nFileSizeLimit.Int=10240\r\n"
        );
    }

    /// 被别的程序占着、不让改名覆盖的 `client.config`（同没有写权限的目录一样落在原子写那一步）：报错，原文件不动、
    /// 临时文件不留。
    #[cfg(windows)]
    #[test]
    fn client_config_held_by_another_program_is_reported() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("client.config");
        std::fs::write(&file, b"[Log]\r\nFileSizeLimit.Int=10240\r\n").expect("写");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&file)
            .expect("占住");
        let result = ensure_client_config(&dir.path().to_string_lossy());
        drop(held);
        let err = result.expect_err("写不进去要报错");
        assert!(err.to_string().contains("client.config"), "{err}");
        assert_eq!(
            std::fs::read(&file).expect("读回"),
            b"[Log]\r\nFileSizeLimit.Int=10240\r\n"
        );
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .expect("列目录")
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, ["client.config"], "临时文件不留");
    }

    /// 读不了的 `client.config`（这里是个同名目录）报错、不当空文件覆盖；安装目录不在时报错、不替它建目录。
    #[test]
    fn unreadable_client_config_or_missing_install_dir_fails() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir(dir.path().join("client.config")).expect("建同名目录");
        assert!(ensure_client_config(&dir.path().to_string_lossy()).is_err());
        let gone = dir.path().join("gone");
        let err = ensure_client_config(&gone.to_string_lossy()).expect_err("安装目录不在");
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert!(!gone.exists(), "不替它建目录");
    }

    /// 冒烟不碰炉石配置；还不知道安装目录时不写、不报错。
    #[test]
    fn client_config_run_skips_smoke_and_unknown_install_dir() {
        let dir = tempfile::tempdir().expect("临时目录");
        let install = dir.path().to_string_lossy().into_owned();
        assert!(matches!(
            run_client_config(true, &install),
            ClientConfigRun::Skipped
        ));
        assert!(matches!(
            run_client_config(false, "  "),
            ClientConfigRun::NoInstallDir
        ));
        assert!(!dir.path().join("client.config").exists());
        assert!(matches!(
            run_client_config(false, &install),
            ClientConfigRun::Done {
                result: Ok((_, true)),
                ..
            }
        ));
    }
}
