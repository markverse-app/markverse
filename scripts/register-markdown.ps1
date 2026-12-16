# Current-user Windows Markdown file association registration for MarkVerse.
# Registers MarkVerse in "Open with" and Windows "Default apps" (HKCU, no admin required).
# Usage:
#   .\register-markdown.ps1                  # Register MarkVerse for .md / .markdown / .mdown / .mkd / .mdx
#   .\register-markdown.ps1 -OpenDefaultApps # Register and open Windows Default Apps settings
#   .\register-markdown.ps1 -Unregister      # Remove current-user registration
#   .\register-markdown.ps1 -ExePath <path>  # Explicitly specify markverse.exe
param(
    [string]$ExePath,
    [switch]$Unregister,
    [switch]$OpenDefaultApps
)

$ErrorActionPreference = 'Stop'

$progId = 'MarkVerse.md'
$appName = 'MarkVerse'
$extensions = @('.md', '.markdown', '.mdown', '.mkd', '.mdx')
$classesRoot = 'HKCU:\Software\Classes'
$progIdKey = Join-Path $classesRoot $progId
$appExeKey = Join-Path $classesRoot 'Applications\markverse.exe'
$dirShellKey = Join-Path $classesRoot 'Directory\shell\MarkVerse'
$dirBgShellKey = Join-Path $classesRoot 'Directory\Background\shell\MarkVerse'
$capabilitiesRel = 'Software\MarkVerse\Capabilities'
$capabilitiesKey = 'HKCU:\' + $capabilitiesRel
$registeredAppsKey = 'HKCU:\Software\RegisteredApplications'

