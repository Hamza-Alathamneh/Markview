# Shared by both entry points. Supports Windows PowerShell 5.1 and PowerShell 7.
function Get-MarkviewShortcuts {
    foreach ($name in 'DesktopDirectory', 'Programs') {
        $folder = [Environment]::GetFolderPath($name)
        if ($folder -and (Test-Path -LiteralPath $folder)) { Join-Path $folder 'Markview.lnk' }
    }
}

function Set-MarkviewPath([string]$Bin, [bool]$Add) {
    $old = [Environment]::GetEnvironmentVariable('Path', 'User')
    $entries = @($old -split ';' | Where-Object { $_ -and $_.TrimEnd('\') -ine $Bin.TrimEnd('\') })
    if ($Add) { $entries += $Bin }
    $new = $entries -join ';'
    if ($new -cne $old) { [Environment]::SetEnvironmentVariable('Path', $new, 'User') }
}

function Assert-MarkviewFolder([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        $item = Get-Item -LiteralPath $Path -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing to change a link or non-directory at $Path"
        }
    }
}

function Test-MarkviewWebView {
    $key = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    foreach ($base in 'HKCU:\Software', 'HKLM:\Software\WOW6432Node', 'HKLM:\Software') {
        $v = Get-ItemPropertyValue -LiteralPath "$base\$key" -Name pv -ErrorAction SilentlyContinue
        if ($v -and $v -ne '0.0.0.0') { return $true }
    }
    return $false
}

function Get-MarkviewMSVC {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (!(Test-Path -LiteralPath $vswhere)) { return }
    $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    $kits = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -Name KitsRoot10 -ErrorAction SilentlyContinue
    if ($vs -and $kits -and (Test-Path "$kits\Lib\*\um\x64\kernel32.lib") -and
        (Test-Path "$kits\Lib\*\ucrt\x64\ucrt.lib")) { return $vs }
}

function Test-MarkviewRust {
    foreach ($tool in 'rustc.exe','cargo.exe') {
        if (!(Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) { return $false }
        $version = & $tool --version
        if ($LASTEXITCODE -ne 0 -or $version -notmatch '^[a-z]+ (\d+\.\d+\.\d+)' -or
            [version]$Matches[1] -lt [version]'1.88.0') { return $false }
    }
    return [bool]((& rustc.exe -vV) -match '^host: x86_64-pc-windows-msvc$')
}

function Get-MarkviewDownload([string]$Url, [string]$File, [string]$Sha256) {
    Invoke-WebRequest -Uri $Url -OutFile $File -UseBasicParsing
    if ($Sha256) {
        if ((Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash -ine $Sha256) {
            throw "Checksum mismatch for $Url"
        }
    } else {
        $signed = Get-AuthenticodeSignature -LiteralPath $File
        if ($signed.Status -ne 'Valid' -or $signed.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
            throw "Microsoft signature check failed for $Url"
        }
    }
}

function Start-MarkviewSetup([string]$File, [string]$Options) {
    $process = Start-Process -FilePath $File -ArgumentList $Options -Wait -PassThru
    if ($process.ExitCode -in 3010,1641) { throw 'Windows needs a restart. Restart and rerun install.ps1.' }
    if ($process.ExitCode -ne 0) { throw "$File failed with exit code $($process.ExitCode)." }
}

function Install-MarkviewBuildTools([string]$Temp) {
    if (!(Get-MarkviewMSVC)) {
        Write-Host 'Installing Microsoft C++ Build Tools and Windows SDK. Approve the Windows prompt.'
        $installer = Join-Path $Temp 'vs_BuildTools.exe'
        Get-MarkviewDownload 'https://aka.ms/vs/17/release/vs_BuildTools.exe' $installer
        $flags = '--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        $finder = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        if (Test-Path -LiteralPath $finder) {
            $old = & $finder -latest -version '[17.0,18.0)' -products Microsoft.VisualStudio.Product.BuildTools -property installationPath
            if ($old) { $flags = 'modify --installPath "' + $old + '" ' + $flags }
        }
        Start-MarkviewSetup $installer $flags
        if (!(Get-MarkviewMSVC)) { throw 'C++ build tools or Windows SDK unavailable. Restart and rerun install.ps1.' }
    }
    if (!(Test-MarkviewRust)) {
        Write-Host 'Setting up stable Rust and Cargo for Windows x64...'
        $toolchain = 'stable-x86_64-pc-windows-msvc'
        if (!(Get-Command rustup.exe -CommandType Application -ErrorAction SilentlyContinue)) {
            $url = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
            $file = Join-Path $Temp 'rustup-init.exe'
            $digest = ((Invoke-RestMethod "$url.sha256" -UseBasicParsing) -split '\s+')[0]
            if ($digest -notmatch '^[a-f0-9]{64}$') { throw 'Invalid rustup checksum' }
            Get-MarkviewDownload $url $file $digest
            Start-MarkviewSetup $file "-y --profile minimal --default-toolchain $toolchain"
        } else {
            & rustup.exe toolchain install $toolchain --profile minimal
            if ($LASTEXITCODE -ne 0) { throw 'Rust installation failed.' }
        }
        $env:RUSTUP_TOOLCHAIN = $toolchain
        if (!(Test-MarkviewRust)) { throw 'Could not activate the Rust MSVC toolchain.' }
    }
}

function Install-MarkviewNode([string]$Temp, [string]$Runtime) {
    # Keep the preview runtime private to Markview, outside the user's PATH.
    $index = Invoke-RestMethod 'https://nodejs.org/dist/latest-v24.x/SHASUMS256.txt' -UseBasicParsing
    if ($index -notmatch '(?m)^([a-f0-9]{64})\s+(node-(v24\.\d+\.\d+)-win-x64)\.zip\r?$') {
        throw 'No matching Node.js LTS package found.'
    }
    $digest = $Matches[1]
    $name = $Matches[2]
    $version = $Matches[3]
    $zip = Join-Path $Temp 'node.zip'
    Get-MarkviewDownload "https://nodejs.org/dist/$version/$name.zip" $zip $digest
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        [void][IO.Directory]::CreateDirectory($Runtime)
        foreach ($part in 'node.exe','LICENSE') {
            [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry("$name/$part"), (Join-Path $Runtime $part), $true)
        }
    } finally { $archive.Dispose() }
}

function Remove-MarkviewFiles([string]$Folder) {
    Assert-MarkviewFolder $Folder
    if (Test-Path -LiteralPath "$Folder\.markview-installed") {
        $assets = Join-Path $Folder 'markview-files'
        Assert-MarkviewFolder $assets
        foreach ($name in 'markview.exe','LICENSE','WebView2Loader.dll','.markview-installed') {
            $file = Join-Path $Folder $name
            if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file -Force }
        }
        foreach ($name in 'runtime','vendor','icon.png','en_words.txt.gz','markview.desktop') {
            $file = Join-Path $assets $name
            if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Recurse -Force }
        }
        if ((Test-Path -LiteralPath $assets) -and !(Get-ChildItem -LiteralPath $assets -Force)) {
            [IO.Directory]::Delete($assets)
        }
    } elseif ((Test-Path -LiteralPath "$Folder\markview.cmd") -and
              (Select-String -LiteralPath "$Folder\markview.cmd" -SimpleMatch 'markview_app.py' -Quiet)) {
        Remove-Item -LiteralPath "$Folder\markview.cmd"
    }
    if (!(Get-ChildItem -LiteralPath $Folder -Force)) { [IO.Directory]::Delete($Folder) }
}
