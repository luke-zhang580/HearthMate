// HearthMate 只读内存侧车（unityspy 风格）
// 不注入、不调用远程函数；仅 OpenProcess + ReadProcessMemory。
// 算法参考：https://github.com/hackf5/unityspy（MIT）AssemblyImageFactory / MonoLibraryOffsets。
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

internal static class Native
{
    // 只读访问掩码，佐证 README「不注入、不写内存」：
    // 0x0010 PROCESS_VM_READ — ReadProcessMemory
    // 0x0400 PROCESS_QUERY_INFORMATION — EnumProcessModulesEx / 模块信息
    // 不含 0x0008 PROCESS_VM_OPERATION、0x0020 PROCESS_VM_WRITE、
    // 0x0002 PROCESS_CREATE_THREAD、0x0800 PROCESS_SUSPEND_RESUME。
    public const uint PROCESS_VM_READ = 0x0010;
    public const uint PROCESS_QUERY_INFORMATION = 0x0400;
    public const uint LIST_MODULES_ALL = 0x03;

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern IntPtr OpenProcess(uint access, bool inherit, int pid);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool CloseHandle(IntPtr h);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool ReadProcessMemory(
        IntPtr hProcess, IntPtr address, byte[] buffer, int size, out int read);

    [DllImport("psapi.dll", SetLastError = true)]
    public static extern bool EnumProcessModulesEx(
        IntPtr hProcess, IntPtr[] modules, int cb, out int needed, uint filter);

    [DllImport("psapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    public static extern uint GetModuleFileNameEx(
        IntPtr hProcess, IntPtr hModule, StringBuilder baseName, uint size);

    [DllImport("psapi.dll", SetLastError = true)]
    public static extern bool GetModuleInformation(
        IntPtr hProcess, IntPtr hModule, out MODULEINFO info, uint cb);

    [StructLayout(LayoutKind.Sequential)]
    public struct MODULEINFO
    {
        public IntPtr BaseOfDll;
        public uint SizeOfImage;
        public IntPtr EntryPoint;
    }
}

/// <summary>Mono 结构偏移（摘自 unityspy MonoLibraryOffsets，x64 PE）。只保留实际读取的字段（A-26）。</summary>
internal sealed class MonoOffsets
{
    public int AssemblyImage;
    public int ReferencedAssemblies;
    public int ImageClassCache;
    public int HashTableSize;
    public int HashTableTable;
    public int TypeDefinitionFieldSize;
    public int TypeDefinitionParent;
    public int TypeDefinitionName;
    public int TypeDefinitionNamespace;
    public int TypeDefinitionVTableSize;
    public int TypeDefinitionFields;
    public int TypeDefinitionRuntimeInfo;
    public int TypeDefinitionFieldCount;
    public int TypeDefinitionNextClassCache;
    public int TypeDefinitionRuntimeInfoDomainVTables;
    public int VTable;

    public static MonoOffsets Unity2021_2022_x64()
    {
        return new MonoOffsets
        {
            AssemblyImage = 0x60,
            ReferencedAssemblies = 0xa0,
            ImageClassCache = 0x4d0,
            HashTableSize = 0x18,
            HashTableTable = 0x20,
            TypeDefinitionFieldSize = 0x20,
            TypeDefinitionParent = 0x30,
            TypeDefinitionName = 0x48,
            TypeDefinitionNamespace = 0x50,
            TypeDefinitionVTableSize = 0x5C,
            TypeDefinitionFields = 0x98,
            TypeDefinitionRuntimeInfo = 0xD0,
            // 与 Firestone UnitySpy MonoLibraryOffsets（Unity2022.3 x64）对齐：
            // 旧值 0xE0/0xE4 会截断 class_cache 哈希链，导致 DraftDisplay 等类永远扫不到。
            TypeDefinitionFieldCount = 0x100,
            TypeDefinitionNextClassCache = 0x108,
            TypeDefinitionRuntimeInfoDomainVTables = 0x8,
            VTable = 0x48,
        };
    }

    public static MonoOffsets Unity2019_2020_x64()
    {
        return new MonoOffsets
        {
            AssemblyImage = 0x60,
            ReferencedAssemblies = 0xc8,
            ImageClassCache = 0x4c0,
            HashTableSize = 0x18,
            HashTableTable = 0x20,
            TypeDefinitionFieldSize = 0x20,
            TypeDefinitionParent = 0x30,
            TypeDefinitionName = 0x48,
            TypeDefinitionNamespace = 0x50,
            TypeDefinitionVTableSize = 0x5c,
            TypeDefinitionFields = 0x98,
            TypeDefinitionRuntimeInfo = 0xd0,
            // 与 UnitySpy Unity2019.4/2020.3 x64 对齐（同上，修复哈希链）
            TypeDefinitionFieldCount = 0x100,
            TypeDefinitionNextClassCache = 0x108,
            TypeDefinitionRuntimeInfoDomainVTables = 0x8,
            VTable = 0x40,
        };
    }
}

internal sealed class ProcMem : IDisposable
{
    public IntPtr Handle { get; private set; }
    public int Pid { get; private set; }
    public const int PtrSize = 8;

    public ProcMem(int pid)
    {
        Pid = pid;
        // 仅 VM_READ | QUERY_INFORMATION，无法 WriteProcessMemory / 远程线程注入。
        Handle = Native.OpenProcess(Native.PROCESS_VM_READ | Native.PROCESS_QUERY_INFORMATION, false, pid);
        if (Handle == IntPtr.Zero)
            throw new InvalidOperationException("OpenProcess failed: " + Marshal.GetLastWin32Error());
    }

    public void Dispose()
    {
        if (Handle != IntPtr.Zero)
        {
            Native.CloseHandle(Handle);
            Handle = IntPtr.Zero;
        }
    }

    public bool TryRead(IntPtr addr, byte[] buf)
    {
        if (addr == IntPtr.Zero || buf == null || buf.Length == 0) return false;
        int read;
        if (!Native.ReadProcessMemory(Handle, addr, buf, buf.Length, out read)) return false;
        return read == buf.Length;
    }

    public bool TryReadInt32(IntPtr addr, out int value)
    {
        value = 0;
        var b = new byte[4];
        if (!TryRead(addr, b)) return false;
        value = BitConverter.ToInt32(b, 0);
        return true;
    }

    public bool TryReadUInt32(IntPtr addr, out uint value)
    {
        value = 0;
        var b = new byte[4];
        if (!TryRead(addr, b)) return false;
        value = BitConverter.ToUInt32(b, 0);
        return true;
    }

    public bool TryReadPtr(IntPtr addr, out IntPtr value)
    {
        value = IntPtr.Zero;
        var b = new byte[PtrSize];
        if (!TryRead(addr, b)) return false;
        value = new IntPtr(BitConverter.ToInt64(b, 0));
        return true;
    }

    public bool TryReadAscii(IntPtr addr, out string s, int max = 256)
    {
        s = null;
        if (addr == IntPtr.Zero) return false;
        var b = new byte[max];
        if (!TryRead(addr, b)) return false;
        int n = 0;
        while (n < b.Length && b[n] != 0) n++;
        s = Encoding.ASCII.GetString(b, 0, n);
        return true;
    }

    public byte[] ReadBytes(IntPtr addr, int size)
    {
        var b = new byte[size];
        if (!TryRead(addr, b)) return null;
        return b;
    }
}

/// <summary>完整 JSON 字符串转义（A-09）：内存里读出的字段名 / 类型名可含任意字符，不得拆帧。</summary>
internal static class Json
{
    public static void AppendString(StringBuilder sb, string s)
    {
        sb.Append('"');
        if (s != null)
        {
            for (int i = 0; i < s.Length; i++)
            {
                char c = s[i];
                switch (c)
                {
                    case '"': sb.Append("\\\""); break;
                    case '\\': sb.Append("\\\\"); break;
                    case '\n': sb.Append("\\n"); break;
                    case '\r': sb.Append("\\r"); break;
                    case '\t': sb.Append("\\t"); break;
                    case '\b': sb.Append("\\b"); break;
                    case '\f': sb.Append("\\f"); break;
                    default:
                        if (c < 0x20 || c == 0x7f || c == '\u2028' || c == '\u2029')
                            sb.Append("\\u").Append(((int)c).ToString("x4"));
                        else
                            sb.Append(c);
                        break;
                }
            }
        }
        sb.Append('"');
    }

    public static string Quote(string s)
    {
        var sb = new StringBuilder((s ?? "").Length + 2);
        AppendString(sb, s);
        return sb.ToString();
    }
}

internal struct ModuleInfo
{
    public string Name;
    public IntPtr Base;
    public int Size;
    public string Path;
}

internal static class ProcessFinder
{
    public const string ProcName = "Hearthstone";
    public const string MonoDll = "mono-2.0-bdwgc.dll";

    public static bool TryFind(out int pid, out ModuleInfo mono)
    {
        pid = 0;
        mono = default(ModuleInfo);
        Process[] procs;
        try { procs = Process.GetProcessesByName(ProcName); }
        catch { return false; }
        if (procs == null || procs.Length == 0) return false;
        int firstPid = 0;
        try { firstPid = procs[0].Id; } catch { }

        foreach (var p in procs)
        {
            try
            {
                // 启动期不要碰进程：战网「正在运行炉石传说」时 Unity 仍在加载。
                // 闪屏已经有主窗口，所以不能只看 MainWindowHandle；进程活满 8s 且有窗口再附着。
                TimeSpan age;
                try { age = DateTime.Now - p.StartTime; }
                catch { continue; }
                if (age.TotalSeconds < 8) continue;
                IntPtr hwnd;
                try { hwnd = p.MainWindowHandle; }
                catch { hwnd = IntPtr.Zero; }
                if (hwnd == IntPtr.Zero) continue;

                using (var mem = new ProcMem(p.Id))
                {
                    ModuleInfo found;
                    if (TryFindMono(mem, out found))
                    {
                        pid = p.Id;
                        mono = found;
                        return true;
                    }
                }
            }
            catch { /* 下一进程 */ }
            finally
            {
                try { p.Dispose(); } catch { }
            }
        }
        // 进程在但尚未加载 mono（pid 必须在 Dispose 之前捕获）
        pid = firstPid;
        return false;
    }

    public static bool TryFindMono(ProcMem mem, out ModuleInfo mono)
    {
        mono = default(ModuleInfo);
        var mods = new IntPtr[1024];
        int needed;
        if (!Native.EnumProcessModulesEx(mem.Handle, mods, mods.Length * IntPtr.Size, out needed, Native.LIST_MODULES_ALL))
            return false;
        int count = needed / IntPtr.Size;
        for (int i = 0; i < count && i < mods.Length; i++)
        {
            var sb = new StringBuilder(1024);
            if (Native.GetModuleFileNameEx(mem.Handle, mods[i], sb, (uint)sb.Capacity) == 0) continue;
            string path = sb.ToString();
            string name = Path.GetFileName(path);
            if (!string.Equals(name, MonoDll, StringComparison.OrdinalIgnoreCase)) continue;
            Native.MODULEINFO mi;
            if (!Native.GetModuleInformation(mem.Handle, mods[i], out mi, (uint)Marshal.SizeOf(typeof(Native.MODULEINFO))))
                continue;
            mono = new ModuleInfo
            {
                Name = name,
                Base = mi.BaseOfDll,
                Size = (int)mi.SizeOfImage,
                Path = path,
            };
            return true;
        }
        return false;
    }
}

/// <summary>PE 导出表：定位 mono_get_root_domain（纯读，不调用）。</summary>
internal static class PeExport
{
    /// <summary>导出目录整块读取上限；mono 的导出表通常 &lt; 200 KB</summary>
    const int MaxExportBlock = 1024 * 1024;

    static bool RvaRangeOk(int rva, long len, int moduleSize)
    {
        return rva > 0 && len >= 0 && (long)rva + len <= moduleSize;
    }