function Notify-ShellAssociationsChanged {
    if (-not ('MarkVerseShellNotify' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MarkVerseShellNotify {
    [DllImport("shell32.dll", CharSet = CharSet.Auto, SetLastError = true)]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
'@
    }
    # SHCNE_ASSOCCHANGED (0x08000000), SHCNF_IDLIST (0x0000)
    [MarkVerseShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
}

function Resolve-MarkVerseExe {
    param([string]$ExplicitPath)
    if ($ExplicitPath) {
        $resolved = (Resolve-Path -LiteralPath $ExplicitPath -ErrorAction Stop).Path
        if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) {
            throw "Executable not found: $ExplicitPath"
        }
        return $resolved
    }

    $repoRoot = Split-Path $PSScriptRoot -Parent
    $candidates = @(
        (Join-Path $PSScriptRoot 'markverse.exe'),
        (Join-Path $repoRoot 'target\release\markverse.exe'),
        (Join-Path $repoRoot 'target\debug\markverse.exe')
    )
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }
    throw 'Could not locate markverse.exe. Place this script beside markverse.exe or pass -ExePath.'
}

if ($Unregister) {
    if (Test-Path -LiteralPath $registeredAppsKey) {
        Remove-ItemProperty -LiteralPath $registeredAppsKey -Name $appName -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $capabilitiesKey) {
        Remove-Item -LiteralPath $capabilitiesKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $progIdKey) {
        Remove-Item -LiteralPath $progIdKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $appExeKey) {
        Remove-Item -LiteralPath $appExeKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $dirShellKey) {
        Remove-Item -LiteralPath $dirShellKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $dirBgShellKey) {
        Remove-Item -LiteralPath $dirBgShellKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    foreach ($ext in $extensions) {
        $openWithProgids = Join-Path $classesRoot ($ext + '\OpenWithProgids')
        if (Test-Path -LiteralPath $openWithProgids) {
            Remove-ItemProperty -LiteralPath $openWithProgids -Name $progId -ErrorAction SilentlyContinue
        }
        $openWithList = Join-Path $classesRoot ($ext + '\OpenWithList\markverse.exe')
        if (Test-Path -LiteralPath $openWithList) {
            Remove-Item -LiteralPath $openWithList -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    Notify-ShellAssociationsChanged
    Write-Host 'MarkVerse file associations have been removed.'
    return
}

$exe = Resolve-MarkVerseExe -ExplicitPath $ExePath
$openCommand = '"' + $exe + '" "%1"'
$appIcon = '"' + $exe + '",0'
$docIcon = '"' + $exe + '",1'

# 1. ProgID (document icon + open command)
New-Item -Path (Join-Path $progIdKey 'DefaultIcon') -Force | Out-Null
New-Item -Path (Join-Path $progIdKey 'shell\open\command') -Force | Out-Null
Set-Item -Path $progIdKey -Value 'Markdown Document'
Set-ItemProperty -Path $progIdKey -Name 'FriendlyTypeName' -Value 'Markdown Document'
Set-Item -Path (Join-Path $progIdKey 'DefaultIcon') -Value $docIcon
Set-Item -Path (Join-Path $progIdKey 'shell\open\command') -Value $openCommand

# 2. Applications\markverse.exe (Open With friendly name + app icon + supported types)
New-Item -Path (Join-Path $appExeKey 'DefaultIcon') -Force | Out-Null
New-Item -Path (Join-Path $appExeKey 'shell\open\command') -Force | Out-Null
New-Item -Path (Join-Path $appExeKey 'SupportedTypes') -Force | Out-Null
Set-ItemProperty -Path $appExeKey -Name 'FriendlyAppName' -Value $appName
Set-ItemProperty -Path $appExeKey -Name 'ApplicationCompany' -Value $appName
Set-Item -Path (Join-Path $appExeKey 'DefaultIcon') -Value $appIcon
Set-Item -Path (Join-Path $appExeKey 'shell\open\command') -Value $openCommand

# 2b. Explorer folder & folder-background context menu ("Open with MarkVerse")
New-Item -Path (Join-Path $dirShellKey 'command') -Force | Out-Null
Set-Item -Path $dirShellKey -Value 'Open with MarkVerse'
Set-ItemProperty -Path $dirShellKey -Name 'Icon' -Value $appIcon
Set-Item -Path (Join-Path $dirShellKey 'command') -Value $openCommand

New-Item -Path (Join-Path $dirBgShellKey 'command') -Force | Out-Null
Set-Item -Path $dirBgShellKey -Value 'Open with MarkVerse'
Set-ItemProperty -Path $dirBgShellKey -Name 'Icon' -Value $appIcon
Set-Item -Path (Join-Path $dirBgShellKey 'command') -Value ('"' + $exe + '" "%V"')

# 3. Per-extension OpenWithProgids + OpenWithList
foreach ($ext in $extensions) {
    Set-ItemProperty -Path (Join-Path $appExeKey 'SupportedTypes') -Name $ext -Value ''
    $openWithProgids = Join-Path $classesRoot ($ext + '\OpenWithProgids')
    New-Item -Path $openWithProgids -Force | Out-Null
    Set-ItemProperty -Path $openWithProgids -Name $progId -Value ''

    $openWithList = Join-Path $classesRoot ($ext + '\OpenWithList\markverse.exe')
    New-Item -Path $openWithList -Force | Out-Null
}

# 4. Windows Default Apps registration (Capabilities + RegisteredApplications)
$fileAssocKey = Join-Path $capabilitiesKey 'FileAssociations'
New-Item -Path $fileAssocKey -Force | Out-Null
Set-ItemProperty -Path $capabilitiesKey -Name 'ApplicationName' -Value $appName
Set-ItemProperty -Path $capabilitiesKey -Name 'ApplicationDescription' -Value 'Local-first Markdown editor'
Set-ItemProperty -Path $capabilitiesKey -Name 'ApplicationIcon' -Value $appIcon
foreach ($ext in $extensions) {
    Set-ItemProperty -Path $fileAssocKey -Name $ext -Value $progId
}
New-Item -Path $registeredAppsKey -Force | Out-Null
Set-ItemProperty -Path $registeredAppsKey -Name $appName -Value $capabilitiesRel

Notify-ShellAssociationsChanged

Write-Host "Registered MarkVerse ($exe) in Windows Open With and Default Apps."
Write-Host 'To set MarkVerse as default, choose "Always" in Open With or use Windows Settings -> Apps -> Default apps.'

if ($OpenDefaultApps) {
    Start-Process 'ms-settings:defaultapps?registeredAppUser=MarkVerse'
}
