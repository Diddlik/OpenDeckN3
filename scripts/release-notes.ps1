#Requires -Version 7
<#
.SYNOPSIS
Writes the release notes for the checked-out commit to a file.

.DESCRIPTION
Collects the files added to release-notes/ since the previous v* tag: one file per
ticket, one bullet per line, duplicates skipped. Without any such file the fallback text is
written. Commit subjects and ticket titles are never published.
Needs the full history including tags (checkout with fetch-depth: 0).
#>
param(
    [Parameter(Mandatory)][string]$OutFile,
    [string]$Heading = '',
    [string]$Fallback = 'Maintenance release.',
    # Google Play accepts at most 500 characters. Only whole entries are written.
    [int]$MaxLength = [int]::MaxValue
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
# Git writes UTF-8; without this, Windows decodes umlauts wrongly.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$repoRoot = Split-Path $PSScriptRoot
$notesPath = 'release-notes/'

function Invoke-Git {
    $output = & git -C $repoRoot -c core.quotepath=false @args
    if ($LASTEXITCODE -ne 0) { throw "git $($args -join ' ') failed with exit code $LASTEXITCODE." }
    $output
}

if ((Invoke-Git rev-parse --is-shallow-repository) -eq 'true') { throw 'The release notes need the full history (fetch-depth: 0).' }

# HEAD^ skips the tag of this release. The first release has no previous tag and takes every note.
$previous = & git -C $repoRoot describe --tags --abbrev=0 --match 'v*' 'HEAD^' 2>$null
$files = if ($LASTEXITCODE -eq 0 -and $previous) {
    Invoke-Git diff --name-only --no-renames --diff-filter=A $previous HEAD -- $notesPath
} else {
    Invoke-Git ls-tree -r --name-only HEAD -- $notesPath
}

$text = $Heading ? "$Heading`n`n" : ''
$seen = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($file in $files | Where-Object { $_ -like '*.md' }) {
    foreach ($line in Invoke-Git show "HEAD:$file") {
        $entry = ($line.Trim([char]0xFEFF, ' ', "`t") -replace '^[-*]\s+', '').Trim()
        if (-not $entry -or $seen.Contains($entry)) { continue }
        if ($text.Length + $entry.Length + 3 -gt $MaxLength) {
            Write-Warning "Left out, longer than $MaxLength characters in total: $entry"
            continue
        }
        [void]$seen.Add($entry)
        $text += "- $entry`n"
    }
}

if ($seen.Count -eq 0) {
    Write-Warning "No release notes added to $notesPath since '$previous'."
    $text = "$Fallback`n"
}

$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutFile)
[System.IO.Directory]::CreateDirectory((Split-Path $target)) | Out-Null
[System.IO.File]::WriteAllText($target, $text, [System.Text.UTF8Encoding]::new($false))
# A failed 'git describe' must not fail the calling CI step.
exit 0
