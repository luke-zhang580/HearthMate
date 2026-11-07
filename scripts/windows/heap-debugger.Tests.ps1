#Requires -Version 5.1
<#
Integration regression for the native runner with the installed Tauri CLI.
Requires Windows, MSVC, Rust and cargo-tauri; fixtures use only local dependencies.
Use -Runner <old heap-debugger.exe> to reproduce the pre-fix watcher exit.
A Tauri case passes when, after a failed build, the runner process has exited and the Tauri watcher is
still alive -SurviveSeconds later. Cases also cover spaces in every path (fixture, runner, Cargo proxy)
and a CARGO_TARGET_DIR outside the project. The runner contract checks that follow need no Tauri:
Cargo proxy quoting, full DWORD exit codes and the kill-on-close job. -RunnerOnly runs only those.
#>
[CmdletBinding()]
param([string]$Runner, [int]$SurviveSeconds = 5, [switch]$RunnerOnly)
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
function Test-ProcessRunning([string]$Path) {
    $name = [IO.Path]::GetFileNameWithoutExtension($Path)
    $null -ne (Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Path } | Select-Object -First 1)
}
function Copy-ToSpacedDirectory([string]$Source, [string]$Directory) {
    $target = Join-Path (Join-Path $testRoot $Directory) (Split-Path $Source -Leaf)
    New-Item -ItemType Directory -Path (Split-Path $target) -Force | Out-Null
    Copy-Item -LiteralPath $Source -Destination $target
    $target
}
function Start-Runner([string]$Path, [string[]]$Arguments, [string]$Directory, [string]$Name) {
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -WorkingDirectory $Directory -WindowStyle Hidden -PassThru `
        -RedirectStandardOutput (Join-Path $Directory "$Name-stdout.log") -RedirectStandardError (Join-Path $Directory "$Name-stderr.log")
    $null = $process.Handle # Retain the native handle so PowerShell 5.1 can read the exit code.
    $process
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vsRoot = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vsRoot) { throw 'Visual Studio C++ build tools were not found.' }
Import-Module (Join-Path $vsRoot 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
Enter-VsDevShell -VsInstallPath $vsRoot -Arch amd64 -HostArch amd64 -SkipAutomaticLocation | Out-Null
$cargo = (Get-Command cargo.exe -CommandType Application).Source
if (-not $Runner) {
    $Runner = Join-Path $testRoot 'heap-debugger.exe'
    & cl.exe /nologo /EHsc /std:c++17 /O2 (Join-Path $PSScriptRoot 'heap-debugger.cpp') "/Fe:$Runner" "/Fo:$(Join-Path $testRoot 'heap-debugger.obj')" dbgeng.lib
    Assert-Runner ($LASTEXITCODE -eq 0) 'Runner compilation failed.'
}
$Runner = (Resolve-Path -LiteralPath $Runner).Path
# rustup's cargo.exe is a proxy that picks the tool from its own file name (argv[0]); a copy under a
# directory with spaces stands in for a user name or CARGO_HOME with spaces.
$spacedRunner = Copy-ToSpacedDirectory $Runner 'runner with space'
$spacedCargo = Copy-ToSpacedDirectory $cargo 'cargo with space'
& $spacedCargo --version | Out-Null
Assert-Runner ($LASTEXITCODE -eq 0) 'The copied Cargo proxy does not run; spaced paths cannot be tested.'
$savedEnvironment = @{}
foreach ($key in @('HM_DEBUG_LOG_DIR', 'HM_DEBUG_TARGET', 'HM_DEBUG_CARGO', 'HM_DEBUG_SYMBOL_PATH', 'CARGO_TARGET_DIR', 'RUSTUP_AUTO_INSTALL')) {
    $savedEnvironment[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}
try {
    $env:RUSTUP_AUTO_INSTALL = '0'
    $cases = @(
        @{ Name = 'lockfile'; Break = 'lockfile' },
        @{ Name = 'syntax'; Break = 'syntax' },
        @{ Name = 'spaced paths'; Break = 'lockfile'; Spaced = $true },
        @{ Name = 'external-target'; Break = 'syntax'; External = $true }
    )
    if ($RunnerOnly) { $cases = @() }
    foreach ($case in $cases) {
        $fixture = Join-Path $testRoot $case.Name
        $tauri = Join-Path $fixture 'src-tauri'
        New-Item -ItemType Directory -Path (Join-Path $tauri 'src'), (Join-Path $tauri 'dep\src') -Force | Out-Null
        $manifest = "[package]`nname = `"runner-fixture`"`nversion = `"0.1.0`"`nedition = `"2021`"`n[workspace]`n"
        $main = 'fn main() { println!("RUNNER_FIXTURE_STARTED"); std::process::exit(101); }'
        Write-Fixture (Join-Path $tauri 'Cargo.toml') $manifest
        Write-Fixture (Join-Path $tauri 'src\main.rs') $main
        Write-Fixture (Join-Path $tauri 'tauri.conf.json') '{"productName":"Runner Fixture","version":"0.1.0","identifier":"test.hearthmate.runner","app":{"windows":[]},"bundle":{"active":false}}'
        & $cargo generate-lockfile --offline --manifest-path (Join-Path $tauri 'Cargo.toml')
        Assert-Runner ($LASTEXITCODE -eq 0) 'Fixture lockfile generation failed.'
        $env:CARGO_TARGET_DIR = if ($case.External) { Join-Path $testRoot "shared target\$($case.Name)" } else { Join-Path $fixture 'target' }
        if ($case.External) {
            # A stale binary at Cargo's default location must never be what the runner starts.
            $decoy = Join-Path $tauri 'target\debug\runner-fixture.exe'
            New-Item -ItemType Directory -Path (Split-Path $decoy) -Force | Out-Null
            Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\hostname.exe') -Destination $decoy
            # What the decoy prints if it is ever started; checked against the watcher's output below.
            $decoyText = (& $decoy | Out-String).Trim()
            Assert-Runner ([bool]$decoyText) 'The decoy prints nothing, so starting it could not be detected.'
        }
        # Same derivation as scripts/start-dev.ps1: the launch target follows Cargo's target directory.
        $metadata = & $cargo metadata --no-deps --offline --format-version 1 --manifest-path (Join-Path $tauri 'Cargo.toml')
        Assert-Runner ($LASTEXITCODE -eq 0) "$($case.Name) fixture metadata failed."
        $env:HM_DEBUG_TARGET = Join-Path (($metadata | Out-String) | ConvertFrom-Json).target_directory 'debug\runner-fixture.exe'
        $env:HM_DEBUG_SYMBOL_PATH = Split-Path $env:HM_DEBUG_TARGET -Parent
        $env:HM_DEBUG_LOG_DIR = $fixture
        # One good build first, so the failing build below leaves a stale binary at the launch target.
        & $cargo build --locked --offline --manifest-path (Join-Path $tauri 'Cargo.toml')
        Assert-Runner ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $env:HM_DEBUG_TARGET)) "$($case.Name) fixture first build failed."
        if ($case.Break -eq 'lockfile') {
            Write-Fixture (Join-Path $tauri 'dep\Cargo.toml') "[package]`nname = `"fixture-dep`"`nversion = `"0.1.0`"`nedition = `"2021`"`n"
            Write-Fixture (Join-Path $tauri 'dep\src\lib.rs') ''
            Write-Fixture (Join-Path $tauri 'Cargo.toml') ($manifest + "[dependencies]`nfixture-dep = { path = `"dep`" }`n")
        } else {
            Write-Fixture (Join-Path $tauri 'src\main.rs') 'fn main() { invalid Rust syntax }'
        }
        $runnerPath = if ($case.Spaced) { $spacedRunner } else { $Runner }
        $env:HM_DEBUG_CARGO = if ($case.Spaced) { $spacedCargo } else { $cargo }
        $dev = Start-Process -FilePath $cargo -ArgumentList @('tauri', 'dev', '--no-dev-server', '--runner', ('"' + $runnerPath + '"'), '--', '--locked', '--offline') `
            -WorkingDirectory $fixture -WindowStyle Hidden -PassThru `
            -RedirectStandardOutput (Join-Path $fixture 'stdout.log') -RedirectStandardError (Join-Path $fixture 'stderr.log')
        $null = $dev.Handle # Retain the native handle so PowerShell 5.1 can read the exit code.
        try {
            # Tauri classifies the failure only once the runner has exited, so the watcher must still be
            # alive $SurviveSeconds after that, not merely when the status file says build-failed.
            Wait-Runner {
                $dev.HasExited -or ((Read-RunnerStatus $fixture).state -eq 'build-failed' -and -not (Test-ProcessRunning $runnerPath))
            } "$($case.Name) build failure and runner exit"
            $watchUntil = [DateTime]::UtcNow.AddSeconds($SurviveSeconds)
            while (-not $dev.HasExited -and [DateTime]::UtcNow -lt $watchUntil) { Start-Sleep -Milliseconds 200 }
            Assert-Runner (-not $dev.HasExited) "$($case.Name) build failure terminated the Tauri watcher. See $fixture."
            $status = Read-RunnerStatus $fixture
            Assert-Runner ($status.state -eq 'build-failed' -and $status.code -eq 101) "$($case.Name) failure status is missing or stale."
            $output = Get-Content -LiteralPath (Join-Path $fixture 'stdout.log') -Raw
            Assert-Runner ("$output" -notmatch 'RUNNER_FIXTURE_STARTED') 'Failed compilation must not launch the stale binary.'
            $diagnostics = Get-Content -LiteralPath (Join-Path $fixture 'stderr.log') -Raw
            if ($case.Break -eq 'lockfile') {
                Assert-Runner ($diagnostics -match 'cannot update the lock file') 'Original Cargo lockfile diagnostic was lost.'
                & $cargo generate-lockfile --offline --manifest-path (Join-Path $tauri 'Cargo.toml')
                Assert-Runner ($LASTEXITCODE -eq 0) 'Fixture lockfile repair failed.'
            }
            # A watched source change must recover the SAME Tauri process.
            Write-Fixture (Join-Path $tauri 'src\main.rs') ($main + "`n")
            Wait-Runner { $dev.HasExited } "$($case.Name) recovery and application exit"
            $dev.WaitForExit()
            Assert-Runner ($dev.ExitCode -eq 101) "Application exit 101 must propagate; actual exit: $($dev.ExitCode)."
            $status = Read-RunnerStatus $fixture
            Assert-Runner ($status.state -eq 'exited' -and $status.code -eq 101) 'Recovered application exit status was not recorded.'
            $output = Get-Content -LiteralPath (Join-Path $fixture 'stdout.log') -Raw
            Assert-Runner ($output -match 'RUNNER_FIXTURE_STARTED') 'The repaired fixture did not run.'
            if ($case.External) {
                Assert-Runner (($output -split "`r?`n") -notcontains $decoyText) 'The runner started the decoy at Cargo''s default target path.'
            }
            Write-Output "PASS: $($case.Name) failure keeps watcher alive; repair runs app; runtime exit 101 propagates."
        } finally {
            if (-not $dev.HasExited) { & taskkill.exe /PID $dev.Id /T /F | Out-Null }
            $dev.Dispose()
        }
    }

    # Runner contract without Tauri. cmd.exe stands in for the application and Windows PowerShell for
    # Cargo: the runner invokes `<cargo> build <args>`, which PowerShell reads as the command `build`
    # (not found) followed by the remaining statements.
    $contract = Join-Path $testRoot 'runner contract'
    New-Item -ItemType Directory -Path $contract -Force | Out-Null
    $powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $env:HM_DEBUG_LOG_DIR = $contract
    $env:HM_DEBUG_SYMBOL_PATH = $contract
    $env:HM_DEBUG_TARGET = Join-Path $env:SystemRoot 'System32\cmd.exe'
    # A Cargo proxy in a directory with spaces still sees its own name, and the application's exit
    # status arrives as the full DWORD (0xC000013A).
    $env:HM_DEBUG_CARGO = $spacedCargo
    $run = Start-Runner $spacedRunner @('run', '--help', '--', '/c', 'exit', '-1073741510') $contract 'quoting'
    Assert-Runner ($run.WaitForExit(120000)) 'The runner did not finish the quoting check.'
    Assert-Runner ($run.ExitCode -eq -1073741510) "Quoted Cargo and application exit: the runner returned $($run.ExitCode). See $contract."
    $status = Read-RunnerStatus $contract
    Assert-Runner ($status.state -eq 'exited' -and $status.code -eq 3221225786) 'The application exit status lost its full DWORD.'
    # A failing Cargo keeps its full exit status as well.
    $env:HM_DEBUG_CARGO = $powershell
    $run = Start-Runner $Runner @('run', ';', 'exit', '-1073741510') $contract 'build-exit'
    Assert-Runner ($run.WaitForExit(60000)) 'The runner did not finish the build exit check.'
    Assert-Runner ($run.ExitCode -eq -1073741510) "Cargo failure: the runner returned $($run.ExitCode). See $contract."
    $status = Read-RunnerStatus $contract
    Assert-Runner ($status.state -eq 'build-failed' -and $status.code -eq 3221225786) 'The Cargo failure status lost its full DWORD.'
    # Ending the runner during the build ends Cargo with it instead of orphaning it.
    $run = Start-Runner $Runner @('run', ';', 'Start-Sleep', '60') $contract 'job'
    $child = $null
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        while (-not $child -and [DateTime]::UtcNow -lt $deadline) {
            $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($run.Id) AND Name = 'powershell.exe'" | Select-Object -First 1
            if (-not $child) { Start-Sleep -Milliseconds 200 }
        }
        Assert-Runner ($null -ne $child) 'The runner did not start the Cargo stand-in.'
        Stop-Process -Id $run.Id -Force
        Wait-Runner { -not (Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue) } 'the Cargo stand-in to end with the runner'
    } finally {
        if ($child) { Stop-Process -Id $child.ProcessId -Force -ErrorAction SilentlyContinue }
        if (-not $run.HasExited) { Stop-Process -Id $run.Id -Force -ErrorAction SilentlyContinue }
    }
    Write-Output 'PASS: runner contract (spaced Cargo path, full DWORD exit codes, kill-on-close job).'
} finally {
    foreach ($key in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($key, $savedEnvironment[$key], 'Process')
    }
}
