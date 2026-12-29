#Requires -Version 5.1
$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$profilePath = $env:USERPROFILE
$userName = $env:USERNAME
if (!$profilePath -or !$userName) {
    throw 'USERPROFILE e USERNAME devem estar definidos.'
}

$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $repo
try {
    $toolchain = & rustc -vV
    if ($LASTEXITCODE -ne 0 -or $toolchain -notcontains 'host: x86_64-pc-windows-msvc') {
        throw 'Use a toolchain Rust x86_64-pc-windows-msvc.'
    }

    $metadataJson = & cargo metadata --locked --offline --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) {
        throw 'Falha ao ler os metadados do Cargo.'
    }
    $metadata = $metadataJson | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object { $_.name -eq 'vexar' }).version
    if (!$version) {
        throw 'Versao do pacote vexar nao encontrada.'
    }

    $cargoHome = $env:CARGO_HOME
    if (!$cargoHome) {
        $cargoHome = Join-Path $profilePath '.cargo'
    }
    $cargoHome = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($cargoHome)

    # Encoded flags replace the target rustflags in .cargo/config.toml.
    $flags = @('-C', 'target-feature=+crt-static')
    $remaps = @(
        @{ From = $profilePath; To = '/user' }
        @{ From = $cargoHome; To = '/cargo' }
        @{ From = $repo; To = '/vexar' }
    )
    foreach ($remap in $remaps) {
        $path = $remap.From.TrimEnd('\', '/')
        $flags += "--remap-path-prefix=$($path.Replace('\', '/'))=$($remap.To)"
        $flags += "--remap-path-prefix=$($path.Replace('/', '\'))=$($remap.To)"
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31

    $targetDir = Join-Path $repo 'target'
    $build = & cargo build --release --locked --offline -p vexar --target-dir $targetDir --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) {
        throw 'Falha ao compilar o release.'
    }

    $exe = Join-Path $targetDir 'release\vexar.exe'
    $builtExe = $build | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'vexar' } |
        Select-Object -ExpandProperty executable
    if ($builtExe -ne $exe) {
        throw 'O Cargo deve gerar o executavel em target/release/vexar.exe. Confira a configuracao do target.'
    }
    $bytes = [IO.File]::ReadAllBytes($exe)
    $utf8 = [Text.Encoding]::UTF8.GetString($bytes)
    $utf16Even = [Text.Encoding]::Unicode.GetString($bytes)
    $utf16Odd = [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
    $comparison = [StringComparison]::OrdinalIgnoreCase
    foreach ($forbidden in @($userName, 'VCRUNTIME140.dll')) {
        if ($utf8.IndexOf($forbidden, $comparison) -ge 0 -or
            $utf16Even.IndexOf($forbidden, $comparison) -ge 0 -or
            $utf16Odd.IndexOf($forbidden, $comparison) -ge 0) {
            throw 'O executavel contem o nome de usuario do Windows ou VCRUNTIME140.dll.'
        }
    }

    $dist = Join-Path $repo 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $name = "VEXAR-$version-windows-x64.exe"
    $artifact = Join-Path $dist $name
    Copy-Item -LiteralPath $exe -Destination $artifact -Force
    $hash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
    Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding Ascii -Value "$hash  $name"
    Write-Output $artifact
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
