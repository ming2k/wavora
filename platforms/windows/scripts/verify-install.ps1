#Requires -Version 5.1
# Run only in a fresh, disposable Windows VM. The installer writes HKCU.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Installer,
    [Parameter(Mandatory)][string] $Portable,
    [Parameter(Mandatory)][version] $Version,
    [string] $PreviousInstaller,
    [version] $PreviousVersion,
    [switch] $DisposableVM
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $DisposableVM) { throw 'Use -DisposableVM only in a fresh throwaway Windows guest.' }
if ($env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitProcess) {
    throw 'Run this check in 64-bit Windows PowerShell.'
}
if ([bool]$PreviousInstaller -ne [bool]$PreviousVersion -or
    ($PreviousInstaller -and $PreviousVersion -ge $Version)) {
    throw 'Supply both an older -PreviousInstaller and its -PreviousVersion, or omit both.'
}

function Resolve-Artifact([string] $Path, [string] $Extension) {
    $item = Get-Item -LiteralPath $Path
    if ($item.PSIsContainer -or $item.Extension -ne $Extension) { throw "Invalid artifact $Path" }
    return $item.FullName
}

$Installer = Resolve-Artifact $Installer '.exe'
$Portable = Resolve-Artifact $Portable '.zip'
if ($PreviousInstaller) { $PreviousInstaller = Resolve-Artifact $PreviousInstaller '.exe' }

$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.hihusky.wavora_is1'
$classes = 'HKCU:\Software\Classes'
$progId = 'com.hihusky.wavora.Audio'
$capabilities = 'HKCU:\Software\Wavora\Capabilities'
$registered = 'HKCU:\Software\RegisteredApplications'

function Test-RegistryValue([string] $Path, [string] $Name) {
    return ((Test-Path -LiteralPath $Path) -and ((Get-Item -LiteralPath $Path).GetValueNames() -contains $Name))
}

if (Test-RegistryValue $registered 'com.hihusky.wavora') { throw 'Existing registered application.' }
foreach ($path in @(
    $uninstallKey, "$classes\$progId", $capabilities,
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.hihusky.wavora_is1',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\com.hihusky.wavora_is1',
    "$env:LOCALAPPDATA\Programs\Wavora",
    "$env:ProgramFiles\Wavora"
)) {
    if (Test-Path -LiteralPath $path) { throw "Refusing an existing Wavora installation at $path" }
}
if (Get-Process -Name wavora -ErrorAction SilentlyContinue) { throw 'Wavora already running.' }

$root = Join-Path ([IO.Path]::GetTempPath()) ("Wavora validation " + [guid]::NewGuid().ToString('N'))
$installDir = Join-Path $root 'Installed app'
$portableDir = Join-Path $root 'Portable app'
$sandbox = Join-Path $root 'User data'
$sentinel = Join-Path $sandbox 'library-marker.txt'
$marker = [guid]::NewGuid().ToString('N')
[void](New-Item -ItemType Directory -Path $root)
[void](New-Item -ItemType Directory -Path $sandbox)
[IO.File]::WriteAllText($sentinel, $marker)
Write-Host "Validation logs and isolated data in $root"

function Invoke-Checked([string] $File, [string] $Arguments, [string] $Step) {
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $File
    $info.Arguments = $Arguments
    $info.WorkingDirectory = $root
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    # Keep the developer's PATH and plugin registry out of every probe.
    $vars = $info.EnvironmentVariables
    foreach ($key in @($vars.Keys)) {
        if ($key -like 'GST_*' -or $key -like 'WAVORA_*' -or $key -like 'OPTICS_*') { $vars.Remove($key) }
    }
    $vars['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
    $vars['WAVORA_SANDBOX'] = $sandbox
    $vars['GST_REGISTRY_1_0'] = Join-Path $sandbox "$Step-registry.bin"
    $process = [Diagnostics.Process]::Start($info)
    try {
        $out = $process.StandardOutput.ReadToEndAsync()
        $err = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(120000)) {
            $process.Kill()
            throw "Timeout in $Step. Discard this guest."
        }
        if (-not $out.Wait(10000) -or -not $err.Wait(10000)) { throw "Output timeout in $Step" }
        [IO.File]::WriteAllText((Join-Path $root "$Step.log"), $out.Result + $err.Result)
        if ($process.ExitCode -ne 0) { throw "$Step exited with $($process.ExitCode). $($err.Result)" }
        return $out.Result.Trim()
    } finally {
        $process.Dispose()
    }
}

function Assert-UserData {
    if ([IO.File]::ReadAllText($sentinel) -cne $marker) {
        throw 'Isolated user data changed during setup or removal.'
    }
}

function Test-Distribution([string] $Exe, [version] $Expected, [string] $Step) {
    $reported = Invoke-Checked $Exe '--version' "$Step-version"
    if ($reported -cne "wavora $Expected") { throw "Unexpected $Step version '$reported'" }
    $runtime = Invoke-Checked $Exe '--check-runtime' "$Step-runtime"
    if ($runtime -notmatch 'PCM pipeline OK') { throw "Unexpected $Step runtime result '$runtime'" }
    # An older installer supplied for upgrade testing may lack this probe.
    if ($Expected -eq $Version) {
        $frame = Invoke-Checked $Exe '--check-graphics' "$Step-graphics"
        if ($frame -notmatch 'D3D12 Chroma Wave frame OK') { throw "Unexpected $Step graphics result '$frame'" }
        Write-Host "Passed $Step with the default adapter policy. $frame"
    }
    Assert-UserData
    Write-Host "Passed $Step, Wavora $Expected and PCM playback plugins"
}

