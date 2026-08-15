param(
  [string]$OutputPath = 'build\sidecar-dist\HmReader.exe'
)

# 使用 Windows 自带 .NET Framework 4.x csc 编译只读内存侧车（零 npm 依赖）
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root 'sidecar\HmReader.cs'
$out = if ([System.IO.Path]::IsPathRooted($OutputPath)) {
  $OutputPath
} else {
  Join-Path $root $OutputPath
}
$outDir = Split-Path -Parent $out
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# 依次探测：64 位 Framework → 32 位 Framework → vswhere 定位的 VS/BuildTools Roslyn csc
# （32 位 csc 也能产出 /platform:x64 的程序集，编译器自身位数不影响目标平台）
function Find-Csc {
  $candidates = @(
    (Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'),
    (Join-Path $env:WINDIR 'Microsoft.NET\Framework\v4.0.30319\csc.exe')
  )
  foreach ($c in $candidates) {
    if (Test-Path $c) { return $c }
  }
  $pf86 = ${env:ProgramFiles(x86)}
  if ($pf86) {
    $vswhere = Join-Path $pf86 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
      try {
        $found = & $vswhere -latest -products * -find 'MSBuild\**\Roslyn\csc.exe' |
          Select-Object -First 1
        if ($found -and (Test-Path $found)) { return $found }
      } catch {
        # vswhere 探测失败不致命，继续返回未找到
      }
    }
  }
  return $null
}

function Get-Sha256Hex([byte[]]$Bytes) {
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try {
    return [System.BitConverter]::ToString($sha.ComputeHash($Bytes)).Replace('-', '').ToLowerInvariant()
  } finally {
    $sha.Dispose()
  }
}

$csc = Find-Csc
if (-not $csc) {
  Write-Error 'csc not found (tried Framework64, Framework (x86), vswhere/Roslyn)'
  exit 1
}
if (-not (Test-Path $src)) {
  Write-Error "source not found: $src"
  exit 1
}

$manifest = Join-Path $outDir 'current.json'
$tmp = Join-Path $outDir ('.HmReader.' + $PID + '.' + [Guid]::NewGuid().ToString('N') + '.tmp.exe')
$sourceTmp = Join-Path $outDir ('.HmReader.' + $PID + '.' + [Guid]::NewGuid().ToString('N') + '.tmp.cs')
$manifestTmp = Join-Path $outDir ('.current.' + $PID + '.' + [Guid]::NewGuid().ToString('N') + '.tmp')
$artifact = $null
$lockTaken = $false
$mutex = $null

try {
  # 同一发布目录只允许一个构建者更新 artifact、manifest 与旧文件清理。
  $lockPath = [System.IO.Path]::GetFullPath($outDir).ToLowerInvariant()
  $lockHash = (Get-Sha256Hex ([System.Text.Encoding]::UTF8.GetBytes($lockPath))).Substring(0, 32)
  $mutex = New-Object System.Threading.Mutex -ArgumentList $false, ('Local\HearthMate.Sidecar.' + $lockHash)
  try {
    $lockTaken = $mutex.WaitOne(120000)
  } catch [System.Threading.AbandonedMutexException] {
    $lockTaken = $true
  }
  if (-not $lockTaken) {
    throw 'timed out waiting for sidecar publish lock'
  }

  # 在锁内一次读取源码并编译该不可变快照，避免 hash 与 csc 读取不同版本。
  $sourceBytes = [System.IO.File]::ReadAllBytes($src)
  [System.IO.File]::WriteAllBytes($sourceTmp, $sourceBytes)
  $sourceHash = Get-Sha256Hex $sourceBytes
  $compilerBytes = [System.IO.File]::ReadAllBytes($csc)
  $compilerHash = Get-Sha256Hex $compilerBytes
  $recipe = 'sidecar-v2|/nologo|/optimize+|/target:exe|/platform:x64|System.dll|System.Core.dll|' + $compilerHash
  $recipeBytes = [System.Text.Encoding]::UTF8.GetBytes($recipe)
  $identityBytes = New-Object byte[] ($sourceBytes.Length + $recipeBytes.Length)
  [System.Array]::Copy($sourceBytes, 0, $identityBytes, 0, $sourceBytes.Length)
  [System.Array]::Copy($recipeBytes, 0, $identityBytes, $sourceBytes.Length, $recipeBytes.Length)
  $buildHash = Get-Sha256Hex $identityBytes

  & $csc /nologo /optimize+ /target:exe /platform:x64 /out:$tmp /reference:System.dll /reference:System.Core.dll $sourceTmp
  if ($LASTEXITCODE -ne 0) {
    throw "csc failed with exit $LASTEXITCODE"
  }
  $binaryHash = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash.ToLowerInvariant()
  $artifact = Join-Path $outDir ('HmReader.' + $binaryHash.Substring(0, 16) + '.exe')
  if (Test-Path -LiteralPath $artifact) {
    $existingHash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($existingHash -ne $binaryHash) {
      throw "sidecar artifact hash-prefix collision: $artifact"
    }
    Remove-Item -LiteralPath $tmp -Force
  } else {
    Move-Item -LiteralPath $tmp -Destination $artifact
  }

  $manifestJson = @{
    file = [System.IO.Path]::GetFileName($artifact)
    sourceHash = $sourceHash
    buildHash = $buildHash
    binaryHash = $binaryHash
  } | ConvertTo-Json -Compress
  [System.IO.File]::WriteAllText(
    $manifestTmp,
    $manifestJson,
    (New-Object System.Text.UTF8Encoding($false))
  )
  Move-Item -LiteralPath $manifestTmp -Destination $manifest -Force

  # 旧不可变产物可在未被进程占用时清理；被占用不影响新版本发布。
  Get-ChildItem -LiteralPath $outDir -Filter 'HmReader.*.exe' -File |
    Where-Object { $_.FullName -ne $artifact } |
    Remove-Item -Force -ErrorAction SilentlyContinue
} catch {
  Write-Error "cannot publish sidecar artifact in $outDir`: $($_.Exception.Message)"
  exit 1
} finally {
  foreach ($pending in @($tmp, $sourceTmp, $manifestTmp)) {
    if (Test-Path -LiteralPath $pending) {
      Remove-Item -LiteralPath $pending -Force -ErrorAction SilentlyContinue
    }
  }
  if ($lockTaken -and $mutex) {
    try { $mutex.ReleaseMutex() } catch { }
  }
  if ($mutex) {
    $mutex.Dispose()
  }
}
Write-Host "Built $artifact"
