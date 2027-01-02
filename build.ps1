# FolaMC build script (PowerShell — Windows / Linux / macOS hosts).
#
# Prompts for the targets to build:
#
#   Build for (0 Windows, 1 Linux, 2 MacOS)
#   > 0 1 3
#
# e.g. `0 1 2` builds every target except macOS.
# Separate numbers with spaces (or commas).
#
# Outputs live OUTSIDE src/, in the repository root's Build/ folder:
#
#   Build/windows/bin/folamc.exe + updater.exe + the VC runtime .dlls
#                                      (VCRUNTIME140.dll & co. — deployed
#                                      ALONGSIDE the exes as separate
#                                      sibling files, the standard
#                                      installed-app layout; NOT one
#                                      compacted portable-style .exe)
#                                      (+ Build/windows/folamc.zip — the
#                                      release archive: exactly that bin/
#                                      folder, exe + dlls side by side;
#                                      Build/windows/folamc-installer-win-
#                                      <arch>.exe — the setup wizard —
#                                      beside the archive)
#   Build/linux/bin/folamc + updater  (raw cargo output — intermediate
#                                      staging, never shipped as-is)
#                                      (+ Build/linux/folamc.appimage —
#                                      the launcher as an AppImage —
#                                      updater.appimage — the updater
#                                      helper as an AppImage, same
#                                      shape — and
#                                      folamc-installer-linux-<tag>
#                                      .AppImage, the installer wizard
#                                      as its own program (never inside
#                                      the FolaAssets payload); the
#                                      folamc.zip that packs the two
#                                      .appimage files flat is
#                                      build.sh's step on a Linux
#                                      host)
#   Build/macos/bin/folamc + updater  (+ the FolaMC.app / folamc.dmg —
#                                      and the wizard's own
#                                      folamc-installer-macos-arm64.dmg —
#                                      the bash flow assembles)
#
# Arch tags: 'universal' is the universal x86-64 baseline (every
# 64-bit AMD/Intel PC — the one and only x86-64 flavor now), 'arm64'
# every 64-bit ARM machine (Apple Silicon, Windows on ARM, Linux
# aarch64). 'amd64'/'intel64' still parse as legacy aliases of the
# baseline. The tag names the installer wizard and the AppImage; CI
# sets it (plus the matching RUSTFLAGS=-C target-cpu=…, where the
# flavor has one) per leg — see -ArchTag below.
#
# Flag manager / flag chooser:
#
#   .\build.ps1 -Targets "0 1 2"
#   .\build.ps1 -ChooseFlags              # interactive menu for optional flags
#   .\build.ps1 -Help
#
# Non-interactive use (env vars still work):
#
#   $env:FOLAMC_TARGETS = "0 1 3"; .\build.ps1
#
# Requirements: Rust (rustup). Windows hosts: build.bat runs this file
# for you; the Linux AppImage is built through bash (WSL / Git Bash)
# when available.

