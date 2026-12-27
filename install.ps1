#Requires -Version 5.1
[CmdletBinding()]
param([switch]$Check)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
if ($env:OS -ne 'Windows_NT' -or ![Environment]::Is64BitProcess -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'Use 64-bit PowerShell on Windows 10 or 11 x64.'
}
. "$PSScriptRoot\scripts\windows.ps1"
$root = Join-Path $env:LOCALAPPDATA 'Markview'
$bin = Join-Path $root 'bin'
$exe = Join-Path $bin 'markview.exe'
$source = Test-Path -LiteralPath "$PSScriptRoot\Cargo.toml"
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$originalPath = $env:Path
$originalToolchain = $env:RUSTUP_TOOLCHAIN
$env:Path = "$cargoHome\bin;$env:Path"
$temp = Join-Path ([IO.Path]::GetTempPath()) ("Markview-" + [guid]::NewGuid())
$stage = Join-Path $root ("stage-" + [guid]::NewGuid())
try {
    if ($Check) {
        $missing = @()
        if (!(Test-MarkviewWebView)) { $missing += 'WebView2 Runtime' }
        if ($source) {
            if (!(Get-MarkviewMSVC)) { $missing += 'C++ Build Tools and Windows SDK' }
            if (!(Test-MarkviewRust)) { $missing += 'Rust 1.88+ and Cargo (x64 MSVC)' }
            if (!(Test-Path -LiteralPath "$bin\markview-files\runtime\node.exe")) { $missing += 'Private Node.js runtime' }
        } else {
            foreach ($file in 'markview.exe','WebView2Loader.dll','markview-files\runtime\node.exe') {
                if (!(Test-Path -LiteralPath "$PSScriptRoot\$file")) { $missing += $file }
            }
        }
        if ($missing.Count) { throw "Required for setup: $($missing -join ', '). Run install.ps1 without -Check." }
        Write-Host 'Markview requirements are available.'
        return
    }

    Assert-MarkviewFolder $root
    Assert-MarkviewFolder $bin
    if (Get-Process -Name markview -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw 'Save your work and close Markview before updating.'
    }
    if ((Test-Path -LiteralPath $bin) -and !(Test-Path -LiteralPath "$bin\.markview-installed")) {
        $other = @(Get-ChildItem -LiteralPath $bin -Force | Where-Object { $_.Name -ne 'markview.cmd' })
        if ($other.Count -or ((Test-Path -LiteralPath "$bin\markview.cmd") -and
            !(Select-String -LiteralPath "$bin\markview.cmd" -SimpleMatch 'markview_app.py' -Quiet))) {
            throw "Unexpected files at $bin. Move them before installation."
        }
    }
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    [void][IO.Directory]::CreateDirectory($temp)
    if (!(Test-MarkviewWebView)) {
        Write-Host 'Installing Microsoft Edge WebView2 Runtime...'
        $bootstrap = Join-Path $temp 'MicrosoftEdgeWebview2Setup.exe'
        Get-MarkviewDownload 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' $bootstrap
        Start-MarkviewSetup $bootstrap '/silent /install'
        if (!(Test-MarkviewWebView)) { throw 'WebView2 is unavailable. Restart Windows and rerun install.ps1.' }
    }

    [void][IO.Directory]::CreateDirectory($stage)
    Copy-Item -LiteralPath "$PSScriptRoot\markview-files" -Destination $stage -Recurse
    Copy-Item -LiteralPath "$PSScriptRoot\LICENSE" -Destination $stage
    $runtime = Join-Path $stage 'markview-files\runtime'
    if ($source) {
        Install-MarkviewBuildTools $temp
        Install-MarkviewNode $temp $runtime
        $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PSScriptRoot\target" }
        & cargo.exe build --release --locked --target x86_64-pc-windows-msvc --manifest-path "$PSScriptRoot\Cargo.toml" --target-dir $target
        if ($LASTEXITCODE -ne 0) { throw "Cargo build failed ($LASTEXITCODE)." }
        Copy-Item -LiteralPath "$target\x86_64-pc-windows-msvc\release\markview.exe" -Destination $stage
    } else {
        Copy-Item -LiteralPath "$PSScriptRoot\markview.exe","$PSScriptRoot\WebView2Loader.dll" -Destination $stage
    }
    & "$runtime\node.exe" --no-deprecation -e 'if (!require(process.argv[1]).Notebook) process.exit(1)' (Join-Path $stage "markview-files\vendor\crossnote\engine.cjs")
    if ($LASTEXITCODE -ne 0) { throw 'Enhanced preview check failed.' }
    Start-MarkviewSetup "$stage\markview.exe" '--help'
    Set-Content -LiteralPath "$stage\.markview-installed" -Value 'Markview Rust 2' -Encoding ASCII
    $backup = Join-Path $root ("previous-" + [guid]::NewGuid())
    if (Test-Path -LiteralPath $bin) { [IO.Directory]::Move($bin, $backup) }
    try { [IO.Directory]::Move($stage, $bin) }
    catch {
        if (Test-Path -LiteralPath $backup) { [IO.Directory]::Move($backup, $bin) }
        throw
    }
    if (Test-Path -LiteralPath $backup) { Remove-MarkviewFiles $backup }
    Set-MarkviewPath $bin $true
    $shell = New-Object -ComObject WScript.Shell
    foreach ($shortcutPath in Get-MarkviewShortcuts) {
        $shortcut = $shell.CreateShortcut($shortcutPath)
        $shortcut.TargetPath = $exe
        $shortcut.Arguments = ''
        $shortcut.WorkingDirectory = $HOME
        $shortcut.IconLocation = "$exe,0"
        $shortcut.Description = 'Markview Markdown and HTML editor'
        $shortcut.Save()
    }
    Write-Host "Installed $exe. Open Markview from Start or a new terminal."
} finally {
    $env:Path = $originalPath
    $env:RUSTUP_TOOLCHAIN = $originalToolchain
    foreach ($path in $temp,$stage) {
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force }
    }
}
