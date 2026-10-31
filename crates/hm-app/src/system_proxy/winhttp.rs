//! WinHTTP 边界（IR2-D-02，`cfg(all(windows, feature = "reqwest-net"))`）：读当前用户的 IE 代理设置、按 PAC / WPAD 为一个地址解析代理。
//!
//! 只做 FFI 与内存搬运；怎么用答复（挑哪一项、绕过、优先级、回落）全在
//! [`hm_data::net::system_proxy`] 的纯函数里。调用都是同步的，只在解析线程（`hm-proxy-resolve`）里跑。
//!
//! 按官方与 Chromium `ProxyResolverWinHttp` 的做法：
//! - 会话用 `WINHTTP_ACCESS_TYPE_NO_PROXY` 打开、从不发请求，只喂 `WinHttpGetProxyForUrl`；超时 10/10/5/5 s
//!   （进程外解析按四项之和等 RPC 应答，也管 PAC 下载）；
//! - 先 `fAutoLogonIfChallenged = FALSE` 解析，遇到 `ERROR_WINHTTP_LOGIN_FAILURE`（下载脚本要认证）再带上
//!   当前登录凭据重试（MSDN `WINHTTP_AUTOPROXY_OPTIONS` 的推荐顺序：进程外解析时性能好）；
//! - `ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR`（系统自动代理服务出错）：重开会话，改在进程内再解析一次；
//! - WinHTTP 分配的串（`lpszProxy` 等）复制后立即 `GlobalFree`。

use core::ffi::c_void;
use std::ptr;

use hm_data::net::system_proxy::{AutoProxyAnswer, AutoProxySource, IeProxyConfig};
use windows_sys::Win32::Foundation::{GetLastError, GlobalFree};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrl, WinHttpOpen,
    WinHttpSetTimeouts, ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR, ERROR_WINHTTP_INVALID_URL,
    ERROR_WINHTTP_LOGIN_FAILURE, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTOPROXY_AUTO_DETECT,
    WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS, WINHTTP_AUTOPROXY_RUN_INPROCESS,
    WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A,
    WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_PROXY_INFO,
};

use super::resolver::{AutoProxyBackend, AutoProxyFailure};

/// UTF-16 + 结尾 NUL；含 NUL 的串不交给 WinHTTP（会被截成另一个地址）。
fn wide(s: &str) -> Option<Vec<u16>> {
    if s.contains('\0') {
        return None;
    }
    Some(s.encode_utf16().chain(std::iter::once(0)).collect())
}

/// 取走 WinHTTP 分配的宽字符串：复制成 `String` 后 `GlobalFree`。空指针 → `None`。
///
/// # Safety
/// `p` 为空，或是 WinHTTP 刚用 `GlobalAlloc` 分配、以 NUL 结尾、尚未释放且此后不再使用的串。
unsafe fn take_global_wide(p: *mut u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let mut len = 0_usize;
    // SAFETY: 调用方保证 `p` 指向以 NUL 结尾的 UTF-16 串；逐个码元读到 NUL 为止，不越过结尾。
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `[p, p + len)` 上面刚逐个读过，都在同一块分配内，且期间没有写者。
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) });
    // SAFETY: `p` 是 WinHTTP 用 GlobalAlloc 分配的（文档要求调用方 GlobalFree），只释放这一次；
    // 内容已复制进 `text`，释放后不再使用 `p`。
    unsafe { GlobalFree(p.cast::<c_void>()) };
    Some(text)
}

/// 当前用户的 IE / WinINet 代理设置（「设置 → 网络 → 代理」同一份）。API 失败（一项设置都没有时返回
/// `ERROR_FILE_NOT_FOUND`）→ `None`。
pub(crate) fn read_ie_proxy_config() -> Option<IeProxyConfig> {
    let mut raw = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: `raw` 是本栈帧上零初始化的结构体，API 只写它的四个字段；成功时三个串由 API 用 GlobalAlloc
    // 分配，下面各取走并释放一次；失败时不分配、字段保持为空。
    let ok = unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut raw) };
    if ok == 0 {
        return None;
    }
    // SAFETY: 成功返回的三个指针要么为空、要么是 API 刚分配的 NUL 结尾串，各取走一次、之后不再使用。
    let (auto_config_url, proxy, proxy_bypass) = unsafe {
        (
            take_global_wide(raw.lpszAutoConfigUrl),
            take_global_wide(raw.lpszProxy),
            take_global_wide(raw.lpszProxyBypass),
        )
    };
    Some(IeProxyConfig {
        auto_detect: raw.fAutoDetect != 0,
        auto_config_url,
        proxy,
        proxy_bypass,
    })
}

