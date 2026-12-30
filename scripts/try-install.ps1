# Installs ADM's Windows files without a window, starts each and removes it (GitHub's runner).
#   ./scripts/try-install.ps1 -Setup <setup.exe> -Msi <msi>
# ADM_LOOK names a folder for a picture of the window, so that somebody can see it.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference = "Stop"
$hostKey = "HKCU:\Software\Google\Chrome\NativeMessagingHosts\org.adm.host"

function Fail($why) { Write-Host "FAILED: $why"; exit 1 }

function Test-Starts($name, $exe) {
  $data = Join-Path $env:RUNNER_TEMP ("adm-" + [guid]::NewGuid())
  New-Item -ItemType Directory $data | Out-Null
  $env:ADM_DATA_DIR = $data
  $p = Start-Process $exe -ArgumentList "--background" -PassThru
  foreach ($i in 1..120) { if (Test-Path "$data\ipc.json") { break }; Start-Sleep -Milliseconds 500 }
  if (-not (Test-Path "$data\ipc.json")) { Get-Content "$data\logs\*" -Tail 40 -ErrorAction SilentlyContinue; Fail "$name doesn't start" }
  Start-Sleep 5
  if ($p.HasExited) { Get-Content "$data\logs\*" -Tail 40; Fail "$name ended by itself" }
  Stop-Process -Id $p.Id -Force; $p.WaitForExit()
  Remove-Item Env:\ADM_DATA_DIR
  Write-Host "${name}: starts"
}

function Save-Look($name, $exe) {
  if (-not $env:ADM_LOOK) { return }
  New-Item -ItemType Directory -Force $env:ADM_LOOK | Out-Null
  $data = Join-Path $env:RUNNER_TEMP ("adm-" + [guid]::NewGuid())
  New-Item -ItemType Directory $data | Out-Null
  $env:ADM_DATA_DIR = $data
  $p = Start-Process $exe -PassThru
  Start-Sleep 20
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $picture = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($b.Left, $b.Top, 0, 0, $picture.Size)
  $picture.Save((Join-Path $env:ADM_LOOK "$name.png"))
  if ($p.HasExited) { Fail "$name with its window ended by itself" }
  Stop-Process -Id $p.Id -Force; $p.WaitForExit()
  Remove-Item Env:\ADM_DATA_DIR
}

# The msi first: it goes where an earlier setup of ADM was, if the registry remembers one.
$log = Join-Path $env:RUNNER_TEMP "msi.log"
$p = Start-Process msiexec -ArgumentList "/i", "`"$Msi`"", "/qn", "/norestart", "/l*v", "`"$log`"" -Wait -PassThru
if ($p.ExitCode) { Get-Content $log -Tail 40; Fail "the msi ended with $($p.ExitCode)" }
$exe = "$env:ProgramFiles\ADM\adm.exe"
if (-not (Test-Path $exe)) {
  Select-String -Path $log -Pattern "INSTALLDIR" | Select-Object -First 5 | Out-Host
  Get-ChildItem $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:LOCALAPPDATA -Filter adm.exe -Recurse -Depth 2 -ErrorAction SilentlyContinue | Out-Host
  Fail "the msi put no ADM into $exe"
}
Test-Starts "msi" $exe
$p = Start-Process msiexec -ArgumentList "/x", "`"$Msi`"", "/qn", "/norestart" -Wait -PassThru
if ($p.ExitCode -or (Test-Path $exe)) { Fail "the msi doesn't remove ADM ($($p.ExitCode))" }
if (Test-Path $hostKey) { Fail "the msi leaves the browser helper registered" }
Write-Host "msi: installed and removed"

$dir = "$env:LOCALAPPDATA\ADM"
$p = Start-Process $Setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode) { Fail "the setup ended with $($p.ExitCode)" }
if (-not (Test-Path "$dir\adm.exe")) { Fail "the setup put no ADM into $dir" }
if (-not (Test-Path $hostKey)) { Fail "the setup doesn't register the browser helper" }
$manifest = Get-Content (Get-ItemProperty $hostKey)."(default)" -Raw | ConvertFrom-Json
if (-not (Test-Path $manifest.path)) { Fail "the browser helper isn't where its registration says: $($manifest.path)" }
Test-Starts "setup" "$dir\adm.exe"
Save-Look "windows" "$dir\adm.exe"
Start-Process "$dir\uninstall.exe" -ArgumentList "/S" -Wait
foreach ($i in 1..60) { if (-not (Test-Path "$dir\adm.exe")) { break }; Start-Sleep -Milliseconds 500 }
if (Test-Path "$dir\adm.exe") { Fail "the uninstaller leaves ADM behind" }
if (Test-Path $hostKey) { Fail "the uninstaller leaves the browser helper registered" }
Write-Host "setup: installed and removed"
Write-Host "WINDOWS INSTALL PASSED"
