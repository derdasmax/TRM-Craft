# Prüft das stille Update unter Windows: A findet, lädt und installiert B von selbst, ohne dass ein fremdes Fenster erscheint.
# Danach ein kaputtes Update (zurück zu A) und der Umzug von der veröffentlichten 2.1.0 (Installer und MSI für alle Benutzer).
# Vier Teile, jeder ein eigener Schritt der CI: Bleibt ein Testrechner stehen, ist wenigstens die Stelle bekannt.
# Aufruf: pwsh e2e/update-windows.ps1 <ordner-A> <ordner-B> <version-A> <teil 1-4>     (nur in der CI, Pakete mit TRM_UPDATE_PROBE gebaut)
param([Parameter(Mandatory)][string]$A, [Parameter(Mandatory)][string]$B, [Parameter(Mandatory)][string]$VA, [Parameter(Mandatory)][int]$Teil)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'Dieses Skript ist nur für die CI gedacht.' }
$script:failed = 0
$n = $VA.Split('.'); $VB = "$($n[0]).$($n[1]).$([int]$n[2] + 1)"
function Check($name, $ok, $extra = '') { if ($ok) { Write-Host "OK   $name  $extra" } else { Write-Host "FEHLER $name  $extra"; $script:failed++ } }
function WaitFor([scriptblock]$what, [double]$sec) { $end = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $end) { if (& $what) { return $true }; Start-Sleep -Milliseconds 100 }; return $false }
function Note($line) { Write-Host $line; if ($env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY "- $line" } }
# Merkt sich alle 15 ms jedes sichtbare Fenster mit Fläche: „Programm | Titel | Klasse“.
Add-Type -TypeDefinition @'
using System; using System.Collections.Concurrent; using System.Diagnostics; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class Fenster {
  delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(Cb c, IntPtr l);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("dwmapi")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  struct R { public int L, T, Ri, B; }
  static volatile bool on; static Thread t;
  public static ConcurrentDictionary<string, DateTime> Seen = new ConcurrentDictionary<string, DateTime>();
  // Wem ein Fenster gehörte: Im Augenblick des Schließens ist das Programm schon weg, das Fenster aber noch zu sehen.
  static ConcurrentDictionary<IntPtr, string> owner = new ConcurrentDictionary<IntPtr, string>();
  static bool One(IntPtr h, IntPtr l) {
    if (!IsWindowVisible(h)) return true;
    R r; GetWindowRect(h, out r); int c = 0; DwmGetWindowAttribute(h, 14, out c, 4);
    if (r.Ri - r.L < 2 || r.B - r.T < 2 || c != 0) return true;
    uint p; GetWindowThreadProcessId(h, out p); if (p == 0) return true; string name = "?"; try { name = Process.GetProcessById((int)p).ProcessName; owner[h] = p + name; }
    catch { string known; if (owner.TryGetValue(h, out known) && known.StartsWith(p.ToString())) return true; }  // schon notiert
    var a = new StringBuilder(200); var b = new StringBuilder(200); GetWindowText(h, a, 200); GetClassName(h, b, 200);
    Seen.TryAdd(name + " | " + a + " | " + b, DateTime.Now); return true;
  }
  public static string[] Now() { Seen.Clear(); EnumWindows(One, IntPtr.Zero); var k = new string[Seen.Count]; Seen.Keys.CopyTo(k, 0); return k; }
  public static void Start() { Seen.Clear(); on = true; t = new Thread(() => { while (on) { EnumWindows(One, IntPtr.Zero); Thread.Sleep(15); } }); t.IsBackground = true; t.Start(); }
  public static string[] Stop() { on = false; t.Join(); var k = new string[Seen.Count]; Seen.Keys.CopyTo(k, 0); return k; }
}
// Hängt etwas, sagt der Lauf nach der Frist, was gerade läuft, und endet, statt still zu warten.
public static class Frist {
  public static void Start(int sec) { var t = new Thread(() => {
    for (int i = 1; ; i++) {
      Thread.Sleep(sec * 1000 / 4);
      var l = Process.GetProcesses(); long ram = 0; var n = new System.Collections.Generic.SortedDictionary<string, int>();
      foreach (var p in l) { try { ram += p.WorkingSet64; } catch {} int c; n.TryGetValue(p.ProcessName, out c); n[p.ProcessName] = c + 1; }
      var b = new StringBuilder("Wächter " + DateTime.Now.ToString("HH:mm:ss") + ": " + l.Length + " Prozesse, " + ram / 1048576 + " MB |");
      foreach (var k in n) if (k.Key.StartsWith("trm") || k.Key.Contains("setup") || k.Key.Contains("msiexec") || k.Key.Contains("webview") || k.Key == "cmd" || k.Key.StartsWith("Wer") || k.Value > 15) b.Append(" " + k.Key + "×" + k.Value);
      Console.WriteLine(b);
      if (i == 4) { Console.WriteLine("FEHLER Frist überschritten"); Environment.Exit(3); }
    } }); t.IsBackground = true; t.Start(); }
}
'@
[Frist]::Start(400)
function Foreign($before, $seen) { @($seen | Where-Object { $before -notcontains $_ -and $_ -notmatch '^(trm-craft|msedgewebview2) \|' }) }
function Tree([int]$id) { $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId; $out = @($id); for ($i = 0; $i -lt $out.Count; $i++) { $out += @($all | Where-Object { $_.ParentProcessId -eq $out[$i] -and $out -notcontains $_.ProcessId } | ForEach-Object { [int]$_.ProcessId }) }; $out }
function Stop-App { Get-Process trm-craft, trm-update -ErrorAction SilentlyContinue | ForEach-Object { Tree $_.Id } | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }; Start-Sleep 2 }
function Version { if (Test-Path $exe) { (Get-Item $exe).VersionInfo.ProductVersion } else { 'fehlt' } }
function Setup($file, [string[]]$arg) { $p = Start-Process $file -ArgumentList $arg -PassThru; $null = $p.Handle; if (-not $p.WaitForExit(240000)) { $p.Kill(); return 'Zeit überschritten' }; $p.ExitCode }
function Registry-Version { (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\TRM-Craft' -ErrorAction SilentlyContinue).DisplayVersion }

$setupA = (Get-ChildItem $A -Recurse -Filter *-setup.exe).FullName; $setupB = (Get-ChildItem $B -Recurse -Filter *-setup.exe).FullName
$exe = Join-Path $env:LOCALAPPDATA 'TRM-Craft\trm-craft.exe'; $data = Join-Path $env:APPDATA 'TRM-Craft'; $guard = Join-Path $data 'guard.json'
$lnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'TRM-Craft.lnk'; $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'TRM-Craft.lnk'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Target($f) { if (Test-Path $f) { (New-Object -ComObject WScript.Shell).CreateShortcut($f).TargetPath } else { 'fehlt' } }

function Data-Ok { (Get-Content (Join-Path $data 'servers\altserver\world\level.dat')) -eq 'meine welt' -and (Get-Content (Join-Path $data 'servers.json') -Raw) -match 'Überlebt' }
function Update-Server {
  $script:srv = Start-Process node -ArgumentList "$PSScriptRoot/update-server.mjs", '8899', $VB, (Resolve-Path $B).Path -PassThru -WindowStyle Hidden -RedirectStandardOutput "$env:RUNNER_TEMP\server.log"
  $env:TRM_UPDATE_URL = 'http://127.0.0.1:8899/latest.json'; Start-Sleep 2
}

if ($Teil -eq 1) {
  # 0. Von der veröffentlichten 2.1.0: Deren Updater startet den neuen Installer mit Fortschrittsfenster (/P). Es darf trotzdem keins geben.
  $old = Join-Path $env:RUNNER_TEMP 'v210.exe'
  Invoke-WebRequest 'https://github.com/derdasmax/TRM-Craft/releases/download/v2.1.0/TRM-Craft-Setup-2.1.0.exe' -OutFile $old
  Check 'veröffentlichte 2.1.0 installiert' ((Setup $old '/S') -eq 0) (Version)
  $before = [Fenster]::Now(); [Fenster]::Start()
  $code = Setup $setupA @('/P', '/R', '/UPDATE'); $up = WaitFor { Get-Process trm-craft -ErrorAction SilentlyContinue } 40; Start-Sleep 5
  $f = Foreign $before ([Fenster]::Stop())
  Check "2.1.0 auf $VA, danach läuft die App" ($code -eq 0 -and $up -and (Version) -like "$VA*") "Code $code, $(Version)"
  Check 'dabei kein Installer-Fenster' ($f.Count -eq 0) ($f -join '; ')
  Stop-App

  # 1. Daten und Autostart, die das Update überstehen müssen.
  New-Item -ItemType Directory -Force (Join-Path $data 'servers\altserver\world') | Out-Null
  Set-Content (Join-Path $data 'servers\altserver\world\level.dat') 'meine welt'
  Set-Content (Join-Path $data 'servers.json') '{"servers":[{"id":"altserver","name":"Überlebt","loader":"paper","mcVersion":"1.21.4","port":25565,"ramMb":2048,"eulaAcceptedAt":"2026-01-01T00:00:00Z","createdAt":"2026-01-01T00:00:00Z","launch":{"type":"jar","jar":"server.jar"}}]}' -Encoding utf8NoBOM
  Set-Content (Join-Path $data 'settings.json') '{"updates":{"installMode":"idle"}}' -Encoding utf8NoBOM
  if (-not (Test-Path $run)) { New-Item $run -Force | Out-Null }  # fehlt auf frischen Testrechnern
  Set-ItemProperty $run 'TRM-Craft' "`"$exe`" --hidden"
}

if ($Teil -eq 2) {
  # 2. A findet B, lädt es und setzt es von selbst ein.
  Update-Server
  $before = [Fenster]::Now(); [Fenster]::Start()
  $app = Start-Process $exe -PassThru; $null = $app.Handle
  Check "$VA beendet sich für das Update" ($app.WaitForExit(120000)); $t0 = Get-Date
  $up = WaitFor { Get-Process trm-craft -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } } 90; $ms = [int]((Get-Date) - $t0).TotalMilliseconds
  Check 'neue Version zeigt ihr Fenster' $up "$ms ms nach dem Schließen"
  Note "Stilles Update unter Windows: neues Fenster $ms ms nach dem Schließen des alten"
  Start-Sleep 6; $f = Foreign $before ([Fenster]::Stop())
  Check "läuft jetzt als $VB" ((Version) -like "$VB*" -and (Registry-Version) -eq $VB) "$(Version), Registry $(Registry-Version)"
  Check 'kein fremdes Fenster während des Updates (kein Installer, keine Konsole)' ($f.Count -eq 0) ($f -join '; ')
  Check 'der Wächter ist wieder weg' (-not (Get-Process trm-update -ErrorAction SilentlyContinue))
  Check 'Daten unverändert' (Data-Ok)
  Check 'Verknüpfungen zeigen auf die App' ((Target $lnk) -eq $exe -and (Target $menu) -eq $exe) "$(Target $lnk) / $(Target $menu)"
  Check 'Autostart ist erhalten' ((Get-ItemProperty $run).'TRM-Craft' -eq "`"$exe`" --hidden") (Get-ItemProperty $run).'TRM-Craft'
  Add-Type -AssemblyName System.Drawing
  $bmp = [System.Drawing.Icon]::ExtractAssociatedIcon($exe).ToBitmap(); $px = $bmp.GetPixel([int]($bmp.Width * 0.62), [int]($bmp.Height * 0.36)); $any = $false
  foreach ($x in 0..($bmp.Width - 1)) { foreach ($y in 0..($bmp.Height - 1)) { $c = $bmp.GetPixel($x, $y); if ($c.G -gt 170 -and $c.R -lt 150 -and $c.B -lt 200 -and $c.A -gt 200) { $any = $true } } }
  Check 'das Programm trägt das neue Logo (grüner Bogen)' $any "$($bmp.Width) px, $px"
  Stop-App
  Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue
}

if ($Teil -eq 3) {
  # 3. Kaputtes Update: B stürzt beim Start ab, die App kommt von selbst als A wieder.
  Check "$VA wieder installiert" ((Setup $setupA '/S') -eq 0 -and (Version) -like "$VA*") (Version); Stop-App
  Update-Server
  Remove-Item $guard -ErrorAction SilentlyContinue
  $env:TRM_TEST_ABSTURZ = $VB; $before = [Fenster]::Now(); [Fenster]::Start()
  $app = Start-Process $exe -PassThru; $null = $app.Handle
  Check 'A startet das kaputte Update' ($app.WaitForExit(120000))
  Check 'es wird erkannt und gesperrt' (WaitFor { (Test-Path $guard) -and (Get-Content $guard -Raw) -match "badVersions`":\[`"$([regex]::Escape($VB))" } 90)
  $up = WaitFor { Get-Process trm-craft -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } } 60
  Check "läuft wieder als $VA" ($up -and (Version) -like "$VA*" -and (Registry-Version) -eq $VA) "$(Version), Registry $(Registry-Version)"
  Start-Sleep 45; $f = Foreign $before ([Fenster]::Stop())
  Check 'versucht es nicht noch einmal' ((Version) -like "$VA*")
  Check 'auch dabei kein fremdes Fenster' ($f.Count -eq 0) ($f -join '; ')
  Check 'Daten auch danach unverändert' (Data-Ok)
  Stop-App; Remove-Item Env:TRM_TEST_ABSTURZ, Env:TRM_UPDATE_URL
  Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue
  [void](Setup (Join-Path $env:LOCALAPPDATA 'TRM-Craft\uninstall.exe') '/S'); [void](WaitFor { -not (Test-Path $exe) } 40)
  Remove-Item 'HKCU:\Software\TRM' -Recurse -ErrorAction SilentlyContinue
}

if ($Teil -eq 4) {
  # 4. Umzug vom MSI (für alle Benutzer) in den Benutzerordner.
  $msi = Join-Path $env:RUNNER_TEMP 'v210.msi'
  Invoke-WebRequest 'https://github.com/derdasmax/TRM-Craft/releases/download/v2.1.0/TRM-Craft-2.1.0.msi' -OutFile $msi
  $code = Setup 'msiexec' @('/i', "`"$msi`"", '/qn', '/norestart'); $sys = Join-Path $env:ProgramFiles 'TRM-Craft\trm-craft.exe'
  Check 'veröffentlichtes MSI 2.1.0 installiert' ($code -eq 0 -and (Test-Path $sys)) "Code $code"
  $code = Setup $setupA @('/P', '/R', '/UPDATE')
  $up = WaitFor { Get-Process trm-craft -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } } 40
  Check 'das Update läuft aus dem Benutzerordner' ($code -eq 0 -and $up) "Code $code"
  Check 'Verknüpfung zeigt auf den Benutzerordner' ((Target $lnk) -eq $exe -and (Target $menu) -eq $exe) "$(Target $lnk) / $(Target $menu)"
  $all = @(Get-ChildItem ([Environment]::GetFolderPath('Desktop')), ([Environment]::GetFolderPath('CommonDesktopDirectory')) -Filter 'TRM-Craft*.lnk' | ForEach-Object { $_.FullName })
  Write-Host "Verknüpfungen auf dem Desktop: $($all -join ', ')"
  Stop-App
}
if ($script:failed) { Get-Content "$env:RUNNER_TEMP\server.log" -ErrorAction SilentlyContinue; Write-Host "$($script:failed) Prüfung(en) fehlgeschlagen"; exit 1 }
Write-Host 'Alle Update-Prüfungen bestanden'
