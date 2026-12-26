#Requires -RunAsAdministrator
param(
    [string]$InstallDir = "C:\Program Files\YoriCamera",
    [switch]$Relaunch
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$DllSrc = Join-Path $ScriptDir "YoriCameraVcam.dll"
$ExeSrc = Join-Path $ScriptDir "yoricamera.exe"
$GuiSrc = Join-Path $ScriptDir "yoricamera-gui.exe"

if (-not (Test-Path $DllSrc)) { throw "Missing $DllSrc" }
if (-not (Test-Path $ExeSrc)) { throw "Missing $ExeSrc" }

Write-Host "[YoriCamera] Stopping running YoriCamera instances and Windows FrameServer (if any)..."
Get-Process -Name "yoricamera-gui" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Get-Process -Name "yoricamera" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Stop-Service -Name "FrameServer" -Force -ErrorAction SilentlyContinue

Write-Host "[YoriCamera] Installing to $InstallDir..."
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$DllDst = Join-Path $InstallDir "YoriCameraVcam.dll"
$ExeDst = Join-Path $InstallDir "yoricamera.exe"
$GuiDst = Join-Path $InstallDir "yoricamera-gui.exe"

if ((Resolve-Path $DllSrc).Path -ne $DllDst) {
    Copy-Item -Force $DllSrc $DllDst
}
if ((Resolve-Path $ExeSrc).Path -ne $ExeDst) {
    Copy-Item -Force $ExeSrc $ExeDst
}
if ((Test-Path $GuiSrc) -and ((Resolve-Path $GuiSrc).Path -ne $GuiDst)) {
    Copy-Item -Force $GuiSrc $GuiDst
}

# Remove Mark-of-the-Web (Zone.Identifier) when installed from a browser-downloaded ZIP
Get-ChildItem -Path $InstallDir -File | Unblock-File -ErrorAction SilentlyContinue

Write-Host "[YoriCamera] Registering Windows 11 Virtual Camera COM DLL..."
$p = Start-Process -FilePath "regsvr32.exe" -ArgumentList "/s", "`"$DllDst`"" -Wait -PassThru
if ($p.ExitCode -ne 0) {
    throw "regsvr32 failed with exit code $($p.ExitCode)"
}
Start-Service -Name "FrameServerMonitor" -ErrorAction SilentlyContinue
Start-Service -Name "FrameServer" -ErrorAction SilentlyContinue

# Create Start Menu shortcut when GUI binary is installed
if (Test-Path $GuiDst) {
    $ShortcutDir = Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs"
    $ShortcutPath = Join-Path $ShortcutDir "YoriCamera.lnk"
    try {
        $Wsh = New-Object -ComObject WScript.Shell
        $Sc = $Wsh.CreateShortcut($ShortcutPath)
        $Sc.TargetPath = $GuiDst
        $Sc.WorkingDirectory = $InstallDir
        $Sc.IconLocation = "$GuiDst,0"
        $Sc.Description = "YoriCamera Android USB Webcam"
        $Sc.Save()
        Write-Host "[YoriCamera] Created Start Menu shortcut: $ShortcutPath"
    } catch {
        Write-Warning "Could not create Start Menu shortcut: $_"
    }
}

# Add InstallDir to machine PATH if not already present
$CurrentPath = [Environment]::GetEnvironmentVariable("Path", "Machine")
$Entries = $CurrentPath -split ";" | Where-Object { $_ -ne "" }
if ($Entries -notcontains $InstallDir) {
    $NewPath = ($Entries + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "Machine")
    Write-Host "[YoriCamera] Added $InstallDir to System PATH."
}

Write-Host "[YoriCamera] Installation complete! Launch 'YoriCamera' from Start Menu or run: yoricamera"
if ($Relaunch -and (Test-Path $GuiDst)) {
    Start-Process -FilePath "explorer.exe" -ArgumentList "`"$GuiDst`""
}
