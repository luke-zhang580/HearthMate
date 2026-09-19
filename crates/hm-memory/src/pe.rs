//! PE 导出表解析：在 mono-2.0-bdwgc.dll 里定位 `mono_get_root_domain`（纯读，不调用）。
//!
//! 与 HmReader.cs `PeExport` 同一套校验口径（A-02 / A-13）：只读 PE 头、导出目录与
//! 名字 / 序号 / 函数表，所有 RVA 都要落在模块内；越界一律判失败而不是抛异常。
//! 这里不碰任何 Win32，调用方只要给一个 `Mem`，所以 Linux host 上可以拿合成 PE 夹具跑。

use crate::mem::Mem;

/// 导出目录整块读取上限；mono 的导出表通常 < 200 KB。
const MAX_EXPORT_BLOCK: i64 = 1024 * 1024;

fn rva_range_ok(rva: i64, len: i64, module_size: i64) -> bool {
    rva > 0 && len >= 0 && rva + len <= module_size
}

/// 返回导出函数的虚拟地址（模块基址 + RVA）。
pub fn find_export<M: Mem>(
    mem: &M,
    module_base: u64,
    module_size: i64,
    wanted: &str,
) -> Option<u64> {
    let base = module_base as i64;
    if module_size < 0x1000 {
        return None;
    }
    let lfanew = mem.read_i32((base + 0x3c) as u64)? as i64;
    if lfanew <= 0 || lfanew > 0x1000 || lfanew + 0x90 > module_size {
        return None;
    }
    // PE32+ 才有我们要的 0x88/0x8c 数据目录布局；PE32 直接判失败（侧车只支持 x64 炉石）
    let magic = mem.read_u32((base + lfanew + 0x18) as u64)?;
    if magic & 0xffff != 0x20b {
        return None;
    }
    let export_rva = mem.read_i32((base + lfanew + 0x88) as u64)? as i64;
    let export_size = mem.read_i32((base + lfanew + 0x8c) as u64)? as i64;
    if !rva_range_ok(export_rva, 0x28, module_size) || export_size < 0x28 {
        return None;
    }

    let dir = mem.read_bytes((base + export_rva) as u64, 0x28)?;
    let num_funcs = i32_at(&dir, 0x14) as i64;
    let num_names = i32_at(&dir, 0x18) as i64;
    let funcs_rva = i32_at(&dir, 0x1c) as i64;
    let names_rva = i32_at(&dir, 0x20) as i64;
    let ords_rva = i32_at(&dir, 0x24) as i64;
    if !(1..=65536).contains(&num_names) || !(1..=65536).contains(&num_funcs) {
        return None;
    }
    if !rva_range_ok(funcs_rva, num_funcs * 4, module_size)
        || !rva_range_ok(names_rva, num_names * 4, module_size)
        || !rva_range_ok(ords_rva, num_names * 2, module_size)
    {
        return None;
    }

    let names = mem.read_bytes((base + names_rva) as u64, (num_names * 4) as usize)?;
    let ords = mem.read_bytes((base + ords_rva) as u64, (num_names * 2) as usize)?;

    // 名字串通常紧跟在导出目录块内：整块读一次，块内的名字直接解析，块外才单独读
    let block_len = export_size
        .min(MAX_EXPORT_BLOCK)
        .min(module_size - export_rva);
    let block = if block_len > 0 {
        mem.read_bytes((base + export_rva) as u64, block_len as usize)
    } else {
        None
    };

    for i in 0..num_names as usize {
        let name_rva = i32_at(&names, i * 4) as i64;
        if !rva_range_ok(name_rva, 1, module_size) {
            continue;
        }
        let rel = name_rva - export_rva;
        let mut name: Option<String> = None;
        if let Some(b) = block.as_ref() {
            if rel >= 0 && (rel as usize) < b.len() {
                let start = rel as usize;
                let mut end = start;
                // 多读一字节才能分辨「正好等长」与「更长的前缀」
                while end < b.len() && b[end] != 0 && end - start <= wanted.len() {
                    end += 1;
                }
                if end < b.len() && b[end] == 0 {
                    name = Some(b[start..end].iter().map(|&c| c as char).collect());
                }
            }
        }
        if name.is_none() {
            name = mem.read_ascii_max((base + name_rva) as u64, wanted.len() + 1);
        }
        if name.as_deref() != Some(wanted) {
            continue;
        }
        let ord = u16::from_le_bytes([ords[i * 2], ords[i * 2 + 1]]) as i64;
        if ord >= num_funcs {
            return None;
        }
        let func_rva = mem.read_i32((base + funcs_rva + ord * 4) as u64)? as i64;
        if !rva_range_ok(func_rva, 8, module_size) {
            return None;
        }
        return Some((base + func_rva) as u64);
    }
    None
}