    /// <summary>
    /// A-02：只读 PE 头、导出目录与名字/序号/函数表，不再整块拷贝 ≤8 MB 的模块；
    /// A-13：所有 RVA（含 ordsRva）都校验落在模块内，负值/越界判失败而不是抛异常把整帧变成 {"ok":false}。
    /// 结果由 Snapshot 按进程缓存，进程存活期间只解析一次。
    /// </summary>
    public static bool TryGetRootDomainFn(ProcMem mem, ModuleInfo mono, out IntPtr fn)
    {
        fn = IntPtr.Zero;
        long baseAddr = mono.Base.ToInt64();
        int moduleSize = mono.Size;
        if (moduleSize < 0x1000) return false;
        int lfanew;
        if (!mem.TryReadInt32(new IntPtr(baseAddr + 0x3c), out lfanew)) return false;
        if (lfanew <= 0 || lfanew > 0x1000 || lfanew + 0x90 > moduleSize) return false;
        uint magicRaw;
        if (!mem.TryReadUInt32(new IntPtr(baseAddr + lfanew + 0x18), out magicRaw)) return false;
        if ((magicRaw & 0xffff) != 0x20b) return false; // PE32+ only（x64）
        // PE32+ export directory RVA/size @ optional header + 0x88 / 0x8c
        int exportRva, exportSize;
        if (!mem.TryReadInt32(new IntPtr(baseAddr + lfanew + 0x88), out exportRva)) return false;
        if (!mem.TryReadInt32(new IntPtr(baseAddr + lfanew + 0x8c), out exportSize)) return false;
        if (!RvaRangeOk(exportRva, 0x28, moduleSize) || exportSize < 0x28) return false;

        byte[] dir = mem.ReadBytes(new IntPtr(baseAddr + exportRva), 0x28);
        if (dir == null) return false;
        int numFuncs = BitConverter.ToInt32(dir, 0x14);
        int numNames = BitConverter.ToInt32(dir, 0x18);
        int funcsRva = BitConverter.ToInt32(dir, 0x1c);
        int namesRva = BitConverter.ToInt32(dir, 0x20);
        int ordsRva = BitConverter.ToInt32(dir, 0x24);
        if (numNames <= 0 || numNames > 65536 || numFuncs <= 0 || numFuncs > 65536) return false;
        if (!RvaRangeOk(funcsRva, (long)numFuncs * 4, moduleSize)) return false;
        if (!RvaRangeOk(namesRva, (long)numNames * 4, moduleSize)) return false;
        if (!RvaRangeOk(ordsRva, (long)numNames * 2, moduleSize)) return false;

        byte[] names = mem.ReadBytes(new IntPtr(baseAddr + namesRva), numNames * 4);
        byte[] ords = mem.ReadBytes(new IntPtr(baseAddr + ordsRva), numNames * 2);
        if (names == null || ords == null) return false;

        // 名字串通常紧跟在导出目录块内：整块读一次，块内的名字直接解析，块外才单独读
        int blockLen = Math.Min(exportSize, Math.Min(MaxExportBlock, moduleSize - exportRva));
        byte[] block = blockLen > 0 ? mem.ReadBytes(new IntPtr(baseAddr + exportRva), blockLen) : null;
        const string Wanted = "mono_get_root_domain";

        for (int i = 0; i < numNames; i++)
        {
            int nameRva = BitConverter.ToInt32(names, i * 4);
            if (!RvaRangeOk(nameRva, 1, moduleSize)) continue;
            string name = null;
            int rel = nameRva - exportRva;
            if (block != null && rel >= 0 && rel < block.Length)
            {
                int end = rel;
                while (end < block.Length && block[end] != 0 && end - rel <= Wanted.Length) end++;
                if (end < block.Length && block[end] == 0) name = Encoding.ASCII.GetString(block, rel, end - rel);
            }
            if (name == null)
            {
                string probe;
                if (!mem.TryReadAscii(new IntPtr(baseAddr + nameRva), out probe, Wanted.Length + 1)) continue;
                name = probe;
            }
            if (name != Wanted) continue;

            ushort ord = BitConverter.ToUInt16(ords, i * 2);
            if (ord >= numFuncs) return false;
            int funcRva;
            if (!mem.TryReadInt32(new IntPtr(baseAddr + funcsRva + (long)ord * 4), out funcRva)) return false;
            if (!RvaRangeOk(funcRva, 8, moduleSize)) return false;
            fn = new IntPtr(baseAddr + funcRva);
            return true;
        }
        return false;
    }
}

/// <summary>从 mono_get_root_domain 机器码解析根域指针（unityspy x64 PE）。</summary>
internal static class MonoDomain
{
    public static bool TryGetRootDomain(ProcMem mem, IntPtr rootDomainFn, out IntPtr domain)
    {
        domain = IntPtr.Zero;
        // mov rax,[rip+disp32]; ret  →  48 8B 05 xx xx xx xx  C3
        // rip 相对：fn+3 处 disp32，有效地址 = fn+7+disp32
        int disp;
        if (!mem.TryReadInt32(new IntPtr(rootDomainFn.ToInt64() + 3), out disp)) return false;
        IntPtr slot = new IntPtr(rootDomainFn.ToInt64() + 7 + disp);
        return mem.TryReadPtr(slot, out domain) && domain != IntPtr.Zero;
    }

    public static bool TryFindAssemblyImage(
        ProcMem mem, IntPtr domain, MonoOffsets off, string assemblyName,
        out IntPtr image, out int assemblyCount, out bool found)
    {
        image = IntPtr.Zero;
        assemblyCount = 0;
        found = false;
        IntPtr list;
        if (!mem.TryReadPtr(new IntPtr(domain.ToInt64() + off.ReferencedAssemblies), out list))
            return false;

        // A-10：独立跳数上限 + visited，全空节点成环也不会死循环
        var visited = new HashSet<long>();
        int hops = 0;
        for (IntPtr node = list; node != IntPtr.Zero; )
        {
            if (hops++ >= 4096 || !visited.Add(node.ToInt64())) break;
            IntPtr assembly;
            if (!mem.TryReadPtr(node, out assembly)) break;
            if (assembly != IntPtr.Zero)
            {
                assemblyCount++;
                IntPtr namePtr;
                if (mem.TryReadPtr(new IntPtr(assembly.ToInt64() + ProcMem.PtrSize * 2), out namePtr))
                {
                    string name;
                    if (mem.TryReadAscii(namePtr, out name) && name == assemblyName)
                    {
                        if (mem.TryReadPtr(new IntPtr(assembly.ToInt64() + off.AssemblyImage), out image)
                            && image != IntPtr.Zero)
                        {
                            found = true;
                            return true;
                        }
                    }
                }
            }
            if (!mem.TryReadPtr(new IntPtr(node.ToInt64() + ProcMem.PtrSize), out node)) break;
            if (assemblyCount > 512) break;
        }
        return true;
    }
}

internal sealed class FieldInfo
{
    public string Name;
    public int Offset;
    public bool IsStatic;
    public byte TypeCode; // mono type attrs >> 16
}

internal sealed class ClassInfo
{
    public IntPtr Address;
    public string Name;
    public string Namespace;
    public string FullName;
    public IntPtr VTable;
    public int VTableSize;
    public int FieldCount;
    public List<FieldInfo> Fields = new List<FieldInfo>();
    public IntPtr Parent;
}

internal static class MonoImage
{
    /// <summary>只有这些类需要字段表；其余只扫名字定位，避免启动期对上万类型做字段探针把 Unity 拖死。</summary>
    static readonly HashSet<string> FieldsWanted = new HashSet<string>(StringComparer.Ordinal)
    {
        "SceneMgr", "NetCache", "NetCacheMedalInfo", "MedalInfo",
        "NetCacheBaconRatingInfo", "GameState",
        "DraftDisplay", "DraftManager", "ArenaDraftManager",
        // TryReadShop：主进程 memoryReader.bgShop → buildState 注入战棋商店
        "BaconBoard", "MinionShop", "TavernMinionBoard", "ShopBoard",
    };

    static bool WantFields(string name)
    {
        return name != null && FieldsWanted.Contains(name);
    }

    /// <summary>哈希链超限/成环警告：全进程限频，避免每桶刷屏。</summary>
    static int _chainWarnTick;
    const int ChainWarnCooldownMs = 30000;

    static void WarnClassCacheChain()
    {
        int now = Environment.TickCount;
        int elapsed = unchecked(now - _chainWarnTick);
        if (_chainWarnTick != 0 && elapsed >= 0 && elapsed < ChainWarnCooldownMs) return;
        _chainWarnTick = now;
        try { Console.Error.WriteLine("HmReader: class-cache chain overflow, skip bucket"); }
        catch { }
    }

