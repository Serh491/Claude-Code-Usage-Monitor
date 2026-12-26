# Create a Desktop shortcut that launches Claude Desktop together with Claude Code Usage Monitor.
[CmdletBinding()]
param(
    [string]$ShortcutName = 'Claude + Monitor',
    [string]$MonitorPath = '',
    [string]$DesktopPath = ''
)

$ErrorActionPreference = 'Stop'

$vbsPath = Join-Path $PSScriptRoot 'Launch-ClaudeWithMonitor.vbs'
if (-not (Test-Path -LiteralPath $vbsPath -PathType Leaf)) {
    throw "Launcher script not found at '$vbsPath'."
}

if (-not $DesktopPath) {
    $DesktopPath = [Environment]::GetFolderPath('Desktop')
}
if (-not $DesktopPath -or -not (Test-Path -LiteralPath $DesktopPath -PathType Container)) {
    throw "Desktop folder could not be resolved ('$DesktopPath'). Pass -DesktopPath explicitly."
}

function Find-MonitorExecutable([string]$ExplicitPath) {
    if ($ExplicitPath) {
        if (Test-Path -LiteralPath $ExplicitPath -PathType Leaf) {
            return [System.IO.Path]::GetFullPath($ExplicitPath)
        }
        return ''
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

    return ''
}

$wscriptPath = Join-Path $env:SystemRoot 'System32\wscript.exe'
$shortcutPath = Join-Path $DesktopPath ($ShortcutName + '.lnk')

$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $wscriptPath
$shortcut.Arguments = '"' + $vbsPath + '"'
$shortcut.WorkingDirectory = $PSScriptRoot
$shortcut.Description = 'Launch Claude Desktop with Claude Code Usage Monitor'

$iconExe = Find-MonitorExecutable $MonitorPath
if ($iconExe) {
    $shortcut.IconLocation = $iconExe + ',0'
}

$shortcut.Save()
Write-Output ("Created shortcut: " + $shortcutPath)
