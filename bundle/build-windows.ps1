# Builds dist\psaxi-offline-server-windows-x64.zip on a Windows x64 machine with
# Visual Studio 2022+ (C++ workload), CMake, Ninja, Python 3 and git. On GitHub it runs on
# windows-2025 after TheMrMilchmann/setup-msvc-dev (same as LandSandBoat's own CI); locally,
# run it from a "x64 Native Tools" prompt.
#
#   .\bundle\build-windows.ps1 -Common <folder containing server\> [-Lsb <LSB checkout>] [-Work <dir>]
#
# -Common is the platform-independent part built by bundle/common/build-common.sh on Linux
# (the CI "server-common" artifact). Env: BUNDLE_VERSION, CACHE_OPTION (sccache|ccache|none).
param(
    [Parameter(Mandatory = $true)][string]$Common,
    [string]$Lsb = "",
    [string]$Work = "",
    [switch]$SkipCompile
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$v = @{}
Get-Content "$here\versions.env" | Where-Object { $_ -match '^\s*([A-Z_]+)=(.*)$' } | ForEach-Object {
    $m = [regex]::Match($_, '^\s*([A-Z_]+)=(.*)$'); $v[$m.Groups[1].Value] = $m.Groups[2].Value.Trim()
}
if (-not $Work) { $Work = Join-Path $here ".work-win" }
New-Item -ItemType Directory -Force $Work | Out-Null
$Work = (Resolve-Path $Work).Path
$dist = Join-Path (Split-Path $here -Parent) "dist"
New-Item -ItemType Directory -Force $dist | Out-Null
$version = if ($env:BUNDLE_VERSION) { $env:BUNDLE_VERSION } else { (Get-Date).ToUniversalTime().ToString("yyyy.M.d.HHmm") }

function Run($exe, [string[]]$argv) {
    & $exe @argv
    if ($LASTEXITCODE -ne 0) { throw "$exe $($argv -join ' ') failed ($LASTEXITCODE)" }
}

# ---- LSB checkout + build -------------------------------------------------------------
if (-not $Lsb) {
    $Lsb = Join-Path $Work "lsb"
    if (-not (Test-Path "$Lsb\.git")) { Run git @("clone", "--filter=blob:none", $v.LSB_REPO, $Lsb) }
    Run git @("-C", $Lsb, "fetch", "-q", "origin", $v.LSB_REF)
    Run git @("-C", $Lsb, "checkout", "-q", "--force", $v.LSB_REF)
}
$Lsb = (Resolve-Path $Lsb).Path

if (-not $SkipCompile) {
    Run python @("-m", "pip", "install", "-q", "jinja2", "jsonschema", "ruamel.yaml")
    $cache = if ($env:CACHE_OPTION) { $env:CACHE_OPTION } else { "sccache" }
    $env:CPM_SOURCE_CACHE = Join-Path $Lsb ".cpm-cache"
    $cfg = @("-G", "Ninja", "-S", $Lsb, "-B", "$Lsb\build", "--fresh",
        "-DCMAKE_BUILD_TYPE=Release", "-DTRACY_ENABLE=OFF", "-DPCH_ENABLE=OFF",
        "-DWARNINGS_AS_ERRORS=FALSE", "-DCMAKE_MSVC_DEBUG_INFORMATION_FORMAT=Embedded")
    if ($cache -ne "none") { $cfg += "-DCACHE_OPTION=$cache" }
    Run cmake $cfg
    Run cmake @("--build", "$Lsb\build")
}

# ---- assemble ---------------------------------------------------------------------------
$out = Join-Path $Work "out"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item -Recurse (Join-Path $Common "server") $out
$S = Join-Path $out "server"

Write-Host "== LSB binaries"
foreach ($b in "xi_connect", "xi_search", "xi_world", "xi_map", "xi_profile") {
    $exe = Join-Path $Lsb "$b.exe"
    if (Test-Path $exe) { Copy-Item $exe "$S\lsb\" }
    elseif ($b -ne "xi_profile") { throw "missing $exe" }
}
# Runtime DLLs LSB keeps in its repo root (release builds only, not the -d debug ones).
Get-ChildItem $Lsb -Filter *.dll | Where-Object { $_.Name -notmatch '-d_64\.dll$' } | Copy-Item -Destination "$S\lsb\"
# MSVC runtime, app-local, so players don't need the VC++ redistributable installed.
$redist = Get-ChildItem -Path $env:VCToolsRedistDir -Recurse -Filter "vcruntime140.dll" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '[\\/]x64[\\/]Microsoft\.VC\d+\.CRT[\\/]' } | Select-Object -First 1
if (-not $redist) { throw "MSVC x64 CRT redist not found under VCToolsRedistDir ($env:VCToolsRedistDir)" }
Get-ChildItem $redist.DirectoryName -Filter *.dll | Copy-Item -Destination "$S\lsb\"
if (Get-Command dumpbin -ErrorAction SilentlyContinue) {
    foreach ($b in Get-ChildItem "$S\lsb\xi_*.exe") { dumpbin /nologo /dependents $b.FullName | Select-String '\.dll' }
}

Write-Host "== MariaDB $($v.MARIADB_VERSION)"
$dl = Join-Path $Work "dl"; New-Item -ItemType Directory -Force $dl | Out-Null
$mzip = Join-Path $dl "mariadb-$($v.MARIADB_VERSION)-winx64.zip"
if (-not (Test-Path $mzip)) {
    Invoke-WebRequest -UseBasicParsing -OutFile $mzip "https://archive.mariadb.org/mariadb-$($v.MARIADB_VERSION)/winx64-packages/mariadb-$($v.MARIADB_VERSION)-winx64.zip"
}
$mtmp = Join-Path $Work "mariadb-x"
if (Test-Path $mtmp) { Remove-Item -Recurse -Force $mtmp }
Expand-Archive $mzip $mtmp
$msrc = (Get-ChildItem $mtmp -Directory | Select-Object -First 1).FullName
$M = Join-Path $S "mariadb"
New-Item -ItemType Directory -Force "$M\bin", "$M\share" | Out-Null
foreach ($b in "mariadbd.exe", "mariadb.exe", "mariadb-admin.exe", "mariadb-dump.exe", "mariadb-install-db.exe", "my_print_defaults.exe") {
    Copy-Item "$msrc\bin\$b" "$M\bin\"
}
Get-ChildItem "$msrc\bin" -Filter *.dll | Copy-Item -Destination "$M\bin\"
Copy-Item -Recurse "$msrc\share\charsets", "$msrc\share\english" "$M\share\"
Get-ChildItem "$msrc\share" -Filter *.sql | Copy-Item -Destination "$M\share\"
if (Test-Path "$msrc\lib\plugin") {
    # Only the auth plugins the client may load; storage engines we don't use stay out.
    New-Item -ItemType Directory -Force "$M\lib\plugin" | Out-Null
    Get-ChildItem "$msrc\lib\plugin" -Filter *.dll | Where-Object { $_.Name -match '^(auth_|client_|caching_sha2|dialog|mysql_clear)' } |
        Copy-Item -Destination "$M\lib\plugin\"
}
if (Test-Path "$msrc\COPYING") { Copy-Item "$msrc\COPYING" "$M\" }
Remove-Item -Recurse -Force $mtmp

Write-Host "== Node $($v.NODE_VERSION)"
$nzip = Join-Path $dl "node-v$($v.NODE_VERSION)-win-x64.zip"
if (-not (Test-Path $nzip)) {
    Invoke-WebRequest -UseBasicParsing -OutFile $nzip "https://nodejs.org/dist/v$($v.NODE_VERSION)/node-v$($v.NODE_VERSION)-win-x64.zip"
}
$ntmp = Join-Path $Work "node-x"
if (Test-Path $ntmp) { Remove-Item -Recurse -Force $ntmp }
Expand-Archive $nzip $ntmp
New-Item -ItemType Directory -Force "$S\node" | Out-Null
Copy-Item "$ntmp\node-v$($v.NODE_VERSION)-win-x64\node.exe", "$ntmp\node-v$($v.NODE_VERSION)-win-x64\LICENSE" "$S\node\"
Remove-Item -Recurse -Force $ntmp

$psaxiRef = (Get-Content "$S\psaxi_ref.txt" -Raw).Trim(); Remove-Item "$S\psaxi_ref.txt"
$json = [ordered]@{
    version = $version; platform = "windows-x64"; lsb_ref = $v.LSB_REF; psaxi_ref = $psaxiRef
    mariadb_version = $v.MARIADB_VERSION; node_version = $v.NODE_VERSION
    built_at = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
} | ConvertTo-Json
[IO.File]::WriteAllText((Join-Path $S "bundle.json"), $json + "`n")  # UTF-8 without BOM

$zip = Join-Path $dist "psaxi-offline-server-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip }
# tar.exe (bsdtar, built into Windows 10+) zips much faster than Compress-Archive and handles >2 GB.
Push-Location $out
Run tar @("-a", "-cf", $zip, "server")
Pop-Location
Write-Host "== $zip ($([math]::Round((Get-Item $zip).Length / 1MB)) MB)"