    public static Dictionary<string, ClassInfo> LoadClasses(ProcMem mem, IntPtr image, MonoOffsets off)
    {
        var byName = new Dictionary<string, ClassInfo>(StringComparer.Ordinal);
        uint cacheSize;
        IntPtr table;
        if (!mem.TryReadUInt32(new IntPtr(image.ToInt64() + off.ImageClassCache + off.HashTableSize), out cacheSize))
            return byName;
        if (!mem.TryReadPtr(new IntPtr(image.ToInt64() + off.ImageClassCache + off.HashTableTable), out table))
            return byName;
        if (cacheSize == 0 || cacheSize > 100000 || table == IntPtr.Zero) return byName;

        const int MaxNodesPerBucket = 10000;
        var seen = new HashSet<long>();
        for (uint i = 0; i < cacheSize; i++)
        {
            IntPtr def;
            if (!mem.TryReadPtr(new IntPtr(table.ToInt64() + (long)i * ProcMem.PtrSize), out def)) continue;
            seen.Clear();
            int hops = 0;
            while (def != IntPtr.Zero)
            {
                long key = def.ToInt64();
                if (hops >= MaxNodesPerBucket || !seen.Add(key))
                {
                    WarnClassCacheChain();
                    break;
                }
                hops++;
                ClassInfo ci;
                if (TryReadClass(mem, def, off, out ci) && WantFields(ci.Name))
                {
                    // 非白名单类不进字典：空 Fields 会挡住 HsArena 里按需 TryBuildClass。
                    if (!string.IsNullOrEmpty(ci.Name) && !byName.ContainsKey(ci.Name))
                        byName[ci.Name] = ci;
                    if (!string.IsNullOrEmpty(ci.FullName) && !byName.ContainsKey(ci.FullName))
                        byName[ci.FullName] = ci;
                }
                if (!mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionNextClassCache), out def))
                    break;
            }
        }
        return byName;
    }

    static bool TryReadClass(ProcMem mem, IntPtr def, MonoOffsets off, out ClassInfo ci)
    {
        ci = null;
        IntPtr namePtr, nsPtr;
        if (!mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionName), out namePtr)) return false;
        if (!mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionNamespace), out nsPtr)) return false;
        string name, ns;
        if (!mem.TryReadAscii(namePtr, out name) || string.IsNullOrEmpty(name)) return false;
        mem.TryReadAscii(nsPtr, out ns);
        if (ns == null) ns = "";
        if (!WantFields(name)) return false;

        IntPtr runtimeInfo;
        mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionRuntimeInfo), out runtimeInfo);
        IntPtr vtable = IntPtr.Zero;
        int vtableSize = 0;
        if (runtimeInfo != IntPtr.Zero)
        {
            mem.TryReadInt32(new IntPtr(def.ToInt64() + off.TypeDefinitionVTableSize), out vtableSize);
            foreach (int dv in new[] { off.TypeDefinitionRuntimeInfoDomainVTables, 0x8, 0x4, 0x0 })
            {
                IntPtr vt;
                if (mem.TryReadPtr(new IntPtr(runtimeInfo.ToInt64() + dv), out vt) && vt != IntPtr.Zero)
                {
                    vtable = vt;
                    break;
                }
            }
        }

        int fieldCount = 0;
        IntPtr firstField = IntPtr.Zero;
        // 多组 field_count / fields 偏移试探（不同 Unity/Mono 布局）
        int[] countOffs = { off.TypeDefinitionFieldCount, 0xE0, 0xF0, 0x100, 0xD8, 0xA4, 0x94 };
        int[] fieldsOffs = { off.TypeDefinitionFields, 0x98, 0xA0, 0x90, 0x88, 0x60 };
        foreach (int cOff in countOffs)
        {
            int fc;
            if (!mem.TryReadInt32(new IntPtr(def.ToInt64() + cOff), out fc)) continue;
            if (fc <= 0 || fc > 512) continue;
            foreach (int fOff in fieldsOffs)
            {
                IntPtr fp;
                if (!mem.TryReadPtr(new IntPtr(def.ToInt64() + fOff), out fp) || fp == IntPtr.Zero) continue;
                // 探针：第一个 MonoClassField 的 name 是否像合法 ASCII
                IntPtr nameProbe;
                if (!mem.TryReadPtr(new IntPtr(fp.ToInt64() + ProcMem.PtrSize), out nameProbe)) continue;
                string probe;
                if (!mem.TryReadAscii(nameProbe, out probe) || string.IsNullOrEmpty(probe) || probe.Length > 80)
                    continue;
                bool ok = true;
                for (int k = 0; k < probe.Length; k++)
                {
                    char ch = probe[k];
                    if (!(char.IsLetterOrDigit(ch) || ch == '_' || ch == '<' || ch == '>' || ch == '`'))
                    {
                        ok = false;
                        break;
                    }
                }
                if (!ok) continue;
                fieldCount = fc;
                firstField = fp;
                break;
            }
            if (firstField != IntPtr.Zero) break;
        }

        IntPtr parent;
        mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionParent), out parent);

        var fields = new List<FieldInfo>();
        if (fieldCount > 0 && firstField != IntPtr.Zero)
        {
            for (int i = 0; i < fieldCount; i++)
            {
                IntPtr fieldAddr = new IntPtr(firstField.ToInt64() + i * off.TypeDefinitionFieldSize);
                // 也试 0x10 field size（老布局）
                IntPtr typePtr, fnamePtr;
                if (!mem.TryReadPtr(fieldAddr, out typePtr) || typePtr == IntPtr.Zero)
                {
                    fieldAddr = new IntPtr(firstField.ToInt64() + i * 0x10);
                    if (!mem.TryReadPtr(fieldAddr, out typePtr) || typePtr == IntPtr.Zero) break;
                }
                if (!mem.TryReadPtr(new IntPtr(fieldAddr.ToInt64() + ProcMem.PtrSize), out fnamePtr)) break;
                string fname;
                if (!mem.TryReadAscii(fnamePtr, out fname) || string.IsNullOrEmpty(fname)) continue;
                int foff;
                if (!mem.TryReadInt32(new IntPtr(fieldAddr.ToInt64() + ProcMem.PtrSize * 3), out foff)) continue;
                uint attrs;
                if (!mem.TryReadUInt32(new IntPtr(typePtr.ToInt64() + ProcMem.PtrSize), out attrs)) continue;
                fields.Add(new FieldInfo
                {
                    Name = fname,
                    Offset = foff,
                    IsStatic = (attrs & 0x10) == 0x10,
                    TypeCode = (byte)(0xff & (attrs >> 16)),
                });
            }
        }

        string full = string.IsNullOrEmpty(ns) ? name : (ns + "." + name);
        ci = new ClassInfo
        {
            Address = def,
            Name = name,
            Namespace = ns,
            FullName = full,
            VTable = vtable,
            VTableSize = vtableSize,
            FieldCount = fieldCount,
            Fields = fields,
            Parent = parent,
        };
        return true;
    }

    public static FieldInfo FindField(ClassInfo ci, string fieldName)
    {
        if (ci == null) return null;
        foreach (var f in ci.Fields)
            if (f.Name == fieldName) return f;
        return null;
    }

    /// <summary>
    /// 类可能在首次扫表时尚未初始化（VTable=0）。进 DRAFT 后再读一次 runtimeInfo。
    /// </summary>
    public static bool TryEnsureVTable(ProcMem mem, ClassInfo ci, MonoOffsets off)
    {
        if (ci == null || ci.Address == IntPtr.Zero) return false;
        if (ci.VTable != IntPtr.Zero) return true;
        IntPtr runtimeInfo;
        mem.TryReadPtr(new IntPtr(ci.Address.ToInt64() + off.TypeDefinitionRuntimeInfo), out runtimeInfo);
        if (runtimeInfo == IntPtr.Zero) return false;
        int vtableSize = 0;
        mem.TryReadInt32(new IntPtr(ci.Address.ToInt64() + off.TypeDefinitionVTableSize), out vtableSize);
        foreach (int dv in new[] { off.TypeDefinitionRuntimeInfoDomainVTables, 0x8, 0x4, 0x0 })
        {
            IntPtr vt;
            if (mem.TryReadPtr(new IntPtr(runtimeInfo.ToInt64() + dv), out vt) && vt != IntPtr.Zero)
            {
                ci.VTable = vt;
                ci.VTableSize = vtableSize;
                return true;
            }
        }
        return false;
    }

    /// <summary>静态字段数据区指针（unityspy：VTable + VTable偏移 + vtableSize*ptr）。</summary>
    public static bool TryGetStaticData(ProcMem mem, ClassInfo ci, MonoOffsets off, out IntPtr data)
    {
        data = IntPtr.Zero;
        if (ci == null) return false;
        if (ci.VTable == IntPtr.Zero && !TryEnsureVTable(mem, ci, off)) return false;
        // 兼容不同 Unity 的 MonoVTable.vtable 偏移
        foreach (int vtOff in new[] { off.VTable, 0x48, 0x40, 0x28 })
        {
            long addr = ci.VTable.ToInt64() + vtOff + (long)ProcMem.PtrSize * Math.Max(ci.VTableSize, 0);
            IntPtr p;
            if (mem.TryReadPtr(new IntPtr(addr), out p) && p != IntPtr.Zero)
            {
                data = p;
                return true;
            }
        }
        return false;
    }

    public static bool TryReadStaticPtr(ProcMem mem, ClassInfo ci, MonoOffsets off, string field, out IntPtr value)
    {
        value = IntPtr.Zero;
        var f = FindField(ci, field);
        if (f == null) return false;
        IntPtr data;
        if (!TryGetStaticData(mem, ci, off, out data)) return false;
        return mem.TryReadPtr(new IntPtr(data.ToInt64() + f.Offset), out value) && value != IntPtr.Zero;
    }

    public static bool TryReadInstanceInt32(ProcMem mem, IntPtr obj, ClassInfo ci, string field, out int value)
    {
        value = 0;
        var f = FindField(ci, field);
        if (f == null || f.IsStatic || obj == IntPtr.Zero) return false;
        return mem.TryReadInt32(new IntPtr(obj.ToInt64() + f.Offset), out value);
    }

    public static bool TryReadInstancePtr(ProcMem mem, IntPtr obj, ClassInfo ci, string field, out IntPtr value)
    {
        value = IntPtr.Zero;
        var f = FindField(ci, field);
        if (f == null || f.IsStatic || obj == IntPtr.Zero) return false;
        return mem.TryReadPtr(new IntPtr(obj.ToInt64() + f.Offset), out value);
    }

    public static bool TryReadMonoString(ProcMem mem, IntPtr obj, out string s)
    {
        s = null;
        if (obj == IntPtr.Zero) return false;
        int len;
        if (!mem.TryReadInt32(new IntPtr(obj.ToInt64() + 0x10), out len)) return false;
        if (len <= 0 || len > 128) return false;
        byte[] bytes = mem.ReadBytes(new IntPtr(obj.ToInt64() + 0x14), len * 2);
        if (bytes == null) return false;
        s = Encoding.Unicode.GetString(bytes);
        return !string.IsNullOrEmpty(s);
    }

    public static string TypeNameOfObject(ProcMem mem, IntPtr obj, MonoOffsets off)
    {
        if (obj == IntPtr.Zero) return null;
        IntPtr vtable, klass, namePtr;
        if (!mem.TryReadPtr(obj, out vtable) || vtable == IntPtr.Zero) return null;
        if (!mem.TryReadPtr(vtable, out klass) || klass == IntPtr.Zero) return null;
        if (!mem.TryReadPtr(new IntPtr(klass.ToInt64() + off.TypeDefinitionName), out namePtr)) return null;
        string name;
        return mem.TryReadAscii(namePtr, out name) ? name : null;
    }
}

/// <summary>Firestone ArenaInfoReader.AddCardsFromSlots：m_slots[i].m_cardId × m_count。</summary>
internal struct ArenaDeckSlot
{
    public string CardId;
    public int Count;
}

/// <summary>竞技场三选一 + DraftManager 权威牌集（HDT/Firestone 同路径）。</summary>
internal static class HsArena
{
    static readonly string[] ArenaClassNames = { "DraftDisplay", "DraftManager", "ArenaDraftManager" };
    static readonly string[] DraftManagerClassNames = { "DraftManager", "ArenaDraftManager" };

