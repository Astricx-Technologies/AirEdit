# Test a fully extracted copy, including when moved and launched from a different directory.
param([string]$EditorPath = 'payload/AirEdit.exe')
$ErrorActionPreference = 'Stop'
$archive = Resolve-Path 'dist/AirEdit-Windows-x64-Portable.zip'
$dir = Join-Path $env:RUNNER_TEMP 'Portable checks 東京 & files'
Expand-Archive -LiteralPath $archive -DestinationPath $dir
$folder = Join-Path $dir 'AirEdit Portable'
$editor = Join-Path $folder 'App/AirEdit.exe'
if ((Get-FileHash -LiteralPath $editor).Hash -ne (Get-FileHash -LiteralPath $EditorPath).Hash) {
    throw 'Different editor in ZIP'
}
if ((Get-ChildItem -LiteralPath $folder -Recurse -File).Count -ne 4) { throw 'Unexpected ZIP payload' }
if ((Get-FileHash -LiteralPath "$folder/Start Here.pdf").Hash -ne (Get-FileHash 'packaging/guides/AirEdit-Windows-Guide.pdf').Hash) {
    throw 'Incorrect portable guide'
}
$env:AIREDIT_STATE_DIR = Join-Path $dir 'normal'
$document = Join-Path $dir 'sample & test 東京.txt'
Set-Content -LiteralPath $document 'Portable profile test'
function Test-PortableWindow([string]$root, [bool]$withDocument) {
    $launcher = Join-Path $root 'AirEdit.exe'
    if ((Get-Item -LiteralPath $launcher).VersionInfo.ProductVersion -ne '1.0.5') { throw 'Missing version' }
    $options = @{FilePath=$launcher; PassThru=$true; WorkingDirectory=$dir}
    if ($withDocument) { $options.ArgumentList = '-- "' + $document + '"' }
    $process = Start-Process @options
    $window = $null
    for ($i = 0; $i -lt 120; $i++) {
        Start-Sleep -Milliseconds 100
        $window = Get-Process -Name AirEdit -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq (Join-Path $root 'App/AirEdit.exe') -and $_.MainWindowHandle -ne 0 } |
            Select-Object -First 1
        if ($window -or $process.HasExited) { break }
    }
    if (!$window) { throw 'No editor window' }
    Start-Sleep -Milliseconds 1200
    if (!$window.CloseMainWindow() -or !$process.WaitForExit(15000) -or $process.ExitCode -ne 0) {
        throw 'Portable editor did not close normally'
    }
    $session = Get-Content -LiteralPath "$root/AirEditData/session.json" -Raw -Encoding utf8 | ConvertFrom-Json
    if ($session.tabs.name -notcontains (Split-Path $document -Leaf)) { throw 'Document missing from session' }
    if (Test-Path $env:AIREDIT_STATE_DIR) { throw 'Regular profile was touched' }
    Write-Host 'PASS launch, Unicode filename, clean quit and recovery in' $root
}
Test-PortableWindow $folder $true
$moved = Join-Path $dir 'Moved AirEdit'
Move-Item -LiteralPath $folder -Destination $moved
Test-PortableWindow $moved $false
