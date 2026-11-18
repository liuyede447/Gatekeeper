# Captures the Gatekeeper window (via PrintWindow, works when covered) to a PNG.
param([Parameter(Mandatory)][string]$Out, [string]$Title = 'Gatekeeper')
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class GkShot {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[void][GkShot]::SetProcessDPIAware()
$h = [GkShot]::FindWindow([NullString]::Value, $Title)
if ($h -eq [IntPtr]::Zero) { throw 'window not found' }
$r = New-Object GkShot+RECT; [void][GkShot]::GetWindowRect($h, [ref]$r)
$bmp = [Drawing.Bitmap]::new($r.R - $r.L, $r.B - $r.T)
$g = [Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
[void][GkShot]::PrintWindow($h, $dc, 2)
$g.ReleaseHdc($dc); $g.Dispose()
$bmp.Save($Out, [Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
"saved $Out"