param(
    [string]$Targets,
    [string]$ArchTag,
    [string]$Version,
    [string]$Verid,
    [switch]$NoAppImage,
    [switch]$Clean,
    [switch]$ChooseFlags,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
$Root = $PSScriptRoot
Set-Location $Root

$BinName   = 'folamc'
$CrateBin  = 'folamc'
$OsNames   = @('windows', 'linux', 'macos')

# Console helpers — defined BEFORE their first call (the version-identity
# echo below runs before the cargo setup, and PowerShell executes top to
# bottom, so a call ahead of its definition is a hard stop — "The term
# 'Say' is not recognized" is what killed the Windows legs of run #38).
function Say([string]$Message)  { Write-Host $Message }
function Note([string]$Message) { Write-Host "note: $Message" -ForegroundColor Yellow }

function Show-Usage {
    @'
FolaMC build — flag manager

Usage:
  .\build.ps1 [-Targets "0 1 2"] [-ArchTag universal]
              [-NoAppImage] [-Clean] [-ChooseFlags] [-Help]

Options:
  -Targets "0 1 2"        Targets to build (0 Windows, 1 Linux, 2 MacOS)
  -ArchTag universal|arm64
                          CPU flavor this build targets — names the
                          installer wizard (folamc-installer-<os>-<tag>)
                          and the AppImage.
                          universal = the x86-64 baseline (default on
                          Linux/Windows hosts; 'amd64'/'intel64' still
                          parse as legacy aliases of it), arm64 =
                          every 64-bit ARM machine
                          (default on macOS hosts; CI also uses it for
                          the Windows-on-ARM and Linux aarch64 legs)
  -Version "0.1.2 Beta 3"  The version string the binaries carry (the
                          launcher's window, launcher.info, the updater
                          hand-off) — the same shape the Build workflow
                          composes from its form: <version> <Channel>
                          [label], e.g. "0.1.2 Beta 3", "0.1.2 Release
                          1", "0.1.2 Release Preview", or the plain
                          "0.1.2". A standalone "beta" word in it makes
                          the build a BETA: title "FolaMC (Beta)", beta
                          channel identity.
  -Verid 4                 The release-track number the updater compares
                          (r<N>/b<N> tags). Release and Beta numbers come
                          from the same field.
  -NoAppImage             Linux: skip the AppImage step
  -Clean                  Remove Build output directories before building
  -ChooseFlags            Interactively choose optional flags
  -Help                   Show this help

Environment variables (still supported):
  FOLAMC_TARGETS              Same as -Targets
  FOLAMC_ARCH_TAG             Same as -ArchTag
  FOLAMC_VERSION              Same as -Version (the version string; a
                              standalone "beta" word makes a Beta build)
  FOLAMC_VERID                Same as -Verid (a plain number)
'@ | Write-Host
}

if ($Help) { Show-Usage; exit 0 }

if ($Targets)    { $env:FOLAMC_TARGETS = $Targets }
if ($ArchTag)    { $env:FOLAMC_ARCH_TAG = $ArchTag }
if ($Version)    { $env:FOLAMC_VERSION = $Version }
if ($Verid)      { $env:FOLAMC_VERID = $Verid }

# The version pair this build bakes in: -Version/-Verid when given (the
# Build workflow passes the Version String + VersionID the run was
# dispatched with), else FOLAMC_VERSION/FOLAMC_VERID from the
# environment, else the in-source defaults in src/version.rs. Echoed so
# the run log always shows the exact identity of the binaries.
if ($env:FOLAMC_VERID -and $env:FOLAMC_VERID -notmatch '^\d+$') {
    Write-Host "error: FOLAMC_VERID must be a plain number (got '$($env:FOLAMC_VERID)')"
    exit 1
}
if ($env:FOLAMC_VERSION) {
    Say "version identity: FOLAMC_VERSION='$($env:FOLAMC_VERSION)' FOLAMC_VERID='$($env:FOLAMC_VERID)'"
}

# The installer family's name prefix: a standalone beta word in the
# version string (a Beta build) names the wizards FolaMC-Beta-Installer-*,
# a Release names them FolaMC-Installer-* — so a user downloading from
# the releases page can never mix the two up. The dmg volume title and
# the macOS .app name follow the same rule.
if ($env:FOLAMC_VERSION -and $env:FOLAMC_VERSION -match '(^|[\s-])beta($|[\s-])') {
    $InstallerPrefix = 'FolaMC-Beta-Installer'
    $InstallerDmgTitle = 'FolaMC Beta Installer'
} else {
    $InstallerPrefix = 'FolaMC-Installer'
    $InstallerDmgTitle = 'FolaMC Installer'
}
Say "installer family: $InstallerPrefix-*"

# Reject a bad tag up front, before anything else can fail.
if ($ArchTag -and $ArchTag -notin @('universal', 'amd64', 'intel64', 'arm64')) {
    Write-Host "error: -ArchTag / FOLAMC_ARCH_TAG must be universal or arm64 (amd64/intel64 are legacy aliases) (got '$ArchTag')"
    exit 1
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue) -and
    (Test-Path (Join-Path $HOME '.cargo/bin/cargo'))) {
    $sep = [System.IO.Path]::PathSeparator
    $env:PATH = "$HOME/.cargo/bin$sep$env:PATH"
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host 'error: cargo not found — install Rust first: https://rustup.rs'
    exit 1
}

