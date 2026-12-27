# Run as ./scripts/cargo-shared.ps1 test --locked ... from a HearthMate checkout.
# Quote the separator when passing extra options, e.g. clippy '--' -D warnings.
# Keep the lock through test execution. Cargo's own build lock is released before
# Windows lets another linker overwrite an executable that is still running.
$ErrorActionPreference = 'Stop'
$settings = @{
    CARGO_TARGET_DIR = [Environment]::GetEnvironmentVariable('CARGO_TARGET_DIR', 'User')
    CARGO_INCREMENTAL = '0'
    CARGO_PROFILE_DEV_DEBUG = '0'
    CARGO_PROFILE_TEST_DEBUG = '0'
}
if (-not $settings.CARGO_TARGET_DIR) {
    $settings.CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'HearthMate\cargo-target'
}

$saved = @{}
$mutex = [Threading.Mutex]::new($false, 'Local\HearthMate.Cargo.Shared')
$held = $false
try {
    # Trunk 0.21 parses NO_COLOR as a boolean. Keep the caller's setting after the build.
    if ($args -contains 'build-ui' -and $env:NO_COLOR -eq '1') {
        $saved['NO_COLOR'] = $env:NO_COLOR
        $env:NO_COLOR = 'true'
    }
    foreach ($key in $settings.Keys) {
        $previous = [Environment]::GetEnvironmentVariable($key, 'Process')
        if (-not $previous) {
            $saved[$key] = $previous
            [Environment]::SetEnvironmentVariable($key, $settings[$key], 'Process')
        }
    }
    try {
        $held = $mutex.WaitOne(0)
        if (-not $held) {
            [Console]::Error.WriteLine('Waiting for another HearthMate Cargo command to finish...')
            $held = $mutex.WaitOne()
        }
    } catch [Threading.AbandonedMutexException] {
        # The previous process exited without releasing the mutex. We own it now.
        $held = $true
    }
    & cargo @args
    $code = $LASTEXITCODE
} finally {
    if ($held) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
    foreach ($key in $saved.Keys) {
        # PowerShell can coerce a null string argument to an empty variable.
        if ($null -eq $saved[$key]) {
            Remove-Item -LiteralPath "Env:$key"
        } else {
            [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process')
        }
    }
}
exit $code
