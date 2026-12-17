#requires -Version 5.1
# Read the visible endpoint configuration only. Never open a stream, write to
# endpoint keys, or infer the active processing mode from a package declaration.
[CmdletBinding()]
param([switch]$ForComparison)
$ErrorActionPreference = 'Stop'
if ($ForComparison) { . "$PSScriptRoot\apo-fingerprint.ps1" }
$fxKey = '{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}'
$modesKey = '{d3993a3f-99c2-4402-b5ec-a92a0367664b}'
$names = @{
    '{c18e2f7e-933d-4965-b7d1-1eef228d2af3}' = 'Default'
    '{98951333-b9cd-48b1-a0a3-ff40682d73f7}' = 'Communications'
    '{fc1cfc9b-b9d6-4cfa-b5e0-4bb2166878b2}' = 'Speech'
    '{4780004e-7133-41d8-8c74-660dadd2c0ee}' = 'Media'
    '{9e90ea20-b493-4fd1-a1a8-7e1361a956cf}' = 'Raw'
}
function Get-SameHearEffectSlot {
    param([Microsoft.Win32.RegistryKey]$Key, [int]$Index)
    # Keys in audioenginebaseapo.h, classes and processing modes use different namespaces.
    $modeList = foreach ($id in $Key.GetValue("$modesKey,$Index")) {
        if ($names.ContainsKey($id)) { $names[$id] } else { 'Other' }
    }
    $classes = foreach ($number in @($Index, ($Index + 8))) {
        foreach ($clsid in $Key.GetValue("$fxKey,$number")) {
            if ($clsid -and $clsid -ne '{00000000-0000-0000-0000-000000000000}') { $clsid }
        }
    }
    $slot = [ordered]@{
        visibleClassCount = @($classes | Where-Object { $_ }).Count
        listedModes = @($modeList | Where-Object { $_ })
    }
    if ($ForComparison) {
        # The same number of effects can hide both a replacement and a reorder.
        $fields = [ordered]@{
            single = $Key.GetValue("$fxKey,$Index")
            composite = $Key.GetValue("$fxKey,$($Index + 8)")
            modes = $Key.GetValue("$modesKey,$Index")
        }
        $slot.fingerprint = Get-SameHearDigest (ConvertTo-Json -InputObject $fields -Compress)
    }
    [PSCustomObject]$slot
}
$root = 'SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture'
$baseKey = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($root, $false)
if ($null -eq $baseKey) { throw 'No readable capture metadata.' }
try {
    $rows = foreach ($name in $baseKey.GetSubKeyNames()) {
        $device = $properties = $fx = $null
        try {
            $device = $baseKey.OpenSubKey($name, $false)
            if ($null -eq $device -or $device.GetValue('DeviceState') -ne 1) { continue }
            $properties = $device.OpenSubKey('Properties', $false)
            $fx = $device.OpenSubKey('FxProperties', $false)
            $label = $stream = $mode = $endpoint = $null
            if ($ForComparison) {
                $label = Get-SameHearDigest $name
            } elseif ($properties) {
                $label = $properties.GetValue('{b3f8fa53-0004-438e-9003-51a46e139bfc},6')
            }
            if ($fx) {
                $stream = Get-SameHearEffectSlot $fx 5
                $mode = Get-SameHearEffectSlot $fx 6
                $endpoint = Get-SameHearEffectSlot $fx 7
            }
            [PSCustomObject]@{
                interfaceName = $label
                readable = $null -ne $fx
                stream = $stream
                mode = $mode
                endpoint = $endpoint
            }
        } finally {
            foreach ($key in @($fx, $properties, $device)) {
                if ($key) { $key.Dispose() }
            }
        }
    }
    ConvertTo-Json -InputObject @($rows) -Depth 5
} finally {
    $baseKey.Dispose()
}
