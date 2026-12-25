# Time from launch request to the image's pixels being on screen.
# Opens a solid magenta test image and polls the desktop until magenta shows up.
#   .\bench.ps1 -Kill Photos                      cold start of the default viewer
#   .\bench.ps1 -Exe path\to\viewer.exe -Kill viewer
param([string]$Exe, [string]$Kill, [string]$CloseProcess, [int]$Runs = 3, [string]$Aumid, [int]$W = 4000, [int]$H = 3000, [string]$Ext = 'jpg')
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;using System.Diagnostics;using System.Drawing;using System.Drawing.Imaging;using System.Runtime.InteropServices;using System.Text;
public static class Bench{
[DllImport("user32.dll")]static extern IntPtr GetDC(IntPtr h);
[DllImport("user32.dll")]static extern int ReleaseDC(IntPtr h,IntPtr d);
[DllImport("user32.dll")]static extern int GetSystemMetrics(int i);
[DllImport("user32.dll")]public static extern bool SetProcessDPIAware();
[DllImport("gdi32.dll")]static extern bool StretchBlt(IntPtr d,int x,int y,int w,int h,IntPtr s,int sx,int sy,int sw,int sh,int rop);
[DllImport("user32.dll")]static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
[DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
delegate bool CB(IntPtr h,IntPtr l);
[DllImport("user32.dll")]static extern bool EnumWindows(CB c,IntPtr l);
[ComImport,Guid("2e941141-7f97-4756-ba1d-9decde894a3d"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAAM{int ActivateApplication([MarshalAs(UnmanagedType.LPWStr)]string a,[MarshalAs(UnmanagedType.LPWStr)]string b,int o,out uint pid);
int ActivateForFile([MarshalAs(UnmanagedType.LPWStr)]string a,[MarshalAs(UnmanagedType.IUnknown)]object items,[MarshalAs(UnmanagedType.LPWStr)]string verb,out uint pid);}
[ComImport,Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")]class AAM{}
[DllImport("shell32.dll",CharSet=CharSet.Unicode,PreserveSig=false)]static extern void SHCreateItemFromParsingName(string p,IntPtr b,ref Guid r,[MarshalAs(UnmanagedType.IUnknown)]out object o);
[DllImport("shell32.dll",PreserveSig=false)]static extern void SHCreateShellItemArrayFromShellItem([MarshalAs(UnmanagedType.IUnknown)]object i,ref Guid r,[MarshalAs(UnmanagedType.IUnknown)]out object o);
static int vx,vy,vw,vh;
public static int Hits(){ if(vw==0){vx=GetSystemMetrics(76);vy=GetSystemMetrics(77);vw=GetSystemMetrics(78);vh=GetSystemMetrics(79);}
 using(var b=new Bitmap(192,108,PixelFormat.Format32bppRgb)){using(var g=Graphics.FromImage(b)){var d=g.GetHdc();var s=GetDC(IntPtr.Zero);StretchBlt(d,0,0,192,108,s,vx,vy,vw,vh,0x00CC0020);ReleaseDC(IntPtr.Zero,s);g.ReleaseHdc(d);}
 var bd=b.LockBits(new Rectangle(0,0,192,108),ImageLockMode.ReadOnly,PixelFormat.Format32bppRgb);var px=new int[192*108];Marshal.Copy(bd.Scan0,px,0,px.Length);b.UnlockBits(bd);
 int n=0;foreach(var p in px){int r=(p>>16)&255,gg=(p>>8)&255,bl=p&255;if(r>225&&gg<50&&bl>225)n++;}return n;}}
public static double Run(string exe,string aumid,string file,int timeout){var sw=Stopwatch.StartNew();
 if(!string.IsNullOrEmpty(aumid)){object it,arr;var g1=new Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe");var g2=new Guid("b63ea76d-1f85-456f-a19c-48159efa858b");SHCreateItemFromParsingName(file,IntPtr.Zero,ref g1,out it);SHCreateShellItemArrayFromShellItem(it,ref g2,out arr);uint pid;((IAAM)new AAM()).ActivateForFile(aumid,arr,"open",out pid);}
 else if(string.IsNullOrEmpty(exe))Process.Start(new ProcessStartInfo(file){UseShellExecute=true});
 else Process.Start(new ProcessStartInfo(exe,"\""+file+"\""){UseShellExecute=false});
 while(sw.ElapsedMilliseconds<timeout){if(Hits()>40)return sw.Elapsed.TotalMilliseconds;}return -1;}
public static void CloseWindows(int pid){EnumWindows((h,l)=>{uint p;GetWindowThreadProcessId(h,out p);if(p==pid&&IsWindowVisible(h))PostMessage(h,0x10,IntPtr.Zero,IntPtr.Zero);return true;},IntPtr.Zero);}
}
"@
Add-Type -AssemblyName System.Drawing
[void][Bench]::SetProcessDPIAware()
$file = Join-Path $env:TEMP "snapview-bench-${W}x$H.$Ext"
if (-not (Test-Path $file)) {
  $b = New-Object System.Drawing.Bitmap $W, $H; $g = [System.Drawing.Graphics]::FromImage($b); $g.Clear([System.Drawing.Color]::Magenta)
  $fmt = if ($Ext -eq 'png') { [System.Drawing.Imaging.ImageFormat]::Png } else { [System.Drawing.Imaging.ImageFormat]::Jpeg }
  $b.Save($file, $fmt); $g.Dispose(); $b.Dispose()
}
if ([Bench]::Hits() -gt 40) { throw 'Magenta is already on screen; close it first.' }
$t = foreach ($i in 1..$Runs) {
  if ($Kill) { Get-Process $Kill -EA SilentlyContinue | Stop-Process -Force; Start-Sleep -Milliseconds 1200 }
  $ms = [Bench]::Run($Exe, $Aumid, $file, 18000); [math]::Round($ms)
  Start-Sleep -Milliseconds 500
  $n = if ($CloseProcess) { $CloseProcess } elseif ($Kill) { $Kill } else { [IO.Path]::GetFileNameWithoutExtension($Exe) }
  Get-Process $n -EA SilentlyContinue | % { [Bench]::CloseWindows($_.Id) }
  Start-Sleep -Milliseconds 900
}
"runs: $($t -join ', ') ms   median: $(($t | sort)[[int][math]::Floor($t.Count/2)]) ms"
