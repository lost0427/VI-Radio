param(
    [string]$App = "$PSScriptRoot/../target/release/vi-radio.exe",
    [string]$Ffmpeg = "$PSScriptRoot/../target/audio-tools/bin/ffmpeg.exe"
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$appFile = Get-Item -LiteralPath $App
$bin = Split-Path (Get-Item -LiteralPath $Ffmpeg -ErrorAction Stop).FullName
$targetDir = Join-Path $root 'target'
$null = New-Item -ItemType Directory -Force $targetDir
$stage = New-Item -ItemType Directory -Path (Join-Path $targetDir ("package-" + [guid]::NewGuid()))
$archive = Join-Path $stage.FullName 'VI-Radio-Windows-x64.zip'
try {
    $bundle = New-Item -ItemType Directory -Path (Join-Path $stage.FullName 'VI-Radio')
    $binDir = New-Item -ItemType Directory -Path (Join-Path $bundle.FullName 'bin')
    Copy-Item -LiteralPath $appFile.FullName -Destination (Join-Path $bundle.FullName 'vi-radio.exe')
    $helper = Join-Path $appFile.DirectoryName 'vi-radio-audio.exe'
    if (Test-Path -LiteralPath $helper) {
        Copy-Item -LiteralPath $helper -Destination $binDir.FullName
    } else {
        Write-Warning "vi-radio-audio.exe is missing; the app will fall back to the main executable"
    }
    Get-ChildItem -LiteralPath $bin -Filter '*.dll' -File | Copy-Item -Destination $binDir.FullName
    Get-ChildItem -LiteralPath $appFile.DirectoryName -Filter '*.dll' -File | Copy-Item -Destination $bundle.FullName
    Copy-Item -LiteralPath $Ffmpeg -Destination $binDir.FullName
    foreach ($name in 'LICENSE','README.txt') {
        $file = Join-Path (Split-Path $bin) $name
        if (Test-Path -LiteralPath $file) { Copy-Item -LiteralPath $file -Destination (Join-Path $binDir.FullName "FFmpeg-$name") }
    }
    foreach ($name in 'MinGW-LICENSE.txt') {
        $license = Join-Path (Split-Path $bin) $name
        if (Test-Path -LiteralPath $license) { Copy-Item -LiteralPath $license -Destination $binDir.FullName }
    }
    $headers = @{}
    if ($env:GITHUB_TOKEN) { $headers['Authorization'] = "Bearer $env:GITHUB_TOKEN" }
    $release = Invoke-RestMethod -Uri 'https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest' -Headers $headers
    $asset = $release.assets | Where-Object name -eq 'yt-dlp.exe'
    if ($asset.digest -notmatch '^sha256:[a-f0-9]{64}$') { throw 'Missing yt-dlp release digest' }
    $resolver = Join-Path $binDir.FullName 'yt-dlp.exe'
    $cache = Join-Path $targetDir 'package-tools/yt-dlp.exe'
    if ((Test-Path -LiteralPath $cache) -and (Get-FileHash $cache).Hash -eq $asset.digest.Substring(7)) {
        Copy-Item -LiteralPath $cache -Destination $resolver
    } else {
        Invoke-WebRequest -UseBasicParsing -Uri $asset.browser_download_url -OutFile $resolver
    }
    if ((Get-FileHash $resolver).Hash -ne $asset.digest.Substring(7)) { throw 'yt-dlp checksum mismatch' }
    Copy-Item -LiteralPath (Join-Path $root 'README.md'),(Join-Path $PSScriptRoot 'install-gugu.ps1') -Destination $bundle.FullName
    Compress-Archive -LiteralPath $bundle.FullName -DestinationPath $archive
    $output = Join-Path $targetDir 'VI-Radio-Windows-x64.zip'
    Move-Item -LiteralPath $archive -Destination $output -Force
    Get-Item -LiteralPath $output
} finally {
    if ($stage.Parent.FullName -eq (Resolve-Path $targetDir).Path) {
        Remove-Item -LiteralPath $stage.FullName -Recurse -Force
    }
}
