param(
    [string]$Version
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    if (-not $Version) {
        $cargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw
        if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
            $Version = $Matches[1]
        } else {
            throw "Could not read version from Cargo.toml"
        }
    }

    Write-Host "==> Packaging Nuggety v$Version (self-contained single-file)" -ForegroundColor Cyan

    Write-Host "==> Running Rust tests..."
    cargo test --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }

    Write-Host "==> Building Rust release binary..."
    cargo build --release --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

    $publishDir = Join-Path $RepoRoot "dist\publish-settings"
    $stageDir = Join-Path $RepoRoot "dist\stage"
    $outDir = Join-Path $RepoRoot "dist\out"

    foreach ($dir in @($publishDir, $stageDir, $outDir)) {
        if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
        New-Item -ItemType Directory -Path $dir | Out-Null
    }

    Write-Host "==> Publishing self-contained single-file settings UI..."
    dotnet publish (Join-Path $RepoRoot "settings-ui\NuggetySettings.csproj") `
        -c Release -r win-x64 --self-contained true `
        -p:PublishSingleFile=true `
        -p:IncludeNativeLibrariesForSelfExtract=true `
        -p:DebugType=None `
        -p:DebugSymbols=false `
        -o $publishDir --nologo
    if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed" }

    $publishedFiles = @(Get-ChildItem $publishDir -File)
    $settingsExe = Join-Path $publishDir "nuggety-settings.exe"
    if (-not (Test-Path $settingsExe)) {
        throw "Published nuggety-settings.exe not found at $settingsExe"
    }
    $settingsSize = (Get-Item $settingsExe).Length
    if ($settingsSize -lt 50MB) {
        throw "nuggety-settings.exe is only $([Math]::Round($settingsSize / 1MB, 1)) MB; expected >= 50 MB self-contained single-file binary!"
    }
    if ($publishedFiles.Count -ne 1) {
        $names = ($publishedFiles | ForEach-Object { $_.Name }) -join ", "
        throw "Unexpected extra files in publish directory (expected single-file only): $names"
    }

    Copy-Item (Join-Path $RepoRoot "target\release\nuggety.exe") $stageDir
    Copy-Item $settingsExe $stageDir

    Write-Host "==> Packing with Velopack..."
    vpk pack `
        --packId Nuggety `
        --packVersion $Version `
        --packDir $stageDir `
        --mainExe nuggety.exe `
        --runtime win-x64 `
        --outputDir $outDir `
        --packTitle Nuggety `
        --packAuthors Nuggety `
        --icon (Join-Path $RepoRoot "settings-ui\Resources\Nuggety.ico") `
        --splashImage (Join-Path $RepoRoot "assets\velopack-splash.png")
    if ($LASTEXITCODE -ne 0) { throw "vpk pack failed" }

    $nupkgPath = Join-Path $outDir "Nuggety-$Version-full.nupkg"
    if (-not (Test-Path $nupkgPath)) {
        throw "Expected nupkg not found: $nupkgPath"
    }
    $nupkgSize = (Get-Item $nupkgPath).Length
    if ($nupkgSize -lt 50MB) {
        throw "Nuggety-$Version-full.nupkg is only $([Math]::Round($nupkgSize / 1MB, 1)) MB; refusing to ship non-self-contained package!"
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($nupkgPath)
    try {
        $badEntries = @($zip.Entries | Where-Object {
            $_.FullName -like "lib/app/*.dll" -or $_.FullName -like "lib/app/*.runtimeconfig.json"
        })
        if ($badEntries.Count -gt 0) {
            $badNames = ($badEntries | ForEach-Object { $_.FullName }) -join ", "
            throw "nupkg contains framework-dependent files: $badNames"
        }
        $nuspecEntry = $zip.Entries | Where-Object { $_.Name -like "*.nuspec" } | Select-Object -First 1
        if ($nuspecEntry) {
            $sr = New-Object System.IO.StreamReader($nuspecEntry.Open())
            $nuspec = $sr.ReadToEnd()
            $sr.Close()
            if ($nuspec -match "<framework") {
                throw "nupkg nuspec declares an external <framework> dependency!"
            }
        }
    } finally {
        $zip.Dispose()
    }

    $checksumTargets = @(
        "Nuggety-win-Setup.exe",
        "Nuggety-win-Portable.zip",
        "Nuggety-$Version-full.nupkg"
    )
    $checksumLines = foreach ($name in $checksumTargets) {
        $artifactPath = Join-Path $outDir $name
        if (Test-Path $artifactPath) {
            $hash = (Get-FileHash -Path $artifactPath -Algorithm SHA256).Hash.ToLowerInvariant()
            "$hash  $name"
        }
    }
    $checksumsPath = Join-Path $outDir "SHA256SUMS.txt"
    [System.IO.File]::WriteAllText(
        $checksumsPath,
        ($checksumLines -join "`n") + "`n",
        [System.Text.UTF8Encoding]::new($false)
    )

    Write-Host "==> Verified self-contained release artifacts in ${outDir}:" -ForegroundColor Green
    Get-ChildItem $outDir -File | Select-Object Name, @{Name="SizeMB";Expression={[Math]::Round($_.Length / 1MB, 2)}} | Format-Table -AutoSize
} finally {
    Pop-Location
}
