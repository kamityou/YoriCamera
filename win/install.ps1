#Requires -RunAsAdministrator
param(
    [string]$InstallDir = "C:\Program Files\YoriCamera"
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$DllSrc = Join-Path $ScriptDir "YoriCameraVcam.dll"
$ExeSrc = Join-Path $ScriptDir "yoricamera.exe"

if (-not (Test-Path $DllSrc)) { throw "Missing $DllSrc" }
if (-not (Test-Path $ExeSrc)) { throw "Missing $ExeSrc" }

Write-Host "[YoriCamera] Stopping running yoricamera.exe instances (if any)..."
Get-Process -Name "yoricamera" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

Write-Host "[YoriCamera] Installing to $InstallDir..."
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$DllDst = Join-Path $InstallDir "YoriCameraVcam.dll"
$ExeDst = Join-Path $InstallDir "yoricamera.exe"

if ((Resolve-Path $DllSrc).Path -ne $DllDst) {
    Copy-Item -Force $DllSrc $DllDst
}
if ((Resolve-Path $ExeSrc).Path -ne $ExeDst) {
    Copy-Item -Force $ExeSrc $ExeDst
}

Write-Host "[YoriCamera] Registering Windows 11 Virtual Camera COM DLL..."
$p = Start-Process -FilePath "regsvr32.exe" -ArgumentList "/s", "`"$DllDst`"" -Wait -PassThru
if ($p.ExitCode -ne 0) {
    throw "regsvr32 failed with exit code $($p.ExitCode)"
}

# Add InstallDir to machine PATH if not already present
$CurrentPath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$Entries = $CurrentPath -split ";" | Where-Object { $_ -ne "" }
if ($Entries -notcontains $InstallDir) {
    $NewPath = ($Entries + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "Machine")
    Write-Host "[YoriCamera] Added $InstallDir to System PATH."
}

Write-Host "[YoriCamera] Installation complete! Open a new terminal and run: yoricamera"