# ---------------------------------------------------------------------------
# Host OS
# ---------------------------------------------------------------------------

$HostOs = 'unknown'
switch ($PSVersionTable.Platform) {
    'Win32NT'  { $HostOs = 'windows' }
    'Unix'     {
        if ($IsMacOS) { $HostOs = 'macos' } else { $HostOs = 'linux' }
    }
    default {
        if ("$env:OS" -eq 'Windows_NT') { $HostOs = 'windows' }
    }
}

# ---------------------------------------------------------------------------
# Arch tag
# ---------------------------------------------------------------------------

# The release arch tag: the CPU flavor this build targets. 'amd64' is
# the universal x86-64 baseline (every 64-bit AMD/Intel PC — default
# everywhere except Apple Silicon), 'intel64' the x86-64-v3 tuning
# (AVX2-era CPUs: Intel 2013+ / AMD Zen+; CI sets it together with
# RUSTFLAGS='-C target-cpu=x86-64-v3'), 'arm64' every 64-bit ARM
# machine (Apple Silicon, Windows on ARM, Linux aarch64). The tag
# names the installer wizard (folamc-installer-<os>-<tag>) and the
# AppImage; the binaries inside cargo's target dir keep their plain
# names — the flavor rides the file names users pick from.
$ArchTag = $env:FOLAMC_ARCH_TAG
if ($ArchTag -and $ArchTag -notin @('universal', 'amd64', 'intel64', 'arm64')) {
    Write-Host "error: -ArchTag / FOLAMC_ARCH_TAG must be universal or arm64 (amd64/intel64 are legacy aliases) (got '$ArchTag')"
    exit 1
}
if (-not $ArchTag) {
    if ($HostOs -eq 'macos') { $ArchTag = 'arm64' } else { $ArchTag = 'universal' }
}

# ---------------------------------------------------------------------------
# Clean
# ---------------------------------------------------------------------------

function Clean-Outputs {
    Say '==> clean: removing previous build outputs (keeping caches)'
    $dirs = @('Build/windows', 'Build/linux', 'Build/macos',
              'Build/.appimage')
    foreach ($d in $dirs) {
        $p = Join-Path $Root $d
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
    }
}

# ---------------------------------------------------------------------------
# Target picker
# ---------------------------------------------------------------------------

function Add-Unique($List, [string]$Name) {
    if (-not $List.Contains($Name)) { $List.Add($Name) | Out-Null }
}

function Pick-Targets {
    $targets = New-Object 'System.Collections.Generic.List[string]'

    $answer = $null
    if ($env:FOLAMC_TARGETS) {
        $answer = $env:FOLAMC_TARGETS
    }
    elseif ($env:DAYZMC_TARGETS) {
        # The launcher's old name; FOLAMC_TARGETS above is the real one.
        $answer = $env:DAYZMC_TARGETS
        Say 'NOTE: DAYZMC_TARGETS is deprecated - set FOLAMC_TARGETS instead.'
    }
    if (-not $answer) {
        Say 'FolaMC build'
        Say ''
        Say 'Build for (0 Windows, 1 Linux, 2 MacOS)'
        $answer = Read-Host '>'
    }

    foreach ($token in ($answer -split '[,\s]+')) {
        $number = $null
        foreach ($pair in @(@('0', 'windows'), @('1', 'linux'),
                            @('2', 'macos'))) {
            if ($token -eq $pair[0]) { $number = $pair[1] }
        }
        if ($number) {
            Add-Unique $targets $number
        }
        elseif ($token -ne '') {
            Write-Host "error: unknown target '$token' (use numbers 0-3, e.g. '0 1 3')"
            exit 1
        }
    }
    if ($targets.Count -eq 0) {
        Write-Host 'error: nothing selected'
        exit 1
    }

    $script:Targets = $targets
}


