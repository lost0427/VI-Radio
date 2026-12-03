$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Devices.Radios.Radio,Windows.System.Devices,ContentType=WindowsRuntime]
$null = [Windows.System.Power.PowerManager,Windows.System.Power,ContentType=WindowsRuntime]
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetGenericArguments().Count -eq 1 -and
    $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
} | Select-Object -First 1
function Await-Result($operation, $type) {
    $task = $asTask.MakeGenericMethod($type).Invoke($null,@($operation))
    $task.GetAwaiter().GetResult()
}
function Radios {
    $type = [System.Collections.Generic.IReadOnlyList[Windows.Devices.Radios.Radio]]
    Await-Result ([Windows.Devices.Radios.Radio]::GetRadiosAsync()) $type
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class Devices {}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IDevices { void Enum(int flow,int mask,out IntPtr v); void Default(int flow,int role,out IDevice device); }
[Guid("D666063F-1587-4E43-81F1-B948E807363F"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IDevice { void Activate(ref Guid iid,uint ctx,IntPtr p,[MarshalAs(UnmanagedType.IUnknown)]out object v); }
[Guid("5CDF2C82-841E-4546-9722-0CF74078229A"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IVolume {
 void Register(IntPtr p); void Unregister(IntPtr p); void Count(out uint n);
 void SetDb(float f,IntPtr p); void SetLevel(float f,IntPtr p); void GetDb(out float f); void GetLevel(out float f);
 void SetChannelDb(uint n,float f,IntPtr p); void SetChannel(uint n,float f,IntPtr p);
 void GetChannelDb(uint n,out float f); void GetChannel(uint n,out float f);
 void SetMute([MarshalAs(UnmanagedType.Bool)] bool m,IntPtr p); void GetMute([MarshalAs(UnmanagedType.Bool)] out bool m);
}
public static class SystemSound {
 public static bool Mute(bool toggle) {
  IDevices list=(IDevices)new Devices(); IDevice device=null; object endpoint=null;
  try { list.Default(0,1,out device); var id=typeof(IVolume).GUID; device.Activate(ref id,23,IntPtr.Zero,out endpoint);
   var volume=(IVolume)endpoint; bool muted; volume.GetMute(out muted);
   if(toggle){volume.SetMute(!muted,IntPtr.Zero);volume.GetMute(out muted);} return muted;
  } finally {if(endpoint!=null)Marshal.ReleaseComObject(endpoint);if(device!=null)Marshal.ReleaseComObject(device);Marshal.ReleaseComObject(list);}
 }
}
'@

if ($env:VI_RADIO_CONTROL) {
    try {
        switch ($env:VI_RADIO_CONTROL) {
            { $_ -in 'WiFi','Bluetooth' } {
                $allow = Await-Result ([Windows.Devices.Radios.Radio]::RequestAccessAsync()) ([Windows.Devices.Radios.RadioAccessStatus])
                if ($allow -ne 'Allowed') { throw "Radio access: $allow" }
                $radio = Radios | Where-Object { $_.Kind.ToString() -eq $env:VI_RADIO_CONTROL } | Select-Object -First 1
                if (!$radio) { throw 'Radio unavailable' }
                $desired = if ($radio.State -eq 'On') {'Off'}else{'On'}
                $result = Await-Result ($radio.SetStateAsync($desired)) ([Windows.Devices.Radios.RadioAccessStatus])
                if ($result -ne 'Allowed') {throw "Radio switch: $result"}
                for ($i = 0; $i -lt 20 -and $radio.State -ne $desired; $i++) { Start-Sleep -Milliseconds 100 }
                if ($radio.State -ne $desired) { throw 'Radio did not confirm the switch' }
                ConvertTo-Json -InputObject ($radio.State -eq 'On') -Compress
            }
            'Mute' { ConvertTo-Json -InputObject ([SystemSound]::Mute($true)) -Compress }
        }
    } catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
    exit 0
}

$computer = Get-CimInstance Win32_ComputerSystem
$os = Get-CimInstance Win32_OperatingSystem
$drive = $env:SystemDrive
$nightKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate'
do {
    $radioStates = @{}
    try { foreach ($radio in Radios) { $radioStates[$radio.Kind.ToString()] = $radio.State.ToString() } } catch {}
    $mute = try {[SystemSound]::Mute($false)} catch {$null}
    $energy = [Windows.System.Power.PowerManager]::EnergySaverStatus.ToString()
    $quiet = try {
        $mode = [Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]::GetDefault().NotificationMode
        if ($null -ne $mode) { $mode -ne 'Unrestricted' }
    } catch { $null }
    $battery = [Windows.System.Power.PowerManager]::BatteryStatus.ToString()
    $percent = [Windows.System.Power.PowerManager]::RemainingChargePercent
    $disk = Get-CimInstance Win32_LogicalDisk -Filter "DeviceID='$drive'" -ErrorAction SilentlyContinue
    $mem = Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory
    $cpu = Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -ErrorAction SilentlyContinue
    $net = Get-CimInstance Win32_PerfFormattedData_Tcpip_NetworkInterface -ErrorAction SilentlyContinue
    $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue
    $busiest = $engines | Group-Object { $_.Name -replace '^pid_\d+_', '' } | ForEach-Object {
        ($_.Group | Measure-Object UtilizationPercentage -Sum).Sum
    } | Measure-Object -Maximum
    $vram = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory -ErrorAction SilentlyContinue
    $airplane = Get-ItemPropertyValue 'HKLM:\SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState' '(default)' -ErrorAction SilentlyContinue
    # Windows 11 stores the manual switch in the nested CloudStore record. Unknown layouts stay unset.
    $night = try {
        $record = Get-ChildItem -LiteralPath $nightKey -ErrorAction Stop | Select-Object -First 1
        $bytes = [BitConverter]::ToString((Get-ItemPropertyValue $record.PSPath Data))
        if ($bytes -match '-43-42-01-00-(10-00-)?D0-0A-') { [bool]$Matches[1] }
    } catch { $null }
    [ordered]@{
        brand = $computer.Manufacturer; user = $env:USERNAME
        battery = $battery; percent = $percent; cpu = $cpu.PercentProcessorTime
        memory = [math]::Round(100 * (1 - $mem.FreePhysicalMemory / $os.TotalVisibleMemorySize))
        disk = $(if ($disk.Size) {[math]::Round(100 * (1 - $disk.FreeSpace / $disk.Size))})
        rx = ($net | Measure-Object BytesReceivedPersec -Sum).Sum
        tx = ($net | Measure-Object BytesSentPersec -Sum).Sum
        gpu = $busiest.Maximum; vram = $(if ($vram) { ($vram | Measure-Object DedicatedUsage -Sum).Sum })
        wifi = $radioStates['WiFi']; bluetooth = $radioStates['Bluetooth']; mute = $mute
        energy = $energy; airplane = $airplane; quiet = $quiet; night = $night
    } | ConvertTo-Json -Compress
    if ($env:VI_RADIO_SAMPLE_ONCE) { break }
    Start-Sleep -Seconds 2
} while ($true)
