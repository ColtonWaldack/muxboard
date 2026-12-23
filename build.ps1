# Builds muxboard on Windows and starts its installer. Needs nothing but git. Run it with build.cmd:
#   build.cmd          asks before it gets anything
#   build.cmd -Yes     does not ask, and leaves the installer to you
param([switch] $Yes)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # Downloads take many times as long with it.
Set-Location $PSScriptRoot

# To change the version, take the sum from https://nodejs.org/dist/v<version>/SHASUMS256.txt, and
# change build.sh as well.
$node = '24.24.0'
$sum = '97cde0e6f2bfc44422cdb37ea507ca06f257b8bd70852ee532d44684e46561fc'

function Confirm-Step($question) {
    if ($Yes) { return }
    if ((Read-Host "$question [Y/n]") -match '^n') { exit 1 }
}
function Invoke-Step([scriptblock] $step, $failure) {
    & $step
    if ($LASTEXITCODE -ne 0) { throw $failure }
}
function Test-Program($name) { [bool] (Get-Command $name -CommandType Application -ErrorAction SilentlyContinue) }

# What Rust links with. Only Microsoft has it, and it is by far the largest part.
$finder = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$compiler = if (Test-Path $finder) { & $finder -products * -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath }
if (-not $compiler) {
    if (-not (Test-Program winget)) { throw 'Install the "Desktop development with C++" part of the Visual Studio Build Tools, then run this again: https://visualstudio.microsoft.com/visual-cpp-build-tools/' }
    Confirm-Step 'Get the C++ build tools from Microsoft? They take several GB, and Windows will ask for permission.'
    Invoke-Step { winget install --exact --id Microsoft.VisualStudio.2022.BuildTools --override '--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended' } 'The C++ build tools were not installed.'
}

$tools = Join-Path $PSScriptRoot 'target\tools'
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:PATH = "$tools\node-v$node-win-x64;$cargo\bin;$env:PATH"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
New-Item -ItemType Directory -Force $tools | Out-Null

if (-not (Test-Program rustup)) {
    Confirm-Step 'Get Rust from rustup.rs, into .cargo and .rustup in your user folder?'
    $setup = Join-Path $tools 'rustup-init.exe'
    Invoke-WebRequest https://win.rustup.rs/x86_64 -OutFile $setup -UseBasicParsing
    Invoke-Step { & $setup -y --profile minimal --default-toolchain none --no-modify-path } 'Rust was not installed.'
    Remove-Item $setup
}
if (-not ((Test-Program node) -and [int] (& node -p 'process.versions.node.split(String.fromCharCode(46))[0]') -ge 24)) {
    Confirm-Step "Get Node $node from nodejs.org, into this folder only?"
    $zip = Join-Path $tools 'node.zip'
    Invoke-WebRequest "https://nodejs.org/dist/v$node/node-v$node-win-x64.zip" -OutFile $zip -UseBasicParsing
    if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sum) { throw 'The download of Node is damaged.' }
    Expand-Archive $zip $tools -Force
    Remove-Item $zip
}

Write-Host 'Building. The first time takes several minutes.'
Push-Location app
Invoke-Step { npm.cmd ci --no-fund --no-audit } 'The packages for the window could not be installed.'
Invoke-Step { npm.cmd run bundle -- --bundles nsis } 'The build failed.'
Pop-Location

$installer = Get-ChildItem target\release\bundle\nsis\*-setup.exe | Sort-Object LastWriteTime | Select-Object -Last 1
Write-Host "Done: $installer"
if (-not $Yes) { Start-Process $installer }