function Build-Launcher([string]$Os) {
    # The desktop release is a family, not one file: the launcher
    # (folamc), the updater helper (folamc-updater) and the
    # installer wizard (folamc-installer). A plain `cargo build` in the
    # workspace root only builds the ROOT crate — which is why the
    # release .zip used to carry a lone folamc.exe — so --workspace is
    # what makes all three land in target/release together.
    $cargoArgs = @('build', '--release', '--workspace')
    $triple = $null

    if ($Os -eq 'windows' -and $HostOs -ne 'windows') {
        if (-not (Get-Command 'x86_64-w64-mingw32-gcc' -ErrorAction SilentlyContinue)) {
            Note "windows: cross-building needs mingw-w64, or run build.bat on Windows — skipped"
            return $false
        }
        & rustup target add x86_64-pc-windows-gnu *> $null
        $triple = 'x86_64-pc-windows-gnu'
        $cargoArgs += @('--target', $triple)
    }
    if ($Os -eq 'linux' -and $HostOs -ne 'linux') {
        Note "linux: build on a Linux host (WSL works) — skipped"
        return $false
    }
    if ($Os -eq 'macos' -and $HostOs -ne 'macos') {
        Note 'macos: needs a macOS host (or osxcross) — skipped'
        return $false
    }

    Say "==> launcher: cargo build --release --workspace$(if ($triple) { " ($triple)" })"
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        Note "launcher build failed for $Os"
        return $false
    }

    $ext = if ($Os -eq 'windows') { '.exe' } else { '' }
    $built = if ($triple) {
        Join-Path $Root "target/$triple/release/$CrateBin$ext"
    }
    else {
        Join-Path $Root "target/release/$CrateBin$ext"
    }
    if (-not (Test-Path $built)) {
        Note "launcher binary not found at $built"
        return $false
    }

    $outdir = Join-Path $Root "Build/$Os/bin"
    New-Item -ItemType Directory -Force -Path $outdir | Out-Null
    Copy-Item $built (Join-Path $outdir "$BinName$ext") -Force
    Say "    -> Build/$Os/bin/$BinName$ext"

    # The updater helper ships beside the launcher: the launcher writes
    # its update.info hand-off file next to it and starts it right before
    # quitting. The installer wizard is the standalone program a user
    # runs to install the launcher: on Windows the program IS the .exe
    # (folamc-installer-win-<arch>.exe, one folder up beside the
    # archives); on Linux/macOS the program is the platform package
    # (.AppImage / .dmg) a later step builds, so only the raw binary is
    # staged into bin/ here. cargo built everything with --workspace
    # above; copy whatever exists without failing a partial build.
    $osTag = @{ windows = 'win'; linux = 'linux'; macos = 'macos' }[$Os]
    $builtDir = Split-Path $built -Parent
    foreach ($sidekick in @('updater', 'folamc-installer')) {
        $sidekickBin = Join-Path $builtDir "$sidekick$ext"
        if (Test-Path $sidekickBin) {
            if ($sidekick -eq 'updater') {
                Copy-Item $sidekickBin (Join-Path $outdir "$sidekick$ext") -Force
                Say "    -> Build/$Os/bin/$sidekick$ext"
            }
            elseif ($Os -eq 'windows') {
                $wizard = "$InstallerPrefix-$osTag-$ArchTag$ext"
                Copy-Item $sidekickBin (Join-Path $Root "Build/$Os/$wizard") -Force
                Say "    -> Build/$Os/$wizard (the installer wizard)"
            }
            else {
                Copy-Item $sidekickBin (Join-Path $outdir "$sidekick$ext") -Force
                Say "    -> Build/$Os/bin/$sidekick$ext (raw — packed into the installer program below)"
            }
        }
        else {
            Note "$Os`: $sidekick$ext was not built — the release family is incomplete"
        }
    }

    # The Windows release is a folder of separate sibling files:
    # folamc.exe + updater.exe + the .dlls they import, deployed
    # ALONGSIDE each other — NOT one compacted portable-style .exe.
    # FolaAssets' index points WINDOWS=Binary/WINDOWS/1/folamc.zip and
    # WINDOWS_UPDATE=Binary/WINDOWS/1/Update/folamc.zip at exactly this
    # archive, and both the installer and the updater unpack every entry
    # of it into the install folder — so the exe + .dlls layout lands in
    # the install dir as-is. (A cross-compiled x86_64-pc-windows-gnu build
    # statically links its CRT, so the dll step is native-MSVC only.)
    if ($Os -eq 'windows') {
        if ($HostOs -eq 'windows') {
            $copiedDlls = @(Deploy-AppLocalCrt $outdir)
            if ($copiedDlls.Count -eq 0) {
                Note 'windows: the app-local .dlls were not deployed — the release family is incomplete'
                return $false
            }
        }
        $zip = Join-Path $Root 'Build/windows/folamc.zip'
        if (Test-Path $zip) { Remove-Item -Force $zip }
        $items = Get-ChildItem $outdir -File
        Compress-Archive -Path $items.FullName -DestinationPath $zip
        Say "    -> Build/windows/folamc.zip (folamc.exe + updater.exe + the .dlls alongside, for FolaAssets Binary/WINDOWS)"
    }
    return $true
}

