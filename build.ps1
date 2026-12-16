# Run from a Windows x64 PowerShell session with MSVC build tools installed.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $cargo = 'cargo.exe'
    if (-not (Get-Command $cargo -ErrorAction SilentlyContinue)) {
        $cargo = Join-Path $PSScriptRoot '.build\cargo\bin\cargo.exe'
        if (-not (Test-Path -LiteralPath $cargo)) {
            throw 'Install stable Rust for x64 MSVC and reopen PowerShell.'
        }
        $env:CARGO_HOME = Join-Path $PSScriptRoot '.build\cargo'
        $env:RUSTUP_HOME = Join-Path $PSScriptRoot '.build\rustup'
        $env:Path = "$(Split-Path $cargo);$env:Path"
    }
    & $cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Build failed' }
    & $cargo test --release --locked
    if ($LASTEXITCODE) { throw 'Tests failed' }
    $zip = 'target\Windows-Remote-MCP-x64.zip'
    Compress-Archive -Force -Path 'target\release\client.exe','target\release\server.exe','README.md','LICENSE' -DestinationPath $zip
    Write-Output (Resolve-Path $zip).Path
} finally {
    Pop-Location
}
