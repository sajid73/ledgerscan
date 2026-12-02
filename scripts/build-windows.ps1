# Builds the installer on Windows. Run from the project folder in PowerShell.
# Needs: Rust (rustup, MSVC toolchain), Node 20+, WebView2 (included in Windows 11).
param(
    [Parameter(Mandatory = $true)][string]$Password
)
$ErrorActionPreference = 'Stop'

# 1. Bake the settings password into the build (only its Argon2id hash is stored).
$hash = cargo run -q -p regscan-cli -- hash-password $Password
if (-not $hash.StartsWith('$argon2id$')) { throw "Could not create the password hash: $hash" }
$env:REGSCAN_PASSWORD_HASH = $hash
cargo run -q -p regscan-cli -- check-password $Password

# 2. Tests for the logic crates.
cargo test --workspace

# 3. Frontend and installer.
npm --prefix app/ui install
npm --prefix app/ui run build
cargo install tauri-cli --version "^2" --locked
Push-Location app/src-tauri
cargo tauri build
Pop-Location
Write-Host "Installer: app/src-tauri/target/release/bundle"
