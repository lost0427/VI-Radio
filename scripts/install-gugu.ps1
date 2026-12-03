$ErrorActionPreference = 'Stop'
$dataDir = if ($env:VI_RADIO_HOME) { $env:VI_RADIO_HOME } else { Join-Path $env:APPDATA 'VI-Radio' }
$guguDir = Join-Path $dataDir 'tools/gugu'
$null = New-Item -ItemType Directory -Force $guguDir
$stage = Join-Path $guguDir ("BilibiliAPI.{0}.tmp" -f $PID)
$url = 'https://raw.githubusercontent.com/Neboer/GuguPlayer/da28c9add9b1bf10aa792e6254fba22d8dce05d2/BilibiliAPI.py'
try {
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $stage
    $expected = '403190F37D5DCDB4AF81ED32E554B37FC724BA0C8BE548B7FD5651C833D3138B'
    if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $expected) { throw 'GuguPlayer checksum mismatch' }
    $venv = Join-Path $guguDir 'venv'
    $python = Join-Path $venv 'Scripts/python.exe'
    if (!(Test-Path -LiteralPath $python)) {
        & python -m venv $venv
        if ($LASTEXITCODE) { throw 'Could not create the Python environment' }
    }
    & $python -m pip install bilibili-api-python fake-useragent aiohttp 'httpx[socks]'
    if ($LASTEXITCODE) { throw 'Could not install the GuguPlayer dependencies' }
    Move-Item -LiteralPath $stage -Destination (Join-Path $guguDir 'BilibiliAPI.py') -Force
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
}
