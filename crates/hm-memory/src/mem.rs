//! 进程内存读取抽象。
//!
//! 把「读字节」收成一个 trait，是为了让 PE / Mono / 炉石数据这三层全部变成可在 Linux host 上
//! 用假内存跑的纯逻辑——Win32 只剩 `proc.rs` 里那一层薄封装。语义与 HmReader.cs 的
//! `ProcMem.TryRead` 保持一致：读不满请求长度即算失败，绝不返回半截数据。

/// x64 目标固定 8 字节指针（侧车只支持 64 位炉石，与 v1 的 `ProcMem.PtrSize` 同）。
pub const PTR_SIZE: u64 = 8;

/// ASCII 串探针默认上限，与 v1 `TryReadAscii(max = 256)` 一致。
pub const ASCII_MAX: usize = 256;

pub trait Mem {
    /// 读满 `buf` 才算成功；地址 0 直接失败（v1 同）。
    fn read_into(&self, addr: u64, buf: &mut [u8]) -> bool;

    fn read_bytes(&self, addr: u64, size: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; size];
        if self.read_into(addr, &mut buf) {
            Some(buf)
        } else {
            None
        }
    }

    fn read_i32(&self, addr: u64) -> Option<i32> {
        let mut b = [0u8; 4];
        if self.read_into(addr, &mut b) {
            Some(i32::from_le_bytes(b))
        } else {
            None
        }
    }

    fn read_u32(&self, addr: u64) -> Option<u32> {
        let mut b = [0u8; 4];
        if self.read_into(addr, &mut b) {
            Some(u32::from_le_bytes(b))
        } else {
            None
        }
    }

    fn read_i64(&self, addr: u64) -> Option<i64> {
        let mut b = [0u8; 8];
        if self.read_into(addr, &mut b) {
            Some(i64::from_le_bytes(b))
        } else {
            None
        }
    }

    /// 读指针；读失败返回 None，读到空指针返回 Some(0)——调用方按 v1 的写法自行判零。
    fn read_ptr(&self, addr: u64) -> Option<u64> {
        let mut b = [0u8; 8];
        if self.read_into(addr, &mut b) {
            Some(u64::from_le_bytes(b))
        } else {
            None
        }
    }

    /// 非零指针快捷读法：读失败或为 0 都返回 None。
    fn read_ptr_nz(&self, addr: u64) -> Option<u64> {
        match self.read_ptr(addr) {
            Some(p) if p != 0 => Some(p),
            _ => None,
        }
    }

    /// 定长探针式读 ASCII：整块读满后截到第一个 NUL。空串也算成功（与 v1 一致）。
    /// 非 ASCII 字节一律映射成 '?'，与 v1 的 `Encoding.ASCII.GetString` 同语义——
    /// 字段名 / 类型名探针据此判「像不像标识符」，放行高位字节会让垃圾指针被当成合法类。
    fn read_ascii_max(&self, addr: u64, max: usize) -> Option<String> {
        if addr == 0 || max == 0 {
            return None;
        }
        let buf = self.read_bytes(addr, max)?;
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Some(
            buf[..end]
                .iter()
                .map(|&b| if b < 0x80 { b as char } else { '?' })
                .collect(),
        )
    }

    fn read_ascii(&self, addr: u64) -> Option<String> {
        self.read_ascii_max(addr, ASCII_MAX)
    }

    /// 非空 ASCII：v1 里大量 `TryReadAscii(...) && !IsNullOrEmpty(...)` 的合写。
    fn read_ascii_nonempty(&self, addr: u64) -> Option<String> {
        match self.read_ascii(addr) {
            Some(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
}

/// 测试用内存：若干 [base, base+len) 区间，越界即读失败。
#[cfg(any(test, feature = "test-support"))]
#[derive(Default, Clone)]
pub struct FakeMem {
    regions: Vec<(u64, Vec<u8>)>,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeMem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_region(mut self, base: u64, bytes: Vec<u8>) -> Self {
        self.regions.push((base, bytes));
        self
    }

    pub fn put(&mut self, base: u64, bytes: &[u8]) {
        self.regions.push((base, bytes.to_vec()));
    }

    pub fn put_u64(&mut self, addr: u64, value: u64) {
        self.put(addr, &value.to_le_bytes());
    }

    pub fn put_i32(&mut self, addr: u64, value: i32) {
        self.put(addr, &value.to_le_bytes());
    }

    /// 写入带 NUL 结尾的 ASCII；read_ascii 是定长探针，所以额外补零到 ASCII_MAX。
    pub fn put_cstr(&mut self, addr: u64, s: &str) {
        let mut bytes = s.as_bytes().to_vec();
        bytes.resize(ASCII_MAX.max(s.len() + 1), 0);
        self.put(addr, &bytes);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Mem for FakeMem {
    fn read_into(&self, addr: u64, buf: &mut [u8]) -> bool {
        if addr == 0 || buf.is_empty() {
            return false;
        }
        // 后写入的区间优先（测试里常覆盖同一地址）
        for (base, bytes) in self.regions.iter().rev() {
            if addr < *base {
                continue;
            }
            let off = (addr - *base) as usize;
            if off >= bytes.len() {
                continue;
            }
            let avail = bytes.len() - off;
            if avail < buf.len() {
                continue;
            }
            buf.copy_from_slice(&bytes[off..off + buf.len()]);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_mem_reads_must_be_complete() {
        let mem = FakeMem::new().with_region(0x1000, vec![1, 2, 3, 4]);
        assert_eq!(mem.read_i32(0x1000), Some(0x04030201));
        // 只剩 3 字节时整读失败，不返回半截数据
        assert_eq!(mem.read_i32(0x1001), None);
        assert_eq!(mem.read_i32(0), None);
    }

    #[test]
    fn read_ascii_maps_high_bytes_like_encoding_ascii() {
        let mut mem = FakeMem::new();
        mem.put(0x5000, &[b'a', 0xe9, b'b', 0, 0, 0, 0, 0]);
        assert_eq!(mem.read_ascii_max(0x5000, 8).as_deref(), Some("a?b"));
    }

    #[test]
    fn read_ascii_stops_at_nul() {
        let mut mem = FakeMem::new();
        mem.put_cstr(0x2000, "mono_get_root_domain");
        assert_eq!(
            mem.read_ascii(0x2000).as_deref(),
            Some("mono_get_root_domain")
        );
        assert_eq!(mem.read_ascii(0x9999), None);
        assert_eq!(mem.read_ascii_nonempty(0x2000 + 20), None);
    }

    #[test]
    fn read_ptr_distinguishes_zero_from_failure() {
        let mut mem = FakeMem::new();
        mem.put_u64(0x3000, 0);
        mem.put_u64(0x3008, 0xdead_beef);
        assert_eq!(mem.read_ptr(0x3000), Some(0));
        assert_eq!(mem.read_ptr_nz(0x3000), None);
        assert_eq!(mem.read_ptr_nz(0x3008), Some(0xdead_beef));
        assert_eq!(mem.read_ptr(0x4000), None);
    }
}
