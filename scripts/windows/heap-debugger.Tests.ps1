#Requires -Version 5.1
<#
Integration regression for the native runner with the installed Tauri CLI.
Requires Windows, MSVC, Rust and cargo-tauri; fixtures use only local dependencies.
Use -Runner <old heap-debugger.exe> to reproduce the pre-fix watcher exit.
#>
[CmdletBinding()]
param([string]$Runner)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$testRoot = Join-Path $repo ('target\heap-debugger-tests\' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot -Force | Out-Null
Write-Output "Evidence: $testRoot"

function Assert-Runner([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}
function Write-Fixture([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, $Text, (New-Object Text.UTF8Encoding($false)))
}
function Read-RunnerStatus([string]$Directory) {
    try { Get-Content -LiteralPath (Join-Path $Directory 'debugger-status.json') -Raw | ConvertFrom-Json }
    catch { return $null } # The runner may currently be replacing the status file.
}
function Wait-Runner([scriptblock]$Condition, [string]$Description) {
    $deadline = [DateTime]::UtcNow.AddSeconds(45)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 200
    }
    throw "Timed out: $Description"
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vsRoot = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
Import-Module (Join-Path $vsRoot 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
Enter-VsDevShell -VsInstallPath $vsRoot -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
$cargo = (Get-Command cargo.exe -CommandType Application).Source
if (-not $Runner) {
    $Runner = Join-Path $testRoot 'heap-debugger.exe'
    & cl.exe /nologo /EHsc /std:c++17 /O2 (Join-Path $PSScriptRoot 'heap-debugger.cpp') "/Fe:$Runner" "/Fo:$(Join-Path $testRoot 'heap-debugger.obj')" dbgeng.lib
    Assert-Runner ($LASTEXITCODE -eq 0) 'Runner compilation failed.'
}
$Runner = (Resolve-Path -LiteralPath $Runner).Path
$savedEnvironment = @{}
foreach ($key in @('HM_DEBUG_LOG_DIR', 'HM_DEBUG_TARGET', 'HM_DEBUG_CARGO', 'HM_DEBUG_SYMBOL_PATH', 'CARGO_TARGET_DIR', 'RUSTUP_AUTO_INSTALL')) {
    $savedEnvironment[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}
try {
    $env:RUSTUP_AUTO_INSTALL = '0'
    $env:HM_DEBUG_CARGO = $cargo
    foreach ($case in @('lockfile', 'syntax')) {
        $fixture = Join-Path $testRoot $case
        $tauri = Join-Path $fixture 'src-tauri'
        New-Item -ItemType Directory -Path (Join-Path $tauri 'src'), (Join-Path $tauri 'dep\src') -Force | Out-Null
        $manifest = "[package]`nname = `"runner-fixture`"`nversion = `"0.1.0`"`nedition = `"2021`"`n[workspace]`n"
        $main = 'fn main() { println!("RUNNER_FIXTURE_STARTED"); std::process::exit(101); }'
        Write-Fixture (Join-Path $tauri 'Cargo.toml') $manifest
        Write-Fixture (Join-Path $tauri 'src\main.rs') $main
        Write-Fixture (Join-Path $tauri 'tauri.conf.json') '{"productName":"Runner Fixture","version":"0.1.0","identifier":"test.hearthmate.runner","app":{"windows":[]},"bundle":{"active":false}}'
        & $cargo generate-lockfile --offline --manifest-path (Join-Path $tauri 'Cargo.toml')
        Assert-Runner ($LASTEXITCODE -eq 0) 'Fixture lockfile generation failed.'
        if ($case -eq 'lockfile') {
            Write-Fixture (Join-Path $tauri 'dep\Cargo.toml') "[package]`nname = `"fixture-dep`"`nversion = `"0.1.0`"`nedition = `"2021`"`n"
            Write-Fixture (Join-Path $tauri 'dep\src\lib.rs') ''
            Write-Fixture (Join-Path $tauri 'Cargo.toml') ($manifest + "[dependencies]`nfixture-dep = { path = `"dep`" }`n")
        } else {
            Write-Fixture (Join-Path $tauri 'src\main.rs') 'fn main() { invalid Rust syntax }'
        }
        $env:CARGO_TARGET_DIR = Join-Path $fixture 'target'
        $env:HM_DEBUG_TARGET = Join-Path $env:CARGO_TARGET_DIR 'debug\runner-fixture.exe'
        $env:HM_DEBUG_SYMBOL_PATH = Join-Path $env:CARGO_TARGET_DIR 'debug'
        $env:HM_DEBUG_LOG_DIR = $fixture
        $dev = Start-Process -FilePath $cargo -ArgumentList @('tauri', 'dev', '--no-dev-server', '--runner', ('"' + $Runner + '"'), '--', '--locked', '--offline') `
            -WorkingDirectory $fixture -WindowStyle Hidden -PassThru `
            -RedirectStandardOutput (Join-Path $fixture 'stdout.log') -RedirectStandardError (Join-Path $fixture 'stderr.log')
        $null = $dev.Handle # Retain the native handle so PowerShell 5.1 can read the exit code.
        try {
            Wait-Runner { $dev.HasExited -or (Read-RunnerStatus $fixture).state -eq 'build-failed' } "$case build failure"
            Start-Sleep -Milliseconds 1500
            Assert-Runner (-not $dev.HasExited) "$case build failure terminated the Tauri watcher. See $fixture."
            $status = Read-RunnerStatus $fixture
            Assert-Runner ($status.state -eq 'build-failed' -and $status.code -eq 101) "$case failure status is missing or stale."
            Assert-Runner (-not (Test-Path -LiteralPath $env:HM_DEBUG_TARGET)) 'Failed compilation must not launch a stale binary.'
            $diagnostics = Get-Content -LiteralPath (Join-Path $fixture 'stderr.log') -Raw
            if ($case -eq 'lockfile') {
                Assert-Runner ($diagnostics -match 'cannot update the lock file') 'Original Cargo lockfile diagnostic was lost.'
                & $cargo generate-lockfile --offline --manifest-path (Join-Path $tauri 'Cargo.toml')
                Assert-Runner ($LASTEXITCODE -eq 0) 'Fixture lockfile repair failed.'
            }
            # A watched source change must recover the SAME Tauri process.
            Write-Fixture (Join-Path $tauri 'src\main.rs') ($main + "`n")
            Wait-Runner { $dev.HasExited } "$case recovery and application exit"
            $dev.WaitForExit()
            Assert-Runner ($dev.ExitCode -eq 101) "Application exit 101 must propagate; actual exit: $($dev.ExitCode)."
            $status = Read-RunnerStatus $fixture
            Assert-Runner ($status.state -eq 'exited' -and $status.code -eq 101) 'Recovered application exit status was not recorded.'
            Assert-Runner ((Get-Content -LiteralPath (Join-Path $fixture 'stdout.log') -Raw) -match 'RUNNER_FIXTURE_STARTED') 'The repaired fixture did not run.'
            Write-Output "PASS: $case failure keeps watcher alive; repair runs app; runtime exit 101 propagates."
        } finally {
            if (-not $dev.HasExited) { & taskkill.exe /PID $dev.Id /T /F | Out-Null }
            $dev.Dispose()
        }
    }
} finally {
    foreach ($key in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($key, $savedEnvironment[$key], 'Process')
    }
}
