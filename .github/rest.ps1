$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class T {
  [DllImport("kernel32.dll")] static extern IntPtr OpenThread(uint a, bool i, uint id);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern bool QueryThreadCycleTime(IntPtr h, out ulong c);
  [DllImport("kernel32.dll")] static extern int GetThreadDescription(IntPtr h, out IntPtr s);
  [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
  [DllImport("ntdll.dll")] static extern int NtQueryInformationThread(IntPtr h, int c, out IntPtr v, int l, IntPtr r);
  public static ulong Cycles(uint id) { var h = OpenThread(0x40, false, id); if (h == IntPtr.Zero) return 0; ulong c; QueryThreadCycleTime(h, out c); CloseHandle(h); return c; }
  public static string Name(uint id) { var h = OpenThread(0x800, false, id); if (h == IntPtr.Zero) return ""; IntPtr s; GetThreadDescription(h, out s); var n = Marshal.PtrToStringUni(s); LocalFree(s); CloseHandle(h); return n; }
  public static long Start(uint id) { var h = OpenThread(0x40, false, id); if (h == IntPtr.Zero) return 0; IntPtr v; NtQueryInformationThread(h, 9, out v, IntPtr.Size, IntPtr.Zero); CloseHandle(h); return v.ToInt64(); }
}
"@
function Snap($p) {
  $p.Refresh(); $m = @{}
  foreach ($t in $p.Threads) { $m[[uint32]$t.Id] = [T]::Cycles([uint32]$t.Id) }
  @{ cpu = $p.TotalProcessorTime.TotalMilliseconds; threads = $m }
}
function Label($p, $id) {
  $n = [T]::Name($id); if ($n) { return $n }
  $a = [T]::Start($id)
  foreach ($m in $p.Modules) { $b = $m.BaseAddress.ToInt64(); if ($a -ge $b -and $a -lt $b + $m.ModuleMemorySize) { return "($($m.ModuleName))" } }
  "(?)"
}
$exe = Resolve-Path target/debug/framebind-gallery-desktop.exe
foreach ($run in 1..8) {
  $log = Join-Path $env:RUNNER_TEMP "rest-$run.log"; $err = "$log.err"
  $p = Start-Process $exe -ArgumentList "--check" -RedirectStandardOutput $log -RedirectStandardError $err -PassThru
  $null = $p.Handle
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while (-not (Select-String -Path $log, $err -Pattern "^presented=" -Quiet -ErrorAction SilentlyContinue) -and $clock.Elapsed.TotalSeconds -lt 40 -and -not $p.HasExited) { Start-Sleep -Milliseconds 50 }
  $out = @("run $run, at rest after $([int]$clock.Elapsed.TotalMilliseconds) ms")
  $labels = @{}; $before = Snap $p
  foreach ($s in 1..9) {
    Start-Sleep -Seconds 1
    if ($p.HasExited) { break }
    $now = Snap $p; $busy = @()
    foreach ($id in $now.threads.Keys) {
      $d = $now.threads[$id] - ($before.threads.ContainsKey($id) ? $before.threads[$id] : 0)
      if ($d -gt 300000) { if (-not $labels[$id]) { $labels[$id] = Label $p $id }; $busy += "$($labels[$id])#$id=$([math]::Round($d / 1e6, 1))M" }
    }
    $gone = @($before.threads.Keys | Where-Object { -not $now.threads.ContainsKey($_) }).Count
    $out += "s$s cpu+$([math]::Round($now.cpu - $before.cpu, 1))ms threads=$($now.threads.Count) gone=$gone $($busy -join ' ')"
    $before = $now
  }
  if (-not $p.WaitForExit(15000)) { $p.Kill() }
  $out += (Get-Content $log, $err | Select-Object -Last 6)
  Write-Output "::notice title=rest $run::$($out -join '%0A')"
}
