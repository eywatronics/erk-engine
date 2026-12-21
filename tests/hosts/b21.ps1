<#
.SYNOPSIS
B21 in every host language in one session (M6.6): B1's page built from C,
Python, Go, Node.js and Bun, by single calls and in one batch.

.DESCRIPTION
Each round runs every language's B21 program once, in an order that
changes from round to round (M5.14's method; M6.4 measured this way). Each
program warms up 3 times, measures -Runs times and prints its median and
95th percentile per way; the report gives, per way, the median of the
rounds' medians, the median of their 95th percentiles, and the median over
the 32 000 changes. No bar: the figures are what the bindings' decisions
rest on (M6 plan, decision 5).

Windows only, by hand, from what tests/hosts/stage.sh lays out (see
memory.ps1 for -Python and -PythonPath).

.EXAMPLE
pwsh tests/hosts/b21.ps1 -Hosts $env:TEMP\erk-hosts -Python py -PythonPath .venv\Lib\site-packages
#>
param(
    [Parameter(Mandatory)][string]$Hosts,
    [string]$Python = "python",
    [string]$PythonPath = "",
    [string]$Node = "node",
    [string]$Bun = "bun",
    [int]$Rounds = 5,
    [int]$Runs = 20,
    [string]$From,
    [string]$Save = "$PSScriptRoot\..\..\target\hosts-b21.json"
)

$ErrorActionPreference = "Stop"
$Hosts = (Resolve-Path $Hosts).Path
$changes = 32000
$programs = @(
    @{ host = "C"; exe = "$Hosts\c\b21.exe"; dir = "$Hosts\c"; args = @() },
    @{ host = "Python"; exe = $Python; dir = "$Hosts\python"; args = @("bench\b21.py") },
    @{ host = "Go"; exe = "$Hosts\go\bin\b21.exe"; dir = "$Hosts\go\bin"; args = @() },
    @{ host = "Node"; exe = $Node; dir = "$Hosts\node\node"; args = @("bench\b21.mjs") },
    @{ host = "Bun"; exe = $Bun; dir = "$Hosts\node\node"; args = @("bench\b21.mjs") }
)

$rows = @()
if ($From) {
    $rows = @(Get-Content $From -Raw | ConvertFrom-Json)
} else {
    if ($PythonPath) { $env:PYTHONPATH = (Resolve-Path $PythonPath).Path }
    for ($round = 0; $round -lt $Rounds; $round++) {
        $order = @(0..($programs.Count - 1) | ForEach-Object { $programs[($_ + $round) % $programs.Count] })
        foreach ($program in $order) {
            Write-Host "round $($round + 1), $($program.host)..."
            Push-Location $program.dir
            try {
                $out = & $program.exe @($program.args + "$Runs") 2>&1
                if ($LASTEXITCODE -ne 0) { throw "$($program.host)'s B21 failed: $out" }
            } finally {
                Pop-Location
            }
            # "B21 <host> <way> median <ms> ms  p95 <ms> ms ..."
            $lines = @($out | Where-Object { "$_" -match '^B21 (\S+)\s+(\S+)\s+median\s+([\d.]+) ms\s+p95\s+([\d.]+) ms' })
            if ($lines.Count -eq 0) { throw "no result from $($program.host): $out" }
            foreach ($line in $lines) {
                $null = "$line" -match '^B21 (\S+)\s+(\S+)\s+median\s+([\d.]+) ms\s+p95\s+([\d.]+) ms'
                $rows += [pscustomobject]@{ round = $round; host = $Matches[1]; way = $Matches[2]
                    median = [double]::Parse($Matches[3], [Globalization.CultureInfo]::InvariantCulture)
                    p95 = [double]::Parse($Matches[4], [Globalization.CultureInfo]::InvariantCulture) }
            }
        }
    }
    New-Item -ItemType Directory -Force (Split-Path $Save) | Out-Null
    $rows | ConvertTo-Json | Set-Content -Encoding utf8 $Save
}

function Get-Median([double[]]$values) {
    $sorted = @($values | Sort-Object)
    $sorted[[int][Math]::Floor($sorted.Count / 2)]
}

"Medians of $(@($rows | Select-Object -ExpandProperty round -Unique).Count) rounds, $Runs runs each."
""
"| Host | Way | Median | p95 | A change | Over C's single calls |"
"|---|---|---|---|---|---|"
$floor = Get-Median @($rows | Where-Object { $_.host -eq "C" -and $_.way -eq "calls" } | ForEach-Object { $_.median })
foreach ($key in @($rows | ForEach-Object { "$($_.host)`t$($_.way)" } | Select-Object -Unique)) {
    $h, $way = $key -split "`t"
    $these = @($rows | Where-Object { $_.host -eq $h -and $_.way -eq $way })
    $median = Get-Median @($these | ForEach-Object { $_.median })
    $p95 = Get-Median @($these | ForEach-Object { $_.p95 })
    $over = if ($floor) { "{0:N0} ns" -f (($median - $floor) * 1e6 / $changes) } else { "-" }
    "| $h | $way | {0:N2} ms | {1:N2} ms | {2:N0} ns | $over |" -f $median, $p95, ($median * 1e6 / $changes)
}
