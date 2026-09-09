param(
  # 发布目录（A-26）。实际产物名恒为 HmReader.<sha256 前 16 位>.exe（不可变产物），
  # current.json 指向它；与 memoryReader.resolveSidecarManifest 的 ^HmReader\.[a-f0-9]{16}\.exe$
  # 以及 package.json extraResources.filter "HmReader.*.exe" 一致。
  # 为兼容旧调用（-OutputPath build\sidecar-dist\HmReader.exe）也接受 .exe 文件路径：只取其目录，
  # 并不会产出名为 HmReader.exe 的文件（该名字不匹配打包 glob）。
  [string]$OutputPath = 'build\sidecar-dist',
  [Alias('OutDir')]
  [string]$OutputDir = ''
)

# 使用 Windows 自带 .NET Framework 4.x csc 编译只读内存侧车（零 npm 依赖）
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root 'sidecar\HmReader.cs'
$target = if ($OutputDir) { $OutputDir } else { $OutputPath }
$targetAbs = if ([System.IO.Path]::IsPathRooted($target)) {
  $target
} else {
  Join-Path $root $target
}
$outDir = if ([System.IO.Path]::GetExtension($targetAbs) -ieq '.exe') {
  # 兼容 package.json 旧写法（-OutputPath ...\HmReader.exe）：只取目录，不产出该文件名。
  # 传了别的 exe 名说明调用方另有预期，提醒一次。
  if ([System.IO.Path]::GetFileName($targetAbs) -ine 'HmReader.exe') {
    Write-Warning "OutputPath points at a file; only its directory is used (artifact is HmReader.<hash16>.exe): $targetAbs"
  }
  Split-Path -Parent $targetAbs
} else {
  $targetAbs
}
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

function Get-FileSha256Hex([string]$Path) {
  Get-Sha256Hex ([System.IO.File]::ReadAllBytes($Path))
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
  $binaryHash = Get-FileSha256Hex $tmp
  $artifactName = 'HmReader.' + $binaryHash.Substring(0, 16) + '.exe'
  # 产物名必须能被打包 glob 与主进程 manifest 校验同时接受
  if ($artifactName -notlike 'HmReader.*.exe' -or $artifactName -notmatch '^HmReader\.[a-f0-9]{16}\.exe$') {
    throw "unexpected sidecar artifact name: $artifactName"
  }
  $artifact = Join-Path $outDir $artifactName
  if (Test-Path -LiteralPath $artifact) {
    $existingHash = Get-FileSha256Hex $artifact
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
