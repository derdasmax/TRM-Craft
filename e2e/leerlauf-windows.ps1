# Vergleicht die CPU-Last im Leerlauf zweier installierter Versionen, aufgeteilt nach Prozessart. Läuft in „Leerlauf unter Windows“ (leerlauf.yml).
# Aufruf: leerlauf-windows.ps1 -Alt <Ordner> -Neu <Ordner> [-Runden 3]
param([Parameter(Mandatory)][string]$Alt, [Parameter(Mandatory)][string]$Neu, [int]$Runden = 3)
$ErrorActionPreference = 'Stop'

function Snapshot($root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CommandLine, Name, UserModeTime, KernelModeTime
  $ids = [System.Collections.Generic.List[int]]@($root)
  for ($i = 0; $i -lt $ids.Count; $i++) { $all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$_.ProcessId) } | ForEach-Object { $ids.Add([int]$_.ProcessId) } }
  $out = @{}
  foreach ($p in $all | Where-Object { $ids.Contains([int]$_.ProcessId) }) {
    $kind = if ($p.ProcessId -eq $root) { 'kern' } elseif ($p.CommandLine -match '--type=([\w-]+)(?:.*--utility-sub-type=([\w.]+))?') { if ($Matches[2]) { $Matches[2].Split('.')[-1] } else { $Matches[1] } } else { 'browser' }
    $out["$kind"] = [double]$out["$kind"] + ($p.UserModeTime + $p.KernelModeTime) / 1e7
  }
  $out
}
function Show($label, $a, $b, $sec) {
  $sum = 0; $parts = foreach ($k in $b.Keys | Sort-Object) { $v = ($b[$k] - [double]$a[$k]) / $sec * 100; $sum += $v; if ($v -gt 0.005) { '{0} {1:N2}' -f $k, $v } }
  '{0,-22} gesamt {1:N2} %  ({2})' -f $label, $sum, ($parts -join ', ')
}
foreach ($r in 1..$Runden) {
  foreach ($v in @(@('alt', $Alt), @('neu', $Neu))) {
    $data = Join-Path $env:RUNNER_TEMP "leer-$($v[0])"
    New-Item -ItemType Directory -Force $data | Out-Null
    if (-not (Test-Path "$data\settings.json")) { Set-Content "$data\settings.json" '{"onboardingDone":true,"runInBackground":false}' -Encoding utf8NoBOM }
    $env:TRM_DATA_DIR = $data
    $p = Start-Process (Join-Path $v[1] 'trm-craft.exe') -PassThru
    Start-Sleep 12
    $a = Snapshot $p.Id; Start-Sleep 60; $b = Snapshot $p.Id
    Show "$($v[0]) $r, 12-72 s" $a $b 60
    Start-Sleep 60; $c = Snapshot $p.Id
    Show "$($v[0]) $r, 72-132 s" $b $c 60
    taskkill /PID $p.Id /T /F | Out-Null
    Start-Sleep 2
  }
}
