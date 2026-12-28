# Install Erg from a GitHub release.
#
#   irm https://raw.githubusercontent.com/erg-lang/erg/main/install.ps1 | iex
#
# Environment:
#   ERG_VERSION      version to install, without the leading `v` (default: the latest release)
#   ERG_INSTALL_DIR  where to install (default: $HOME\.erg)
#
# The executable goes to $ERG_INSTALL_DIR\bin and the standard library to
# $ERG_INSTALL_DIR\lib, which is where the executable looks for it (one level up from
# itself). The library is copied over any existing one rather than replacing it, so that
# packages already installed under lib\pkgs survive.

$ErrorActionPreference = 'Stop'

$repo = 'erg-lang/erg'
$installDir = if ($env:ERG_INSTALL_DIR) { $env:ERG_INSTALL_DIR } else { Join-Path $HOME '.erg' }

$target = switch ($env:PROCESSOR_ARCHITECTURE) {
    'AMD64' { 'x86_64-pc-windows-msvc' }
    'x86' { 'i686-pc-windows-msvc' }
    default {
        throw "no release is built for $env:PROCESSOR_ARCHITECTURE; build from source with ``cargo install erg``"
    }
}

$url = if ($env:ERG_VERSION) {
    "https://github.com/$repo/releases/download/v$env:ERG_VERSION/erg-$target.zip"
} else {
    "https://github.com/$repo/releases/latest/download/erg-$target.zip"
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("erg-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "downloading $url"
    $archive = Join-Path $tmp 'erg.zip'
    Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing
    Expand-Archive -Path $archive -DestinationPath $tmp -Force

    $exe = Join-Path $tmp 'erg.exe'
    if (-not (Test-Path $exe)) { throw 'the archive holds no `erg.exe`' }

    New-Item -ItemType Directory -Path (Join-Path $installDir 'bin') -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $installDir 'lib') -Force | Out-Null
    Copy-Item $exe (Join-Path $installDir 'bin\erg.exe') -Force
    $lib = Join-Path $tmp 'lib'
    if (Test-Path $lib) {
        Copy-Item (Join-Path $lib '*') (Join-Path $installDir 'lib') -Recurse -Force
    }
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

$bin = Join-Path $installDir 'bin'
Write-Host "installed to $(Join-Path $bin 'erg.exe')"

if (-not (Get-Command python -ErrorAction SilentlyContinue)) {
    Write-Warning 'no Python interpreter found. Erg compiles to Python bytecode and needs Python 3.11+.'
}

# The user's own PATH, not the session's: a line added here would be gone at the next prompt.
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($userPath -notlike "*$bin*") {
    Write-Host ''
    Write-Host 'Add it to your PATH:'
    Write-Host "    [Environment]::SetEnvironmentVariable('Path', `"$bin;`" + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')"
}
