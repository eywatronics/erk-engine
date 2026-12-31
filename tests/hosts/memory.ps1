<#
.SYNOPSIS
The memory of the bindings' README example in each host language (M6.6):
C, Python, Go, Node.js and Bun, with the GPU and on the CPU, and each
runtime's own share.

.DESCRIPTION
M1.0's method: once the example's window is shown ("Merhaba Erk", 360x160,
the same page in every language), three seconds later, the private bytes,
the working set and the peak working set of the process tree. The window is
shown just before its first frame (Erk shows it once its accessibility
adapter is made); the first frame follows within tens of milliseconds.

Each language's runtime alone (Python with nothing imported, Go built with
cgo and without Erk, Node and Bun with nothing loaded) is measured the same
way, at the same time after its start as its window took plus three
seconds. The example's working set less the runtime's is what Erk and the
binding add. Its private bytes less the runtime's are not, for runtimes
with a heap of their own: Go, V8 and JavaScriptCore commit their heaps
differently once Erk is loaded (M6.6's notes). C is the floor: Erk with
nothing else in the process.

Each case is measured with DevTools closed, as above, and open (M7.7): half
a second after the window is shown the script sends it F12, and the three
seconds count from DevTools' own window. The key is posted to the window,
not typed: the measurement needs neither the focus nor the mouse.

Every round runs every case once, in an order that changes from round to
round; the report gives each figure's median over the rounds. Not a bar:
information (M6 plan, M6.6).

Windows only, by hand, like tests/memory-compare: it opens windows. Before
the first run, stage the bindings and build the programs:

    cargo build --release -p erk-ffi
    bash tests/hosts/stage.sh target/release/erk_ffi.dll $env:TEMP\erk-hosts

-Python must be an interpreter, not a virtual environment's launcher (which
runs the interpreter as a second process), able to import cffi: give the
environment's site-packages as -PythonPath.

.EXAMPLE
pwsh tests/hosts/memory.ps1 -Hosts $env:TEMP\erk-hosts -Python py -PythonPath .venv\Lib\site-packages
#>
param(
    [Parameter(Mandatory)][string]$Hosts,
    [string]$Python = "python",
    [string]$PythonPath = "",
    [string]$Node = "node",
    [string]$Bun = "bun",
    [int]$Rounds = 5,
    [double]$After = 3,
    # Report from the measurements a run saved, without measuring again.
    [string]$From,
    [string]$Save = "$PSScriptRoot\..\..\target\hosts-memory.json"
)

$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Runtime.InteropServices;

public static class ErkF12 {
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

  // The window of `process` titled `title`, or zero.
  public static IntPtr Find(string title, int process) {
    IntPtr at = IntPtr.Zero;
    while ((at = FindWindowExW(IntPtr.Zero, at, null, title)) != IntPtr.Zero) {
      uint owner;
      GetWindowThreadProcessId(at, out owner);
      if (owner == (uint)process) return at;
    }
    return IntPtr.Zero;
  }

  // F12 down and up (scan code 0x58), as the keyboard's messages come.
  public static bool Press(IntPtr window) {
    return PostMessageW(window, 0x0100, new IntPtr(0x7B), new IntPtr(0x00580001))
        && PostMessageW(window, 0x0101, new IntPtr(0x7B), new IntPtr(unchecked((int)0xC0580001)));
  }
}
"@
$Hosts = (Resolve-Path $Hosts).Path
$title = "Merhaba Erk"

# Every case: the language, how it draws, and the program.
$cases = @(
    @{ host = "C"; exe = "$Hosts\c\counter.exe"; dir = "$Hosts\c"; gpu = @(); cpu = @("--cpu") },
    @{ host = "Python"; exe = $Python; dir = "$Hosts\python"; gpu = @("bench\window.py"); cpu = @("bench\window.py", "--cpu"); bare = @("bench\window.py", "--bare") },
    @{ host = "Go"; exe = "$Hosts\go\bin\window.exe"; dir = "$Hosts\go\bin"; gpu = @(); cpu = @("-cpu"); bareExe = "$Hosts\go\bin\bare.exe" },
    @{ host = "Node"; exe = $Node; dir = "$Hosts\node\node"; gpu = @("bench\window.ts"); cpu = @("bench\window.ts", "--cpu"); bare = @("bench\window.ts", "--bare") },
    @{ host = "Bun"; exe = $Bun; dir = "$Hosts\node\node"; gpu = @("bench\window.ts"); cpu = @("bench\window.ts", "--cpu"); bare = @("bench\window.ts", "--bare") }
)

