param(
    [string]$Name = "osu-hub",
    [string]$DatabasePath = (Join-Path $env:APPDATA "app.osuhub.sessionlens\session-lens.sqlite3")
)

$ErrorActionPreference = "Stop"
$serverPath = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "server.py") -ErrorAction Stop).Path
$database = (Resolve-Path -LiteralPath $DatabasePath -ErrorAction Stop).Path

if (-not (Get-Command codex -ErrorAction SilentlyContinue)) {
    throw "Codex CLI was not found in PATH."
}
if (-not (Get-Command python -ErrorAction SilentlyContinue)) {
    throw "Python was not found in PATH."
}

$configuredServers = (& codex mcp list 2>$null | Out-String)
if ($configuredServers -match "(?m)^\s*$([regex]::Escape($Name))\s+") {
    throw "MCP server '$Name' already exists. Run 'codex mcp remove $Name' before reinstalling it."
}

& codex mcp add $Name --env "OSU_HUB_DB_PATH=$database" -- python $serverPath
if ($LASTEXITCODE -ne 0) {
    throw "Could not add MCP server '$Name'."
}

Write-Host "Installed read-only MCP server '$Name'."
Write-Host "Restart Codex, then use /mcp to verify the connection."
