# Vergleicht zwei Versionen auf demselben Rechner: Start, RAM und CPU im Leerlauf, die CPU aufgeteilt nach Prozessart.
# Die Versionen laufen abwechselnd (alt neu, neu alt, …) mit gleichen Daten. So trifft jede Schwankung des Rechners beide.
# Aufruf: vergleich-windows.ps1 -Alt <Ordner> -Neu <Ordner> [-Daten <Vorlage>] [-Runden 4]     Fehlercode 1: neu ist schlechter.
param([Parameter(Mandatory)][string]$Alt, [Parameter(Mandatory)][string]$Neu, [string]$Daten, [int]$Runden = 4)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Fenster {
  [StructLayout(LayoutKind.Sequential)] struct R { public int L, T, Ri, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  public static int Breite(IntPtr h) { R r; return GetWindowRect(h, out r) ? r.Ri - r.L : 0; }
}
'@
function Note($line) { Write-Host $line; if ($env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY "- $line" } }
function Avg($l) { ($l | Measure-Object -Average).Average }
function Median($l) { $s = @($l | Sort-Object); $m = [math]::Floor($s.Count / 2); if ($s.Count % 2) { $s[$m] } else { ($s[$m - 1] + $s[$m]) / 2 } }

function Snapshot($root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CommandLine, UserModeTime, KernelModeTime
  $ids = [System.Collections.Generic.List[int]]@($root)
  for ($i = 0; $i -lt $ids.Count; $i++) { $all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$_.ProcessId) } | ForEach-Object { $ids.Add([int]$_.ProcessId) } }
  $cpu = @{}; $kinds = @{}
  foreach ($p in $all | Where-Object { $ids.Contains([int]$_.ProcessId) }) {
    $kind = if ($p.ProcessId -eq $root) { 'kern' } elseif ($p.CommandLine -match '--utility-sub-type=([\w.]+)') { $Matches[1].Split('.')[-1] } elseif ($p.CommandLine -match '--type=([\w-]+)') { $Matches[1] } else { 'browser' }
    $kinds[[int]$p.ProcessId] = $kind
    $cpu[$kind] = [double]$cpu[$kind] + ($p.UserModeTime + $p.KernelModeTime) / 1e7
  }
  @{ ids = $ids; cpu = $cpu; kind = $kinds }
}
function Start-Once($exe) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $p = Start-Process $exe -PassThru
  while ($sw.Elapsed.TotalSeconds -lt 60) {
    $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
    if ($q -and $q.MainWindowHandle -ne 0 -and [Fenster]::Breite($q.MainWindowHandle) -ge 700) { return $p, $sw.Elapsed.TotalSeconds }
    Start-Sleep -Milliseconds 20
  }
  throw "$exe zeigt kein Fenster."
}
function Stop-Tree($id) { taskkill /PID $id /T /F *> $null; $global:LASTEXITCODE = 0; Start-Sleep 2 }