# ---------------------------------------------------------------------------
# App-local VC runtime (Windows)
# ---------------------------------------------------------------------------

function Find-VcRedistCrtDir {
    # The MSVC exes import VCRUNTIME140.dll (dynamically linked CRT), and
    # that .dll is NOT part of Windows. Visual Studio ships it precisely
    # so apps can copy it next to their own .exe — the "Redist" folder.
    # Find <VS>\<year>\<edition>\VC\Redist\MSVC\<ver>\<arch>\Microsoft.VC*.CRT.
    # The Redist tree carries one folder per architecture — x64 on the
    # amd64/intel64 legs, arm64 on the Windows-on-ARM leg. The folder
    # follows the MACHINE running the build (a native host compiles for
    # itself; the cross-compiled x86_64-pc-windows-gnu path never gets
    # here — it statically links its CRT and skips the dll step).
    $redistArch = if ("$env:PROCESSOR_ARCHITECTURE" -eq 'ARM64') { 'arm64' } else { 'x64' }
    $roots = @()
    if ($env:ProgramFiles)       { $roots += (Join-Path $env:ProgramFiles 'Microsoft Visual Studio') }
    if (${env:ProgramFiles(x86)}) { $roots += (Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio') }
    $crtDirs = @()
    foreach ($root in $roots) {
        if (-not $root -or -not (Test-Path $root)) { continue }
        $crtDirs += Get-Item -Path (Join-Path $root "*\*\VC\Redist\MSVC\*\$redistArch\Microsoft.VC*.CRT") -ErrorAction SilentlyContinue
    }
    if ($crtDirs.Count -eq 0) { return $null }
    # Highest Redist toolkit version wins (the segment right after
    # `MSVC\` — sorting the full path would let an edition name like
    # BuildTools outrank a newer Enterprise redist).
    $best = $crtDirs | Sort-Object { Redist-VersionKey $_.FullName } -Descending |
        Select-Object -First 1
    return $best.FullName
}

function Redist-VersionKey([string]$Path) {
    # .../VC/Redist/MSVC/14.40.33807/<arch>/Microsoft.VC143.CRT -> 14.40.33807
    $parts = $Path -split '[\\/]'
    $i = [array]::IndexOf($parts, 'MSVC')
    if ($i -ge 0 -and $i + 1 -lt $parts.Count) {
        try { return [version]$parts[$i + 1] } catch { return [version]'0.0' }
    }
    return [version]'0.0'
}

function Deploy-AppLocalCrt([string]$Dest) {
    # Copy the VC runtime .dlls INTO the release bin folder so they ship
    # as separate sibling files ALONGSIDE the .exe files — the standard
    # installed-app layout, not one compacted portable-style .exe that
    # leaves the runtime to the machine. Returns the copied names
    # (empty = the release family is incomplete).
    $crt = Find-VcRedistCrtDir
    if (-not $crt) {
        $redistArch = if ("$env:PROCESSOR_ARCHITECTURE" -eq 'ARM64') { 'arm64' } else { 'x64' }
        Write-Host "error: the VC Redist (Microsoft.VC*.CRT\$redistArch) was not found — the Windows release needs the .dlls deployed alongside the .exe"
        return @()
    }
    $dlls = @(Get-ChildItem $crt -Filter '*.dll' -File)
    if ($dlls.Count -eq 0) {
        Write-Host "error: no .dll files under $crt — the Windows release needs the .dlls deployed alongside the .exe"
        return @()
    }
    foreach ($dll in $dlls) {
        Copy-Item $dll.FullName (Join-Path $Dest $dll.Name) -Force
        Say "    -> $(Split-Path $Dest -Leaf)/$($dll.Name) (deployed alongside the exe)"
    }
    return @($dlls | ForEach-Object { $_.Name })
}

# ---------------------------------------------------------------------------
# Linux AppImage
# ---------------------------------------------------------------------------

function Build-AppImage {
    if ($NoAppImage) {
        Note 'appimage: skipped (-NoAppImage)'
        return $true
    }
    $bash = Get-Command bash -ErrorAction SilentlyContinue
    if (-not $bash) {
        Note 'appimage: bash not found (use WSL / Git Bash) — skipped'
        return $false
    }
    # appimagetool is fetched per real machine arch (x86_64 on the
    # universal runners, aarch64 on the ARM64 runner). The AppImage
    # files themselves carry plain names — folamc.appimage /
    # updater.appimage — because the release path
    # (Binary/LINUX_UNIVERSAL|LINUX_ARM/<VERSIONID>/folamc.zip) is what
    # tells the CPU family apart, not the file name inside the zip.
    $toolArch = 'unknown'
    switch ("$(uname -m 2>$null)") {
        'x86_64'  { $toolArch = 'x86_64' }
        'aarch64' { $toolArch = 'aarch64' }
        default  { $toolArch = "$(uname -m)" }
    }

    $cache = Join-Path $Root "Build/.cache/appimagetool-$toolArch"
    $tool = Join-Path $cache 'tool.AppImage'
    $extracted = Join-Path $cache 'squashfs-root/AppRun'
    if (-not (Test-Path $extracted)) {
        Say "==> appimagetool: fetching (one-time, into Build/.cache/appimagetool-$toolArch)"
        New-Item -ItemType Directory -Force -Path $cache | Out-Null
        $url = "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$toolArch.AppImage"
        & curl -sSfL $url -o $tool
        if ($LASTEXITCODE -ne 0) {
            Note 'appimage: could not download appimagetool — skipped'
            return $false
        }
        & chmod +x $tool
        Push-Location $cache
        try { & ./tool.AppImage --appimage-extract *> $null }
        finally { Pop-Location }
        if ($LASTEXITCODE -ne 0) {
            Note 'appimage: could not extract appimagetool — skipped'
            return $false
        }
    }

    $icon = Join-Path $Root 'src/lib/ui-kit/src/assets/512/folaico/1.png'

    # --- the launcher: folamc.appimage ---
    $appdir = Join-Path $Root 'Build/.appimage/FolaMC.AppDir'
    if (Test-Path $appdir) { Remove-Item -Recurse -Force $appdir }
    $dirs = @(
        (Join-Path $appdir 'usr/bin'),
        (Join-Path $appdir 'usr/share/icons/hicolor/512x512/apps')
    )
    foreach ($d in $dirs) { New-Item -ItemType Directory -Force -Path $d | Out-Null }

    Copy-Item (Join-Path $Root "Build/linux/bin/$BinName") (Join-Path $appdir "usr/bin/$BinName")
    if (Test-Path $icon) {
        Copy-Item $icon (Join-Path $appdir "usr/share/icons/hicolor/512x512/apps/$BinName.png")
        Copy-Item $icon (Join-Path $appdir "$BinName.png")
    }

    $desktop = @"
[Desktop Entry]
Type=Application
Name=FolaMC
Comment=A modern, high-performance Rust and Java Minecraft Launcher crafted with Material You (Material UI 3) design.
Exec=folamc
Icon=folamc
Terminal=false
Categories=Game;
"@
    Set-Content -Path (Join-Path $appdir "$BinName.desktop") -Value $desktop

    $appRun = '#!/bin/sh' + "`n" + 'exec "$(dirname "$0")/usr/bin/folamc" "$@"' + "`n"
    Set-Content -Path (Join-Path $appdir 'AppRun') -Value $appRun
    & chmod +x (Join-Path $appdir 'AppRun')

    $out = Join-Path $Root 'Build/linux/folamc.appimage'
    & $extracted $appdir $out
    if ($LASTEXITCODE -ne 0) {
        Note 'appimage: building folamc.appimage failed — skipped'
        return $false
    }
    Say '    -> Build/linux/folamc.appimage'

    # --- the updater: updater.appimage (the same shape, one binary
    # deeper — the updater helper gets the AppImage treatment too, so
    # the install folder holds the same file type for both) ---
    $updaterBin = Join-Path $Root 'Build/linux/bin/updater'
    if (-not (Test-Path $updaterBin)) {
        Note 'appimage: the updater binary was not built — no updater.appimage, the .zip would be incomplete'
        return $false
    }
    $updir = Join-Path $Root 'Build/.appimage/FolaMC-Updater.AppDir'
    if (Test-Path $updir) { Remove-Item -Recurse -Force $updir }
    New-Item -ItemType Directory -Force -Path (Join-Path $updir 'usr/bin') | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $updir 'usr/share/icons/hicolor/512x512/apps') | Out-Null

    Copy-Item $updaterBin (Join-Path $updir 'usr/bin/updater')
    if (Test-Path $icon) {
        # The updater has no icon of its own; it rides the launcher's
        # 512px icon under the updater's id.
        Copy-Item $icon (Join-Path $updir 'usr/share/icons/hicolor/512x512/apps/updater.png')
        Copy-Item $icon (Join-Path $updir 'updater.png')
    }

    $updaterDesktop = @"
[Desktop Entry]
Type=Application
Name=FolaMC Updater
Comment=The FolaMC updater helper, packed as an AppImage.
Exec=updater
Icon=updater
Terminal=false
Categories=Utility;
"@
    Set-Content -Path (Join-Path $updir 'updater.desktop') -Value $updaterDesktop

    $updaterAppRun = '#!/bin/sh' + "`n" + 'exec "$(dirname "$0")/usr/bin/updater" "$@"' + "`n"
    Set-Content -Path (Join-Path $updir 'AppRun') -Value $updaterAppRun
    & chmod +x (Join-Path $updir 'AppRun')

    $upOut = Join-Path $Root 'Build/linux/updater.appimage'
    & $extracted $updir $upOut
    if ($LASTEXITCODE -ne 0) {
        Note 'appimage: building updater.appimage failed — skipped'
        return $false
    }
    Say '    -> Build/linux/updater.appimage'

    # --- the installer wizard: folamc-installer-linux-<tag>.AppImage ---
    # A program users download and run (drafted on the FolaMC repo,
    # never inside the FolaAssets payload family) — the same AppImage
    # treatment: one self-contained file with its own icon and desktop
    # id, named after the leg's CPU family.
    $wizardBin = Join-Path $Root 'Build/linux/bin/folamc-installer'
    if (-not (Test-Path $wizardBin)) {
        Note 'appimage: the installer wizard binary was not built — no installer AppImage'
        return $false
    }
    $wdir = Join-Path $Root 'Build/.appimage/FolaMC-Installer.AppDir'
    if (Test-Path $wdir) { Remove-Item -Recurse -Force $wdir }
    New-Item -ItemType Directory -Force -Path (Join-Path $wdir 'usr/bin') | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $wdir 'usr/share/icons/hicolor/512x512/apps') | Out-Null

    Copy-Item $wizardBin (Join-Path $wdir 'usr/bin/folamc-installer')
    if (Test-Path $icon) {
        Copy-Item $icon (Join-Path $wdir 'usr/share/icons/hicolor/512x512/apps/folamc-installer.png')
        Copy-Item $icon (Join-Path $wdir 'folamc-installer.png')
    }

    $wizardDesktop = @"
[Desktop Entry]
Type=Application
Name=FolaMC Installer
Comment=The FolaMC installer wizard — installs the launcher from FolaAssets.
Exec=folamc-installer
Icon=folamc-installer
Terminal=false
Categories=Utility;
"@
    Set-Content -Path (Join-Path $wdir 'folamc-installer.desktop') -Value $wizardDesktop

    $wizardAppRun = '#!/bin/sh' + "`n" + 'exec "$(dirname "$0")/usr/bin/folamc-installer" "$@"' + "`n"
    Set-Content -Path (Join-Path $wdir 'AppRun') -Value $wizardAppRun
    & chmod +x (Join-Path $wdir 'AppRun')

    $wizardOut = Join-Path $Root "Build/linux/$InstallerPrefix-linux-$ArchTag.AppImage"
    & $extracted $wdir $wizardOut
    if ($LASTEXITCODE -ne 0) {
        Note 'appimage: building the installer AppImage failed — skipped'
        return $false
    }
    Say "    -> Build/linux/folamc-installer-linux-$ArchTag.AppImage (the installer wizard — a program, not a zip)"
    return $true
}

