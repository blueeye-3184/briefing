param(
    [Parameter(Mandatory)][ValidateSet('prepare','publish','check')][string]$Phase,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
$repo = 'blueeye-3184/briefing'
$gh = 'C:\Program Files\GitHub CLI\gh.exe'
$now = [TimeZoneInfo]::ConvertTimeBySystemTimeZoneId([DateTime]::UtcNow, 'Korea Standard Time')
$day = $now.ToString('yyyy-MM-dd')
$minutes = $now.Hour * 60 + $now.Minute
if (!$DryRun -and ($minutes -lt 360 -or ($Phase -eq 'prepare' -and $minutes -ge 497) -or ($Phase -ne 'prepare' -and $minutes -lt 497))) { return }
$workflow = & $gh workflow view daily_briefing.yml --repo $repo --ref main --yaml
if ($LASTEXITCODE) { throw 'Cannot check workflow inputs' }
$staged = [bool]($workflow -match '^      phase:')
if (!$staged -and $Phase -eq 'prepare') { Write-Output 'Waiting for staged workflow'; return }
if ($Phase -eq 'check') {
    $runs = & $gh run list --repo $repo --branch main --workflow daily_briefing.yml --event workflow_dispatch --limit 30 --json displayTitle,status,conclusion | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot check publication status' }
    $published = $runs | Where-Object { $_.displayTitle -like "*$day*" -and $_.displayTitle -like '*publish*' -and ($_.status -ne 'completed' -or $_.conclusion -eq 'success') }
    if (!$staged) {
        $record = Join-Path $PSScriptRoot "publish-$day.txt"
        if (Test-Path -LiteralPath $record) {
            $runId = Get-Content -LiteralPath $record -TotalCount 1
            if ($runId -notmatch '^\d+$') { throw 'Invalid run ID' }
            $state = & $gh run view $runId --repo $repo --json status,conclusion | ConvertFrom-Json
            if ($LASTEXITCODE) { throw 'Cannot check dispatch' }
            $published = $state.status -ne 'completed' -or $state.conclusion -eq 'success'
        }
    }
    if ($published) { Write-Output 'Published or in progress'; return }
    $Phase = 'publish'
}
if ($DryRun) { Write-Output "Would dispatch $Phase $day"; return }
if ($staged) {
    & $gh workflow run daily_briefing.yml --repo $repo --ref main -f "phase=$Phase" -f "report_date=$day"
} else {
    $url = & $gh workflow run daily_briefing.yml --repo $repo --ref main -f "report_date=$day" -f preview_only=false
    if ($url -match '/runs/(\d+)') { Set-Content -LiteralPath (Join-Path $PSScriptRoot "publish-$day.txt") -Value $Matches[1] }
}
if ($LASTEXITCODE) { throw 'Dispatch failed' }
