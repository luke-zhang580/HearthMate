//! Windows 分享图：在阻塞任务的同一线程内创建所有者、打开、写入、关闭剪贴板。
//!
//! arboard 3.6.1 使用 OpenClipboard(NULL)，本机独立复现 SetClipboardData 的 1418。
//! Win32 要求写入有窗口所有者；消息窗口不显示、不抢焦点，也不依赖主窗是否已经销毁。
//! PNG 与正高度 DIBV5 同时发布；编码在打开前完成，缩短系统剪贴板占用时间。

use std::{ptr::null_mut, thread, time::Duration};

use clipboard_win::{formats::CF_DIBV5, raw, Clipboard};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
};

#[derive(Debug, thiserror::Error)]
pub(super) enum Error {
    #[error("invalid RGBA image dimensions")]
    InvalidDimensions,
    #[error("{0}: {1}")]
    Win32(&'static str, #[source] std::io::Error),
}

fn win32(operation: &'static str, error: clipboard_win::ErrorCode) -> Error {
    Error::Win32(
        operation,
        std::io::Error::from_raw_os_error(error.raw_code()),
    )
}

pub(super) fn write(png: &[u8], rgba: &[u8], width: u32, height: u32) -> Result<(), Error> {
    let dib = dib_v5(rgba, width, height)?;
    let png_format = clipboard_win::register_format("PNG")
        .ok_or_else(|| Error::Win32("RegisterClipboardFormat", std::io::Error::last_os_error()))?;
    let owner = Owner::new()?;
    // 声明顺序保证先关剪贴板、再销毁本线程的消息窗口；没有 await 或跨线程移动。
    let _clipboard = open(owner.0)?;
    publish(png_format.get(), png, &dib)
}

fn publish(png_format: u32, png: &[u8], dib: &[u8]) -> Result<(), Error> {
    raw::empty().map_err(|e| win32("EmptyClipboard", e))?;
    // raw::set_without_clear 的 HGLOBAL 守卫只在成功后移交所有权，失败则释放；
    // Clipboard::drop 继续使用库内的匿名令牌保护来关闭剪贴板。
    raw::set_without_clear(png_format, png).map_err(|e| win32("SetClipboardData(PNG)", e))?;
    raw::set_without_clear(CF_DIBV5, dib).map_err(|e| win32("SetClipboardData(DIBV5)", e))
}

fn open(owner: HWND) -> Result<Clipboard, Error> {
    // 保持原 arboard 的占用等待上限：首次 + 5 次，每次间隔 5 ms；只重试打开。
    for attempt in 0..=5 {
        match Clipboard::new_for(owner) {
            Ok(clipboard) => return Ok(clipboard),
            Err(e) if attempt == 5 => return Err(win32("OpenClipboard", e)),
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    }
    unreachable!("最后一次打开失败已返回")
}

struct Owner(HWND);

impl Owner {
    fn new() -> Result<Self, Error> {
        // 系统预定义 STATIC 类。
        let class = [83_u16, 84, 65, 84, 73, 67, 0];
        // SAFETY: 两个字符串均以 NUL 结尾；使用系统类和 HWND_MESSAGE，无用户回调、
        // 实例数据或菜单；句柄只在当前线程使用，并由 Owner 在关闭剪贴板之后销毁。
        let handle = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if handle.is_null() {
            Err(Error::Win32(
                "CreateWindowExW",
                std::io::Error::last_os_error(),
            ))
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: 这是当前线程创建且独占持有的窗口，剪贴板守卫已经释放。
        unsafe { DestroyWindow(self.0) };
    }
}

fn dib_v5(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, Error> {
    let row = usize::try_from(width)
        .ok()
        .and_then(|w| w.checked_mul(4))
        .ok_or(Error::InvalidDimensions)?;
    let pixels = row
        .checked_mul(height as usize)
        .ok_or(Error::InvalidDimensions)?;
    if width == 0
        || height == 0
        || width > i32::MAX as u32
        || height > i32::MAX as u32
        || pixels != rgba.len()
        || pixels > u32::MAX as usize
    {
        return Err(Error::InvalidDimensions);
    }
    let size = 124_usize
        .checked_add(pixels)
        .ok_or(Error::InvalidDimensions)?;
    let mut dib = vec![0; size];
    // BITMAPV5HEADER 的固定小端线格式；不用把 Rust 结构的填充字节拷到系统内存。
    for (offset, value) in [
        (0, 124),
        (4, width),
        (8, height),
        (16, 3), // BI_BITFIELDS
        (20, pixels as u32),
        (40, 0x00ff_0000),
        (44, 0x0000_ff00),
        (48, 0x0000_00ff),
        (52, 0xff00_0000),
        (56, 0x7352_4742), // sRGB
        (108, 4),          // LCS_GM_IMAGES
    ] {
        dib[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32_u16.to_le_bytes());
    // 正高度：由下向上的 BGRA；保留 alpha，兼容不接受负高度 DIB 的粘贴目标。
    for (source, target) in rgba
        .chunks_exact(row)
        .rev()
        .zip(dib[124..].chunks_exact_mut(row))
    {
        for (rgba, bgra) in source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(target.as_chunks_mut::<4>().0)
        {
            bgra.copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        }
    }
    Ok(dib)
}

#[cfg(test)]
mod tests {
    use super::dib_v5;

    #[test]
    fn dib_header_and_bottom_up_bgra_preserve_transparency() {
        let dib = dib_v5(
            &[1, 2, 3, 255, 4, 5, 6, 128, 7, 8, 9, 0, 10, 11, 12, 64],
            2,
            2,
        )
        .unwrap();
        assert_eq!(dib.len(), 140);
        assert_eq!(
            &dib[..24],
            &[124, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 32, 0, 3, 0, 0, 0, 16, 0, 0, 0]
        );
        assert_eq!(
            &dib[40..60],
            &[0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255, 66, 71, 82, 115]
        );
        assert_eq!(&dib[108..112], &[4, 0, 0, 0]);
        assert!(dib[24..40]
            .iter()
            .chain(&dib[60..108])
            .chain(&dib[112..124])
            .all(|&v| v == 0));
        assert_eq!(
            &dib[124..],
            &[9, 8, 7, 0, 12, 11, 10, 64, 3, 2, 1, 255, 6, 5, 4, 128]
        );
    }

    #[test]
    fn invalid_dimensions_fail_before_clipboard_is_opened() {
        for (width, height) in [
            (0, 1),
            (1, 0),
            (1, 1),
            (u32::MAX, 1),
            (1, u32::MAX),
            (u32::MAX, u32::MAX),
        ] {
            assert!(dib_v5(&[], width, height).is_err());
        }
        assert!(dib_v5(&[1, 2, 3], 1, 1).is_err());
        assert!(dib_v5(&[0; 8], 1, 1).is_err());
    }

    #[test]
    #[ignore = "writes synthetic image formats to the real Windows clipboard; run explicitly on a desktop"]
    fn native_owned_clipboard_roundtrip() {
        use super::{open, publish, raw, Owner, CF_DIBV5};
        let png = include_bytes!("../../../icons/32x32.png");
        let image = tauri::image::Image::from_bytes(png).unwrap();
        // 另一线程占用时有界失败，不清空、抢夺或重试整次写入。
        std::thread::scope(|scope| {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let holder = scope.spawn(move || {
                let owner = Owner::new().unwrap();
                let _clipboard = open(owner.0).unwrap();
                ready_tx.send(()).unwrap();
                release_rx
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            });
            ready_rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            let result = super::write(png, image.rgba(), image.width(), image.height());
            release_tx.send(()).unwrap();
            holder.join().unwrap();
            assert!(matches!(
                result,
                Err(super::Error::Win32("OpenClipboard", _))
            ));
        });
        // 只在本线程持有剪贴板锁、清空并写入测试内容之后读取；不读取原有用户内容。
        let owner = Owner::new().unwrap();
        let _clipboard = open(owner.0).unwrap();
        let format = clipboard_win::register_format("PNG").unwrap().get();
        let dib = dib_v5(image.rgba(), image.width(), image.height()).unwrap();
        publish(format, png, &dib).unwrap();
        assert_eq!(
            clipboard_win::get_owner().map(std::ptr::NonNull::as_ptr),
            Some(owner.0)
        );
        let mut copied = Vec::new();
        raw::get_vec(format, &mut copied).unwrap();
        assert_eq!(&copied, png);
        copied.clear();
        raw::get_vec(CF_DIBV5, &mut copied).unwrap();
        assert_eq!(copied, dib);
    }
}
