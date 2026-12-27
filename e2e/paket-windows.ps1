# Prüft die Windows-Pakete wie auf einem echten PC: alte Electron-Version 1.1.0 installieren, Daten anlegen,
# Brücken-Update genau so starten wie ihr Updater, danach Daten, Startzeit, Speicher und Deinstallation prüfen.
# Aufruf: pwsh e2e/paket-windows.ps1 <setup.exe> <paket.msi>     (nur in der CI: Das Skript verändert den Benutzerordner.)
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Dieses Skript ist nur für die CI gedacht.' }
$script:failed = 0
function Check($name, $ok, $extra = '') { if ($ok) { Write-Host "OK   $name  $extra" } else { Write-Host "FEHLER $name  $extra"; $script:failed++ } }
function WaitFor([scriptblock]$what, [int]$sec) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { if (& $what) { return $true }; Start-Sleep -Milliseconds 200 }; return $false }
function Tree([int]$id) { $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId; $out = @($id); for ($i = 0; $i -lt $out.Count; $i++) { $out += @($all | Where-Object { $_.ParentProcessId -eq $out[$i] -and $out -notcontains $_.ProcessId } | ForEach-Object { [int]$_.ProcessId }) }; $out }
function Measure-App($label, $exe) {
  $times = @()
  foreach ($n in 1..3) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process $exe -PassThru
    # Das kleine Startbild der alten App zählt nicht: Gemessen wird bis zum Hauptfenster.
    $ok = WaitFor { $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue; $q -and $q.MainWindowHandle -ne 0 -and [Win]::Width($q.MainWindowHandle) -ge 700 } 60
    $times += $sw.Elapsed.TotalSeconds
    if (-not $ok) { Check "$label zeigt ein Fenster" $false; break }
    if ($n -eq 3) {
      Start-Sleep 12
      $ids = Tree $p.Id
      $a = (Get-Process -Id $ids -ErrorAction SilentlyContinue | Measure-Object CPU -Sum).Sum
      $mem = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains [int]$_.IDProcess } | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
      Start-Sleep 15
      $b = (Get-Process -Id $ids -ErrorAction SilentlyContinue | Measure-Object CPU -Sum).Sum
      $line = '{0}: Start {1:N2} / {2:N2} / {3:N2} s | RAM (privat) {4:N0} MB in {5} Prozessen | CPU im Leerlauf {6:N1} % eines Kerns' -f $label, $times[0], $times[1], $times[2], $mem, $ids.Count, (($b - $a) / 15 * 100)
      Write-Host $line
      if ($env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY "- $line" }
    }
    Tree $p.Id | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
    Start-Sleep 2
  }
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] struct R { public int L, T, Ri, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  public static int Width(IntPtr h) { R r; return GetWindowRect(h, out r) ? r.Ri - r.L : 0; }
}
'@

# 1. Alte Version, wie sie heute auf den PCs der Nutzer ist.
$old = Join-Path $env:RUNNER_TEMP 'alt.exe'
Invoke-WebRequest 'https://github.com/derdasmax/TRM-Craft/releases/download/v1.1.0/TRM-Craft-Setup-1.1.0.exe' -OutFile $old
$key = 'HKCU:\Software\24ed6563-675c-5f0b-a0b8-0b0edc1b6156'
foreach ($try in 1..3) {
  $p = Start-Process $old '/S' -PassThru
  if (WaitFor { $p.HasExited } 180) { Write-Host "Alter Installer beendet, Code $($p.ExitCode)" } else { Write-Host 'Alter Installer hängt'; $p.Kill() }
  if (WaitFor { Test-Path $key } 20) { break }
}
if (-not (Test-Path $key)) { throw 'Die alte Version 1.1.0 ließ sich nicht installieren.' }
$oldDir = (Get-ItemProperty $key).InstallLocation
$oldExe = Join-Path $oldDir 'TRM-Craft.exe'
Check 'alte Version 1.1.0 installiert' (Test-Path $oldExe) $oldDir
Measure-App 'Electron 1.1.0' $oldExe

# 2. Daten der alten Version.
$data = Join-Path $env:APPDATA 'TRM-Craft'
New-Item -ItemType Directory -Force (Join-Path $data 'servers\altserver\world') | Out-Null
Set-Content (Join-Path $data 'servers\altserver\world\level.dat') 'meine welt'
Set-Content (Join-Path $data 'servers.json') '{"servers":[{"id":"altserver","name":"Überlebt","loader":"paper","mcVersion":"1.21.4","port":25565,"ramMb":2048,"eulaAcceptedAt":"2026-01-01T00:00:00Z","createdAt":"2026-01-01T00:00:00Z","launch":{"type":"jar","jar":"server.jar"}}]}' -Encoding utf8NoBOM

