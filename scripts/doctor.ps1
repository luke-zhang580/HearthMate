#Requires -Version 5.1
<#
Windows build preflight. Runs before Cargo/xtask can be compiled.
Never installs tools or changes the developer environment. Only writes diagnostics
and tiny compiler probes under the report directory (target/doctor by default).
Exit 0: prerequisites passed (warnings may remain); 1: missing/broken prerequisites.
#>
[CmdletBinding()]
param([string]$ReportPath = 'target/doctor/report.json')

$ErrorActionPreference = 'Stop'
# Native nonzero exits are captured below, including on PowerShell 7.
$PSNativeCommandUseErrorActionPreference = $false

function Invoke-DoctorCommand {
    param([string]$Command, [string[]]$Arguments = @())
    $oldPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $output = @(& $Command @Arguments 2>&1 | ForEach-Object { "$_" })
        $code = $LASTEXITCODE
        [pscustomobject]@{ ExitCode = $code; Output = ($output -join "`n").Trim() }
    } catch {
        [pscustomobject]@{ ExitCode = 127; Output = $_.Exception.Message }
    } finally {
        $ErrorActionPreference = $oldPreference
    }
}

function Find-DoctorTool {
    param([string]$Name)
    $tool = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($tool) { $tool.Source }
}

function Find-ResourceCompiler {
    $onPath = Find-DoctorTool 'rc.exe'
    if ($onPath) { return $onPath }
    $roots = @($env:WindowsSdkDir)
    foreach ($key in @('HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots',
                       'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows Kits\Installed Roots')) {
        $item = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
        if ($item) { $roots += $item.KitsRoot10 }
    }
    if (${env:ProgramFiles(x86)}) { $roots += Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10' }
    foreach ($root in ($roots | Where-Object { $_ } | Select-Object -Unique)) {
        $candidate = Get-ChildItem -Path (Join-Path $root 'bin\*\x64\rc.exe') -File -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($candidate) { return $candidate.FullName }
    }
}

function Invoke-HearthMateDoctor {
    param([string]$Destination)
    $repo = Split-Path $PSScriptRoot -Parent
    if (-not [IO.Path]::IsPathRooted($Destination)) { $Destination = Join-Path $repo $Destination }
    $Destination = [IO.Path]::GetFullPath($Destination)
    $reportDir = Split-Path $Destination -Parent
    $checks = [Collections.Generic.List[object]]::new()
    $report = [ordered]@{ schemaVersion = 1; generatedAtUtc = [DateTime]::UtcNow.ToString('o');
        repository = $repo; checks = $checks; commands = [ordered]@{} }

    function Add-Check {
        param([string]$Name, [bool]$Passed, [string]$Detail, [string]$Remedy, [switch]$Warning)
        $status = if ($Passed) { 'pass' } elseif ($Warning) { 'warn' } else { 'fail' }
        $checks.Add([pscustomobject]@{ name = $Name; status = $status; detail = $Detail;
            remedy = $(if ($Passed) { '' } else { $Remedy }) })
        Write-Host "[$status] $Name : $Detail"
        if (-not $Passed -and $Remedy) { Write-Host "  -> $Remedy" }
    }

    function Measure-Command {
        param([string]$Name, [string]$Command, [string[]]$Arguments)
        $result = Invoke-DoctorCommand $Command $Arguments
        $report.commands[$Name] = [ordered]@{ executable = $Command; arguments = $Arguments;
            exitCode = $result.ExitCode; output = $result.Output }
        $result
    }

    $previousAutoInstall = $env:RUSTUP_AUTO_INSTALL
    Push-Location -LiteralPath $repo
    try {
        # rustup's default is to install a missing active toolchain, even for a query.
        $env:RUSTUP_AUTO_INSTALL = '0'
        New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
        $windows = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
        Add-Check 'platform' $windows ([Environment]::OSVersion.VersionString) 'Use Windows x64 for the native build.'
        $channel = [regex]::Match((Get-Content rust-toolchain.toml -Raw), '(?m)^channel\s*=\s*"([^"]+)"').Groups[1].Value
        if (-not $channel) { throw 'Cannot read the pinned channel from rust-toolchain.toml.' }
        $expectedToolchain = "$channel-x86_64-pc-windows-msvc"
        $repairRust = "rustup toolchain install $expectedToolchain --component rustfmt,clippy --target wasm32-unknown-unknown; rustup override set $expectedToolchain"
        $active = Measure-Command 'activeToolchain' 'rustup' @('show', 'active-toolchain')
        $activeName = ($active.Output -split '\s+')[0]
        Add-Check 'toolchain-selection' ($active.ExitCode -eq 0 -and $activeName -eq $expectedToolchain) $active.Output $repairRust
        $rustc = Measure-Command 'rustc' 'rustc' @('-vV')
        Add-Check 'rustc-version-and-host' ($rustc.ExitCode -eq 0 -and
            $rustc.Output -match "(?m)^release: $([regex]::Escape($channel))\r?$" -and
            $rustc.Output -match '(?m)^host: x86_64-pc-windows-msvc\r?$') $rustc.Output $repairRust
        $cargo = Measure-Command 'cargo' 'cargo' @('--version')
        Add-Check 'cargo' ($cargo.ExitCode -eq 0) $cargo.Output $repairRust
        $components = Measure-Command 'components' 'rustup' @('component', 'list', '--installed')
        foreach ($component in @('rustfmt', 'clippy')) {
            Add-Check $component ($components.ExitCode -eq 0 -and $components.Output -match "(?m)^$component-x86_64-pc-windows-msvc\r?$") $components.Output $repairRust
        }
        $targets = Measure-Command 'targets' 'rustup' @('target', 'list', '--installed')
        foreach ($target in @('x86_64-pc-windows-msvc', 'wasm32-unknown-unknown')) {
            Add-Check $target ($targets.ExitCode -eq 0 -and $targets.Output -match "(?m)^$target\r?$") $targets.Output "rustup target add --toolchain $expectedToolchain $target"
        }

        # Read the actual CI pins, rather than maintaining a third version list.
        $workflow = Get-Content .github/workflows/rust.yml -Raw
        foreach ($tool in @(@('trunk', 'trunk'), @('cargo-tauri', 'tauri-cli'))) {
            $version = [regex]::Match($workflow, "cargo install $($tool[1]) --version ([0-9.]+) --locked").Groups[1].Value
            if (-not $version) { throw "Cannot read CI version for $($tool[1])." }
            $result = Measure-Command $tool[1] $tool[0] @('--version')
            Add-Check $tool[1] ($result.ExitCode -eq 0 -and $result.Output -eq "$($tool[1]) $version") $result.Output "cargo install $($tool[1]) --version $version --locked"
        }
        $gzip = Measure-Command 'gzip' 'gzip' @('--version')
        Add-Check 'gnu-gzip' ($gzip.ExitCode -eq 0 -and $gzip.Output -match '^gzip [0-9]') $gzip.Output 'Run the size gate in Git Bash, or add the Git for Windows usr\bin directory to this terminal PATH.'

        $msvcRemedy = 'Open Developer PowerShell for VS with the x64 toolchain and rerun. If unavailable, install/repair Desktop development with C++ (MSVC x64/x86 tools and Windows SDK) in Visual Studio Installer.'
        $vswhere = Find-DoctorTool 'vswhere.exe'
        if (-not $vswhere -and ${env:ProgramFiles(x86)}) {
            $candidate = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
            if (Test-Path -LiteralPath $candidate) { $vswhere = $candidate }
        }
        if ($vswhere) {
            $vs = Measure-Command 'visualStudio' $vswhere @('-latest', '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-property', 'installationPath')
            $report.visualStudio = $vs.Output
        }
        # An actual link catches missing SDK libraries and non-MSVC link.exe on PATH.
        # rustc may locate MSVC through the registry even when link.exe is not on PATH.
        $probeDir = Join-Path $reportDir ('probe-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $probeDir | Out-Null
        $probeSource = Join-Path $probeDir 'probe.rs'
        [IO.File]::WriteAllText($probeSource, 'fn main() { println!("HearthMate build probe"); }')
        $link = Measure-Command 'msvcLink' 'rustc' @('--edition=2021', '--target', 'x86_64-pc-windows-msvc', $probeSource, '-o', (Join-Path $probeDir 'probe.exe'))
        Add-Check 'msvc-link' ($link.ExitCode -eq 0 -and (Test-Path -LiteralPath (Join-Path $probeDir 'probe.exe'))) $link.Output $msvcRemedy
        $rc = Find-ResourceCompiler
        if ($rc) {
            $resource = Join-Path $probeDir 'probe.rc'
            [IO.File]::WriteAllText($resource, '1 RCDATA { 1, 2, 3 }')
            $resourceOutput = Join-Path $probeDir 'probe.res'
            $compile = Measure-Command 'resourceCompile' $rc @('/nologo', '/fo', $resourceOutput, $resource)
            Add-Check 'windows-sdk-rc' ($compile.ExitCode -eq 0 -and (Test-Path -LiteralPath $resourceOutput)) "$rc`n$($compile.Output)" $msvcRemedy
        } else {
            Add-Check 'windows-sdk-rc' $false 'rc.exe was not found on PATH or in registered Windows SDK bin directories.' $msvcRemedy
        }

        $head = Measure-Command 'head' 'git' @('rev-parse', 'HEAD')
        $status = Measure-Command 'workingTree' 'git' @('status', '--porcelain')
        Add-Check 'git-baseline' ($head.ExitCode -eq 0 -and $status.ExitCode -eq 0) $head.Output 'Run from a Git checkout with git on PATH.'
        $hooksPath = Measure-Command 'gitHooksPath' 'git' @('config', '--get', 'core.hooksPath')
        $hooksConfigured = ($hooksPath.ExitCode -eq 0 -and ($hooksPath.Output -replace '\\', '/').Trim().TrimEnd('/') -eq 'scripts/githooks')
        Add-Check 'git-hooks-path' $hooksConfigured $(if ($hooksPath.Output) { $hooksPath.Output } else { 'unset' }) 'Enable local pre-push gates with: git config core.hooksPath scripts/githooks' -Warning
        $report.head = $head.Output
        $report.workingTree = $status.Output
        $files = Measure-Command 'sourceFiles' 'git' @('-c', 'core.quotepath=false', 'ls-files', '--cached', '--others', '--exclude-standard')
        $report.sources = @($files.Output -split "`n" | Sort-Object -Unique | ForEach-Object {
            $path = $_.TrimEnd("`r")
            if ($path -and (Test-Path -LiteralPath $path -PathType Leaf)) {
                [ordered]@{ path = $path; sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash }
            }
        })
        $report.lockfiles = @('Cargo.lock', 'crates/hm-ui/Cargo.lock', 'crates/hm-browser/Cargo.lock') | ForEach-Object {
            [ordered]@{ path = $_; sha256 = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash }
        }
        $report.frontend = @('crates/hm-ui/dist', 'dist/tauri') | ForEach-Object {
            $directory = $_
            [ordered]@{ path = $directory; provenance = 'unverified; timestamps and hashes do not establish the source commit';
                files = @(Get-ChildItem -LiteralPath $directory -File -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
                    [ordered]@{ path = $_.FullName.Substring($repo.Length + 1).Replace('\', '/');
                        modifiedAtUtc = $_.LastWriteTimeUtc.ToString('o'); sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }
                }) }
        }
        Add-Check 'frontend-provenance' $false 'Existing frontend assets are inventoried but not certified for this HEAD.' 'Build and stage the UI from the candidate, then run verify-bundle and ui-size; retain those logs.' -Warning
        $report.exitCode = [int](@($checks | Where-Object status -eq 'fail').Count -gt 0)
        [IO.File]::WriteAllText($Destination, ($report | ConvertTo-Json -Depth 8) + "`n", [Text.UTF8Encoding]::new($false))
        Write-Host "Report: $Destination"
        return $report.exitCode
    } finally {
        $env:RUSTUP_AUTO_INSTALL = $previousAutoInstall
        Pop-Location
    }
}

# Dot-sourcing loads helpers for the dependency-free regression checks.
if ($MyInvocation.InvocationName -ne '.') {
    exit (Invoke-HearthMateDoctor $ReportPath)
}
