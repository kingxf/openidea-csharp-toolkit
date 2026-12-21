[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$Pack
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$revision = '71464ce92e6713074ac162894e904a314adae50c'

Push-Location -LiteralPath $PSScriptRoot
try {
    $sdk = '.sdk/openidea'
    if (-not (Test-Path -LiteralPath $sdk)) {
        git clone --depth 1 --filter=blob:none --sparse --branch v0.1.62 https://github.com/l0ng-ai/openidea.git $sdk
    }
    $actual = git -C $sdk rev-parse HEAD
    if ($actual -ne $revision) { throw "Expected OpenIDEA SDK $revision; found $actual." }
    if (-not (Test-Path -LiteralPath "$sdk/sdk/rust/openidea-plugin/Cargo.toml")) {
        git -C $sdk sparse-checkout set sdk/rust/openidea-plugin
    }
    if ($Test) { cargo test --locked }
    openidea-plugin build .
    if ($Pack) {
        $versionLine = Get-Content -LiteralPath plugin.toml | Select-String '^version = "([^"]+)"$'
        $version = $versionLine.Matches[0].Groups[1].Value
        $package = "dist/openidea.csharp-toolkit-$version.oiplugin"
        openidea-plugin pack . --out $package
        openidea-plugin check $package
    }
} finally {
    Pop-Location
}
