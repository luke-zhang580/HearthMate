# 使用 Windows 自带 .NET Framework 4.x csc 编译只读内存侧车（零 npm 依赖）
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root 'sidecar\HmReader.cs'
$out = Join-Path $root 'sidecar\HmReader.exe'
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'

if (-not (Test-Path $csc)) {
  Write-Error "csc not found: $csc"
  exit 1
}
if (-not (Test-Path $src)) {
  Write-Error "source not found: $src"
  exit 1
}

& $csc /nologo /optimize+ /target:exe /platform:x64 /out:$out /reference:System.dll /reference:System.Core.dll $src
if ($LASTEXITCODE -ne 0) {
  Write-Error "csc failed with exit $LASTEXITCODE"
  exit $LASTEXITCODE
}
Write-Host "Built $out"