    public static bool TryRead(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] choices, out string[][] packages, out string[] packagePopup)
    {
        string ignore;
        return TryRead(mem, classes, off, out choices, out packages, out packagePopup, out ignore);
    }

    /// <summary>读三选一；miss 为简短诊断（类缺失 / 无单例 / 列表尺寸 / 无 cardId）。</summary>
    public static bool TryRead(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] choices, out string[][] packages, out string[] packagePopup, out string miss)
    {
        choices = null;
        packages = null;
        packagePopup = null;
        var bits = new StringBuilder();
        foreach (var className in ArenaClassNames)
        {
            ClassInfo ci;
            if (!classes.TryGetValue(className, out ci) || ci == null)
            {
                if (bits.Length > 0) bits.Append('|');
                bits.Append(className).Append(":absent");
                continue;
            }
            MonoImage.TryEnsureVTable(mem, ci, off);
            int fc = ci.Fields != null ? ci.Fields.Count : 0;
            IntPtr inst;
            if (!TryReadSingleton(mem, ci, off, out inst) || inst == IntPtr.Zero)
            {
                if (bits.Length > 0) bits.Append('|');
                bits.Append(className).Append(":noInst,vt=")
                    .Append(ci.VTable != IntPtr.Zero ? "1" : "0")
                    .Append(",fields=").Append(fc);
                // 附带静态字段名，便于对照
                if (ci.Fields != null)
                {
                    bits.Append(",sf=");
                    bool first = true;
                    foreach (var f in ci.Fields)
                    {
                        if (!f.IsStatic) continue;
                        if (!first) bits.Append(',');
                        first = false;
                        bits.Append(f.Name);
                    }
                }
                continue;
            }
            string[][] pkgs;
            string[] popup;
            int listSize;
            string choiceErr;
            bool haveChoices = TryChoicesFromObject(
                mem, inst, ci, classes, off, out choices, out pkgs, out listSize, out choiceErr);
            bool havePopup = TryReadPackagePopup(mem, inst, ci, classes, off, out popup);
            if (haveChoices) packages = pkgs;
            if (havePopup) packagePopup = popup;
            if (haveChoices || havePopup)
            {
                miss = null;
                return true;
            }
            if (bits.Length > 0) bits.Append('|');
            bits.Append(className).Append(":instOk,list=").Append(listSize)
                .Append(",err=").Append(choiceErr ?? "none")
                .Append(",fields=").Append(fc);
        }
        miss = bits.ToString();
        return false;
    }

    /// <summary>
    /// Firestone ArenaInfoReader.ReadArenaDeck：
    /// DraftManager → m_draftDeck / m_undergroundDraftDeck / m_undergroundRedraftDeck → m_slots。
    /// 某 deck 字段读成功时对应数组非 null（可为空列表）；读失败则为 null（调用方不得覆盖旧数据）。
    /// </summary>
    public static bool TryReadDraftDecks(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out bool? undergroundActive,
        out ArenaDeckSlot[] draft,
        out ArenaDeckSlot[] undergroundDraft,
        out ArenaDeckSlot[] undergroundRedraft,
        out string miss)
    {
        undergroundActive = null;
        draft = null;
        undergroundDraft = null;
        undergroundRedraft = null;
        var bits = new StringBuilder();
        foreach (var className in DraftManagerClassNames)
        {
            ClassInfo ci;
            if (!classes.TryGetValue(className, out ci) || ci == null)
            {
                if (bits.Length > 0) bits.Append('|');
                bits.Append(className).Append(":absent");
                continue;
            }
            MonoImage.TryEnsureVTable(mem, ci, off);
            IntPtr inst;
            if (!TryReadSingleton(mem, ci, off, out inst) || inst == IntPtr.Zero)
            {
                if (bits.Length > 0) bits.Append('|');
                bits.Append(className).Append(":noInst");
                continue;
            }
            int ug;
            if (MonoImage.TryReadInstanceInt32(mem, inst, ci, "m_undergroundActive", out ug))
                undergroundActive = ug != 0;
            ArenaDeckSlot[] d, ud, ur;
            bool gotDraft = TryReadDeckSlots(mem, inst, ci, classes, off, "m_draftDeck", out d);
            bool gotUg = TryReadDeckSlots(mem, inst, ci, classes, off, "m_undergroundDraftDeck", out ud);
            bool gotRedraft = TryReadDeckSlots(mem, inst, ci, classes, off, "m_undergroundRedraftDeck", out ur);
            if (gotDraft) draft = d;
            if (gotUg) undergroundDraft = ud;
            if (gotRedraft) undergroundRedraft = ur;
            if (gotDraft || gotUg || gotRedraft)
            {
                miss = null;
                return true;
            }
            // A-12：只读到旗标不算命中，继续尝试下一个候选类（ArenaDraftManager）；
            // 旗标保留在 out 里，调用方仍可输出 undergroundActive。
            if (bits.Length > 0) bits.Append('|');
            bits.Append(className).Append(undergroundActive.HasValue ? ":flagOnly" : ":noDeck");
        }
        miss = undergroundActive.HasValue ? null : bits.ToString();
        return false;
    }

    /// <summary>读 CollectionDeck/DraftDeck.m_slots → [{m_cardId,m_count},…]；成功时 slots 非 null。</summary>
    static bool TryReadDeckSlots(
        ProcMem mem, IntPtr manager, ClassInfo managerCi, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        string deckField, out ArenaDeckSlot[] slots)
    {
        slots = null;
        IntPtr deck;
        if (!MonoImage.TryReadInstancePtr(mem, manager, managerCi, deckField, out deck) || deck == IntPtr.Zero)
            return false;
        ClassInfo deckCi;
        if (!TryClassOf(mem, deck, classes, off, out deckCi)) return false;
        IntPtr slotsList;
        if (!MonoImage.TryReadInstancePtr(mem, deck, deckCi, "m_slots", out slotsList) || slotsList == IntPtr.Zero)
        {
            slots = new ArenaDeckSlot[0];
            return true;
        }
        IntPtr items;
        int size;
        // 完整构筑 30 张；槽位按牌种计通常 ≤30，放宽到 40 防地下/异常
        if (!TryListContents(mem, slotsList, off, 0, 40, out items, out size))
            return false;
        if (size == 0)
        {
            slots = new ArenaDeckSlot[0];
            return true;
        }
        var acc = new List<ArenaDeckSlot>(size);
        for (int i = 0; i < size; i++)
        {
            IntPtr item;
            if (!mem.TryReadPtr(new IntPtr(items.ToInt64() + i * ProcMem.PtrSize), out item) || item == IntPtr.Zero)
                continue;
            string id;
            if (!TryCardIdFromObject(mem, item, classes, off, 0, out id) || string.IsNullOrEmpty(id))
                continue;
            if (id.StartsWith("HERO_", StringComparison.OrdinalIgnoreCase)
                && id.IndexOf("bp", StringComparison.OrdinalIgnoreCase) >= 0)
                continue;
            int count = 1;
            ClassInfo slotCi;
            if (TryClassOf(mem, item, classes, off, out slotCi))
            {
                int c;
                if (MonoImage.TryReadInstanceInt32(mem, item, slotCi, "m_count", out c) && c > 0)
                    count = c > 30 ? 30 : c;
            }
            acc.Add(new ArenaDeckSlot { CardId = id, Count = count });
        }
        slots = acc.ToArray();
        return true;
    }

    /// <summary>单例字段名兼容；再回退到名称含 instance 的静态引用字段。</summary>
    static bool TryReadSingleton(ProcMem mem, ClassInfo ci, MonoOffsets off, out IntPtr inst)
    {
        inst = IntPtr.Zero;
        foreach (var fname in new[] { "s_instance", "sInstance", "<s_instance>k__BackingField", "m_instance" })
        {
            if (MonoImage.TryReadStaticPtr(mem, ci, off, fname, out inst) && inst != IntPtr.Zero)
                return true;
        }
        if (ci.Fields == null) return false;
        foreach (var f in ci.Fields)
        {
            if (!f.IsStatic || f.Name == null) continue;
            if (f.Name.IndexOf("instance", StringComparison.OrdinalIgnoreCase) < 0) continue;
            if (MonoImage.TryReadStaticPtr(mem, ci, off, f.Name, out inst) && inst != IntPtr.Zero)
                return true;
        }
        return false;
    }

    static bool TryChoicesFromObject(
        ProcMem mem, IntPtr obj, ClassInfo ci, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] choices, out string[][] packages)
    {
        int listSize;
        string err;
        return TryChoicesFromObject(mem, obj, ci, classes, off, out choices, out packages, out listSize, out err);
    }

    static bool TryChoicesFromObject(
        ProcMem mem, IntPtr obj, ClassInfo ci, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] choices, out string[][] packages, out int listSize, out string err)
    {
        choices = null;
        packages = null;
        listSize = -1;
        err = "noList";
        var names = new[]
        {
            // 不含 m_chosenCards：选完后那是已选牌，不是当前三选一
            "m_choices", "m_draftChoices", "m_choiceActors", "Choices",
            "<m_choices>k__BackingField",
        };
        foreach (var fname in names)
        {
            IntPtr list;
            if (!MonoImage.TryReadInstancePtr(mem, obj, ci, fname, out list) || list == IntPtr.Zero)
                continue;
            string bundleErr;
            int sz;
            if (TryReadChoiceBundle(mem, list, classes, off, out choices, out packages, out sz, out bundleErr))
            {
                listSize = sz;
                err = null;
                return true;
            }
            listSize = sz;
            err = fname + ":" + (bundleErr ?? "fail");
        }
        if (ci.Fields == null) return false;
        foreach (var f in ci.Fields)
        {
            if (f.IsStatic) continue;
            IntPtr list;
            if (!mem.TryReadPtr(new IntPtr(obj.ToInt64() + f.Offset), out list) || list == IntPtr.Zero)
                continue;
            string bundleErr;
            int sz;
            if (TryReadChoiceBundle(mem, list, classes, off, out choices, out packages, out sz, out bundleErr))
            {
                listSize = sz;
                err = null;
                return true;
            }
            if (sz == 3)
            {
                listSize = sz;
                err = f.Name + ":" + (bundleErr ?? "fail");
            }
        }
        return false;
    }

    /// <summary>
    /// Firestone ArenaInfoReader.ReadCardOptions：
    /// DraftDisplay.s_instance.m_choices[i].m_cardID + m_packageCardIds。
    /// 礼包子卡缺失时仍返回三张父卡，不下伪包。
    /// </summary>
    static bool TryReadChoiceBundle(
        ProcMem mem, IntPtr listObj, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] choices, out string[][] packages)
    {
        int size;
        string err;
        return TryReadChoiceBundle(mem, listObj, classes, off, out choices, out packages, out size, out err);
    }

    static bool TryReadChoiceBundle(
        ProcMem mem, IntPtr listObj, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] choices, out string[][] packages, out int size, out string err)
    {
        choices = null;
        packages = null;
        size = 0;
        err = "badList";
        IntPtr items;
        if (!TryListContents(mem, listObj, off, 0, 16, out items, out size))
            return false;
        if (size != 3)
        {
            err = "size=" + size;
            return false;
        }
        var ids = new List<string>(3);
        var pkgs = new string[3][];
        for (int i = 0; i < 3; i++)
        {
            IntPtr item;
            if (!mem.TryReadPtr(new IntPtr(items.ToInt64() + i * ProcMem.PtrSize), out item) || item == IntPtr.Zero)
            {
                err = "nullItem" + i;
                return false;
            }
            string id;
            if (!TryCardIdFromObject(mem, item, classes, off, 0, out id))
            {
                err = "noCardId" + i + ":" + (MonoImage.TypeNameOfObject(mem, item, off) ?? "?");
                return false;
            }
            if (id.StartsWith("HERO_", StringComparison.OrdinalIgnoreCase)
                && id.IndexOf("bp", StringComparison.OrdinalIgnoreCase) >= 0)
            {
                err = "heroPower";
                return false;
            }
            ids.Add(id);
            string[] nested;
            pkgs[i] = TryReadPackageIdsOnChoice(mem, item, classes, off, out nested) ? nested : new string[0];
        }
        choices = ids.ToArray();
        packages = pkgs;
        err = null;
        return true;
    }

    static bool TryReadPackageIdsOnChoice(
        ProcMem mem, IntPtr choice, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] ids)
    {
        ids = null;
        ClassInfo ci;
        if (!TryClassOf(mem, choice, classes, off, out ci)) return false;
        foreach (var fname in new[] { "m_packageCardIds", "PackageCardIds", "<PackageCardIds>k__BackingField" })
        {
            IntPtr list;
            if (!MonoImage.TryReadInstancePtr(mem, choice, ci, fname, out list) || list == IntPtr.Zero)
                continue;
            if (TryReadCardIdListFlexible(mem, list, classes, off, 1, 12, out ids))
                return true;
        }
        return false;
    }

    /// <summary>
    /// Firestone ReadPackageCardOptions：
    /// DraftDisplay.s_instance.m_packageCardsPopup.m_relatedCardsTray.m_relatedCardList.m_list[*].m_CardId
    /// 弹层未开（按钮未 enable）则不读，避免陈旧列表。
    /// </summary>
    static bool TryReadPackagePopup(
        ProcMem mem, IntPtr display, ClassInfo displayCi, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out string[] ids)
    {
        ids = null;
        IntPtr popup;
        if (!MonoImage.TryReadInstancePtr(mem, display, displayCi, "m_packageCardsPopup", out popup)
            || popup == IntPtr.Zero)
            return false;
        ClassInfo popupCi;
        if (!TryClassOf(mem, popup, classes, off, out popupCi)) return false;
        IntPtr btn;
        if (MonoImage.TryReadInstancePtr(mem, popup, popupCi, "m_chooseButtonVisualController", out btn)
            && btn != IntPtr.Zero)
        {
            ClassInfo btnCi;
            int enabled;
            if (TryClassOf(mem, btn, classes, off, out btnCi)
                && MonoImage.TryReadInstanceInt32(mem, btn, btnCi, "m_enabledInternally", out enabled)
                && enabled == 0)
                return false;
        }
        IntPtr cur = popup;
        ClassInfo curCi = popupCi;
        foreach (var fname in new[] { "m_relatedCardsTray", "m_relatedCardList", "m_list" })
        {
            IntPtr next;
            if (!MonoImage.TryReadInstancePtr(mem, cur, curCi, fname, out next) || next == IntPtr.Zero)
                return false;
            cur = next;
            if (!TryClassOf(mem, cur, classes, off, out curCi)) return false;
        }
        return TryReadCardIdListFlexible(mem, cur, classes, off, 1, 16, out ids);
    }

    static bool TryClassOf(
        ProcMem mem, IntPtr obj, Dictionary<string, ClassInfo> classes, MonoOffsets off, out ClassInfo ci)
    {
        ci = null;
        string tname = MonoImage.TypeNameOfObject(mem, obj, off);
        if (!string.IsNullOrEmpty(tname) && classes.TryGetValue(tname, out ci) && ci != null)
            return true;
        IntPtr vt, klass;
        if (!mem.TryReadPtr(obj, out vt) || !mem.TryReadPtr(vt, out klass) || klass == IntPtr.Zero)
            return false;
        return HsData.TryBuildClassPublic(mem, klass, off, out ci);
    }

    static bool TryReadCardIdListFlexible(
        ProcMem mem, IntPtr listObj, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        int minSize, int maxSize, out string[] ids)
    {
        ids = null;
        IntPtr items;
        int size;
        if (!TryListContents(mem, listObj, off, minSize, maxSize, out items, out size))
            return false;
        var acc = new List<string>(size);
        for (int i = 0; i < size; i++)
        {
            IntPtr item;
            if (!mem.TryReadPtr(new IntPtr(items.ToInt64() + i * ProcMem.PtrSize), out item) || item == IntPtr.Zero)
                return false;
            string id = null;
            string asStr;
            if (MonoImage.TryReadMonoString(mem, item, out asStr) && LooksLikeCardId(asStr))
                id = asStr;
            else if (!TryCardIdFromObject(mem, item, classes, off, 0, out id))
                return false;
            if (id.StartsWith("HERO_", StringComparison.OrdinalIgnoreCase)
                && id.IndexOf("bp", StringComparison.OrdinalIgnoreCase) >= 0)
                return false;
            acc.Add(id);
        }
        ids = acc.ToArray();
        return true;
    }

    static bool TryListContents(
        ProcMem mem, IntPtr listObj, MonoOffsets off, int minSize, int maxSize, out IntPtr items, out int size)
    {
        items = IntPtr.Zero;
        size = 0;
        if (listObj == IntPtr.Zero) return false;

        // 1) 常规：按 List`1 字段名解析（非泛型膨胀类时常有效）
        IntPtr vt, klass;
        if (mem.TryReadPtr(listObj, out vt) && mem.TryReadPtr(vt, out klass) && klass != IntPtr.Zero)
        {
            ClassInfo listCi;
            if (HsData.TryBuildClassPublic(mem, klass, off, out listCi)
                && TryListContentsFromClass(mem, listObj, listCi, minSize, maxSize, out items, out size))
                return true;
            // 泛型实例：字段在 generic_class -> container_class 上
            ClassInfo defCi;
            if (TryResolveGenericDefinition(mem, klass, off, out defCi)
                && TryListContentsFromClass(mem, listObj, defCi, minSize, maxSize, out items, out size))
                return true;
        }

        // 2) 硬编码 Mono x64 List`1 布局回退：obj+0x10=_items, +0x18=_size
        //    （Firestone/HearthMirror 同布局；泛型 MonoClass 字段表经常扫不到）
        foreach (var pair in new[]
        {
            new { Items = 0x10, Size = 0x18 },
            new { Items = 0x08, Size = 0x10 },
            new { Items = 0x18, Size = 0x20 },
        })
        {
            int sz;
            IntPtr arr;
            if (!mem.TryReadInt32(new IntPtr(listObj.ToInt64() + pair.Size), out sz)) continue;
            if (sz < minSize || sz > maxSize) continue;
            if (!mem.TryReadPtr(new IntPtr(listObj.ToInt64() + pair.Items), out arr) || arr == IntPtr.Zero)
                continue;
            int count;
            if (!mem.TryReadInt32(new IntPtr(arr.ToInt64() + ProcMem.PtrSize * 3), out count) || count < sz)
                continue;
            size = sz;
            items = new IntPtr(arr.ToInt64() + ProcMem.PtrSize * 4);
            return true;
        }
        return false;
    }

    static bool TryListContentsFromClass(
        ProcMem mem, IntPtr listObj, ClassInfo listCi, int minSize, int maxSize, out IntPtr items, out int size)
    {
        items = IntPtr.Zero;
        size = 0;
        if (listCi == null) return false;
        bool sizeOk = false;
        foreach (var sizeName in new[] { "_size", "m_size", "size" })
        {
            if (MonoImage.TryReadInstanceInt32(mem, listObj, listCi, sizeName, out size)
                && size >= minSize && size <= maxSize)
            {
                sizeOk = true;
                break;
            }
        }
        if (!sizeOk) return false;
        foreach (var itemsName in new[] { "_items", "m_items", "items" })
        {
            IntPtr arr;
            if (!MonoImage.TryReadInstancePtr(mem, listObj, listCi, itemsName, out arr) || arr == IntPtr.Zero)
                continue;
            int count;
            if (!mem.TryReadInt32(new IntPtr(arr.ToInt64() + ProcMem.PtrSize * 3), out count) || count < size)
                continue;
            items = new IntPtr(arr.ToInt64() + ProcMem.PtrSize * 4);
            return true;
        }
        return false;
    }

    /// <summary>
    /// Mono 泛型实例：klass->generic_class->container_class 上才有真正的字段表。
    /// 偏移与 UnitySpy TypeDefinitionMonoGenericClass / 常见 0xF0 试探对齐。
    /// </summary>
    static bool TryResolveGenericDefinition(ProcMem mem, IntPtr klass, MonoOffsets off, out ClassInfo defCi)
    {
        defCi = null;
        foreach (int gOff in new[] { 0xF0, 0xE8, 0x100, 0xD8 })
        {
            IntPtr genericClass;
            if (!mem.TryReadPtr(new IntPtr(klass.ToInt64() + gOff), out genericClass) || genericClass == IntPtr.Zero)
                continue;
            foreach (int cOff in new[] { 0x0, 0x8 })
            {
                IntPtr container;
                if (!mem.TryReadPtr(new IntPtr(genericClass.ToInt64() + cOff), out container) || container == IntPtr.Zero)
                    continue;
                if (container == klass) continue;
                ClassInfo ci;
                if (!HsData.TryBuildClassPublic(mem, container, off, out ci) || ci.Fields == null)
                    continue;
                bool hasSize = false, hasItems = false;
                foreach (var f in ci.Fields)
                {
                    if (f.Name == "_size" || f.Name == "m_size") hasSize = true;
                    if (f.Name == "_items" || f.Name == "m_items") hasItems = true;
                }
                if (hasSize && hasItems)
                {
                    defCi = ci;
                    return true;
                }
            }
        }
        return false;
    }

    static readonly string[] CardIdFieldNames =
    {
        "m_cardId", "m_cardID", "cardId", "CardId", "<CardId>k__BackingField", "m_CardId",
    };

    /// <summary>每帧对象探针预算（A-11）：偏移错配时深度 3 × 512 字段的递归不能耗数分钟。</summary>
    static int _probeBudget;
    public const int ProbeBudgetPerCapture = 6000;

    public static void ResetProbeBudget()
    {
        _probeBudget = ProbeBudgetPerCapture;
    }

    static bool TryCardIdFromObject(
        ProcMem mem, IntPtr obj, Dictionary<string, ClassInfo> classes, MonoOffsets off, int depth,
        out string id)
    {
        return TryCardIdFromObject(mem, obj, classes, off, depth, new HashSet<long>(), out id);
    }

    static bool TryCardIdFromObject(
        ProcMem mem, IntPtr obj, Dictionary<string, ClassInfo> classes, MonoOffsets off, int depth,
        HashSet<long> visited, out string id)
    {
        id = null;
        if (obj == IntPtr.Zero || depth > 3) return false;
        // A-11：visited 防对象图成环重复探针；预算耗尽直接放弃本帧
        if (!visited.Add(obj.ToInt64())) return false;
        if (_probeBudget <= 0) return false;
        _probeBudget--;
        IntPtr vt, klass;
        if (!mem.TryReadPtr(obj, out vt) || !mem.TryReadPtr(vt, out klass)) return false;
        ClassInfo ci;
        if (!classes.TryGetValue(MonoImage.TypeNameOfObject(mem, obj, off) ?? "", out ci))
        {
            if (!HsData.TryBuildClassPublic(mem, klass, off, out ci)) return false;
        }
        if (TryCardIdFields(mem, obj, ci, out id)) return true;

        // HearthMirror 经典路径：choice.m_actor.m_entityDef.m_cardId；或 Actor 自身带 m_entityDef。
        foreach (var chain in new[]
        {
            new[] { "m_actor", "m_entityDef" },
            new[] { "m_entityDef" },
            new[] { "m_actor" },
        })
        {
            IntPtr cur = obj;
            ClassInfo curCi = ci;
            bool ok = true;
            foreach (var fname in chain)
            {
                IntPtr next;
                if (!MonoImage.TryReadInstancePtr(mem, cur, curCi, fname, out next) || next == IntPtr.Zero)
                {
                    ok = false;
                    break;
                }
                cur = next;
                if (!TryClassOf(mem, cur, classes, off, out curCi))
                {
                    ok = false;
                    break;
                }
            }
            if (ok && TryCardIdFields(mem, cur, curCi, out id)) return true;
            if (ok && depth < 3 && TryCardIdFromObject(mem, cur, classes, off, depth + 1, visited, out id))
                return true;
        }

        if (ci.Fields != null)
        {
            foreach (var f in ci.Fields)
            {
                if (f.IsStatic) continue;
                IntPtr child;
                if (!mem.TryReadPtr(new IntPtr(obj.ToInt64() + f.Offset), out child) || child == IntPtr.Zero)
                    continue;
                string s;
                if (MonoImage.TryReadMonoString(mem, child, out s) && LooksLikeCardId(s))
                {
                    id = s;
                    return true;
                }
                if (depth < 3 && TryCardIdFromObject(mem, child, classes, off, depth + 1, visited, out id))
                    return true;
            }
        }
        return false;
    }

    static bool TryCardIdFields(ProcMem mem, IntPtr obj, ClassInfo ci, out string id)
    {
        id = null;
        if (obj == IntPtr.Zero || ci == null) return false;
        foreach (var fname in CardIdFieldNames)
        {
            IntPtr str;
            if (!MonoImage.TryReadInstancePtr(mem, obj, ci, fname, out str) || str == IntPtr.Zero)
                continue;
            string s;
            if (MonoImage.TryReadMonoString(mem, str, out s) && LooksLikeCardId(s))
            {
                id = s;
                return true;
            }
        }
        return false;
    }

    static bool LooksLikeCardId(string s)
    {
        if (string.IsNullOrEmpty(s) || s.Length < 3 || s.Length > 80) return false;
        char c0 = s[0];
        if (!((c0 >= 'A' && c0 <= 'Z') || (c0 >= 'a' && c0 <= 'z'))) return false;
        for (int i = 1; i < s.Length; i++)
        {
            char ch = s[i];
            if (!((ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9') || ch == '_'))
                return false;
        }
        return true;
    }

    public static bool TryReadHover(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off, out string cardId)
    {
        cardId = null;
        foreach (var className in new[] { "InputManager", "GameState", "InputMgr" })
        {
            ClassInfo ci;
            if (!classes.TryGetValue(className, out ci)) continue;
            IntPtr inst = IntPtr.Zero;
            foreach (var fname in new[] { "s_instance", "sInstance", "<s_instance>k__BackingField", "m_instance" })
            {
                if (MonoImage.TryReadStaticPtr(mem, ci, off, fname, out inst) && inst != IntPtr.Zero)
                    break;
            }
            if (inst == IntPtr.Zero) continue;
            foreach (var field in new[] {
                "m_mousedOverCard", "m_mousedOverEntity", "m_hoveredCard", "m_overCard",
                "MousedOverCard", "HoveredCard", "<MousedOverCard>k__BackingField"
            })
            {
                IntPtr obj;
                if (!MonoImage.TryReadInstancePtr(mem, inst, ci, field, out obj) || obj == IntPtr.Zero)
                    continue;
                string id;
                if (TryCardIdFromObject(mem, obj, classes, off, 0, out id))
                {
                    cardId = id;
                    return true;
                }
            }
        }
        return false;
    }

    public static bool TryReadShop(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off, out string[] ids)
    {
        ids = null;
        foreach (var className in new[] { "BaconBoard", "MinionShop", "TavernMinionBoard", "ShopBoard" })
        {
            ClassInfo ci;
            if (!classes.TryGetValue(className, out ci)) continue;
            IntPtr inst = IntPtr.Zero;
            foreach (var fname in new[] { "s_instance", "sInstance", "<s_instance>k__BackingField", "m_instance" })
            {
                if (MonoImage.TryReadStaticPtr(mem, ci, off, fname, out inst) && inst != IntPtr.Zero)
                    break;
            }
            if (inst == IntPtr.Zero) continue;
            foreach (var field in new[] { "m_minions", "m_cards", "m_shopMinions", "m_board" })
            {
                IntPtr list;
                if (!MonoImage.TryReadInstancePtr(mem, inst, ci, field, out list) || list == IntPtr.Zero)
                    continue;
                string[] got;
                if (TryReadCardIdListFlexible(mem, list, classes, off, 1, 7, out got))
                {
                    ids = got;
                    return true;
                }
            }
        }
        return false;
    }

    /// <summary>
    /// GameState 上的 AvailableRaces（List&lt;TAG_RACE&gt; / List&lt;int&gt;）。
    /// 读不到就当没有——Node 侧回退日志 BACON_SUBSET_* / seenRaces。
    /// </summary>
    public static bool TryReadAvailableRaces(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off, out int[] races)
    {
        races = null;
        ClassInfo ci;
        if (!classes.TryGetValue("GameState", out ci)) return false;
        IntPtr inst = IntPtr.Zero;
        foreach (var fname in new[] { "s_instance", "sInstance", "<s_instance>k__BackingField", "m_instance" })
        {
            if (MonoImage.TryReadStaticPtr(mem, ci, off, fname, out inst) && inst != IntPtr.Zero)
                break;
        }
        if (inst == IntPtr.Zero) return false;
        foreach (var field in new[] {
            "m_availableRaces", "AvailableRaces", "m_races", "m_validRaces",
            "<AvailableRaces>k__BackingField", "m_AvailableRaces"
        })
        {
            IntPtr list;
            if (!MonoImage.TryReadInstancePtr(mem, inst, ci, field, out list) || list == IntPtr.Zero)
                continue;
            int[] got;
            if (TryReadIntList(mem, list, off, 2, 8, out got))
            {
                races = got;
                return true;
            }
        }
        return false;
    }

    static bool TryReadIntList(
        ProcMem mem, IntPtr listObj, MonoOffsets off, int minSize, int maxSize, out int[] values)
    {
        values = null;
        IntPtr items;
        int size;
        if (!TryListContents(mem, listObj, off, minSize, maxSize, out items, out size)) return false;
        var acc = new List<int>(size);
        for (int i = 0; i < size; i++)
        {
            int n;
            // List<int>/List<enum>：元素 4 字节；偶尔装箱成对象再读首字段。
            if (mem.TryReadInt32(new IntPtr(items.ToInt64() + i * 4), out n) && n > 0 && n < 256)
            {
                acc.Add(n);
                continue;
            }
            IntPtr boxed;
            if (!mem.TryReadPtr(new IntPtr(items.ToInt64() + i * ProcMem.PtrSize), out boxed) || boxed == IntPtr.Zero)
                continue;
            if (mem.TryReadInt32(new IntPtr(boxed.ToInt64() + ProcMem.PtrSize * 2), out n) && n > 0 && n < 256)
                acc.Add(n);
        }
        if (acc.Count < minSize) return false;
        values = acc.ToArray();
        return true;
    }
}

/// <summary>L3：SceneMgr.m_mode + NetCache MedalInfo / BaconRating（尽力）。</summary>
internal static class HsData
{
    public static void TryRead(
        ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        out int? scene, out string rankJson, out int? bgRating)
    {
        scene = null;
        rankJson = null;
        bgRating = null;

        ClassInfo sceneMgr;
        if (classes.TryGetValue("SceneMgr", out sceneMgr))
        {
            IntPtr inst = IntPtr.Zero;
            foreach (var fname in new[] { "s_instance", "sInstance", "<s_instance>k__BackingField", "m_instance" })
            {
                if (MonoImage.TryReadStaticPtr(mem, sceneMgr, off, fname, out inst) && inst != IntPtr.Zero)
                    break;
            }
            if (inst != IntPtr.Zero)
            {
                int mode;
                foreach (var fname in new[] { "m_mode", "mode", "<m_mode>k__BackingField" })
                {
                    if (MonoImage.TryReadInstanceInt32(mem, inst, sceneMgr, fname, out mode))
                    {
                        scene = mode;
                        break;
                    }
                }
            }
        }

        // NetCache.s_instance → m_netCache（字典）→ 找 MedalInfo / BaconRating
        ClassInfo netCache;
        if (!classes.TryGetValue("NetCache", out netCache)) return;
        IntPtr ncInst;
        if (!MonoImage.TryReadStaticPtr(mem, netCache, off, "s_instance", out ncInst) || ncInst == IntPtr.Zero)
            return;

        IntPtr mapObj;
        if (!MonoImage.TryReadInstancePtr(mem, ncInst, netCache, "m_netCache", out mapObj) || mapObj == IntPtr.Zero)
            return;

        // 字典对象：用其 vtable 找类型，再找 _entries / entries 字段
        IntPtr mapVtable, mapKlass;
        if (!mem.TryReadPtr(mapObj, out mapVtable) || !mem.TryReadPtr(mapVtable, out mapKlass)) return;

        ClassInfo mapClass;
        if (!TryBuildClass(mem, mapKlass, off, out mapClass)) return;

        IntPtr entriesArr = IntPtr.Zero;
        foreach (var fname in new[] { "_entries", "entries" })
        {
            if (MonoImage.TryReadInstancePtr(mem, mapObj, mapClass, fname, out entriesArr) && entriesArr != IntPtr.Zero)
                break;
        }
        if (entriesArr == IntPtr.Zero) return;

        // MonoArray: header 2ptr + bounds + max_length(nint) + data
        int count;
        if (!mem.TryReadInt32(new IntPtr(entriesArr.ToInt64() + ProcMem.PtrSize * 3), out count)) return;
        if (count < 0 || count > 4096) return;
        IntPtr dataStart = new IntPtr(entriesArr.ToInt64() + ProcMem.PtrSize * 4);

        // Entry 布局粗估：hashCode(4)+next(4)+padding + key(ptr) + value(ptr) ≈ 0x18 或 0x20
        // 用多种 stride 尝试匹配类型名
        int? stdLeague = null, stdStars = null, stdLegend = null;
        int? wildLeague = null, wildStars = null, wildLegend = null;

        foreach (int stride in new[] { 0x18, 0x20, 0x28 })
        {
            for (int i = 0; i < count; i++)
            {
                IntPtr entry = new IntPtr(dataStart.ToInt64() + i * stride);
                int hash;
                if (!mem.TryReadInt32(entry, out hash)) continue;
                if (hash < 0) continue; // 空槽

                // value 通常在 entry + 0x10 或 0x18
                foreach (int valOff in new[] { 0x10, 0x18 })
                {
                    IntPtr val;
                    if (!mem.TryReadPtr(new IntPtr(entry.ToInt64() + valOff), out val) || val == IntPtr.Zero)
                        continue;
                    string tname = MonoImage.TypeNameOfObject(mem, val, off);
                    if (string.IsNullOrEmpty(tname)) continue;

                    if (tname.IndexOf("MedalInfo", StringComparison.OrdinalIgnoreCase) >= 0
                        && tname.IndexOf("Bacon", StringComparison.OrdinalIgnoreCase) < 0)
                    {
                        TryReadMedal(mem, val, classes, off,
                            ref stdLeague, ref stdStars, ref stdLegend,
                            ref wildLeague, ref wildStars, ref wildLegend);
                    }
                    else if (tname.IndexOf("BaconRating", StringComparison.OrdinalIgnoreCase) >= 0
                             || tname.IndexOf("Bacon", StringComparison.OrdinalIgnoreCase) >= 0
                                && tname.IndexOf("Rating", StringComparison.OrdinalIgnoreCase) >= 0)
                    {
                        int r;
                        if (TryReadBgRating(mem, val, classes, off, out r))
                            bgRating = r;
                    }
                }
            }
            if (stdLeague.HasValue || wildLeague.HasValue || bgRating.HasValue) break;
        }

        if (stdLeague.HasValue || wildLeague.HasValue || stdLegend.HasValue || wildLegend.HasValue)
        {
            var sb = new StringBuilder();
            sb.Append('{');
            sb.Append("\"standard\":{");
            sb.Append("\"league\":").Append(stdLeague.HasValue ? stdLeague.Value.ToString() : "null").Append(',');
            sb.Append("\"stars\":").Append(stdStars.HasValue ? stdStars.Value.ToString() : "null").Append(',');
            sb.Append("\"legend\":").Append(stdLegend.HasValue ? stdLegend.Value.ToString() : "null");
            sb.Append("},\"wild\":{");
            sb.Append("\"league\":").Append(wildLeague.HasValue ? wildLeague.Value.ToString() : "null").Append(',');
            sb.Append("\"stars\":").Append(wildStars.HasValue ? wildStars.Value.ToString() : "null").Append(',');
            sb.Append("\"legend\":").Append(wildLegend.HasValue ? wildLegend.Value.ToString() : "null");
            sb.Append("}}");
            rankJson = sb.ToString();
        }
    }

    /// <summary>按 MonoClass 地址缓存已构建的字段表（A-11）；随类表缓存一起清空。只缓存有字段的结果。</summary>
    static readonly Dictionary<long, ClassInfo> _builtClasses = new Dictionary<long, ClassInfo>();
    const int MaxBuiltClasses = 4096;

    public static void ClearBuiltClassCache()
    {
        _builtClasses.Clear();
    }

    public static bool TryBuildClassPublic(ProcMem mem, IntPtr def, MonoOffsets off, out ClassInfo ci)
    {
        ci = null;
        if (def == IntPtr.Zero) return false;
        long key = def.ToInt64();
        if (_builtClasses.TryGetValue(key, out ci) && ci != null) return true;
        if (!TryBuildClass(mem, def, off, out ci)) return false;
        if (ci.Fields != null && ci.Fields.Count > 0)
        {
            if (_builtClasses.Count >= MaxBuiltClasses) _builtClasses.Clear();
            _builtClasses[key] = ci;
        }
        return true;
    }

    static bool TryBuildClass(ProcMem mem, IntPtr def, MonoOffsets off, out ClassInfo ci)
    {
        // 与 MonoImage.TryReadClass 同套字段偏移试探，避免嵌套 Actor/EntityDef 读空字段表。
        ci = null;
        IntPtr namePtr;
        if (!mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionName), out namePtr)) return false;
        string name;
        if (!mem.TryReadAscii(namePtr, out name)) return false;

        int fieldCount = 0;
        IntPtr firstField = IntPtr.Zero;
        int[] countOffs = { off.TypeDefinitionFieldCount, 0xE0, 0xF0, 0x100, 0xD8, 0xA4, 0x94 };
        int[] fieldsOffs = { off.TypeDefinitionFields, 0x98, 0xA0, 0x90, 0x88, 0x60 };
        foreach (int cOff in countOffs)
        {
            int fc;
            if (!mem.TryReadInt32(new IntPtr(def.ToInt64() + cOff), out fc)) continue;
            if (fc <= 0 || fc > 512) continue;
            foreach (int fOff in fieldsOffs)
            {
                IntPtr fp;
                if (!mem.TryReadPtr(new IntPtr(def.ToInt64() + fOff), out fp) || fp == IntPtr.Zero) continue;
                IntPtr nameProbe;
                if (!mem.TryReadPtr(new IntPtr(fp.ToInt64() + ProcMem.PtrSize), out nameProbe)) continue;
                string probe;
                if (!mem.TryReadAscii(nameProbe, out probe) || string.IsNullOrEmpty(probe) || probe.Length > 80)
                    continue;
                bool ok = true;
                for (int k = 0; k < probe.Length; k++)
                {
                    char ch = probe[k];
                    if (!(char.IsLetterOrDigit(ch) || ch == '_' || ch == '<' || ch == '>' || ch == '`'))
                    {
                        ok = false;
                        break;
                    }
                }
                if (!ok) continue;
                fieldCount = fc;
                firstField = fp;
                break;
            }
            if (firstField != IntPtr.Zero) break;
        }

        var fields = new List<FieldInfo>();
        if (fieldCount > 0 && firstField != IntPtr.Zero)
        {
            for (int i = 0; i < fieldCount; i++)
            {
                IntPtr fieldAddr = new IntPtr(firstField.ToInt64() + i * off.TypeDefinitionFieldSize);
                IntPtr typePtr, fnamePtr;
                if (!mem.TryReadPtr(fieldAddr, out typePtr) || typePtr == IntPtr.Zero)
                {
                    fieldAddr = new IntPtr(firstField.ToInt64() + i * 0x10);
                    if (!mem.TryReadPtr(fieldAddr, out typePtr) || typePtr == IntPtr.Zero) break;
                }
                if (!mem.TryReadPtr(new IntPtr(fieldAddr.ToInt64() + ProcMem.PtrSize), out fnamePtr)) break;
                string fname;
                if (!mem.TryReadAscii(fnamePtr, out fname) || string.IsNullOrEmpty(fname)) continue;
                int foff;
                if (!mem.TryReadInt32(new IntPtr(fieldAddr.ToInt64() + ProcMem.PtrSize * 3), out foff)) continue;
                uint attrs;
                if (!mem.TryReadUInt32(new IntPtr(typePtr.ToInt64() + ProcMem.PtrSize), out attrs)) continue;
                fields.Add(new FieldInfo
                {
                    Name = fname,
                    Offset = foff,
                    IsStatic = (attrs & 0x10) == 0x10,
                    TypeCode = (byte)(0xff & (attrs >> 16)),
                });
            }
        }
        // 合并父类字段（一层即可）
        IntPtr parent;
        if (mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionParent), out parent) && parent != IntPtr.Zero)
        {
            ClassInfo parentCi;
            if (TryBuildClassShallow(mem, parent, off, out parentCi) && parentCi.Fields != null)
                fields.AddRange(parentCi.Fields);
        }

        ci = new ClassInfo { Address = def, Name = name, Fields = fields };
        return true;
    }

    static bool TryBuildClassShallow(ProcMem mem, IntPtr def, MonoOffsets off, out ClassInfo ci)
    {
        ci = null;
        int fieldCount = 0;
        mem.TryReadInt32(new IntPtr(def.ToInt64() + off.TypeDefinitionFieldCount), out fieldCount);
        var fields = new List<FieldInfo>();
        IntPtr firstField;
        if (fieldCount > 0 && fieldCount < 512
            && mem.TryReadPtr(new IntPtr(def.ToInt64() + off.TypeDefinitionFields), out firstField)
            && firstField != IntPtr.Zero)
        {
            for (int i = 0; i < fieldCount; i++)
            {
                IntPtr fieldAddr = new IntPtr(firstField.ToInt64() + i * off.TypeDefinitionFieldSize);
                IntPtr typePtr, fnamePtr;
                if (!mem.TryReadPtr(fieldAddr, out typePtr) || typePtr == IntPtr.Zero) break;
                if (!mem.TryReadPtr(new IntPtr(fieldAddr.ToInt64() + ProcMem.PtrSize), out fnamePtr)) break;
                string fname;
                if (!mem.TryReadAscii(fnamePtr, out fname)) continue;
                int foff;
                mem.TryReadInt32(new IntPtr(fieldAddr.ToInt64() + ProcMem.PtrSize * 3), out foff);
                uint attrs;
                mem.TryReadUInt32(new IntPtr(typePtr.ToInt64() + ProcMem.PtrSize), out attrs);
                fields.Add(new FieldInfo
                {
                    Name = fname,
                    Offset = foff,
                    IsStatic = (attrs & 0x10) == 0x10,
                    TypeCode = (byte)(0xff & (attrs >> 16)),
                });
            }
        }
        ci = new ClassInfo { Address = def, Fields = fields };
        return true;
    }

    static void TryReadMedal(
        ProcMem mem, IntPtr medalObj, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        ref int? stdLeague, ref int? stdStars, ref int? stdLegend,
        ref int? wildLeague, ref int? wildStars, ref int? wildLegend)
    {
        ClassInfo medalCi;
        if (!classes.TryGetValue("NetCacheMedalInfo", out medalCi)
            && !classes.TryGetValue("MedalInfo", out medalCi))
        {
            // 从对象自身类型构建
            IntPtr vt, klass;
            if (!mem.TryReadPtr(medalObj, out vt) || !mem.TryReadPtr(vt, out klass)) return;
            if (!TryBuildClass(mem, klass, off, out medalCi)) return;
        }

        // 常见字段：Standard / Wild 为嵌套对象，或扁平 StarLevel* 等
        IntPtr stdPtr, wildPtr;
        if (MonoImage.TryReadInstancePtr(mem, medalObj, medalCi, "Standard", out stdPtr) && stdPtr != IntPtr.Zero)
            ReadMedalFormat(mem, stdPtr, classes, off, ref stdLeague, ref stdStars, ref stdLegend);
        if (MonoImage.TryReadInstancePtr(mem, medalObj, medalCi, "Wild", out wildPtr) && wildPtr != IntPtr.Zero)
            ReadMedalFormat(mem, wildPtr, classes, off, ref wildLeague, ref wildStars, ref wildLegend);

        // 扁平后备
        if (!stdLeague.HasValue)
        {
            int v;
            if (MonoImage.TryReadInstanceInt32(mem, medalObj, medalCi, "Standard", out v)) { /* enum skip */ }
            foreach (var n in new[] { "StarLevel", "LeagueId", "LegendRank" })
            {
                if (MonoImage.TryReadInstanceInt32(mem, medalObj, medalCi, n, out v))
                {
                    if (n == "LeagueId") stdLeague = v;
                    else if (n == "StarLevel") stdStars = v;
                    else if (n == "LegendRank") stdLegend = v;
                }
            }
        }
    }

    static void ReadMedalFormat(
        ProcMem mem, IntPtr fmtObj, Dictionary<string, ClassInfo> classes, MonoOffsets off,
        ref int? league, ref int? stars, ref int? legend)
    {
        IntPtr vt, klass;
        if (!mem.TryReadPtr(fmtObj, out vt) || !mem.TryReadPtr(vt, out klass)) return;
        ClassInfo ci;
        if (!TryBuildClass(mem, klass, off, out ci)) return;
        int v;
        if (MonoImage.TryReadInstanceInt32(mem, fmtObj, ci, "LeagueId", out v)) league = v;
        else if (MonoImage.TryReadInstanceInt32(mem, fmtObj, ci, "League", out v)) league = v;
        if (MonoImage.TryReadInstanceInt32(mem, fmtObj, ci, "StarLevel", out v)) stars = v;
        else if (MonoImage.TryReadInstanceInt32(mem, fmtObj, ci, "Stars", out v)) stars = v;
        if (MonoImage.TryReadInstanceInt32(mem, fmtObj, ci, "LegendRank", out v)) legend = v;
    }

    static bool TryReadBgRating(
        ProcMem mem, IntPtr obj, Dictionary<string, ClassInfo> classes, MonoOffsets off, out int rating)
    {
        rating = 0;
        ClassInfo ci;
        if (!classes.TryGetValue("NetCacheBaconRatingInfo", out ci))
        {
            IntPtr vt, klass;
            if (!mem.TryReadPtr(obj, out vt) || !mem.TryReadPtr(vt, out klass)) return false;
            if (!TryBuildClass(mem, klass, off, out ci)) return false;
        }
        foreach (var n in new[] { "Rating", "m_rating", "BaconRating" })
        {
            if (MonoImage.TryReadInstanceInt32(mem, obj, ci, n, out rating)) return true;
        }
        return false;
    }
}