function Assert-ExplorerVerbs([string[]] $Extensions, [switch] $Removed) {
    $targets = @('Directory') + @($Extensions | ForEach-Object { "SystemFileAssociations\$_" })
    foreach ($target in $targets) {
        foreach ($verb in @('Play', 'Enqueue')) {
            $path = "$classes\$target\shell\Wavora.$verb"
            if ($Removed) {
                if (Test-Path -LiteralPath $path) { throw "Stale Explorer verb $path" }
                continue
            }
            $key = Get-Item -LiteralPath $path
            $expected = '"{0}\bin\wavora.exe" --{1} "%1"' -f $installDir, $verb.ToLowerInvariant()
            if (-not $key.GetValue('') -or $key.GetValue('MultiSelectModel') -ne 'Player' -or
                -not (Test-RegistryValue $path 'NeverDefault') -or
                (Get-Item -LiteralPath "$path\command").GetValue('') -cne $expected) {
                throw "Invalid Explorer verb $path"
            }
        }
    }
}

function Assert-Associations([string] $Step) {
    $command = (Get-Item -LiteralPath "$classes\$progId\shell\open\command").GetValue('')
    if ($command -cne ('"{0}\bin\wavora.exe" "%1"' -f $installDir)) { throw "Invalid Open With command $command" }
    if ((Get-Item -LiteralPath $registered).GetValue('com.hihusky.wavora') -ne 'Software\Wavora\Capabilities') {
        throw 'Missing Windows application capabilities registration.'
    }
    $types = Get-Item -LiteralPath "$capabilities\FileAssociations"
    $extensions = $types.GetValueNames()
    if ($Step -ne 'previous') { Assert-ExplorerVerbs $extensions }
    foreach ($required in '.flac', '.mp3', '.wav') {
        if ($extensions -notcontains $required) { throw "Missing association for $required" }
    }
    foreach ($ext in $extensions) {
        if ($types.GetValue($ext) -ne $progId -or -not (Test-RegistryValue "$classes\$ext\OpenWithProgids" $progId)) {
            throw "Incomplete association for $ext"
        }
    }
}

function Install-Checked([string] $Setup, [version] $Expected, [string] $Step) {
    $log = Join-Path $root "$Step-inno.log"
    $flags = "/CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOICONS /DIR=`"$installDir`" /LOG=`"$log`""
    [void](Invoke-Checked $Setup $flags "$Step-setup")
    $entry = Get-ItemProperty -LiteralPath $uninstallKey
    if ($entry.DisplayVersion -ne "$Expected" -or $entry.InstallLocation.TrimEnd('\') -ne $installDir) {
        throw "Unexpected uninstall entry after $Step"
    }
    Assert-Associations $Step
    Test-Distribution (Join-Path $installDir 'bin\wavora.exe') $Expected $Step
}

# The portable package must work before setup has installed any libraries.
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($Portable, $portableDir)
$executables = @(Get-ChildItem -LiteralPath $portableDir -Filter 'wavora.exe' -File -Recurse)
if ($executables.Count -ne 1) { throw 'Expected a single Wavora executable in the portable archive.' }
Test-Distribution $executables[0].FullName $Version 'portable'
if (Test-Path -LiteralPath $uninstallKey) { throw 'Portable launch registered an installer.' }

if ($PreviousInstaller) {
    Install-Checked $PreviousInstaller $PreviousVersion 'previous'
    Install-Checked $Installer $Version 'upgrade'
} else {
    Install-Checked $Installer $Version 'fresh'
    Install-Checked $Installer $Version 'reinstall'
    Write-Host 'No older build supplied. A version upgrade was not tested.'
}

$extensions = (Get-Item -LiteralPath "$capabilities\FileAssociations").GetValueNames()
$uninstaller = @(Get-ChildItem -LiteralPath $installDir -Filter 'unins*.exe' -File)
if ($uninstaller.Count -ne 1) { throw 'Expected one uninstaller after the second install.' }
$uninstallLog = Join-Path $root 'uninstall-inno.log'
[void](Invoke-Checked $uninstaller[0].FullName "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=`"$uninstallLog`"" 'uninstall')
if ((Test-Path -LiteralPath $uninstallKey) -or (Test-Path -LiteralPath (Join-Path $installDir 'bin\wavora.exe'))) {
    throw 'Uninstaller left an application executable or registration behind.'
}
if ((Test-Path -LiteralPath "$classes\$progId") -or (Test-Path -LiteralPath $capabilities) -or
    (Test-RegistryValue $registered 'com.hihusky.wavora')) { throw 'Application registration was not removed.' }
foreach ($ext in $extensions) {
    if (Test-RegistryValue "$classes\$ext\OpenWithProgids" $progId) { throw "Stale registration for $ext" }
}
Assert-ExplorerVerbs $extensions -Removed
Assert-UserData
Write-Host 'Uninstall and user data preservation passed. Collect logs and discard the VM overlay.'
