#Requires -RunAsAdministrator
param(
    [string]$InstallDir = "C:\Program Files\YoriCamera"
)

$ErrorActionPreference = "Stop"

Write-Host "[YoriCamera] Stopping running YoriCamera instances..."
Get-Process -Name "yoricamera-gui" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Get-Process -Name "yoricamera" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

$ShortcutPath = Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs\YoriCamera.lnk"
if (Test-Path $ShortcutPath) {
    Remove-Item -Force $ShortcutPath -ErrorAction SilentlyContinue
}

$DllDst = Join-Path $InstallDir "YoriCameraVcam.dll"
if (Test-Path $DllDst) {
    Write-Host "[YoriCamera] Unregistering Windows 11 Virtual Camera COM DLL..."
    $p = Start-Process -FilePath "regsvr32.exe" -ArgumentList "/u", "/s", "`"$DllDst`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Write-Warning "regsvr32 /u exited with code $($p.ExitCode)"
    }
    Stop-Service -Name "FrameServer" -Force -ErrorAction SilentlyContinue
}

# Remove InstallDir from machine PATH
$CurrentPath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$Entries = $CurrentPath -split ";" | Where-Object { $_ -ne "" -and $_ -ne $InstallDir }
[Environment]::SetEnvironmentVariable("Path", ($Entries -join ";"), "Machine")

if (Test-Path $InstallDir) {
    Remove-Item -Recurse -Force $InstallDir -ErrorAction SilentlyContinue
}

# Restart Windows Camera Frame Server so other camera apps keep working immediately
Start-Service -Name "FrameServerMonitor" -ErrorAction SilentlyContinue
Start-Service -Name "FrameServer" -ErrorAction SilentlyContinue

Write-Host "[YoriCamera] Uninstalled."