/// <summary>侧车版本与偏移方案标识：随首行握手上报，供 Node 侧判断「等待适配」。</summary>
internal static class SidecarInfo
{
    /// <summary>侧车协议/实现版本。无握手行的历史构建视为 0.1.x；输出协议变化时递增。</summary>
    public const string Version = "0.5.4";
    /// <summary>内置 Mono 结构偏移方案：Unity 2019/20 与 2021/22 两套 x64（对齐 UnitySpy；v2 修正 NextClassCache）。</summary>
    public const string OffsetsSchema = "unity2019-22/v2";
    /// <summary>能力清单：快照可能出现的关键字段。</summary>
    public const string CapabilitiesJson = "[\"scene\",\"rank\",\"bgRating\",\"arenaDraft\",\"hoverCard\",\"bgShop\",\"bgRaces\"]";

    /// <summary>
    /// 首行握手 JSON。老 Node 会把它当普通行解析（无 attached → 视为未连接），
    /// 只发生在进程启动瞬间、与冷启动初始状态一致，无副作用。
    /// </summary>
    public static string HelloLine()
    {
        return "{\"ok\":true,\"hello\":true"
            + ",\"sidecarVersion\":\"" + Version + "\""
            + ",\"offsetsSchema\":\"" + OffsetsSchema + "\""
            + ",\"capabilities\":" + CapabilitiesJson
            + "}";
    }
}

