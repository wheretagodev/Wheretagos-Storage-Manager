# Run as administrator: a copy that runs elevated in the tray must show up when a normal one is opened.
param([Parameter(Mandatory)][string]$exe)
Add-Type @'
using System;using System.Runtime.InteropServices;
public class Windows {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  public static bool Shown() { return IsWindowVisible(FindWindow("Tauri Window", "Wheretago's Storage Manager")); }
}
'@
function Fail($why) { "::error::$why"; Stop-Process $admin -ErrorAction SilentlyContinue; exit 1 }
$admin = Start-Process $exe --hidden -PassThru
Start-Sleep 15
if ($admin.HasExited) { Fail "It closed by itself." }
if ([Windows]::Shown()) { Fail "Started hidden, it showed a window." }
runas /trustlevel:0x20000 "`"$exe`""
for ($i = 0; $i -lt 20 -and -not [Windows]::Shown(); $i++) { Start-Sleep 1 }
$copies = @(Get-Process storage-manager).Count
if (-not [Windows]::Shown()) { Fail "It did not show up again ($copies copies)." }
if ($admin.HasExited) { Fail "The first copy is gone." }
Stop-Process $admin
"It shows up again."
exit 0
