$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

function Find-Control($root, $id) {
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::AutomationIdProperty, $id)
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Read-Switch($root) {
    if ($name -eq 'Night') {
        foreach ($action in 'On', 'Off') {
            $item = Find-Control $root "SystemSettings_Display_BlueLight_ManualToggle${action}_Button"
            if ($item) { return @{ item = $item; enabled = ($action -eq 'Off') } }
        }
        return
    }
    $item = Find-Control $root $id
    if (!$item -and $name -eq 'Energy') {
        $label = Find-Control $root 'SystemSettings_PowerAndBattery_EnergySaver_ValueTextBlock'
        if ($label) {
            $parent = [System.Windows.Automation.TreeWalker]::RawViewWalker.GetParent($label)
            $expand = $parent.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
            if ($expand.Current.ExpandCollapseState -eq 'Collapsed') { $expand.Expand() }
        }
    }
    if ($item) {
        $pattern = $item.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
        if ($pattern.Current.ToggleState -ne 'Indeterminate') {
            return @{ item = $item; enabled = ($pattern.Current.ToggleState -eq 'On') }
        }
    }
}

$name = $env:VI_RADIO_CONTROL
$page, $id = switch ($name) {
    'Airplane' { 'network-airplanemode', 'SystemSettings_Radio_IsAirplaneModeEnabled_SettingsApp_ToggleSwitch' }
    'Energy'   { 'powersleep', 'SystemSettings_PowerAndBattery_EnergySaverAlwaysOn_ToggleSwitch' }
    'Night'    { 'nightlight', '' }
    'Quiet'    { 'notifications', 'SystemSettings_Notifications_QuietHours_MuteNotification_Enabled_ToggleSwitch' }
    default    { throw 'Unknown Windows setting' }
}
$before = (Get-Process SystemSettings -ErrorAction SilentlyContinue).MainWindowHandle
$window = $null
try {
    Start-Process "ms-settings:$page"
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    $original = $null
    do {
        Start-Sleep -Milliseconds 150
        $window = Get-Process SystemSettings -ErrorAction SilentlyContinue | Where-Object MainWindowHandle | Select-Object -First 1
        if (!$window) { continue }
        try {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($window.MainWindowHandle)
            $switch = Read-Switch $root
        } catch [System.Windows.Automation.ElementNotAvailableException] { continue }
        if (!$switch) { continue }
        if ($null -eq $original) {
            if (!$switch.item.Current.IsEnabled) { throw 'Windows has disabled this control' }
            $original = $switch.enabled
            if ($name -eq 'Night') {
                $switch.item.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
            } else {
                $switch.item.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
            }
        } elseif ($switch.enabled -ne $original) {
            ConvertTo-Json -InputObject $switch.enabled -Compress
            return
        }
    } while ([DateTime]::UtcNow -lt $deadline)
    throw 'Windows did not confirm the switch'
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
} finally {
    if (!$before -and $window) { $null = $window.CloseMainWindow() }
}
