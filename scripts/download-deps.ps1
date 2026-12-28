# Downloads libmpv-2.dll and ffmpeg.exe for building or running Konus on Windows.
#
# Examples:
#   .\scripts\download-deps.ps1
#   .\scripts\download-deps.ps1 -Component all -TargetDir .\dist
#   .\scripts\download-deps.ps1 -Component mpv
#   .\scripts\download-deps.ps1 -Component ffmpeg

param(
    [ValidateSet("", "all", "ffmpeg", "mpv")]
    [string]$Component = "",
    [string]$TargetDir = ""
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
} catch {}

function Find-7Zip {
    foreach ($name in @("7z", "7z.exe", "7za.exe")) {
        $cmd = Get-Command $name -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
    }

    foreach ($regPath in @(
        "HKLM:\SOFTWARE\7-Zip",
        "HKLM:\SOFTWARE\WOW6432Node\7-Zip",
        "HKCU:\SOFTWARE\7-Zip"
    )) {
        if (Test-Path $regPath) {
            try {
                $props = Get-ItemProperty -Path $regPath -ErrorAction SilentlyContinue
                foreach ($key in @("Path", "Path64")) {
                    $dir = $props.$key
                    if ($dir) {
                        $exe = Join-Path $dir "7z.exe"
                        if (Test-Path $exe) { return $exe }
                    }
                }
            } catch {}
        }
    }

    foreach ($candidate in @(
        "$env:ProgramFiles\7-Zip\7z.exe",
        "${env:ProgramFiles(x86)}\7-Zip\7z.exe",
        "$env:USERPROFILE\scoop\apps\7zip\current\7z.exe",
        "$env:ProgramData\chocolatey\bin\7z.exe"
    )) {
        if ($candidate -and (Test-Path $candidate)) { return $candidate }
    }

    $wingetPkgs = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages"
    if (Test-Path $wingetPkgs) {
        $found = Get-ChildItem -Path $wingetPkgs -Recurse -Filter "7z.exe" -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if ($found) { return $found.FullName }
    }

    return $null
}

function Expand-7zArchive([string]$ArchivePath, [string]$OutDir) {
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $sevenZip = Find-7Zip
        if ($sevenZip) {
            Write-Host "  Extracting with $sevenZip..." -ForegroundColor DarkGray
            & $sevenZip x $ArchivePath "-o$OutDir" -y | Out-Null
            if ($LASTEXITCODE -eq 0) { return $true }
        }

        $tar = Get-Command "tar.exe" -ErrorAction SilentlyContinue
        if ($tar) {
            New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
            Write-Host "  Extracting with tar.exe..." -ForegroundColor DarkGray
            & $tar.Source -xf $ArchivePath -C $OutDir 2>$null
            if ($LASTEXITCODE -eq 0) { return $true }
        }
    }
    catch {}
    finally {
        $ErrorActionPreference = $prevEap
    }

    return $false
}

function Install-FFmpeg([string]$DestDir, [string]$TmpDir) {
    Write-Host ""
    Write-Host "Downloading latest Windows FFmpeg (GPL x64)..." -ForegroundColor Cyan
    $ffZip = Join-Path $TmpDir "ffmpeg.zip"
    $ffUrl = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
    Invoke-WebRequest -Uri $ffUrl -OutFile $ffZip -UseBasicParsing

    Write-Host "  Extracting ffmpeg.exe..." -ForegroundColor DarkGray
    $ffExtract = Join-Path $TmpDir "ffmpeg"
    Expand-Archive -Path $ffZip -DestinationPath $ffExtract -Force

    $ffExe = Get-ChildItem -Path $ffExtract -Recurse -Filter "ffmpeg.exe" | Select-Object -First 1
    if (-not $ffExe) { throw "ffmpeg.exe was not found inside the downloaded archive." }

    $outPath = Join-Path $DestDir "ffmpeg.exe"
    Copy-Item -Path $ffExe.FullName -Destination $outPath -Force
    Write-Host "  Saved: $outPath" -ForegroundColor Green
}