/// 只喂 `WinHttpGetProxyForUrl` 的 WinHTTP 会话句柄；析构时关闭。
#[derive(Debug)]
struct Session(*mut c_void);

impl Session {
    /// 打开会话；失败返回 `GetLastError`。
    fn open() -> Result<Self, u32> {
        // SAFETY: 入参全部按值传入或为空指针（不给 UA、不设代理名 / 绕过表、同步模式），不涉及调用方内存；
        // 失败返回空句柄。
        let handle = unsafe {
            WinHttpOpen(
                ptr::null(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if handle.is_null() {
            // SAFETY: GetLastError 无前置条件；紧跟在失败的 WinHttpOpen 之后读取。
            return Err(unsafe { GetLastError() });
        }
        // 与 Chromium 同值：这个会话从不建连，超时只作用于 PAC 下载与进程外解析的 RPC 等待（四项之和）。
        // 设置失败不影响解析（按 WinHTTP 缺省超时），不必处理返回值。
        // SAFETY: `handle` 是上面判过非空、尚未关闭的会话句柄；其余参数按值传入。
        unsafe { WinHttpSetTimeouts(handle, 10_000, 10_000, 5_000, 5_000) };
        Ok(Self(handle))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: 句柄由 `Session::open` 取得、非空，只在这里关闭一次，之后不再使用。
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// WinHTTP 自动代理后端：会话懒打开，出服务错误时重开。只在解析线程里构造与使用。
#[derive(Debug, Default)]
pub(crate) struct WinHttpBackend {
    session: Option<Session>,
}

impl AutoProxyBackend for WinHttpBackend {
    fn resolve(
        &mut self,
        source: &AutoProxySource,
        query_url: &str,
    ) -> Result<AutoProxyAnswer, AutoProxyFailure> {
        match self.get_proxy(source, query_url, 0) {
            Err(AutoProxyFailure { code }) if code == ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR => {
                // 进程外自动代理服务出错：重开会话、改在进程内再解析一次（Chromium 同样重开会话）
                self.session = None;
                self.get_proxy(source, query_url, WINHTTP_AUTOPROXY_RUN_INPROCESS)
            }
            other => other,
        }
    }
}

impl WinHttpBackend {
    fn get_proxy(
        &mut self,
        source: &AutoProxySource,
        query_url: &str,
        extra_flags: u32,
    ) -> Result<AutoProxyAnswer, AutoProxyFailure> {
        let invalid = AutoProxyFailure {
            code: ERROR_WINHTTP_INVALID_URL,
        };
        let url_w = wide(query_url).ok_or(invalid)?;
        let pac_w = match source {
            AutoProxySource::Pac(url) => Some(wide(url).ok_or(invalid)?),
            AutoProxySource::Wpad => None,
        };
        if self.session.is_none() {
            self.session = Some(Session::open().map_err(|code| AutoProxyFailure { code })?);
        }
        let Some(session) = self.session.as_ref() else {
            return Err(invalid);
        };

        let mut options = WINHTTP_AUTOPROXY_OPTIONS::default();
        match &pac_w {
            Some(pac) => {
                options.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL | extra_flags;
                options.lpszAutoConfigUrl = pac.as_ptr();
            }
            None => {
                options.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT | extra_flags;
                options.dwAutoDetectFlags =
                    WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
            }
        }
        // 先不带凭据；下载脚本要认证时再带上当前登录凭据重试（MSDN 推荐顺序）
        options.fAutoLogonIfChallenged = 0;
        let mut info = WINHTTP_PROXY_INFO::default();
        let mut result = get_proxy_for_url(session, &url_w, &mut options, &mut info);
        if result == Err(ERROR_WINHTTP_LOGIN_FAILURE) {
            options.fAutoLogonIfChallenged = 1;
            info = WINHTTP_PROXY_INFO::default();
            result = get_proxy_for_url(session, &url_w, &mut options, &mut info);
        }
        result.map_err(|code| AutoProxyFailure { code })?;
        // SAFETY: 成功返回时 lpszProxy / lpszProxyBypass 要么为空、要么是 WinHTTP 用 GlobalAlloc 分配的
        // NUL 结尾串，各取走一次、之后不再使用 `info` 里的指针。
        let (proxy, bypass) = unsafe {
            (
                take_global_wide(info.lpszProxy),
                take_global_wide(info.lpszProxyBypass),
            )
        };
        Ok(AutoProxyAnswer {
            direct: info.dwAccessType == WINHTTP_ACCESS_TYPE_NO_PROXY,
            proxy,
            bypass,
        })
    }
}

/// 调一次 `WinHttpGetProxyForUrl`；失败返回 `GetLastError`。
fn get_proxy_for_url(
    session: &Session,
    url: &[u16],
    options: &mut WINHTTP_AUTOPROXY_OPTIONS,
    info: &mut WINHTTP_PROXY_INFO,
) -> Result<(), u32> {
    // SAFETY: `session.0` 是打开着的会话句柄（`Session` 存活期间不会关闭）；`url` 以 NUL 结尾、调用期间存活；
    // `options.lpszAutoConfigUrl` 为空或指向调用方持有、调用期间存活的 NUL 结尾串；`info` 是可写的零初始化
    // 结构体，成功时 API 往里写 GlobalAlloc 的串、由调用方释放。同步调用，返回后 API 不再持有任何指针。
    let ok = unsafe { WinHttpGetProxyForUrl(session.0, url.as_ptr(), options, info) };
    if ok != 0 {
        return Ok(());
    }
    // SAFETY: GetLastError 无前置条件；紧跟在失败的调用之后读取，中间没有其它 Win32 调用。
    Err(unsafe { GetLastError() })
}

#[cfg(test)]
mod tests {
    /// hm-data 里抄的错误码（纯函数按数值给日志说明）与 windows-sys 常量逐个一致。
    #[test]
    fn winhttp_error_codes_match_windows_sys() {
        use hm_data::net::system_proxy as sp;
        use windows_sys::Win32::Networking::WinHttp as wh;
        let pairs = [
            (sp::WINHTTP_ERROR_TIMEOUT, wh::ERROR_WINHTTP_TIMEOUT),
            (sp::WINHTTP_ERROR_INVALID_URL, wh::ERROR_WINHTTP_INVALID_URL),
            (
                sp::WINHTTP_ERROR_UNRECOGNIZED_SCHEME,
                wh::ERROR_WINHTTP_UNRECOGNIZED_SCHEME,
            ),
            (
                sp::WINHTTP_ERROR_LOGIN_FAILURE,
                wh::ERROR_WINHTTP_LOGIN_FAILURE,
            ),
            (
                sp::WINHTTP_ERROR_BAD_AUTO_PROXY_SCRIPT,
                wh::ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT,
            ),
            (
                sp::WINHTTP_ERROR_UNABLE_TO_DOWNLOAD_SCRIPT,
                wh::ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT,
            ),
            (
                sp::WINHTTP_ERROR_AUTO_PROXY_SERVICE_ERROR,
                wh::ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR,
            ),
            (
                sp::WINHTTP_ERROR_AUTODETECTION_FAILED,
                wh::ERROR_WINHTTP_AUTODETECTION_FAILED,
            ),
        ];
        for (ours, theirs) in pairs {
            assert_eq!(ours, theirs);
        }
    }

    #[test]
    fn wide_strings_are_nul_terminated_and_reject_inner_nul() {
        assert_eq!(
            super::wide("ab"),
            Some(vec![u16::from(b'a'), u16::from(b'b'), 0])
        );
        assert_eq!(super::wide("a\0b"), None);
    }
}
