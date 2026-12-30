$ErrorActionPreference = 'Stop'
if ((Get-TimeZone).Id -ne 'Korea Standard Time') { throw 'KST required' }
$folder = Join-Path $env:LOCALAPPDATA 'DailyBriefing'
$script = Join-Path $folder 'daily-dispatch.ps1'
$tasks = [ordered]@{prepare='06:00'; publish='08:17'; check='08:30'}
foreach ($phase in $tasks.Keys) {
    if (Get-ScheduledTask -TaskName "DailyBriefing-$phase" -ErrorAction SilentlyContinue) { throw 'Task already exists' }
}
New-Item -Type Directory -Path $folder -Force | Out-Null
if (Test-Path -LiteralPath $script) { throw 'Dispatcher already installed' }
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'daily-dispatch.ps1') -Destination $script
$options = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit (New-TimeSpan -Minutes 5)
$principal = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Limited
foreach ($phase in $tasks.Keys) {
    $action = New-ScheduledTaskAction -Execute "$PSHOME\powershell.exe" -Argument "-WindowStyle Hidden -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File `"$script`" -Phase $phase"
    $start = (Get-Date).Date.AddDays(1).Add([TimeSpan]::Parse($tasks[$phase]))
    $trigger = New-ScheduledTaskTrigger -Daily -At $start
    Register-ScheduledTask -TaskName "DailyBriefing-$phase" -Action $action -Trigger $trigger -Settings $options -Principal $principal | Select-Object TaskName,State
}
