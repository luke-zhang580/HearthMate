param(
  # 发布目录（A-26）。实际产物名恒为 HmReader.<sha256 前 16 位>.exe（不可变产物），
  # current.json 指向它；与 memoryReader.resolveSidecarManifest 的 ^HmReader\.[a-f0-9]{16}\.exe$
  # 以及 package.json extraResources.filter "HmReader.*.exe" 一致。
  # 为兼容旧调用（-OutputPath build\sidecar-dist\HmReader.exe）也接受 .exe 文件路径：只取其目录。
  [string]$OutputPath = 'build\sidecar-dist',
  [Alias('OutDir')]
  [string]$OutputDir = ''
)

# Windows 备选入口：侧车自 2026-09-19 起是 Rust crate（sidecar-rs/），构建与发布逻辑只有
# scripts/build-sidecar.mjs 一份——产物名、current.json 字段与原子发布都在那里。本脚本保留是因为
# 主进程 memoryReader.tryBuildSidecar 在开发态按固定路径 spawn 它，这里只做「找到 node 并转调」。
# 需要 Rust 工具链（rustup + x86_64-pc-windows-msvc 或 -gnu 目标）。
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($OutputDir) { $OutputDir } else { $OutputPath }

$node = Get-Command node -ErrorAction SilentlyContinue
if (-not $node) {
  Write-Error 'node not found; build the sidecar with: node scripts/build-sidecar.mjs --out-dir build\sidecar-dist'
  exit 1
}

& $node.Source (Join-Path $root 'scripts\build-sidecar.mjs') '--out-dir' $target
if ($LASTEXITCODE -ne 0) {
  Write-Error "build-sidecar.mjs failed with exit $LASTEXITCODE"
  exit 1
}
