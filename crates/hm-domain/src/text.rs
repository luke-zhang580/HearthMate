//! 小型纯文本工具函数（WP-2C W2 / P2-1）。
//!
//! - `decode_file_url` 及其私有判据 `has_windows_drive_prefix`：自 hm-app `skin_presets.rs` 下沉（皮肤预设、
//!   IPC 校验与皮肤底图设置的 `file://` 形状关共用）；
//! - `url_userinfo_at` 及其两个私有判据：自 hm-app `logging.rs` 下沉（写入剥离、诊断包打码、日志脱敏
//!   三道共用）；
//! - HTTP 覆盖页 token 的纯判据 `TOKEN_HEX_LEN`、`token_is_well_formed`、
//!   `http_overlay_token_needs_persist`：自 hm-app `integrations/http_overlay.rs` 下沉（W3 / P3-4，
//!   让 L1 的 `secrets` 不再引用 `integrations`）；要随机数的生成 / 归一进 hm-app `secrets.rs`。
//!
//! 原处改 `pub use`，`crate::skin_presets::…` / `crate::logging::…` / `crate::integrations::http_overlay::…`
//! 路径不变。`log_config.rs` 剩下的函数都碰环境变量或文件（纯文本部分 W1 已进 `log_config_text`），
//! 这里没有要搬的。

use std::path::PathBuf;

/// `C:/…` 形式的盘符前缀。
#[must_use]
fn has_windows_drive_prefix(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\')
}

/// 本机 `file://` URL → 绝对路径（E1-08 的形状关）。**不碰文件系统。**
///
/// 收：`file:///C:/…`、Unix 的 `file:///abs/…`。拒：主机形式（`file://host/…`，UNC；少一个斜杠的
/// `file://C:/…` 同样落在这里）、解码后以 `//` / `\\` 开头的
/// （`file:////host`、`%2F%2F`、`\\?\` 设备路径——对它们调 `exists()` 就会发起 SMB，外泄 NTLM 哈希）、
/// 非法百分号序列（按 `decodeURIComponent` 口径，`%+F` 这类带符号的写法也不算）、解码后含 NUL 的、
/// 解码后有整段 `..` 的（按本平台路径段判，Windows 上反斜杠也是分隔符；名字里带 `..` 的照收）、
/// 本平台上不是绝对路径的。
#[must_use]
pub fn decode_file_url(url: &str) -> Option<PathBuf> {
    let raw = url.strip_prefix("file://")?;
    if !raw.starts_with('/') {
        return None;
    }
    let text = hm_core::jsfmt::percent_decode(raw)?;
    if text.contains('\0') || text.replace('\\', "/").starts_with("//") {
        return None;
    }
    // Windows 上 `file:///C:/…` 解出来是 `/C:/…`，得去掉前导斜杠；别的平台原样保留
    let text = if cfg!(windows) && has_windows_drive_prefix(&text[1..]) {
        &text[1..]
    } else {
        text.as_str()
    };
    let path = PathBuf::from(text);
    let traversal = path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir));
    (path.is_absolute() && !traversal).then_some(path)
}

/// URL 里 userinfo 结尾那个 `@` 的字节下标（E1-09 / IR-D-18）；没有 userinfo 返回 `None`。
///
/// `auth` 是 `://` 之后（或无 scheme 时整串开头）的下标，`limit` 是这个 URL 记号的边界
/// （设置值取第一个空白，日志取 hm-app `logging::is_url_token_byte` 的截止处）。下面的 authority 指记号里
/// 第一个 `/`、`?`、`#` 之前的部分，「锚点」指记号内最后一个其后紧跟带显式端口的 `host:port`
/// 的 `@`（`…@h:1`、`…@[::1]:4455/…`）。三级判据（写入剥离、诊断包打码、日志脱敏三道共用）：
///
/// 1. authority 里有 `@` → 取其中最后一个（E1-09 原口径）。例外（IR-D-18-r1）：authority 里
///    `@` 之后不是 `host:port`、而锚点在 authority 之后——密码里的 `@` 出现在 `/?#` 之前
///    （`bob:p@ss#x@h:1`），延伸到锚点。authority 里已是完整的 `host:port` 时不延伸
///    （`u:pw@host:8080/a@b:1` 的路径里的 `@` 不是 userinfo）。
/// 2. authority 里没有 `@`、但它不可能是主机：用户名为空（`:p#ss@h:1`），或冒号后不是纯数字
///    端口（`bob:p#ss@h:1`）——密码里含 `/?#`（IR-D-18）。取锚点；没有锚点取记号内最后一个 `@`。
/// 3. authority 形如 `host:port` 或 `host` → 与 `host:8080/path?a=b@c`、`https://host/p@th` 同形，
///    只有存在锚点才算 userinfo（纯数字密码 `bob:1234/x@h:1`、只有用户名的 `tok#en@h:1`，
///    IR-D-18-r1）。`[` 开头的 IPv6 字面量主机不延伸（`[::1]:4455/x@y`）。
///
/// 取锚点而不是「最后一个 `@`」：userinfo 之后的路径 / 查询里还有 `@` 时（`bob:p/ss@h:1/p?q=a@b`），
/// 旧口径把查询里的 `a` 也算进密码、写入剥离把代理主机改成 `b`。
///
/// 有意放过的残留：第 3 级里没有锚点的形态，如 `http://bob:1234/x@h`（纯数字密码）、
/// `http://tok/en@h`（只有用户名）。它们与 E1-09 的保留用例 `http://proxy.lan:8080/path?a=b@c`、
/// `https://host/p@th` 逐字节同形（`名字:数字/…@名字`、`名字/…@名字`），只看记号本身的判据分不开；
/// 代理 / OBS 地址几乎都带端口，判据以「`@` 之后有没有显式端口」为界。
#[must_use]
pub fn url_userinfo_at(text: &str, auth: usize, limit: usize) -> Option<usize> {
    let token = text.get(auth..limit)?;
    let last_at = token.rfind('@')?;
    let authority_end = token.find(['/', '?', '#']).unwrap_or(token.len());
    let authority = &token[..authority_end];
    let anchor = token
        .rmatch_indices('@')
        .map(|(i, _)| i)
        .find(|&i| starts_with_host_port(&token[i + 1..]));
    if let Some(at) = authority.rfind('@') {
        let end = match anchor {
            Some(a) if a > at && !starts_with_host_port(&authority[at + 1..]) => a,
            _ => at,
        };
        return Some(auth + end);
    }
    if authority.starts_with('[') {
        return None; // IPv6 字面量主机：`@` 在路径 / 查询里
    }
    match authority.split_once(':') {
        Some((user, port))
            if user.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(auth + anchor.unwrap_or(last_at))
        }
        _ => anchor.map(|a| auth + a),
    }
}

