#Requires -Version 5.1
<#
.SYNOPSIS
Samples the Windows private working set and commit of Gilvave and its descendants.
.EXAMPLE
./scripts/measure-desktop-memory.ps1 -Samples 90 | Export-Csv memory.csv -NoTypeInformation
#>
[CmdletBinding()]
param(
    [ValidateRange(1, 2147483647)] [int] $ProcessId,
    [ValidateRange(1, 86400)] [int] $Samples = 60,
    [ValidateRange(1, 3600)] [int] $IntervalSeconds = 1
)

$ErrorActionPreference = 'Stop'
if ($PSBoundParameters.ContainsKey('ProcessId')) {
    $client = Get-Process -Id $ProcessId
} else {
    $clients = @(Get-Process -Name Gilvave -ErrorAction SilentlyContinue)
    if ($clients.Count -ne 1) {
        throw 'Start a single Gilvave instance or supply its PID with -ProcessId.'
    }
    $client = $clients[0]
}

for ($sample = 0; $sample -lt $Samples; $sample++) {
    if ($sample -gt 0) { Start-Sleep -Seconds $IntervalSeconds }

    # Use one snapshot so a renderer restart cannot count both old and new trees.
    $processes = Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process
    $root = $processes | Where-Object IDProcess -EQ $client.Id
    if ($client.HasExited -or !$root) { break }

    $tree = @{ $root.IDProcess = $root }
    do {
        $previousCount = $tree.Count
        foreach ($process in $processes) {
            $parent = $tree[$process.CreatingProcessID]
            # In the raw counter class ElapsedTime is the process start timestamp.
            if ($parent -and $process.ElapsedTime -ge $parent.ElapsedTime) {
                $tree[$process.IDProcess] = $process
            }
        }
    } while ($tree.Count -gt $previousCount)

    $resident = ($tree.Values | Measure-Object WorkingSetPrivate -Sum).Sum
    $committed = ($tree.Values | Measure-Object PrivateBytes -Sum).Sum
    [pscustomobject]@{
        Time = (Get-Date).ToString('o')
        ProcessId = $client.Id
        Processes = $tree.Count
        HostMiB = [math]::Round($root.WorkingSetPrivate / 1MB, 1)
        PrivateWorkingSetMiB = [math]::Round($resident / 1MB, 1)
        PrivateCommitMiB = [math]::Round($committed / 1MB, 1)
    }
}
