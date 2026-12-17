#requires -Version 5.1
# Read-only Windows 11 research probe. No recording, device activation for
# streaming, configuration changes, persistent output, or network requests.
# Use Windows PowerShell 5.1 for .NET Framework WinRT projections.
[CmdletBinding()]
param([switch]$ForComparison)
if ($PSVersionTable.PSEdition -ne 'Desktop') {
    throw 'Run with powershell.exe -NoProfile -File scripts/inspect-capture-effects.ps1'
}
$ErrorActionPreference = 'Stop'
if ($ForComparison) { . "$PSScriptRoot\apo-fingerprint.ps1" }
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$media = [Windows.Media.Devices.MediaDevice, Windows.Media.Devices, ContentType=WindowsRuntime]
$role = [Windows.Media.Devices.AudioDeviceRole, Windows.Media.Devices, ContentType=WindowsRuntime]
$info = [Windows.Devices.Enumeration.DeviceInformation, Windows.Devices.Enumeration, ContentType=WindowsRuntime]
$collection = [Windows.Devices.Enumeration.DeviceInformationCollection, Windows.Devices.Enumeration, ContentType=WindowsRuntime]
$fx = [Windows.Media.Effects.AudioEffectsManager, Windows.Media.Effects, ContentType=WindowsRuntime]
$category = [Windows.Media.Capture.MediaCategory, Windows.Media.Capture, ContentType=WindowsRuntime]
$mode = [Windows.Media.AudioProcessing, Windows.Media, ContentType=WindowsRuntime]
$rawKey = 'System.Devices.AudioDevice.RawProcessingSupported'
$defaultId = $media::GetDefaultAudioCaptureId($role::Default)
$callId = $media::GetDefaultAudioCaptureId($role::Communications)

# Select AsTask<TResult>(IAsyncOperation<TResult>) without a progress callback.
$bridge = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and
    $_.GetGenericArguments().Count -eq 1 -and $_.GetParameters().Count -eq 1
} | Select-Object -First 1
$pending = $info::FindAllAsync($media::GetAudioCaptureSelector(), [string[]]@($rawKey))
$devices = $bridge.MakeGenericMethod($collection).Invoke($null, @($pending)).GetAwaiter().GetResult()

$rows = foreach ($device in $devices) {
    $label = if ($ForComparison) { Get-SameHearDigest $device.Id } else { $device.Name }
    $supportsRaw = $null
    foreach ($property in $device.Properties) {
        if ($property.Key -eq $rawKey) { $supportsRaw = $property.Value }
    }
    foreach ($use in @($category::Communications, $category::Media)) {
        foreach ($processing in @($mode::Default, $mode::Raw)) {
            if ($processing -eq $mode::Raw -and $supportsRaw -ne $true) { continue }
            $effects = $null
            $failure = $null
            try {
                $manager = $fx::CreateAudioCaptureEffectsManager($device.Id, $use, $processing)
                $effects = @($manager.GetAudioCaptureEffects() | ForEach-Object { [string]$_.AudioEffectType })
            } catch {
                # An empty effect list, an unknown capability and an error are distinct.
                $failure = $_.Exception.GetBaseException().HResult
            }
            [PSCustomObject]@{
                device = $label
                defaultInput = $device.Id -eq $defaultId
                communicationsInput = $device.Id -eq $callId
                rawSupported = $supportsRaw
                category = [string]$use
                processing = [string]$processing
                reportedEffects = $effects
                errorCode = $failure
            }
        }
    }
}
ConvertTo-Json -InputObject @($rows) -Depth 4