$res = @{}
foreach ($v in 'alt', 'neu') {
  $res[$v] = @{ start = @(); ram = @(); cpu = @() }
  $d = Join-Path $env:RUNNER_TEMP "daten-$v"
  if ($Daten) { Copy-Item $Daten $d -Recurse } else { New-Item -ItemType Directory $d | Out-Null; Set-Content "$d\settings.json" '{"onboardingDone":true}' -Encoding utf8NoBOM }
}
foreach ($r in 0..$Runden) {
  foreach ($v in $(if ($r % 2) { 'alt', 'neu' } else { 'neu', 'alt' })) {
    $exe = Join-Path $(if ($v -eq 'alt') { $Alt } else { $Neu }) 'trm-craft.exe'
    $env:TRM_DATA_DIR = Join-Path $env:RUNNER_TEMP "daten-$v"
    # Runde 0 wärmt nur auf: erster Start, Startanimation nach einem Update, Zwischenspeicher von Windows.
    if ($r -eq 0) { $p, $t = Start-Once $exe; Start-Sleep 15; Stop-Tree $p.Id; continue }
    foreach ($n in 1..3) { $p, $t = Start-Once $exe; $res[$v].start += $t; if ($n -lt 3) { Start-Sleep 1; Stop-Tree $p.Id } }
    Start-Sleep 12
    $a = Snapshot $p.Id
    $mem = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $a.ids -contains [int]$_.IDProcess }
    $ram = ($mem | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
    $rams = foreach ($m in $mem) { '{0} {1:N1}' -f $a.kind[[int]$m.IDProcess], ($m.WorkingSetPrivate / 1MB) }
    # Windows zählt CPU-Zeit in Schritten von 16 ms: Erst eine Minute macht Werte unter 1 % aussagekräftig.
    Start-Sleep 60
    $b = Snapshot $p.Id
    Stop-Tree $p.Id
    $sum = 0
    $parts = foreach ($k in $b.cpu.Keys | Sort-Object) { $x = ($b.cpu[$k] - [double]$a.cpu[$k]) / 60 * 100; $sum += $x; if ($x -gt 0.005) { '{0} {1:N2}' -f $k, $x } }
    $res[$v].ram += $ram; $res[$v].cpu += $sum
    Write-Host ('{0} Runde {1}: RAM {2:N1} MB ({5}), CPU {3:N2} % ({4})' -f $v, $r, $ram, $sum, ($parts -join ', '), (($rams | Sort-Object) -join ', '))
  }
}
# Wann der Inhalt zu sehen ist (nicht nur das Fenster): letzte große Zeichnung laut Browser. Dafür braucht es den Debug-Zugang.
$pol = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
New-Item -Force $pol | New-ItemProperty -Name 'trm-craft.exe' -Value '--remote-debugging-port=9223' | Out-Null
$inhalt = @{ alt = @(); neu = @() }
foreach ($r in 1..8) {
  foreach ($v in $(if ($r % 2) { 'alt', 'neu' } else { 'neu', 'alt' })) {
    $env:TRM_DATA_DIR = Join-Path $env:RUNNER_TEMP "daten-$v"
    $sec = [double](node "$PSScriptRoot\inhalt-windows.mjs" (Join-Path $(if ($v -eq 'alt') { $Alt } else { $Neu }) 'trm-craft.exe') 9223)
    if ($sec -le 0) { throw "Kein Messwert für den Inhalt ($v)." }
    $inhalt[$v] += $sec
  }
}
Remove-Item $pol -Recurse
$o = @{}
foreach ($v in 'alt', 'neu') {
  $o[$v] = @{ start = Median $res[$v].start; inhalt = Median $inhalt[$v]; ram = Median $res[$v].ram; cpu = Avg $res[$v].cpu }
  Note ('Vergleich {0}: Fenster nach {1:N2} s (Median aus {2}), Inhalt nach {6:N2} s (Median aus 8) | RAM (privat) {3:N1} MB | CPU im Leerlauf {4:N2} % eines Kerns (Mittel aus {5} Minuten)' -f $v, $o[$v].start, $res[$v].start.Count, $o[$v].ram, $o[$v].cpu, $Runden, $o[$v].inhalt)
}
$bad = 0
foreach ($c in @(@('Start bis zum Fenster', 'start', 1.05, 0.02), @('Start bis zum Inhalt', 'inhalt', 1.05, 0.02), @('RAM', 'ram', 1.03, 0), @('CPU im Leerlauf', 'cpu', 1, 0.2))) {
  $limit = $o.alt[$c[1]] * $c[2] + $c[3]
  $ok = $o.neu[$c[1]] -le $limit; if (-not $ok) { $bad++ }
  Write-Host ('{0} {1} nicht schlechter als vorher: {2:N2} statt {3:N2} (Grenze {4:N2})' -f $(if ($ok) { 'OK  ' } else { 'FEHLER' }), $c[0], $o.neu[$c[1]], $o.alt[$c[1]], $limit)
}
exit [int]($bad -gt 0)
