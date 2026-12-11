# Starts (or stops) this project's own Laya instance, on a free port.
#
# No port number is fixed anywhere. Laya is the local reviewer behind
# tools/jev/ask.js, and other applications (SKWAD Wall's own Laya, other dev
# servers, a second checkout of this project) must be able to run beside it, so
# each start asks the operating system for a free port, records it in
# .data/jev/laya/laya.json, and ask.js reads it from there.
#
#   powershell -ExecutionPolicy Bypass -File scripts/laya-start.ps1          # start
#   powershell -ExecutionPolicy Bypass -File scripts/laya-start.ps1 -Stop    # stop
#
# The Laya runtime and weights live outside this repository. Point LAYA_HOME at
# them if they are not in the default place below.

param(
    [switch]$Stop
)

$ErrorActionPreference = 'Stop'

$repo = Split-Path $PSScriptRoot -Parent
$layaHome = if ($env:LAYA_HOME) { $env:LAYA_HOME } else { 'D:\Project KK\Personal projects\Gen AI Thumbnail generator' }
$state = Join-Path $repo '.data\jev\laya'
$stateFile = Join-Path $state 'laya.json'
New-Item -ItemType Directory -Force -Path $state | Out-Null

function Test-Health([int]$Port) {
    try {
        Invoke-RestMethod -Uri "http://127.0.0.1:$Port/health" -TimeoutSec 3 | Out-Null
        return $true
    } catch {
        return $false
    }
}

# A free port, as the operating system sees it right now. Another program can
# still take it before Laya binds, so the caller retries on failure.
function Get-FreePort {
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $listener.Stop()
    return $port
}

function Read-State {
    if (-not (Test-Path $stateFile)) { return $null }
    try { return Get-Content $stateFile -Raw | ConvertFrom-Json } catch { return $null }
}

function Stop-Recorded($recorded) {
    if (-not $recorded) { return }
    # The venv's python.exe is a launcher that spawns the real interpreter, so
    # the whole tree has to go. Only ever the process this script started,
    # never one that merely holds a port.
    taskkill /PID $recorded.pid /T /F 2>&1 | Out-Null
}

$recorded = Read-State

if ($Stop) {
    if ($recorded) {
        Stop-Recorded $recorded
        Remove-Item $stateFile -Force -ErrorAction SilentlyContinue
        Write-Host "Stopped Laya (pid $($recorded.pid), port $($recorded.port))."
    } else {
        Write-Host 'No Laya started by this script is recorded; nothing to stop.'
    }
    return
}

# Already running: the process we started is alive and answering on its port.
if ($recorded -and (Get-Process -Id $recorded.pid -ErrorAction SilentlyContinue) -and (Test-Health $recorded.port)) {
    Write-Host "Laya is already running on port $($recorded.port)."
    return
}
# A stale record (crashed, rebooted, port reused) is cleared, not trusted.
if ($recorded) {
    Stop-Recorded $recorded
    Remove-Item $stateFile -Force -ErrorAction SilentlyContinue
}

$python = Join-Path $layaHome '.venv-laya\Scripts\python.exe'
$script = Join-Path $layaHome 'scripts\laya-serve.py'
foreach ($required in $python, $script) {
    if (-not (Test-Path $required)) {
        throw "Laya runtime not found: $required. Set LAYA_HOME to the folder that holds scripts\laya-serve.py and .venv-laya."
    }
}

$env:LAYA_MODELS = 'english'
$env:LAYA_DEFAULT_MODEL = 'english'

$attempts = 5
for ($attempt = 1; $attempt -le $attempts; $attempt++) {
    $port = Get-FreePort
    $env:LAYA_PORT = "$port"
    $log = Join-Path $state "serve-$port.log"

    $process = Start-Process -FilePath $python -ArgumentList "`"$script`"" -WorkingDirectory $layaHome `
        -WindowStyle Hidden -RedirectStandardOutput $log -RedirectStandardError "$log.err" -PassThru
    @{ pid = $process.Id; port = $port; started = (Get-Date).ToString('o') } | ConvertTo-Json | Set-Content $stateFile

    Write-Host "Starting Laya on free port $port (pid $($process.Id)); loading the model can take a minute..."
    $deadline = (Get-Date).AddSeconds(180)
    $ready = $false
    while ((Get-Date) -lt $deadline) {
        if ($process.HasExited) { break }
        if (Test-Health $port) { $ready = $true; break }
        Start-Sleep -Seconds 3
    }

    if ($ready) {
        Write-Host "Laya is ready: http://127.0.0.1:$port  (recorded in $stateFile)"
        return
    }

    # Either it exited (most likely the port was taken in the meantime) or it
    # never answered. Clean up and pick another port.
    Stop-Recorded @{ pid = $process.Id }
    Remove-Item $stateFile -Force -ErrorAction SilentlyContinue
    if (-not $process.HasExited -or $attempt -eq $attempts) {
        throw "Laya did not become ready on port $port. See $log.err"
    }
    Write-Host "Port $port was not usable; trying another."
}