internal static class Snapshot
{
    /// <summary>连续「attached 且已进入 Mono 解析、但 scene/rank/bgRating/arenaDraft 全空」的轮询数。</summary>
    static int _criticalNullStreak;
    /// <summary>疑点诊断已发出：只发一次，直到任一关键读取恢复或进程脱离后复位。</summary>
    static bool _diagSent;
    /// <summary>普通轮询 2s 一次，连续 10 次全空 ≈ 20s，足以跨过登录/场景加载期，降低误报。</summary>
    const int CriticalNullThreshold = 10;

    static void ResetDiag()
    {
        _criticalNullStreak = 0;
        _diagSent = false;
    }

    static Dictionary<string, ClassInfo> _classCache;
    static IntPtr _classCacheImage;
    static int _classCachePid;
    /// <summary>上次全量 LoadClasses 的 TickCount；非竞技场重扫退避用。</summary>
    static int _classCacheTick;
    const int ClassCacheRescanMinMs = 30000;

    static void ClearClassCache()
    {
        _classCache = null;
        _classCacheImage = IntPtr.Zero;
        _classCachePid = 0;
        _classCacheTick = 0;
        HsData.ClearBuiltClassCache();
    }

    /// <summary>SceneMgr.Mode.DRAFT（HDT/Firestone 枚举；8 是 FRIENDLY，不能拿来判选秀）。</summary>
    public const int SceneDraft = 10;