# The process `root` and every process it started, and they started; only
# those started after `root` (Windows reuses process ids). Not conhost.exe:
# Windows gives a console program whose output is redirected a console host
# of its own (2 MB private), the program's in no language.
function Get-Tree([int]$root) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CreationDate
    $born = ($all | Where-Object { $_.ProcessId -eq $root }).CreationDate
    $ids = [System.Collections.Generic.List[int]]::new()
    $ids.Add($root)
    for ($at = 0; $at -lt $ids.Count; $at++) {
        foreach ($child in $all | Where-Object { $_.ParentProcessId -eq $ids[$at] -and $_.CreationDate -ge $born }) {
            if (-not $ids.Contains([int]$child.ProcessId)) { $ids.Add([int]$child.ProcessId) }
        }
    }
    $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue } |
        Where-Object { $_.ProcessName -ne "conhost" }
}

# Open DevTools in the window of one of the processes `ids`, and wait for
# its window.
function Open-DevTools([int[]]$ids) {
    $process = $ids | Where-Object { [ErkF12]::Find($title, $_) -ne [IntPtr]::Zero } | Select-Object -First 1
    if (-not $process) { throw "no process of $ids has the window" }
    Start-Sleep -Milliseconds 500
    if (-not [ErkF12]::Press([ErkF12]::Find($title, $process))) { throw "F12 was not sent" }
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ([ErkF12]::Find("DevTools — $title", $process) -eq [IntPtr]::Zero) {
        if ($clock.Elapsed.TotalSeconds -gt 10) { throw "F12 opened no DevTools in 10 s" }
        Start-Sleep -Milliseconds 10
    }
}

# Start `exe`; once its window is shown (or, with no window, after `wait`
# seconds), and DevTools' with `open`, wait $After seconds and read the
# tree's memory.
function Measure-Case([string]$exe, [string[]]$arguments, [string]$dir, [double]$wait, [bool]$open) {
    $log = [System.IO.Path]::GetTempFileName()
    $start = @{ FilePath = $exe; WorkingDirectory = $dir; PassThru = $true
        RedirectStandardOutput = $log; RedirectStandardError = "$log.err" }
    $arguments = @($arguments | Where-Object { $_ })
    # Start-Process refuses an empty list.
    if ($arguments.Count) { $start.ArgumentList = $arguments }
    $started = Start-Process @start
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        if ($wait -lt 0) {
            # The program's own process every 10 ms; its tree, slow to list,
            # every quarter of a second.
            for ($poll = 0; ; $poll++) {
                $started.Refresh()
                if ($started.MainWindowTitle -eq $title) { break }
                if ($poll % 25 -eq 24 -and (Get-Tree $started.Id | Where-Object { $_.MainWindowTitle -eq $title })) { break }
                if ($started.HasExited -or $clock.Elapsed.TotalSeconds -gt 30) {
                    throw "no window from $exe $arguments in 30 s: $(Get-Content -Raw "$log.err")"
                }
                Start-Sleep -Milliseconds 10
            }
            $shown = $clock.Elapsed.TotalSeconds
            if ($open) { Open-DevTools @(Get-Tree $started.Id | ForEach-Object { $_.Id }) }
        } else {
            Start-Sleep -Milliseconds ([int]($wait * 1000))
            $shown = $wait
        }
        Start-Sleep -Milliseconds ([int]($After * 1000))
        if ($started.HasExited) { throw "$exe $arguments ended: $(Get-Content -Raw "$log.err")" }
        $tree = @(Get-Tree $started.Id)
        [pscustomobject]@{
            shown = $shown
            processes = $tree.Count
            private = ($tree | Measure-Object PrivateMemorySize64 -Sum).Sum
            working = ($tree | Measure-Object WorkingSet64 -Sum).Sum
            peak = ($tree | Measure-Object PeakWorkingSet64 -Sum).Sum
        }
    } finally {
        Get-Tree $started.Id | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
        Remove-Item $log, "$log.err" -ErrorAction SilentlyContinue
    }
}