function Install-LibMpv([string]$DestDir, [string]$TmpDir) {
    Write-Host ""
    Write-Host "Downloading latest Windows libmpv (x64)..." -ForegroundColor Cyan
    $headers = @{ "User-Agent" = "konus-deps-script" }
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest" -Headers $headers

    $asset = $release.assets | Where-Object {
        $_.name -match "^mpv-dev-x86_64-\d+.*\.7z$" -and $_.name -notmatch "v3"
    } | Select-Object -First 1
    if (-not $asset) {
        $asset = $release.assets | Where-Object { $_.name -match "^mpv-dev-x86_64-.*\.7z$" } | Select-Object -First 1
    }
    if (-not $asset) { throw "Could not find mpv-dev-x86_64-*.7z in the latest release." }

    $mpv7z = Join-Path $TmpDir $asset.name
    Write-Host "  Downloading $($asset.name)..." -ForegroundColor DarkGray
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $mpv7z -UseBasicParsing

    $mpvExtract = Join-Path $TmpDir "mpv"
    $extracted = Expand-7zArchive -ArchivePath $mpv7z -OutDir $mpvExtract

    $dll = $null
    if ($extracted -and (Test-Path $mpvExtract)) {
        $dll = Get-ChildItem -Path $mpvExtract -Recurse -Filter "libmpv-2.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $dll) {
            $dll = Get-ChildItem -Path $mpvExtract -Recurse -Filter "mpv-2.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
        }
    }

    if ($dll) {
        $outPath = Join-Path $DestDir $dll.Name
        Copy-Item -Path $dll.FullName -Destination $outPath -Force
        Write-Host "  Saved: $outPath" -ForegroundColor Green
        return
    }

    $savedArchive = Join-Path $DestDir $asset.name
    Copy-Item -Path $mpv7z -Destination $savedArchive -Force
    Write-Warning "Automatic .7z extraction failed (install 7-Zip or extract manually)."
    Write-Host "  Archive saved to: $savedArchive" -ForegroundColor Yellow
    Write-Host "  Extract libmpv-2.dll into: $DestDir" -ForegroundColor Yellow
}

if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $parentDir = Split-Path -Parent $PSScriptRoot
    if ($parentDir -and (Test-Path (Join-Path $parentDir "Cargo.toml"))) {
        $TargetDir = Join-Path $parentDir "dist"
    } else {
        $TargetDir = Join-Path $PSScriptRoot "dist"
    }
}
$TargetDir = [System.IO.Path]::GetFullPath($TargetDir)
New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null

Write-Host "Target directory: $TargetDir" -ForegroundColor White

if ([string]::IsNullOrWhiteSpace($Component)) {
    $hasFFmpeg = Test-Path (Join-Path $TargetDir "ffmpeg.exe")
    $hasMpv = (Test-Path (Join-Path $TargetDir "libmpv-2.dll")) -or (Test-Path (Join-Path $TargetDir "mpv-2.dll"))
    $ffMark = if ($hasFFmpeg) { " (present)" } else { "" }
    $mpvMark = if ($hasMpv) { " (present)" } else { "" }

    Write-Host ""
    Write-Host "Select dependencies to download:" -ForegroundColor Cyan
    Write-Host "  [1] Both (libmpv-2.dll + ffmpeg.exe)"
    Write-Host "  [2] libmpv-2.dll only$mpvMark"
    Write-Host "  [3] ffmpeg.exe only$ffMark"
    Write-Host "  [0] Exit"
    Write-Host ""

    while ([string]::IsNullOrWhiteSpace($Component)) {
        $choice = Read-Host "Choice (1/2/3/0)"
        switch ($choice.Trim()) {
            "1" { $Component = "all" }
            "2" { $Component = "mpv" }
            "3" { $Component = "ffmpeg" }
            "0" { exit 0 }
            default { Write-Host "Enter 1, 2, 3, or 0." -ForegroundColor Yellow }
        }
    }
}

$tmp = Join-Path $env:TEMP ("konus_deps_" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null

try {
    if ($Component -eq "all" -or $Component -eq "ffmpeg") {
        Install-FFmpeg -DestDir $TargetDir -TmpDir $tmp
    }
    if ($Component -eq "all" -or $Component -eq "mpv") {
        Install-LibMpv -DestDir $TargetDir -TmpDir $tmp
    }

    Write-Host ""
    Write-Host "Done. Place konus.exe in $TargetDir to run Konus." -ForegroundColor Green
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