    // --- 上一帧结构化结果（A-19）：主循环据此定轮询周期，不再反解自己生成的 JSON ---
    public static bool LastAttached;
    public static bool LastHasCritical;
    /// <summary>选秀 / 悬停等需要 200 ms 周期的热态</summary>
    public static bool LastHot;
    public static bool LastSuspect;

    // --- A-02 / A-08：附着缓存——进程句柄、mono 模块、根域函数 / 根域 / Assembly-CSharp image 与偏移方案 ---
    static ProcMem _mem;
    static int _attachedPid;
    static ModuleInfo _attachedMono;
    static IntPtr _rootFn;
    static IntPtr _domain;
    static IntPtr _image;
    static MonoOffsets _used;
    static int _assemblies;
    static bool _foundAsm;

    static void DetachCached()
    {
        if (_mem != null)
        {
            try { _mem.Dispose(); } catch { }
            _mem = null;
        }
        _attachedPid = 0;
        _attachedMono = default(ModuleInfo);
        _rootFn = IntPtr.Zero;
        _domain = IntPtr.Zero;
        _image = IntPtr.Zero;
        _used = null;
        _assemblies = 0;
        _foundAsm = false;
        _draftRescanTick = 0;
        _draftRescanCount = 0;
        ClearClassCache();
    }

    static bool ProcessAlive(int pid)
    {
        if (pid <= 0) return false;
        try
        {
            using (var p = Process.GetProcessById(pid))
            {
                return !p.HasExited;
            }
        }
        catch
        {
            return false;
        }
    }

    // --- A-03：选秀读空重扫的独立退避与次数上限 ---
    static int _draftRescanTick;
    static int _draftRescanCount;
    const int DraftRescanMinMs = 5000;
    const int DraftRescanMaxPerAttach = 12;

    static bool DraftRescanAllowed()
    {
        if (_draftRescanCount >= DraftRescanMaxPerAttach) return false;
        int now = Environment.TickCount;
        int elapsed = unchecked(now - _draftRescanTick);
        if (_draftRescanTick != 0 && elapsed >= 0 && elapsed < DraftRescanMinMs) return false;
        _draftRescanTick = now;
        _draftRescanCount++;
        return true;
    }

    /// <summary>选秀期重扫：只丢类表本身，保留非竞技场路径的 30 s 退避时间戳语义由 LoadClassesCached 重设。</summary>
    static Dictionary<string, ClassInfo> RescanClasses(ProcMem mem, IntPtr image, MonoOffsets used, int pid)
    {
        _classCache = null;
        _classCacheImage = IntPtr.Zero;
        _classCachePid = 0;
        HsData.ClearBuiltClassCache();
        return LoadClassesCached(mem, image, used, pid);
    }

    static bool HasArenaClass(Dictionary<string, ClassInfo> classes)
    {
        if (classes == null) return false;
        return classes.ContainsKey("DraftDisplay")
            || classes.ContainsKey("DraftManager")
            || classes.ContainsKey("ArenaDraftManager");
    }

    static void RefreshArenaVTables(ProcMem mem, Dictionary<string, ClassInfo> classes, MonoOffsets off)
    {
        if (classes == null) return;
        foreach (var name in new[] { "DraftDisplay", "DraftManager", "ArenaDraftManager" })
        {
            ClassInfo ci;
            if (classes.TryGetValue(name, out ci) && ci != null)
                MonoImage.TryEnsureVTable(mem, ci, off);
        }
    }

    static Dictionary<string, ClassInfo> LoadClassesCached(ProcMem mem, IntPtr image, MonoOffsets used, int pid)
    {
        if (_classCache != null
            && _classCachePid == pid
            && _classCacheImage == image
            && _classCache.ContainsKey("SceneMgr"))
        {
            // 首次扫表时常在 HUB：DraftDisplay 可能尚未进 Mono 类表，或 VTable 仍为 0。
            // 有竞技场类则就地补 VTable 并即时复用。
            if (HasArenaClass(_classCache))
            {
                RefreshArenaVTables(mem, _classCache, used);
                return _classCache;
            }
            // 非竞技场：全量重扫加时间退避，避免每秒扫十万桶把 Unity 拖死。
            int elapsed = unchecked(Environment.TickCount - _classCacheTick);
            if (_classCacheTick != 0 && elapsed >= 0 && elapsed < ClassCacheRescanMinMs)
                return _classCache;
        }
        var loaded = MonoImage.LoadClasses(mem, image, used);
        _classCache = loaded;
        _classCacheImage = image;
        _classCachePid = pid;
        _classCacheTick = Environment.TickCount;
        RefreshArenaVTables(mem, loaded, used);
        return loaded;
    }

    static bool HasAnyPackage(string[][] packages)
    {
        if (packages == null) return false;
        for (int i = 0; i < packages.Length; i++)
        {
            if (packages[i] != null && packages[i].Length > 0) return true;
        }
        return false;
    }

    static void AppendJsonString(StringBuilder sb, string s)
    {
        Json.AppendString(sb, s);
    }

    static void AppendJsonStringArray(StringBuilder sb, string[] items)
    {
        sb.Append('[');
        if (items != null)
        {
            for (int i = 0; i < items.Length; i++)
            {
                if (i > 0) sb.Append(',');
                AppendJsonString(sb, items[i]);
            }
        }
        sb.Append(']');
    }

    static void AppendArenaDeckSlots(StringBuilder sb, ArenaDeckSlot[] slots)
    {
        sb.Append("{\"slots\":[");
        if (slots != null)
        {
            for (int i = 0; i < slots.Length; i++)
            {
                if (i > 0) sb.Append(',');
                sb.Append("{\"cardId\":");
                AppendJsonString(sb, slots[i].CardId);
                sb.Append(",\"count\":").Append(slots[i].Count).Append('}');
            }
        }
        sb.Append("]}");
    }

    /// <summary>
    /// attached 分支统一收尾：统计连续关键读取全空，达阈值时在本行 JSON 附一次性
    /// {"diag":"offsets-suspect"}。只加信息，不改变任何既有字段与降级行为（fail-safe）。
    /// </summary>
    static string FinishAttached(StringBuilder sb, bool hasCriticalData)
    {
        if (hasCriticalData)
        {
            ResetDiag();
        }
        else
        {
            _criticalNullStreak++;
            if (_criticalNullStreak >= CriticalNullThreshold && !_diagSent)
            {
                _diagSent = true;
                LastSuspect = true;
                sb.Append(",\"diag\":\"offsets-suspect\"");
            }
        }
        LastHasCritical = hasCriticalData;
        sb.Append('}');
        return sb.ToString();
    }