$rows = @()
if ($From) {
    $rows = @(Get-Content $From -Raw | ConvertFrom-Json)
} else {
    if ($PythonPath) { $env:PYTHONPATH = (Resolve-Path $PythonPath).Path }
    foreach ($exe in @("$Hosts\c\counter.exe", "$Hosts\go\bin\window.exe", "$Hosts\go\bin\bare.exe")) {
        if (-not (Test-Path $exe)) { throw "not found: $exe (run tests/hosts/stage.sh)" }
    }
    for ($round = 0; $round -lt $Rounds; $round++) {
        # A different order each round: the first case of a round does not
        # always pay for a cold file cache.
        $order = @(0..($cases.Count - 1) | ForEach-Object { $cases[($_ + $round) % $cases.Count] })
        foreach ($case in $order) {
            $modes = if ($round % 2) { @("cpu", "gpu", "cpu open", "gpu open") } else { @("gpu open", "cpu open", "gpu", "cpu") }
            $shownCpu = $null
            foreach ($mode in $modes) {
                Write-Host "round $($round + 1), $($case.host), $mode..."
                $m = Measure-Case $case.exe $case[$mode.Split(" ")[0]] $case.dir -1 $mode.EndsWith("open")
                if ($mode -eq "cpu") { $shownCpu = $m.shown }
                $rows += [pscustomobject]@{ round = $round; host = $case.host; mode = $mode; shown = $m.shown
                    processes = $m.processes; private = $m.private; working = $m.working; peak = $m.peak }
            }
            if ($case.bare -or $case.bareExe) {
                Write-Host "round $($round + 1), $($case.host), alone..."
                $exe = if ($case.bareExe) { $case.bareExe } else { $case.exe }
                $m = Measure-Case $exe @($case.bare) $case.dir $shownCpu $false
                $rows += [pscustomobject]@{ round = $round; host = $case.host; mode = "alone"; shown = $m.shown
                    processes = $m.processes; private = $m.private; working = $m.working; peak = $m.peak }
            }
        }
    }
    New-Item -ItemType Directory -Force (Split-Path $Save) | Out-Null
    $rows | ConvertTo-Json | Set-Content -Encoding utf8 $Save
}

function Get-Median([double[]]$values) {
    $sorted = @($values | Sort-Object)
    if ($sorted.Count -eq 0) { return $null }
    $sorted[[int][Math]::Floor($sorted.Count / 2)]
}
$mb = { param($bytes) if ($null -eq $bytes) { "-" } else { "{0:N1}" -f ($bytes / 1MB) } }
$median = { param($host_, $mode, $field) Get-Median @($rows | Where-Object { $_.host -eq $host_ -and $_.mode -eq $mode } | ForEach-Object { $_.$field }) }

"Medians of $(@($rows | Select-Object -ExpandProperty round -Unique).Count) rounds, MB: private / working set / peak working set."
""
"| Host | GPU | CPU | Runtime alone | CPU less the runtime: private / working set | Processes |"
"|---|---|---|---|---|---|"
foreach ($case in $cases) {
    $h = $case.host
    $cell = { param($mode) "$(& $mb (& $median $h $mode private)) / $(& $mb (& $median $h $mode working)) / $(& $mb (& $median $h $mode peak))" }
    $alone = if ($case.bare -or $case.bareExe) { & $cell "alone" } else { "-" }
    $added = if ($case.bare -or $case.bareExe) {
        "$(& $mb ((& $median $h cpu private) - (& $median $h alone private))) / $(& $mb ((& $median $h cpu working) - (& $median $h alone working)))"
    } else { "-" }
    $processes = (@($rows | Where-Object { $_.host -eq $h } | Select-Object -ExpandProperty processes -Unique) | Sort-Object) -join ", "
    "| $h | $(& $cell gpu) | $(& $cell cpu) | $alone | $added | $processes |"
}
""
"DevTools open, and what it adds to the same window with it closed (private / working set)."
""
"| Host | GPU, open | It adds | CPU, open | It adds |"
"|---|---|---|---|---|"
foreach ($case in $cases) {
    $h = $case.host
    $open = { param($mode) "$(& $mb (& $median $h "$mode open" private)) / $(& $mb (& $median $h "$mode open" working)) / $(& $mb (& $median $h "$mode open" peak))" }
    $adds = { param($mode) "$(& $mb ((& $median $h "$mode open" private) - (& $median $h $mode private))) / $(& $mb ((& $median $h "$mode open" working) - (& $median $h $mode working)))" }
    "| $h | $(& $open gpu) | $(& $adds gpu) | $(& $open cpu) | $(& $adds cpu) |"
}
""
"Window shown after (median, s): " + (($cases | ForEach-Object { "$($_.host) {0:N2}" -f (& $median $_.host cpu shown) }) -join ", ")
