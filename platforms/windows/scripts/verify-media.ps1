# Test only the new Wavora session carrying this sandbox's unique title.
# This helper is loaded by verify-window.ps1 -Media in Windows PowerShell.
function New-SilentTrack([string] $Root) {
    $name = 'QA-' + [guid]::NewGuid().ToString('N').Substring(0, 12) + ' ' + [char]0x97f3 + [char]0x4e50 + ' 100%.wav'
    $file = Join-Path $Root $name
    $bytes = 44100 * 2 * 60
    $writer = New-Object IO.BinaryWriter ([IO.File]::Open($file, [IO.FileMode]::CreateNew))
    try {
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF'))
        $writer.Write([int]($bytes + 36))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '))
        $writer.Write([int]16)
        $writer.Write([int16]1)
        $writer.Write([int16]1)
        $writer.Write([int]44100)
        $writer.Write([int]88200)
        $writer.Write([int16]2)
        $writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data'))
        $writer.Write([int]$bytes)
        $writer.Write((New-Object byte[] $bytes))
    } finally {
        $writer.Dispose()
    }
    return $file
}

function Wait-MediaOperation($Operation, [Type]$ResultType) {
    $asyncMethod = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
        $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Length -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
    } | Select-Object -First 1
    $task = $asyncMethod.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    if (!$task.Wait(5000)) { throw 'Media session operation timed out' }
    return $task.Result
}

function Wait-PlaybackState($Session, [string] $Expected) {
    $limit = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $state = [string]$Session.GetPlaybackInfo().PlaybackStatus
        if ($state -eq $Expected) {
            Write-Output "SMTC playback state $state"
            return
        }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $limit)
    throw "SMTC playback stayed at $state, expected $Expected"
}

function Test-WavoraMediaSession([string] $Sample) {
    Add-Type -AssemblyName System.Runtime.WindowsRuntime
    $managerType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType=WindowsRuntime]
    $propertiesType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType=WindowsRuntime]
    $manager = Wait-MediaOperation ($managerType::RequestAsync()) $managerType
    $limit = [DateTime]::UtcNow.AddSeconds(10)
    $title = [IO.Path]::GetFileNameWithoutExtension($Sample)
    do {
        foreach ($session in $manager.GetSessions()) {
            if ($session.SourceAppUserModelId -ne 'com.hihusky.wavora') { continue }
            $metadata = Wait-MediaOperation ($session.TryGetMediaPropertiesAsync()) $propertiesType
            if ($metadata.Title -cne $title) { continue }
            Write-Output 'Matched Wavora media session and exact Unicode title'
            Wait-PlaybackState $session 'Playing'
            if (!(Wait-MediaOperation ($session.TryPauseAsync()) ([bool]))) { throw 'Pause rejected' }
            Wait-PlaybackState $session 'Paused'
            if (!(Wait-MediaOperation ($session.TryPlayAsync()) ([bool]))) { throw 'Play rejected' }
            Wait-PlaybackState $session 'Playing'
            return
        }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $limit)
    throw 'No Wavora media session matched the test sample'
}