fn i32_at(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[cfg(test)]
pub mod fixture {
    /// 合成一个最小 PE32+ 镜像（只含我们真正解析的那几段），返回 (bytes, module_size)。
    /// 不依赖 mingw 产物，夹具完全确定，跨平台可跑。
    pub struct PeBuilder {
        pub magic: u16,
        pub exports: Vec<(String, u32)>,
        /// 故意把名字表 RVA 指到模块外，用于越界分支
        pub corrupt_names_rva: bool,
        pub size: usize,
    }

    impl Default for PeBuilder {
        fn default() -> Self {
            PeBuilder {
                magic: 0x20b,
                exports: vec![
                    ("mono_free".to_string(), 0x4000),
                    ("mono_get_root_domain".to_string(), 0x5000),
                    ("mono_thread_attach".to_string(), 0x6000),
                ],
                corrupt_names_rva: false,
                size: 0x20000,
            }
        }
    }

    const LFANEW: usize = 0x100;
    const EXPORT_RVA: usize = 0x1000;

    impl PeBuilder {
        pub fn build(&self) -> Vec<u8> {
            let mut img = vec![0u8; self.size];
            img[0] = b'M';
            img[1] = b'Z';
            img[0x3c..0x40].copy_from_slice(&(LFANEW as u32).to_le_bytes());
            img[LFANEW..LFANEW + 4].copy_from_slice(b"PE\0\0");
            // optional header magic @ lfanew+0x18
            img[LFANEW + 0x18..LFANEW + 0x1a].copy_from_slice(&self.magic.to_le_bytes());

            let n = self.exports.len();
            let funcs_rva = EXPORT_RVA + 0x28;
            let names_rva = funcs_rva + n * 4;
            let ords_rva = names_rva + n * 4;
            let strings_rva = ords_rva + n * 2;

            // IMAGE_EXPORT_DIRECTORY
            let d = EXPORT_RVA;
            img[d + 0x14..d + 0x18].copy_from_slice(&(n as u32).to_le_bytes());
            img[d + 0x18..d + 0x1c].copy_from_slice(&(n as u32).to_le_bytes());
            img[d + 0x1c..d + 0x20].copy_from_slice(&(funcs_rva as u32).to_le_bytes());
            let names_field = if self.corrupt_names_rva {
                self.size as u32 + 0x1000
            } else {
                names_rva as u32
            };
            img[d + 0x20..d + 0x24].copy_from_slice(&names_field.to_le_bytes());
            img[d + 0x24..d + 0x28].copy_from_slice(&(ords_rva as u32).to_le_bytes());

            let mut str_cursor = strings_rva;
            for (i, (name, func_rva)) in self.exports.iter().enumerate() {
                img[funcs_rva + i * 4..funcs_rva + i * 4 + 4]
                    .copy_from_slice(&func_rva.to_le_bytes());
                img[names_rva + i * 4..names_rva + i * 4 + 4]
                    .copy_from_slice(&(str_cursor as u32).to_le_bytes());
                img[ords_rva + i * 2..ords_rva + i * 2 + 2]
                    .copy_from_slice(&(i as u16).to_le_bytes());
                img[str_cursor..str_cursor + name.len()].copy_from_slice(name.as_bytes());
                str_cursor += name.len() + 1;
            }
            // 导出目录 Size 覆盖到字符串尾（让整块读路径生效）
            let export_size = (str_cursor - EXPORT_RVA) as u32;
            img[LFANEW + 0x88..LFANEW + 0x8c].copy_from_slice(&(EXPORT_RVA as u32).to_le_bytes());
            img[LFANEW + 0x8c..LFANEW + 0x90].copy_from_slice(&export_size.to_le_bytes());
            img
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::PeBuilder;
    use super::*;
    use crate::mem::FakeMem;

    const BASE: u64 = 0x7fff_0000_0000;

    fn mem_of(b: &PeBuilder) -> (FakeMem, i64) {
        let img = b.build();
        let size = img.len() as i64;
        (FakeMem::new().with_region(BASE, img), size)
    }

    #[test]
    fn finds_mono_get_root_domain() {
        let (mem, size) = mem_of(&PeBuilder::default());
        assert_eq!(
            find_export(&mem, BASE, size, "mono_get_root_domain"),
            Some(BASE + 0x5000)
        );
        assert_eq!(
            find_export(&mem, BASE, size, "mono_free"),
            Some(BASE + 0x4000)
        );
        assert_eq!(find_export(&mem, BASE, size, "mono_missing_export"), None);
    }

    #[test]
    fn name_longer_than_wanted_is_not_a_prefix_match() {
        // 「更长的同前缀导出」不得误命中：块内解析必须看到结尾 NUL
        let b = PeBuilder {
            exports: vec![("mono_get_root_domain_ex".to_string(), 0x4000)],
            ..Default::default()
        };
        let (mem, size) = mem_of(&b);
        assert_eq!(find_export(&mem, BASE, size, "mono_get_root_domain"), None);
    }

    #[test]
    fn rejects_pe32_and_out_of_range_tables() {
        let (mem, size) = mem_of(&PeBuilder {
            magic: 0x10b,
            ..Default::default()
        });
        assert_eq!(find_export(&mem, BASE, size, "mono_get_root_domain"), None);

        let (mem, size) = mem_of(&PeBuilder {
            corrupt_names_rva: true,
            ..Default::default()
        });
        assert_eq!(find_export(&mem, BASE, size, "mono_get_root_domain"), None);

        // 模块太小 / 读不到任何字节
        let (mem, _) = mem_of(&PeBuilder::default());
        assert_eq!(find_export(&mem, BASE, 0x800, "mono_get_root_domain"), None);
        assert_eq!(
            find_export(&FakeMem::new(), BASE, 0x20000, "mono_get_root_domain"),
            None
        );
    }

    #[test]
    fn falls_back_to_single_name_reads_outside_the_block() {
        // 字符串区在导出目录块之外时走 read_ascii 单读路径
        let b = PeBuilder {
            exports: vec![("mono_get_root_domain".to_string(), 0x7000)],
            ..Default::default()
        };
        let mut img = b.build();
        // 把导出目录 Size 砍到只覆盖表头，强制名字落在块外
        img[0x100 + 0x8c..0x100 + 0x90].copy_from_slice(&0x30u32.to_le_bytes());
        let size = img.len() as i64;
        let mem = FakeMem::new().with_region(BASE, img);
        assert_eq!(
            find_export(&mem, BASE, size, "mono_get_root_domain"),
            Some(BASE + 0x7000)
        );
    }
}
