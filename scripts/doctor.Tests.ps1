#Requires -Version 5.1
# No Pester, Cargo, SDK, network, or administrator access required.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'doctor.ps1')

function Assert-Doctor {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw $Message }
}

$missing = Invoke-DoctorCommand 'hearthmate-doctor-missing-executable'
Assert-Doctor ($missing.ExitCode -eq 127) 'A missing executable must fail with exit 127.'
$nonzero = Invoke-DoctorCommand 'cmd.exe' @('/d', '/c', 'exit 7')
Assert-Doctor ($nonzero.ExitCode -eq 7) 'A native nonzero exit must be preserved.'

$repo = Split-Path $PSScriptRoot -Parent
$channel = [regex]::Match((Get-Content (Join-Path $repo 'rust-toolchain.toml') -Raw), '(?m)^channel\s*=\s*"([^"]+)"').Groups[1].Value
$workflow = Get-Content (Join-Path $repo '.github/workflows/rust.yml') -Raw
$trunkVersion = [regex]::Match($workflow, 'cargo install trunk --version ([0-9.]+) --locked').Groups[1].Value
$tauriVersion = [regex]::Match($workflow, 'cargo install tauri-cli --version ([0-9.]+) --locked').Groups[1].Value
$testRoot = Join-Path $repo ('target/doctor-tests/' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot -Force | Out-Null
$script:scenario = 'healthy'

# Simulate externally observable tool behavior, including an executable that
# claims success but fails to produce its output. Never run the fake binaries.
function Find-DoctorTool {
    param([string]$Name)
    if ($Name -eq 'vswhere.exe') { 'fake-vswhere.exe' }
}
function Find-ResourceCompiler {
    if ($script:scenario -ne 'missing-rc') { 'fake-rc.exe' }
}
function Invoke-DoctorCommand {
    param([string]$Command, [string[]]$Arguments = @())
    Assert-Doctor ($env:RUSTUP_AUTO_INSTALL -eq '0') 'Preflight must disable automatic Rust downloads.'
    $code = 0
    $output = ''
    switch ($Command) {
        'rustup' {
            switch ($Arguments[0]) {
                'show' { $output = "$channel-x86_64-pc-windows-msvc (active)" }
                'component' { $output = "rustfmt-x86_64-pc-windows-msvc`nclippy-x86_64-pc-windows-msvc" }
                'target' { $output = "x86_64-pc-windows-msvc`nwasm32-unknown-unknown" }
                default { throw "Unexpected rustup command: $Arguments" }
            }
        }
        'rustc' {
            if ($Arguments[0] -eq '-vV') {
                $hostTriple = if ($script:scenario -eq 'wrong-host') { 'x86_64-pc-windows-gnu' } else { 'x86_64-pc-windows-msvc' }
                $output = "release: $channel`nhost: $hostTriple"
            } elseif ($script:scenario -eq 'missing-link') {
                $code = 1; $output = 'link.exe not found'
            } else {
                [IO.File]::WriteAllText($Arguments[-1], 'fake linker output')
            }
        }
        'cargo' { $output = "cargo $channel" }
        'trunk' { $output = if ($script:scenario -eq 'wrong-trunk') { 'trunk 0.0.0' } else { "trunk $trunkVersion" } }
        'cargo-tauri' { $output = "tauri-cli $tauriVersion" }
        'gzip' { $output = 'gzip 1.13' }
        'fake-vswhere.exe' { $output = 'C:\MockVisualStudio' }
        'fake-rc.exe' {
            if ($script:scenario -ne 'rc-no-output') { [IO.File]::WriteAllText($Arguments[2], 'fake resource output') }
        }
        'git' {
            switch ($Arguments[0]) {
                'rev-parse' { $output = '0123456789012345678901234567890123456789' }
                'status' { $output = ' M README.md' }
                'config' { $output = 'scripts/githooks' }
                '-c' { $output = 'README.md' }
                default { throw "Unexpected git command: $Arguments" }
            }
        }
        default { throw "Unexpected command: $Command" }
    }
    [pscustomobject]@{ ExitCode = $code; Output = $output }
}

$oldAutoInstall = $env:RUSTUP_AUTO_INSTALL
$initialLocation = (Get-Location).Path
try {
    $env:RUSTUP_AUTO_INSTALL = '1'
    # Resolve all inputs relative to the script, including when invoked outside the repo.
    Push-Location -LiteralPath $testRoot
    foreach ($case in @(@('healthy', ''), @('missing-link', 'msvc-link'), @('missing-rc', 'windows-sdk-rc'),
                       @('rc-no-output', 'windows-sdk-rc'), @('wrong-host', 'rustc-version-and-host'), @('wrong-trunk', 'trunk'))) {
        $script:scenario = $case[0]
        $reportPath = Join-Path $testRoot "$($case[0]).json"
        $code = Invoke-HearthMateDoctor $reportPath 6> (Join-Path $testRoot "$($case[0]).log")
        $report = Get-Content -LiteralPath $reportPath -Raw | ConvertFrom-Json
        Assert-Doctor ($code -eq [int]($case[0] -ne 'healthy')) "Unexpected exit for $($case[0])."
        Assert-Doctor ($report.exitCode -eq $code) 'The report exit code must agree with the process result.'
        Assert-Doctor ($report.visualStudio -eq 'C:\MockVisualStudio') 'The simulated VS installation must be recorded.'
        if ($case[1]) {
            Assert-Doctor (@($report.checks | Where-Object { $_.name -eq $case[1] -and $_.status -eq 'fail' }).Count -eq 1) "Missing failure: $($case[1])."
        }
        Assert-Doctor ($report.lockfiles.Count -eq 3 -and $report.sources.Count -eq 1) 'Candidate fingerprints are missing.'
        Assert-Doctor ($report.workingTree -eq ' M README.md') 'Dirty candidates must be recorded honestly.'
        Assert-Doctor ($env:RUSTUP_AUTO_INSTALL -eq '1') 'Preflight leaked environment changes.'
        Assert-Doctor ((Get-Location).Path -eq $testRoot) 'Preflight changed the caller working directory.'
        Write-Host "PASS $($case[0])"
    }
} finally {
    Pop-Location
    $env:RUSTUP_AUTO_INSTALL = $oldAutoInstall
}
Assert-Doctor ((Get-Location).Path -eq $initialLocation) 'Regression checks changed the caller working directory.'
Write-Host 'Doctor: 8 checks passed (2 command checks, 6 simulated environments).'

# The command checks deliberately run a native command that exits 7. Once every
# assertion has passed, publish the suite's success instead of letting the GitHub
# Actions PowerShell wrapper reuse that expected nonzero LASTEXITCODE. A failed
# assertion throws before reaching this success-only exit.
exit 0