# ---------------------------------------------------------------------------
# Run
# ---------------------------------------------------------------------------

if ($Clean) { Clean-Outputs }

Pick-Targets

Say "==> targets: $($Targets -join ', ') — host: $HostOs, PS $($PSVersionTable.PSVersion)"

$Failed = New-Object 'System.Collections.Generic.List[string]'

foreach ($target in $Targets) {
    if (Build-Launcher $target) {
        if ($target -eq 'linux' -and -not (Build-AppImage)) {
            $Failed.Add('linux appimage') | Out-Null
        }
    }
    else {
        $Failed.Add($target) | Out-Null
    }
}

Say ''
Say '================ FolaMC build summary ================'
foreach ($target in $Targets) {
    $ext = if ($target -eq 'windows') { '.exe' } else { '' }
    $bin = Join-Path $Root "Build/$target/bin/$BinName$ext"
    if (Test-Path $bin) {
        Say "  ${target}: Build/$target/bin/"
    }
    else {
        Say "  ${target}: SKIPPED/FAILED"
    }
    if ($target -eq 'linux') {
        $launcherImage = Join-Path $Root 'Build/linux/folamc.appimage'
        $updaterImage  = Join-Path $Root 'Build/linux/updater.appimage'
        if ((Test-Path $launcherImage) -and (Test-Path $updaterImage)) {
            Say '  appimages: Build/linux/folamc.appimage + updater.appimage'
        }
        else {
            Say '  appimages: SKIPPED/FAILED'
        }
        $installerImage = Join-Path $Root "Build/linux/$InstallerPrefix-linux-$ArchTag.AppImage"
        if (Test-Path $installerImage) {
            Say "  installer: Build/linux/folamc-installer-linux-$ArchTag.AppImage"
        }
        else {
            Say '  installer: SKIPPED/FAILED'
        }
    }
    if ($target -eq 'windows') {
        $installerExe = Join-Path $Root "Build/windows/$InstallerPrefix-win-$ArchTag.exe"
        if (Test-Path $installerExe) {
            Say "  installer: Build/windows/$InstallerPrefix-win-$ArchTag.exe"
        }
    }
}

if ($Failed.Count -gt 0) {
    Note "skipped: $($Failed -join ', ')"
    exit 1
}
Say 'all requested targets built.'