/// `s` 是否以带显式端口的 `host:port` 开头（IR-D-18-r1）：主机名（或 `[IPv6]`）、冒号、1–5 位
/// 数字，其后是结尾、非主机名字节（`/`、`?`、`#`、`,`、`)` 等），或句末的一个 `.`。
fn starts_with_host_port(s: &str) -> bool {
    let b = s.as_bytes();
    let host_len = if b.first() == Some(&b'[') {
        match b.iter().position(|&c| c == b']') {
            Some(i) => i + 1,
            None => return false,
        }
    } else {
        b.iter().take_while(|&&c| is_host_byte(c)).count()
    };
    if host_len == 0 || b.get(host_len) != Some(&b':') {
        return false;
    }
    let port = &b[host_len + 1..];
    let digits = port.iter().take_while(|c| c.is_ascii_digit()).count();
    if !(1..=5).contains(&digits) {
        return false;
    }
    match &port[digits..] {
        [] => true,
        [b'.', rest @ ..] => rest.first().is_none_or(|&c| !is_host_byte(c)),
        [c, ..] => !is_host_byte(*c),
    }
}

/// 主机名里可能出现的字节：字母数字、`-._~`、百分号编码，以及国际化域名的非 ASCII 字节。
fn is_host_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'%') || b >= 0x80
}

/// HTTP 覆盖页 token 的十六进制长度（16 字节随机数）。
pub const TOKEN_HEX_LEN: usize = 32;

/// HTTP 覆盖页 token 合法形状：32 位十六进制（大小写不限）。
#[must_use]
pub fn token_is_well_formed(token: &str) -> bool {
    token.len() == TOKEN_HEX_LEN && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 磁盘上的 token 与内存不一致才重写，避免每次 sync 都打盘
/// （`httpOverlay.ts:78 httpOverlayTokenNeedsPersist`）。
#[must_use]
pub fn http_overlay_token_needs_persist(has_store: bool, persisted: &str, current: &str) -> bool {
    has_store && persisted != current
}

#[cfg(test)]
mod tests {
    use super::decode_file_url;

    /// `file://C:/…`（少一个斜杠，盘符落在主机位）与别的主机形式一样不收；`file:///C:/…` 照常解出盘符路径。
    #[test]
    fn two_slash_drive_url_is_rejected() {
        assert_eq!(decode_file_url("file://C:/x.png"), None);
        assert_eq!(decode_file_url("file://c:/u/skins/current/a.png"), None);
        let ok = decode_file_url("file:///C:/x.png").expect("三斜杠盘符路径");
        #[cfg(windows)]
        assert_eq!(ok, std::path::PathBuf::from("C:/x.png"));
        #[cfg(not(windows))]
        assert_eq!(ok, std::path::PathBuf::from("/C:/x.png"));
    }

    /// 皮肤底图设置、IPC 校验与皮肤预设共用这道形状关：带符号的「十六进制」（`%+F`）与解码出的 NUL 都不收；
    /// `%2B` 照常解成 `+`。
    #[test]
    fn signed_hex_and_nul_are_rejected() {
        for bad in [
            "file:///C:/u/skins/current/a%+Fb.png",
            "file:///C:/u/skins/current/a%00.png",
        ] {
            assert_eq!(decode_file_url(bad), None, "{bad}");
        }
        let plus = decode_file_url("file:///C:/u/skins/current/a%2Bb.png").expect("合法转义");
        assert!(
            plus.to_string_lossy().ends_with("current/a+b.png"),
            "{plus:?}"
        );
    }

    /// 穿越只认解码后的整段 `..`（含 `%2e%2e`；Windows 上反斜杠也是分隔符）；名字里带 `..` 的照常收。
    #[test]
    fn only_whole_segment_dot_dot_is_traversal() {
        assert!(decode_file_url("file:///C:/Users/john..doe/skins/current/a.png").is_some());
        assert_eq!(
            decode_file_url("file:///C:/Users/u/skins/current/%2e%2e/secret.png"),
            None
        );
        assert_eq!(
            decode_file_url("file:///C:/Users/u/skins/current/../secret.png"),
            None
        );
        #[cfg(windows)]
        assert_eq!(
            decode_file_url("file:///C:/Users/u/skins/current/..%5Csecret.png"),
            None
        );
    }
}