    public static string Capture()
    {
        LastAttached = false;
        LastHasCritical = false;
        LastHot = false;
        LastSuspect = false;
        try
        {
            int pid;
            ModuleInfo mono;
            bool attached;
            // A-08：附着后按 pid 缓存进程句柄与 mono 模块，不再每帧枚举进程 / 两次枚举全部模块
            if (_mem != null && _attachedPid != 0 && ProcessAlive(_attachedPid))
            {
                pid = _attachedPid;
                mono = _attachedMono;
                attached = true;
            }
            else
            {
                DetachCached();
                attached = ProcessFinder.TryFind(out pid, out mono);
                if (attached)
                {
                    try
                    {
                        _mem = new ProcMem(pid);
                        _attachedPid = pid;
                        _attachedMono = mono;
                    }
                    catch
                    {
                        DetachCached();
                        attached = false;
                    }
                }
            }
            LastAttached = attached;

            var sb = new StringBuilder(512);
            sb.Append('{');
            sb.Append("\"ok\":true,");
            sb.Append("\"attached\":").Append(attached ? "true" : "false").Append(',');
            if (pid != 0) sb.Append("\"pid\":").Append(pid).Append(',');
            else sb.Append("\"pid\":null,");
            if (attached)
                sb.Append("\"module\":\"").Append(ProcessFinder.MonoDll).Append(" found\"");
            else
                sb.Append("\"module\":null");

            if (!attached || mono.Base == IntPtr.Zero)
            {
                // 未连接：不属于偏移问题，复位诊断（下次连接重新观察）
                ResetDiag();
                DetachCached();
                sb.Append('}');
                return sb.ToString();
            }

            // 本轮是否读到任一关键字段（scene/rank/bgRating/arenaDraft）
            bool hasCriticalData = false;

            {
                var mem = _mem;

                // A-02：根域函数 / 根域 / Assembly-CSharp image 与偏移方案按进程缓存，只解析一次
                if (_rootFn == IntPtr.Zero && !PeExport.TryGetRootDomainFn(mem, mono, out _rootFn))
                {
                    _rootFn = IntPtr.Zero;
                    sb.Append(",\"assemblies\":0,\"assemblyCSharp\":false");
                    return FinishAttached(sb, false);
                }

                if (_domain == IntPtr.Zero && !MonoDomain.TryGetRootDomain(mem, _rootFn, out _domain))
                {
                    _domain = IntPtr.Zero;
                    sb.Append(",\"assemblies\":0,\"assemblyCSharp\":false");
                    return FinishAttached(sb, false);
                }

                if (!_foundAsm)
                {
                    // 先试 2021/2022 偏移，再回退 2019/2020；Assembly-CSharp 可能晚加载，未命中时下一帧再试
                    MonoOffsets[] candidates = { MonoOffsets.Unity2021_2022_x64(), MonoOffsets.Unity2019_2020_x64() };
                    _used = candidates[0];
                    foreach (var off in candidates)
                    {
                        IntPtr img;
                        int cnt;
                        bool found;
                        if (MonoDomain.TryFindAssemblyImage(mem, _domain, off, "Assembly-CSharp", out img, out cnt, out found))
                        {
                            _assemblies = cnt;
                            if (found)
                            {
                                _image = img;
                                _foundAsm = true;
                                _used = off;
                                break;
                            }
                        }
                    }
                }
                IntPtr image = _image;
                MonoOffsets used = _used;
                bool foundAsm = _foundAsm;

                sb.Append(",\"assemblies\":").Append(_assemblies);
                sb.Append(",\"assemblyCSharp\":").Append(foundAsm ? "true" : "false");

                if (foundAsm && image != IntPtr.Zero)
                {
                    try
                    {
                        var classes = LoadClassesCached(mem, image, used, pid);
                        sb.Append(",\"classCount\":").Append(classes.Count);
                        int? scene;
                        string rankJson;
                        int? bg;
                        HsData.TryRead(mem, classes, used, out scene, out rankJson, out bg);
                        hasCriticalData = scene.HasValue || rankJson != null || bg.HasValue;
                        if (scene.HasValue) sb.Append(",\"scene\":").Append(scene.Value);
                        if (rankJson != null) sb.Append(",\"rank\":").Append(rankJson);
                        if (bg.HasValue) sb.Append(",\"bgRating\":").Append(bg.Value);
                        try
                        {
                            HsArena.ResetProbeBudget();
                            string[] arenaChoices;
                            string[][] arenaPackages;
                            string[] arenaPopup;
                            string arenaMiss;
                            bool? ugActive = null;
                            ArenaDeckSlot[] draftSlots = null, ugDraftSlots = null, ugRedraftSlots = null;
                            string deckMiss = null;
                            bool gotChoices = HsArena.TryRead(
                                mem, classes, used, out arenaChoices, out arenaPackages, out arenaPopup, out arenaMiss)
                                && ((arenaChoices != null && arenaChoices.Length == 3)
                                    || (arenaPopup != null && arenaPopup.Length > 0));
                            bool gotDecks = HsArena.TryReadDraftDecks(
                                mem, classes, used, out ugActive, out draftSlots, out ugDraftSlots, out ugRedraftSlots, out deckMiss);
                            if (gotChoices || gotDecks) _draftRescanCount = 0;
                            // 选秀中读空时重扫类表（补上晚加载的 DraftDisplay）——A-03：独立退避 ≥5 s、每次附着 ≤12 次，
                            // 不再每帧清缓存全量重扫十万桶
                            if ((!gotChoices || !gotDecks) && scene.HasValue && scene.Value == SceneDraft
                                && DraftRescanAllowed())
                            {
                                classes = RescanClasses(mem, image, used, pid);
                                if (!gotChoices)
                                {
                                    gotChoices = HsArena.TryRead(
                                        mem, classes, used, out arenaChoices, out arenaPackages, out arenaPopup, out arenaMiss)
                                        && ((arenaChoices != null && arenaChoices.Length == 3)
                                            || (arenaPopup != null && arenaPopup.Length > 0));
                                }
                                if (!gotDecks)
                                {
                                    gotDecks = HsArena.TryReadDraftDecks(
                                        mem, classes, used, out ugActive, out draftSlots, out ugDraftSlots, out ugRedraftSlots, out deckMiss);
                                }
                            }
                            if (scene.HasValue && scene.Value == SceneDraft) LastHot = true;
                            if (!gotChoices && !gotDecks && scene.HasValue && scene.Value == SceneDraft)
                            {
                                string miss = arenaMiss;
                                if (!string.IsNullOrEmpty(deckMiss))
                                    miss = string.IsNullOrEmpty(miss) ? deckMiss : (miss + ";" + deckMiss);
                                if (!string.IsNullOrEmpty(miss))
                                {
                                    sb.Append(",\"arenaMiss\":");
                                    AppendJsonString(sb, miss);
                                }
                            }
                            if (gotChoices || gotDecks || ugActive.HasValue)
                            {
                                hasCriticalData = true;
                                LastHot = true;
                                sb.Append(",\"arenaDraft\":{");
                                bool first = true;
                                if (arenaChoices != null && arenaChoices.Length == 3)
                                {
                                    sb.Append("\"choices\":[");
                                    for (int i = 0; i < arenaChoices.Length; i++)
                                    {
                                        if (i > 0) sb.Append(',');
                                        AppendJsonString(sb, arenaChoices[i]);
                                    }
                                    sb.Append(']');
                                    first = false;
                                    if (HasAnyPackage(arenaPackages))
                                    {
                                        sb.Append(",\"packages\":[");
                                        for (int i = 0; i < arenaPackages.Length; i++)
                                        {
                                            if (i > 0) sb.Append(',');
                                            AppendJsonStringArray(sb, arenaPackages[i]);
                                        }
                                        sb.Append(']');
                                    }
                                }
                                if (arenaPopup != null && arenaPopup.Length > 0)
                                {
                                    if (!first) sb.Append(',');
                                    sb.Append("\"packagePopup\":");
                                    AppendJsonStringArray(sb, arenaPopup);
                                    first = false;
                                }
                                if (ugActive.HasValue)
                                {
                                    if (!first) sb.Append(',');
                                    sb.Append("\"undergroundActive\":").Append(ugActive.Value ? "true" : "false");
                                    first = false;
                                }
                                if (gotDecks)
                                {
                                    if (!first) sb.Append(',');
                                    sb.Append("\"decks\":{");
                                    bool df = true;
                                    if (draftSlots != null)
                                    {
                                        sb.Append("\"draft\":");
                                        AppendArenaDeckSlots(sb, draftSlots);
                                        df = false;
                                    }
                                    if (ugDraftSlots != null)
                                    {
                                        if (!df) sb.Append(',');
                                        sb.Append("\"undergroundDraft\":");
                                        AppendArenaDeckSlots(sb, ugDraftSlots);
                                        df = false;
                                    }
                                    if (ugRedraftSlots != null)
                                    {
                                        if (!df) sb.Append(',');
                                        sb.Append("\"undergroundRedraft\":");
                                        AppendArenaDeckSlots(sb, ugRedraftSlots);
                                    }
                                    sb.Append('}');
                                }
                                sb.Append('}');
                            }
                            string hoverId;
                            if (HsArena.TryReadHover(mem, classes, used, out hoverId) && hoverId != null)
                            {
                                hasCriticalData = true;
                                LastHot = true;
                                sb.Append(",\"hoverCard\":");
                                AppendJsonString(sb, hoverId);
                            }
                            string[] shopIds;
                            if (HsArena.TryReadShop(mem, classes, used, out shopIds) && shopIds != null && shopIds.Length > 0)
                            {
                                sb.Append(",\"bgShop\":");
                                AppendJsonStringArray(sb, shopIds);
                            }
                            int[] raceInts;
                            if (HsArena.TryReadAvailableRaces(mem, classes, used, out raceInts) && raceInts != null && raceInts.Length > 0)
                            {
                                sb.Append(",\"bgRaces\":[");
                                for (int i = 0; i < raceInts.Length; i++)
                                {
                                    if (i > 0) sb.Append(',');
                                    sb.Append(raceInts[i]);
                                }
                                sb.Append(']');
                            }
                        }
                        catch
                        {
                            // 读不到候选不影响段位/场景
                        }
                        // 诊断：有类表但读不出场景时标一下（便于实机对照字段/偏移）
                        if (!scene.HasValue && classes.ContainsKey("SceneMgr"))
                        {
                            var sm = classes["SceneMgr"];
                            sb.Append(",\"l3note\":\"SceneMgr fields=").Append(sm.Fields.Count)
                              .Append(" vtable=").Append(sm.VTable != IntPtr.Zero ? "1" : "0")
                              .Append(" vtsz=").Append(sm.VTableSize).Append('"');
                        }
                    }
                    catch
                    {
                        // L3 失败不影响 L1/L2
                    }
                }
            }

            return FinishAttached(sb, hasCriticalData);
        }
        catch (Exception ex)
        {
            return Err(ex.Message);
        }
    }

    public static string Err(string msg)
    {
        if (msg == null) msg = "unknown";
        return "{\"ok\":false,\"err\":" + Json.Quote(msg) + "}";
    }
}

internal static class Program
{
    static volatile bool _exit;

    static int Main()
    {
        try
        {
            Console.OutputEncoding = Encoding.UTF8;
            // 首行握手：上报侧车版本 / 偏移方案 / 能力，Node 侧可选解析（老 Node 忽略无副作用）
            Console.WriteLine(SidecarInfo.HelloLine());
            var stdinThread = new Thread(ReadStdin) { IsBackground = true };
            stdinThread.Start();

            while (!_exit)
            {
                string snap = null;
                try
                {
                    snap = Snapshot.Capture();
                    Console.WriteLine(snap);
                }
                catch (Exception ex)
                {
                    snap = Snapshot.Err(ex.Message);
                    Console.WriteLine(snap);
                }
                // 默认 2s。启动期/偏移未读到切勿提到 300ms：全量扫类表会把 Unity 卡在战网「正在运行」。
                // A-19：按 Capture 落下的结构化标志定周期，不再反解自己生成的 JSON（"scene":8 会误命中 80，
                // 且 8 是 FRIENDLY 不是 DRAFT）；优先级：疑点 > 热态 > 有关键数据 > 默认。
                int ticks = PollTicks(
                    Snapshot.LastAttached, Snapshot.LastHasCritical, Snapshot.LastHot, Snapshot.LastSuspect);
                for (int i = 0; i < ticks && !_exit; i++)
                    Thread.Sleep(100);
            }
            return 0;
        }
        catch (Exception ex)
        {
            try { Console.WriteLine(Snapshot.Err(ex.Message)); } catch { }
            return 1;
        }
    }

    /// <summary>轮询周期（×100 ms）。疑点 5 s；选秀 / 悬停 200 ms；附着且有关键数据 1 s；否则 2 s。</summary>
    public static int PollTicks(bool attached, bool hasCritical, bool hot, bool suspect)
    {
        if (suspect) return 50;
        if (attached && hot) return 2;
        if (attached && hasCritical) return 10;
        return 20;
    }

    static void ReadStdin()
    {
        try
        {
            string line;
            while ((line = Console.ReadLine()) != null)
            {
                if (string.Equals(line.Trim(), "exit", StringComparison.OrdinalIgnoreCase))
                    break;
            }
        }
        catch
        {
            // 读 stdin 异常同样视为主进程已离开
        }
        finally
        {
            // A-21：stdin EOF（主进程崩溃 / 管道关闭）无条件退出，避免成为 0.2–2 s 周期轮询的孤儿进程
            _exit = true;
        }
    }
}
