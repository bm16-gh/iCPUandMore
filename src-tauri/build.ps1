# Builds the finished program into the project folder and its installer into ..\installers.
$ErrorActionPreference = 'Stop'
$me = $env:USERPROFILE
# Rust and the C compiler write the full path of every source file into the program. This leaves out the home folder.
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$me=~"
$env:CFLAGS = "/d1trimfile:$me\"
# A stray quote mark in PATH hides every folder after it from npm's own scripts.
$env:Path = $env:Path.Replace('"', '')
Push-Location $PSScriptRoot
try {
    # A setup file left by an earlier build must not be taken for this one.
    Remove-Item 'target\release\bundle\nsis\*-setup.exe' -ErrorAction SilentlyContinue
    $ErrorActionPreference = 'Continue' # the build tools write their progress as errors
    & npx.cmd --yes '@tauri-apps/cli@2.13.1' build --bundles nsis
    if ($LASTEXITCODE) { throw 'The build failed.' }
    $ErrorActionPreference = 'Stop'
    $exe = 'target\release\icpu-and-more.exe'
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes((Resolve-Path $exe)))
    $name = Split-Path $me -Leaf
    foreach ($w in $name, (-join ($name.ToCharArray() | ForEach-Object { "$_`0" }))) {
        if ($text.IndexOf($w, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "The program contains '$name', so it wasn't copied." }
    }
    Copy-Item $exe '..\iCPU and More.exe'
    New-Item -ItemType Directory -Force '..\installers' | Out-Null
    # Dots, because GitHub replaces the spaces in a release's file names.
    $setup = '..\installers\iCPU.and.More.setup.exe'
    Copy-Item (Get-Item 'target\release\bundle\nsis\*-setup.exe') $setup -Force
    # People can compare this with their download: Get-FileHash "iCPU.and.More.setup.exe"
    $hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
    "$hash  iCPU.and.More.setup.exe" | Out-File '..\installers\SHA256.txt' -Encoding ascii
} finally { Pop-Location }
