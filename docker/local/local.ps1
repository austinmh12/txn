# Local install of transaction-app with LOCAL-ONLY default credentials.
# Wraps docker-compose.local.yml; see docker/README.md, "Local install".
#
#   .\docker\local\local.ps1 [up]    build and start (migrates, adds the default user)
#   .\docker\local\local.ps1 down    stop; keeps the data
#   .\docker\local\local.ps1 reset   stop and DELETE the local data volume
#   .\docker\local\local.ps1 logs    follow the server log
#   .\docker\local\local.ps1 status  show the containers
param(
    [ValidateSet('up', 'down', 'reset', 'logs', 'status')]
    [string]$Command = 'up'
)

$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$composeFile = Join-Path $root 'docker-compose.local.yml'

function Invoke-Compose {
    docker compose -f $composeFile @args
    if ($LASTEXITCODE -ne 0) {
        throw "docker compose $($args -join ' ') failed (exit code $LASTEXITCODE)"
    }
}

function Get-LocalSetting([string]$Name, [string]$Default) {
    $value = [Environment]::GetEnvironmentVariable($Name)
    if ([string]::IsNullOrEmpty($value)) { $Default } else { $value }
}

switch ($Command) {
    'up' {
        Invoke-Compose up -d --build
        $port = Get-LocalSetting 'TXN_LOCAL_PORT' '3000'
        $user = Get-LocalSetting 'TXN_LOCAL_USER' 'local'
        $password = Get-LocalSetting 'TXN_LOCAL_PASSWORD' 'local-password'
        Write-Host ''
        Write-Host "transaction-app (local) is running: http://127.0.0.1:$port"
        Write-Host "Sign in as '$user' with password '$password'."
        Write-Host 'These are LOCAL-ONLY defaults. Do not use them for a real deployment.' -ForegroundColor Yellow
    }
    'down' { Invoke-Compose down }
    'reset' { Invoke-Compose down -v }
    'logs' { Invoke-Compose logs -f server }
    'status' { Invoke-Compose ps -a }
}
