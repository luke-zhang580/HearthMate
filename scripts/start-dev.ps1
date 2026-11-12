#Requires -Version 5.1
<#
Start the Windows Tauri development app with native heap diagnostics.
Usage: powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/start-dev.ps1
The default invocation starts a hidden worker. Logs and dumps stay in
target/dev-sessions/<session>; target/dev-session.json points to the latest run.
#>
[CmdletBinding()]
param([switch]$Worker, [string]$SessionDirectory)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$repo = Split-Path $PSScriptRoot -Parent
$windowsPowerShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'

if (-not $Worker) {
    $sessionName = (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
    $SessionDirectory = Join-Path $repo "target\dev-sessions\$sessionName"
    New-Item -ItemType Directory -Path $SessionDirectory -Force | Out-Null
    $workerArgs = @('-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File',
        ('"' + $PSCommandPath + '"'), '-Worker', '-SessionDirectory', ('"' + $SessionDirectory + '"'))
    $process = Start-Process -FilePath $windowsPowerShell -ArgumentList $workerArgs `
        -WorkingDirectory $repo -WindowStyle Hidden -PassThru `
        -RedirectStandardOutput (Join-Path $SessionDirectory 'stdout.log') `
        -RedirectStandardError (Join-Path $SessionDirectory 'stderr.log')
    Write-Output "HearthMate development launcher PID: $($process.Id)"
    Write-Output "Logs: $SessionDirectory"
    return
}

if (-not $SessionDirectory) { throw 'The worker requires a session directory.' }
Set-Location -LiteralPath $repo
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
$env:Path = "$cargoBin;$env:Path"
$env:RUSTUP_AUTO_INSTALL = '0'

# The development binary is under Cargo's target directory, which CARGO_TARGET_DIR or build.target-dir
# can move away from <repo>\target; a fixed target\debug path would start a stale binary.
function Get-AppTarget {
    # Cargo emits UTF-8 JSON even when Windows PowerShell uses a legacy console code page.
    $consoleEncoding = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
        $metadata = & cargo.exe metadata --no-deps --format-version 1 --manifest-path (Join-Path $repo 'Cargo.toml')
        if ($LASTEXITCODE -ne 0) { throw "cargo metadata exited with code $LASTEXITCODE." }
    } finally {
        [Console]::OutputEncoding = $consoleEncoding
    }
    Join-Path (($metadata | Out-String) | ConvertFrom-Json).target_directory 'debug\hearthmate.exe'
}

$sha = [Security.Cryptography.SHA256]::Create()
try { $workspaceHash = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($repo.ToLowerInvariant()))).Replace('-', '') }
finally { $sha.Dispose() }
$mutex = New-Object Threading.Mutex($false, "Local\HearthMateDev-$workspaceHash")
$ownsMutex = $false
$devExitCode = 1
try {
    try { $ownsMutex = $mutex.WaitOne(0) }
    catch [Threading.AbandonedMutexException] { $ownsMutex = $true }
    if (-not $ownsMutex) {
        $appTarget = Get-AppTarget
        $runningApp = Get-Process -Name hearthmate -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq $appTarget } | Select-Object -First 1
        if ($runningApp) {
            # The application's single-instance handler shows the existing main window.
            Start-Process -FilePath $appTarget -WorkingDirectory $repo -WindowStyle Hidden
            Write-Output 'HearthMate is already running; requested its main window.'
        } else {
            Write-Output 'HearthMate development startup is already in progress.'
        }
        $devExitCode = 0
        return
    }
    $session = [ordered]@{
        launcherPid = $PID
        startedAtUtc = [DateTime]::UtcNow.ToString('o')
        directory = $SessionDirectory
        repository = $repo
        mode = 'Tauri dev with standard debug heap and native exception dumps'
    }
    $sessionJson = $session | ConvertTo-Json
    $sessionJson | Set-Content -LiteralPath (Join-Path $SessionDirectory 'session.json') -Encoding UTF8
    $sessionJson | Set-Content -LiteralPath (Join-Path $repo 'target\dev-session.json') -Encoding UTF8

    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $vsRoot = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vsRoot) { throw 'Visual Studio C++ build tools were not found.' }
    Import-Module (Join-Path $vsRoot 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
    Enter-VsDevShell -VsInstallPath $vsRoot -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
    $env:Path = "$cargoBin;$env:Path"
    $gitTools = Join-Path $env:ProgramFiles 'Git\usr\bin'
    if (Test-Path -LiteralPath $gitTools) { $env:Path += ";$gitTools" }
    $env:NO_COLOR = 'true'
    Remove-Item Env:\_NO_DEBUG_HEAP -ErrorAction SilentlyContinue

    $runner = Join-Path $SessionDirectory 'heap-debugger.exe'
    $compilerArgs = @('/nologo', '/EHsc', '/std:c++17', '/O2',
        (Join-Path $PSScriptRoot 'windows\heap-debugger.cpp'),
        ('/Fe:' + $runner), ('/Fo:' + (Join-Path $SessionDirectory 'heap-debugger.obj')), 'dbgeng.lib')
    & cl.exe @compilerArgs
    if ($LASTEXITCODE -ne 0) { throw "Heap debugger compilation failed ($LASTEXITCODE)." }

    $env:HM_DEBUG_CARGO = (Get-Command cargo.exe -CommandType Application).Source
    # beforeDevCommand runs `cargo xtask build-ui` / `stage-tauri` without --locked, where Cargo would
    # silently rewrite an out-of-sync lock file. Stop here with Cargo's own diagnostic instead.
    & $env:HM_DEBUG_CARGO build --locked -p xtask
    if ($LASTEXITCODE -ne 0) {
        $devExitCode = $LASTEXITCODE
        throw "cargo build --locked -p xtask exited with code $devExitCode (is Cargo.lock out of sync?)."
    }
    & $env:HM_DEBUG_CARGO metadata --locked --format-version 1 --filter-platform wasm32-unknown-unknown `
        --manifest-path (Join-Path $repo 'crates\hm-ui\Cargo.toml') | Out-Null
    if ($LASTEXITCODE -ne 0) {
        $devExitCode = $LASTEXITCODE
        throw "cargo metadata --locked for crates/hm-ui exited with code $devExitCode (is crates/hm-ui/Cargo.lock out of sync?)."
    }

    $env:HM_DEBUG_LOG_DIR = $SessionDirectory
    $env:HM_DEBUG_TARGET = Get-AppTarget
    $env:HM_DEBUG_SYMBOL_PATH = Split-Path $env:HM_DEBUG_TARGET -Parent
    & $env:HM_DEBUG_CARGO tauri dev --runner $runner -- --locked
    $devExitCode = $LASTEXITCODE
    if ($devExitCode -ne 0) { throw "Tauri development command exited with code $devExitCode." }
} catch {
    $_ | Out-String | Set-Content -LiteralPath (Join-Path $SessionDirectory 'launcher-error.log') -Encoding UTF8
    Write-Output "Development startup failed. See $SessionDirectory\launcher-error.log"
    # Preserve the actual native exit code in exit-code.txt (101 is a Cargo
    # failure, while native faults can carry a Windows exception status).
    try {
        Add-Type -AssemblyName System.Windows.Forms
        [System.Windows.Forms.MessageBox]::Show(
            "HearthMate development environment stopped with an error.`r`n`r`nLogs: $SessionDirectory`r`n`r`n$($_.Exception.Message)",
            'HearthMate development environment',
            [System.Windows.Forms.MessageBoxButtons]::OK,
            [System.Windows.Forms.MessageBoxIcon]::Error
        ) | Out-Null
    } catch { Write-Output 'Could not display the startup error dialog; consult the session logs.' }
} finally {
    Set-Content -LiteralPath (Join-Path $SessionDirectory 'exit-code.txt') -Value $devExitCode
    if ($ownsMutex) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
exit $devExitCode
