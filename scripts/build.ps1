[CmdletBinding()]
param([switch]$Offline)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $netArgs = @()
    if ($Offline) { $netArgs += '--offline' }
    cargo fmt --all -- --check
    if ($LASTEXITCODE) { throw 'Formatage Rust à corriger.' }
    cargo clippy --all-targets --locked @netArgs -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy a signalé une erreur.' }
    cargo test --locked @netArgs
    if ($LASTEXITCODE) { throw 'Les tests ont échoué.' }
    # The static MSVC CRT keeps the portable package independent of the VC redistributable.
    $previousFlags = $env:RUSTFLAGS
    try {
        $env:RUSTFLAGS = "$previousFlags -C target-feature=+crt-static".Trim()
        cargo build --release --target x86_64-pc-windows-msvc --locked @netArgs
        if ($LASTEXITCODE) { throw 'Compilation Release impossible.' }
    } finally {
        $env:RUSTFLAGS = $previousFlags
    }
} finally {
    Pop-Location
}
