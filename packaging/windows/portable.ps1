# Run from the repository root with x64 MSVC Rust and windres available.
param(
    [Parameter(Mandatory)][string]$Editor,
    [Parameter(Mandatory)][string]$Notices
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PWD 'dist/AirEdit Portable'
if (Test-Path -LiteralPath $root) { throw 'Use an empty staging folder to avoid including private data.' }
New-Item -ItemType Directory -Path "$root/App" | Out-Null
Copy-Item -LiteralPath $Editor -Destination "$root/App/AirEdit.exe"
Copy-Item -LiteralPath $Notices -Destination "$root/LICENSES.txt"
Copy-Item -LiteralPath 'packaging/guides/AirEdit-Windows-Guide.pdf' -Destination "$root/Start Here.pdf"
windres.exe -J rc -O res -i packaging/windows/AirEdit.rc -o dist/portable.res
if ($LASTEXITCODE) { throw 'Could not compile the icon and version resources.' }
rustc --edition 2024 -D warnings -C opt-level=s -C panic=abort -C link-arg=dist/portable.res packaging/windows/portable.rs -o "$root/AirEdit.exe"
if ($LASTEXITCODE) { throw 'Could not compile the portable launcher.' }
$archive = Join-Path $PWD 'dist/AirEdit-Windows-x64-Portable.zip'
# Only these files belong in the ZIP. Keep any compiler debug output out.
$zip = [IO.Compression.ZipFile]::Open($archive, 'Create')
try {
    foreach ($item in @('AirEdit.exe','App/AirEdit.exe','LICENSES.txt','Start Here.pdf')) {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $zip, "$root/$item", "AirEdit Portable/$item", 'Optimal') | Out-Null
    }
} finally { $zip.Dispose() }
Get-FileHash $archive
