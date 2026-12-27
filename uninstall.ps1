#Requires -Version 5.1
[CmdletBinding()]
param([switch]$Purge)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Run uninstall.ps1 on Windows.' }
. "$PSScriptRoot\scripts\windows.ps1"
$root = Join-Path $env:LOCALAPPDATA 'Markview'
$bin = Join-Path $root 'bin'
$exe = Join-Path $bin 'markview.exe'
Assert-MarkviewFolder $root
Assert-MarkviewFolder $bin
if (Get-Process -Name markview -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
    throw 'Save your work and close Markview before uninstalling.'
}
if (Test-Path -LiteralPath "$bin\.markview-installed") {
    $shell = New-Object -ComObject WScript.Shell
    foreach ($file in Get-MarkviewShortcuts) {
        if ((Test-Path -LiteralPath $file) -and $shell.CreateShortcut($file).TargetPath -eq $exe) {
            Remove-Item -LiteralPath $file -Force
        }
    }
    Remove-MarkviewFiles $bin
    Set-MarkviewPath $bin $false
}
if ($Purge) {
    Assert-MarkviewFolder "$root\WebView2"
    foreach ($file in 'settings.json','WebView2') {
        $path = Join-Path $root $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force }
    }
}
if ((Test-Path -LiteralPath $root) -and !(Get-ChildItem -LiteralPath $root -Force)) {
    [IO.Directory]::Delete($root)
}
Write-Host 'Markview is uninstalled. Shared tools and runtimes were kept.'