# 3. Brücken-Update: Die alte App läuft noch, wenn ihr Updater den neuen Installer startet, und schließt sich dann.
$app = Start-Process $oldExe -PassThru
Start-Sleep 6
$inst = Start-Process $Setup '--updated','/S','--force-run' -PassThru
Start-Sleep 8
Check 'Installer wartet, solange die alte App läuft' ((-not $inst.HasExited) -and (Test-Path $oldExe))
Tree $app.Id | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
$done = $inst.WaitForExit(180000)
Check 'Installer ist fertig' ($done -and $inst.ExitCode -eq 0) "Code $($inst.ExitCode)"
Check 'alte Version ist entfernt' ((-not (Test-Path $oldExe)) -and (-not (Test-Path $key)))
$new = Join-Path $env:LOCALAPPDATA 'TRM-Craft\trm-craft.exe'
Check 'neue Version ist installiert' (Test-Path $new) $new
Check 'neue Version startet von selbst' (WaitFor { Get-Process trm-craft -ErrorAction SilentlyContinue } 40)
Start-Sleep 8
Check 'Welt ist noch da' ((Get-Content (Join-Path $data 'servers\altserver\world\level.dat')) -eq 'meine welt')
Check 'Server steht in der Liste' ((Get-Content (Join-Path $data 'servers.json') -Raw) -match 'Überlebt')
Check 'Übernahme-Bericht ist geschrieben' (Test-Path (Join-Path $data 'migration.json'))
$lnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'TRM-Craft.lnk'
$target = if (Test-Path $lnk) { (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath } else { 'fehlt' }
Check 'Verknüpfung zeigt auf die neue Version' ($target -like '*trm-craft.exe' -and $target -notlike '*Programs*') $target
Get-Process trm-craft -ErrorAction SilentlyContinue | ForEach-Object { Tree $_.Id } | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
Start-Sleep 2
Measure-App 'Rust 2.0.0' $new

# 4. Update der Rust-Version über sich selbst, danach stille Deinstallation: Daten bleiben.
# Nicht mit -Wait: Das wartet auch auf die App, die der Installer danach öffnet.
$again = Start-Process $Setup '/P','/R','/UPDATE' -PassThru
[void]$again.WaitForExit(180000)
Check 'Update über sich selbst' ($again.ExitCode -eq 0 -and (WaitFor { Get-Process trm-craft -ErrorAction SilentlyContinue } 40))
Get-Process trm-craft -ErrorAction SilentlyContinue | ForEach-Object { Tree $_.Id } | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
Start-Sleep 2
Start-Process (Join-Path $env:LOCALAPPDATA 'TRM-Craft\uninstall.exe') '/S' -Wait
Check 'stille Deinstallation entfernt das Programm' (WaitFor { -not (Test-Path $new) } 40)
Check 'Daten bleiben nach der Deinstallation' (Test-Path (Join-Path $data 'servers\altserver\world\level.dat'))

# 5. MSI
$m = Start-Process msiexec -ArgumentList '/i', "`"$Msi`"", '/qn', '/norestart' -Wait -PassThru
# Das MSI nimmt den Ordner einer früheren Installation, sonst „Programme“.
$msiExe = @((Join-Path $env:ProgramFiles 'TRM-Craft\trm-craft.exe'), $new) | Where-Object { Test-Path $_ } | Select-Object -First 1
Check 'MSI installiert' ($m.ExitCode -eq 0 -and $msiExe) "Code $($m.ExitCode) $msiExe"
if (-not $msiExe) { Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall', 'HKCU:\SOFTWARE\TRM' -Recurse -ErrorAction SilentlyContinue | Get-ItemProperty | Where-Object { "$_" -match 'TRM' } | Format-List | Out-String | Write-Host }
$m = Start-Process msiexec -ArgumentList '/x', "`"$Msi`"", '/qn', '/norestart' -Wait -PassThru
Check 'MSI deinstalliert' ($m.ExitCode -eq 0 -and $msiExe -and -not (Test-Path $msiExe)) "Code $($m.ExitCode)"

if ($script:failed) { Write-Host "$($script:failed) Prüfung(en) fehlgeschlagen"; exit 1 }
Write-Host 'Alle Paket-Prüfungen bestanden'
