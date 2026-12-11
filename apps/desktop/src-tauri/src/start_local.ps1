$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'SKWAD Office Dev'
$ports = Get-Content (Join-Path $root 'ports.json') -Raw | ConvertFrom-Json
$bin = Join-Path $env:ProgramFiles 'PostgreSQL\16\bin'
$bindAddress = "127.0.0.1:$([uint16]$ports.serverPort)"
$dbPort = [uint16]$ports.dbPort
$health = "http://$bindAddress/health"

function Test-SkwadReady {
    try {
        $response = Invoke-RestMethod $health -TimeoutSec 3 -MaximumRedirection 0
        return $null -ne $response.apiVersion
    } catch { return $false }
}

# Serialize launches so concurrent clients cannot race to start the database.
$mutex = [Threading.Mutex]::new($false, "Local\SkwadOfficeStart-$dbPort")
try {
    try { $locked = $mutex.WaitOne(120000) }
    catch [Threading.AbandonedMutexException] { $locked = $true }
    if (!$locked) { throw 'Another local startup timed out.' }
    $data = Join-Path $root 'pg'
    & "$bin\pg_ctl.exe" -D $data status *> $null
    if ($LASTEXITCODE -ne 0) {
        & "$bin\pg_ctl.exe" -D $data -l "$root\postgres.log" -o "-h 127.0.0.1 -p $dbPort" -w start
        if ($LASTEXITCODE) { throw 'PostgreSQL failed to start. See postgres.log.' }
    }
    if (Test-SkwadReady) { return }
    $env:SKWAD_SERVER_BIND = $bindAddress
    $env:SKWAD_SERVER_LIBRARY = "$root\library"
    $env:SKWAD_SERVER_MACHINE_SETTINGS = "$root\machine.json"
    $env:SKWAD_AUTH_FILE = "$root\library\auth\credentials.json"
    $env:SKWAD_SERVER_MEDIA_ROOTS = "$root\footage"
    $env:SKWAD_SERVER_OUTPUT_ROOTS = "$root\exports"
    $secret = Get-Content "$root\db.secret" | ConvertTo-SecureString
    $password = [Net.NetworkCredential]::new('', $secret).Password
    $env:SKWAD_DATABASE_URL = "postgresql://skwad_dev:${password}@127.0.0.1:$dbPort/postgres"
    $server = Start-Process -FilePath "$env:SKWAD_DESKTOP_DIR\server\skwad-server.exe" -ArgumentList 'run' -WindowStyle Hidden -WorkingDirectory $root -RedirectStandardOutput "$root\server.out" -RedirectStandardError "$root\server.err" -PassThru
    $deadline = [DateTime]::UtcNow.AddSeconds(90)
    do {
        if ($server.HasExited) { throw 'Local SKWAD server exited. See server.err.' }
        if (Test-SkwadReady) { return }
        Start-Sleep -Milliseconds 500
    } while ([DateTime]::UtcNow -lt $deadline)
    throw 'Local SKWAD server did not become ready. See server.err.'
} finally {
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
