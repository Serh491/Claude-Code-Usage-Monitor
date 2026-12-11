# Launch Claude Desktop (MSIX) together with Claude Code Usage Monitor.
[CmdletBinding()]
param(
    [string]$MonitorPath = '',
    [string]$AppId = 'Claude_pzs8sxrjxfjjc!Claude',
    [string[]]$MonitorArgs = @()
)

$ErrorActionPreference = 'Stop'

function Resolve-MonitorExecutable([string]$ExplicitPath) {
    if ($ExplicitPath) {
        if (-not (Test-Path -LiteralPath $ExplicitPath -PathType Leaf)) {
            throw "Monitor executable not found at '$ExplicitPath'."
        }
        return [System.IO.Path]::GetFullPath($ExplicitPath)
    }

    $repoRoot = Split-Path -Parent $PSScriptRoot
    $candidates = New-Object System.Collections.Generic.List[string]
    $candidates.Add((Join-Path $PSScriptRoot 'claude-code-usage-monitor.exe'))
    $candidates.Add((Join-Path $repoRoot 'claude-code-usage-monitor.exe'))
    $candidates.Add((Join-Path $repoRoot 'target\release\claude-code-usage-monitor.exe'))
    if ($env:LOCALAPPDATA) {
        $candidates.Add((Join-Path $env:LOCALAPPDATA 'Programs\ClaudeCodeUsageMonitor\claude-code-usage-monitor.exe'))
    }

    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return [System.IO.Path]::GetFullPath($candidate)
        }
    }

    $command = Get-Command 'claude-code-usage-monitor.exe' -ErrorAction SilentlyContinue
    if ($command -and $command.Source) {
        return $command.Source
    }

    throw 'Could not locate claude-code-usage-monitor.exe. Pass -MonitorPath or place it next to this script.'
}

$resolvedMonitor = Resolve-MonitorExecutable $MonitorPath

Start-Process -FilePath 'explorer.exe' -ArgumentList "shell:AppsFolder\$AppId"

if ($MonitorArgs.Count -gt 0) {
    Start-Process -FilePath $resolvedMonitor -ArgumentList $MonitorArgs
} else {
    Start-Process -FilePath $resolvedMonitor
}
