#Requires -RunAsAdministrator
param(
    [string]$InstallDir = "C:\Program Files\YoriCamera"
)

$ErrorActionPreference = "Stop"

Write-Host "[YoriCamera] Stopping running yoricamera.exe instances..."
Get-Process -Name "yoricamera" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

$DllDst = Join-Path $InstallDir "YoriCameraVcam.dll"
if (Test-Path $DllDst) {
    Write-Host "[YoriCamera] Unregistering Windows 11 Virtual Camera COM DLL..."
    $p = Start-Process -FilePath "regsvr32.exe" -ArgumentList "/u", "/s", "`"$DllDst`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Write-Warning "regsvr32 /u exited with code $($p.ExitCode)"
    }
}

# Remove InstallDir from machine PATH
$CurrentPath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$Entries = $CurrentPath -split ";" | Where-Object { $_ -ne "" -and $_ -ne $InstallDir }
[Environment]::SetEnvironmentVariable("Path", ($Entries -join ";"), "Machine")

if (Test-Path $InstallDir) {
    Remove-Item -Recurse -Force $InstallDir -ErrorAction SilentlyContinue
}

Write-Host "[YoriCamera] Uninstalled."
