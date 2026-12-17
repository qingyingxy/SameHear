param([int]$Instance, [long]$WindowId, [ValidateSet("Simulate", "Hide", "HideIdle", "Stop")][string]$Step, [switch]$Tabs)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$proc=Get-Process -Id $Instance
if ($proc.Name -ne 'SameHear' -or !$WindowId) {throw "Only visible SameHear test window allowed"}
$win=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowId)
if ($win.Current.Name -ne 'SameHear' -or $win.Current.ProcessId -ne $Instance) {
    throw "Test window mismatch for $Step (PID $($win.Current.ProcessId) / $Instance, expected title $($win.Current.Name -eq 'SameHear'))"
}
function Find-SimulationControl([string]$caption, [bool]$button) {
    $until=[datetime]::UtcNow.AddSeconds(6)
    $named=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, $caption)
    $type=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button)
    $query=$named
    if ($button) {$query=[System.Windows.Automation.AndCondition]::new($named,$type)}
    while ([datetime]::UtcNow -lt $until) {
        $found=$win.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$query)
        if ($null -ne $found -and $found.Current.IsEnabled -and !$found.Current.IsOffscreen) {return $found}
        Start-Sleep -Milliseconds 170
    }
    throw "Expected test control not available ($caption)"
}
function Invoke-SimulationButton([string]$caption) {
    $control=Find-SimulationControl $caption $true
    $action=$null
    if ($control.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$action)) {
        $action.Invoke()
    } elseif ($control.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern,[ref]$action)) {
        $action.Toggle()
    } elseif ($control.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern,[ref]$action)) {
        $action.Select()
    } else {
        $patterns=($control.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -join ', '
        throw "Cannot activate $caption (supported patterns: $patterns)"
    }
}
switch ($Step) {
    "Simulate" {
        if ($Tabs) {
            Invoke-SimulationButton '设备与通话设置'
            Invoke-SimulationButton '测试'
        }
        Invoke-SimulationButton '模拟通话'
        Invoke-SimulationButton '模拟接通'
        $null=Find-SimulationControl '仅模拟人声' $false
        $null=Find-SimulationControl '结束演练' $true
        Invoke-SimulationButton '开始分享'
        $null=Find-SimulationControl '人声 + 音乐' $false
    }
    "Hide" {
        $null=Find-SimulationControl '结束演练' $true
        Invoke-SimulationButton '收起到托盘'
    }
    "HideIdle" {
        if ($Tabs) { $null=Find-SimulationControl '准备分享音乐' $false }
        else { $null=Find-SimulationControl '等待开始' $false }
        Invoke-SimulationButton '收起到托盘'
    }
    "Stop" {
        Invoke-SimulationButton '结束演练'
        if ($Tabs) { $null=Find-SimulationControl '准备分享音乐' $false }
        else { $null=Find-SimulationControl '等待开始' $false }
    }
}
Write-Output "Confirmed $Step in test window"
