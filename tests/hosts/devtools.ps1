<#
.SYNOPSIS
DevTools on the README example of each host language, driven with the
mouse and the keyboard (M7.7).

.DESCRIPTION
What no headless test covers: the operating system's own input reaching
two windows of one process. For each host the script starts the example
and does what a person would, checking each step before the next:

  1. a click on the page's button counts (the page works);
  2. F12 opens DevTools in a second window;
  3. the pick button, then a click on the page's button, selects it: the
     click does not count, and Layout shows the button's own size;
  4. the pick button, then a click beside the button, selects <body>, and
     Styles shows its margin; the margin is edited and the page moves;
  5. the button, where it is now, still counts;
  6. Performance lists a frame and its stages;
  7. F12 in DevTools' window closes it, F12 on the page opens it again;
  8. the page's window closes and the process ends without an error.

What the windows show is read through their accessibility trees. A text
has no place there (Erk gives only elements theirs), so what is clicked in
DevTools is found where its style sheets put it (Segoe UI's widths for the
tabs); a click that missed fails the step that reads what it shows. Clicks
and keys go in as input (mouse_event, keybd_event), each only if the
window it is meant for is under the cursor or has the focus; otherwise the
script stops rather than click on something else.

Windows only, by hand, like memory.ps1, on a desktop nobody else is using.
Stage the bindings first:

    cargo build --release -p erk-ffi -p erk-shell
    bash tests/hosts/stage.sh target/release/erk_ffi.dll $env:TEMP\erk-hosts

The Rust host is `erk` itself, with -Shell: its page is a file without a
click handler, so the steps that count are left out, and --watch is tried
in their place: a style sheet saved while the window is open moves the
button.

.EXAMPLE
pwsh tests/hosts/devtools.ps1 -Hosts $env:TEMP\erk-hosts -Shell target\release\erk.exe -Python py -PythonPath .venv\Lib\site-packages
#>
param(
    [Parameter(Mandatory)][string]$Hosts,
    [string]$Shell = "",
    [string]$Python = "python",
    [string]$PythonPath = "",
    [string]$Node = "node",
    [string]$Bun = "bun",
    # Only these hosts.
    [string[]]$Only = @(),
    # Save a picture of DevTools' window at each step here.
    [string]$Pictures = ""
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Threading;

public static class ErkInput {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out RECT rect);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref POINT point);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT point);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT point);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code, uint type);

  // Every coordinate here is a physical pixel, as UI Automation gives them.
  static void Physical() { SetThreadDpiAwarenessContext(new IntPtr(-4)); }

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

  public static double Scale(IntPtr window) { return GetDpiForWindow(window) / 96.0; }

  // Put the window there, above every other.
  public static void Place(IntPtr window, int x, int y) {
    Physical();
    SetWindowPos(window, new IntPtr(-1), x, y, 0, 0, 0x0001 | 0x0040); // TOPMOST; NOSIZE, SHOWWINDOW
  }

  // The window's client area on the screen: left, top, width, height.
  public static int[] Client(IntPtr window) {
    Physical();
    RECT rect;
    GetClientRect(window, out rect);
    POINT corner = new POINT();
    ClientToScreen(window, ref corner);
    return new int[] { corner.X, corner.Y, rect.Right, rect.Bottom };
  }

  // Why a click now would not land on `window`, or "".
  static string Missed(IntPtr window, int x, int y) {
    POINT at;
    if (!GetCursorPos(out at)) return "the cursor's place is unknown";
    if (Math.Abs(at.X - x) > 2 || Math.Abs(at.Y - y) > 2)
      return "someone moved the mouse to " + at.X + ", " + at.Y;
    IntPtr under = GetAncestor(WindowFromPoint(at), 2); // GA_ROOT
    if (under == window) return "";
    uint process;
    GetWindowThreadProcessId(under, out process);
    return "a window of process " + process + " covers it";
  }

  // A left click at a point of the screen, if `window` is there: "", or
  // why not.
  public static string Click(IntPtr window, int x, int y) {
    Physical();
    SetCursorPos(x, y);
    // A move there and back: the window learns where the cursor is from
    // moves, and SetCursorPos alone sends none.
    mouse_event(0x0001, 1, 0, 0, UIntPtr.Zero);
    mouse_event(0x0001, -1, 0, 0, UIntPtr.Zero);
    Thread.Sleep(60);
    string missed = Missed(window, x, y);
    if (missed != "") return missed;
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); // left down
    Thread.Sleep(30);
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); // left up
    return "";
  }

  // Press `keys` together, if `window` has the focus.
  public static bool Press(IntPtr window, params byte[] keys) {
    if (GetForegroundWindow() != window) return false;
    foreach (byte key in keys) keybd_event(key, (byte)MapVirtualKeyW(key, 0), 0, UIntPtr.Zero);
    Thread.Sleep(20);
    for (int at = keys.Length - 1; at >= 0; at--)
      keybd_event(keys[at], (byte)MapVirtualKeyW(keys[at], 0), 0x0002, UIntPtr.Zero); // up
    return true;
  }

  public static void Close(IntPtr window) { PostMessageW(window, 0x0010, IntPtr.Zero, IntPtr.Zero); }
}
"@

$Hosts = (Resolve-Path $Hosts).Path
$F12 = 0x7B

# Try `get` until it gives something, for at most five seconds.
function Wait-For([string]$what, [scriptblock]$get) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        try { $got = & $get } catch [System.Windows.Automation.ElementNotAvailableException] { $got = $null }
        if ($got) { return $got }
        if ($clock.Elapsed.TotalSeconds -gt 5) { throw "waited 5 s for $what" }
        Start-Sleep -Milliseconds 30
    }
}

# What the window's accessibility tree says: every named node and where it
# is on the screen.
function Get-Names([IntPtr]$window) {
    $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
    $stack = [System.Collections.Generic.Stack[object]]::new()
    $stack.Push([System.Windows.Automation.AutomationElement]::FromHandle($window))
    while ($stack.Count) {
        $node = $stack.Pop()
        $now = $node.Current
        if ($now.Name) { [pscustomobject]@{ name = $now.Name; box = $now.BoundingRectangle; kind = $now.ControlType.ProgrammaticName } }
        $children = @()
        for ($child = $walker.GetFirstChild($node); $child; $child = $walker.GetNextSibling($child)) { $children += $child }
        [array]::Reverse($children)
        foreach ($child in $children) { $stack.Push($child) }
    }
}

# The first node of `window` whose name matches.
function Find-Name([IntPtr]$window, [string]$pattern) {
    Get-Names $window | Where-Object { $_.name -match $pattern } | Select-Object -First 1
}

function Send-Click([IntPtr]$window, [double]$x, [double]$y) {
    $missed = [ErkInput]::Click($window, [int]$x, [int]$y)
    if ($missed) {
        if ($missed -match "process (\d+)") { $missed += " ($((Get-Process -Id $Matches[1] -ErrorAction SilentlyContinue).ProcessName))" }
        throw "no click at $([int]$x), $([int]$y): $missed"
    }
}

function Send-ClickOn([IntPtr]$window, $node) {
    Send-Click $window ($node.box.X + $node.box.Width / 2) ($node.box.Y + $node.box.Height / 2)
}

function Send-Keys([IntPtr]$window, [byte[]]$keys) {
    if (-not [ErkInput]::Press($window, $keys)) { throw "the window does not have the focus" }
    Start-Sleep -Milliseconds 40
}

function Save-Picture([IntPtr]$window, [string]$name) {
    if (-not $Pictures) { return }
    New-Item -ItemType Directory -Force $Pictures | Out-Null
    Start-Sleep -Milliseconds 150
    $at = [ErkInput]::Client($window)
    $picture = [System.Drawing.Bitmap]::new($at[2], $at[3])
    $graphics = [System.Drawing.Graphics]::FromImage($picture)
    $graphics.CopyFromScreen($at[0], $at[1], 0, 0, $picture.Size)
    $picture.Save((Join-Path (Resolve-Path $Pictures) "$name.png"))
    $graphics.Dispose()
    $picture.Dispose()
}

# DevTools' window of `process`, titled `tools`, put below the page's.
function Wait-DevTools([int]$process, [string]$tools, [IntPtr]$page) {
    $window = Wait-For "DevTools' window" { $w = [ErkInput]::Find($tools, $process); if ($w -ne [IntPtr]::Zero) { $w } }
    $at = [ErkInput]::Client($page)
    [ErkInput]::Place($window, 40, $at[1] + $at[3] + 20)
    Wait-For "DevTools' tabs" { Find-Name $window "^Performance$" } | Out-Null
    $window
}

# Where the parts of DevTools clicked here are in its window, in CSS
# pixels: the pick button and the tabs in the toolbar, and in Styles the
# value of element.style's second declaration.
$parts = @{ pick = 15, 13; Styles = 118, 13; Layout = 238, 13; Performance = 355, 13; margin = 98, 95 }

function Send-ClickPart([IntPtr]$devtools, [string]$part) {
    $at = [ErkInput]::Client($devtools)
    $scale = [ErkInput]::Scale($devtools)
    Send-Click $devtools ($at[0] + $parts[$part][0] * $scale) ($at[1] + $parts[$part][1] * $scale)
    Start-Sleep -Milliseconds 100
}

# One host through the steps of the description; `counts`: its page counts
# clicks.
function Test-Host($case) {
    $log = [System.IO.Path]::GetTempFileName()
    $start = @{ FilePath = $case.exe; WorkingDirectory = $case.dir; PassThru = $true
        RedirectStandardOutput = $log; RedirectStandardError = "$log.err" }
    if ($case.arguments.Count) { $start.ArgumentList = $case.arguments }
    $started = Start-Process @start
    $null = $started.Handle # keeps the exit code readable
    $tools = "DevTools — $($case.title)"
    $done = [System.Collections.Generic.List[string]]::new()
    try {
        $page = Wait-For "the page's window" { $w = [ErkInput]::Find($case.title, $started.Id); if ($w -ne [IntPtr]::Zero) { $w } }
        [ErkInput]::Place($page, 40, 40)
        $scale = [ErkInput]::Scale($page)
        $button = Wait-For "the page's button" { Find-Name $page "^Gönder$" }
        if ($case.counts) {
            Send-ClickOn $page $button
            Wait-For "the first click to count" { Find-Name $page "^1 kez gönderildi\.$" } | Out-Null
            $done.Add("click")
        } else {
            # The page's window takes the focus.
            Send-ClickOn $page $button
        }

        Send-Keys $page $F12
        $devtools = Wait-DevTools $started.Id $tools $page
        $done.Add("F12")

        Send-ClickPart $devtools "pick"
        Send-ClickOn $page $button
        Send-ClickPart $devtools "Layout"
        $size = Wait-For "the button's size in Layout" { Find-Name $devtools "^[\d.]+ × [\d.]+$" }
        Save-Picture $devtools "$($case.host)-layout"
        # The content box: no larger than the button, and all but its
        # padding and border.
        $width, $height = $size.name.Split(" × ") | ForEach-Object { [double]::Parse($_, [cultureinfo]::InvariantCulture) }
        $over = @(($button.box.Width / $scale - $width), ($button.box.Height / $scale - $height))
        if ($over[0] -lt 0 -or $over[0] -gt 20 -or $over[1] -lt 0 -or $over[1] -gt 12) {
            throw "Layout shows $($size.name) for a button of $($button.box.Width / $scale) x $($button.box.Height / $scale)"
        }
        if ($case.counts -and -not (Find-Name $page "^1 kez gönderildi\.$")) { throw "the picking click reached the page" }
        $done.Add("pick, Layout ($($size.name))")

        Send-ClickPart $devtools "pick"
        Send-Click $page ($button.box.Right + 60 * $scale) ($button.box.Y + $button.box.Height / 2)
        Send-ClickPart $devtools "Styles"
        Wait-For "the margin in Styles" { Find-Name $devtools "^24px$" } | Out-Null
        Save-Picture $devtools "$($case.host)-styles"
        Send-ClickPart $devtools "margin"
        Start-Sleep -Milliseconds 200
        Send-Keys $devtools 0x11, 0x41 # Ctrl+A
        foreach ($key in 0x36, 0x30, 0x50, 0x58, 0x0D) { Send-Keys $devtools $key } # 60px, Enter
        $moved = Wait-For "the page to move" {
            $now = Find-Name $page "^Gönder$"
            if ($now -and [Math]::Abs($now.box.X - $button.box.X - 36 * $scale) -le 1.5) { $now }
        }
        Save-Picture $devtools "$($case.host)-styles-edited"
        Save-Picture $page "$($case.host)-page-edited"
        $done.Add("Styles, page moved 36 px")
        if ($case.counts) {
            Send-ClickOn $page $moved
            Wait-For "the second click to count" { Find-Name $page "^2 kez gönderildi\.$" } | Out-Null
        }

        Send-ClickPart $devtools "Performance"
        $frame = Wait-For "a frame in Performance" { Find-Name $devtools "^Frame \d+ at " }
        foreach ($stage in "Style", "Display list", "Raster", "Total") {
            Wait-For "the stage $stage" { Find-Name $devtools "^$stage$" } | Out-Null
        }
        Save-Picture $devtools "$($case.host)-performance"
        $done.Add("Performance ($($frame.name))")

        # From DevTools' own window, which has the focus.
        Send-Keys $devtools $F12
        Wait-For "DevTools to close" { [ErkInput]::Find($tools, $started.Id) -eq [IntPtr]::Zero } | Out-Null
        $moved = Find-Name $page "^Gönder$"
        Send-Click $page ($moved.box.Right + 60 * $scale) ($moved.box.Y + $moved.box.Height / 2)
        Send-Keys $page $F12
        Wait-DevTools $started.Id $tools $page | Out-Null
        $done.Add("closed and opened again")

        if ($case.sheet) {
            Set-Content -Encoding utf8NoBOM $case.sheet "#send { margin-left: 80px; }"
            Wait-For "--watch to show the saved sheet" {
                $now = Find-Name $page "^Gönder$"
                if ($now -and [Math]::Abs($now.box.X - $moved.box.X - 80 * $scale) -le 1.5) { $now }
            } | Out-Null
            $done.Add("--watch")
        }

        # The page's window takes DevTools' with it.
        [ErkInput]::Close($page)
        if (-not $started.WaitForExit(10000)) { throw "still running 10 s after its window closed" }
        if ($started.ExitCode -ne 0) { throw "ended with $($started.ExitCode)" }
        # `erk` says what it draws with; nothing else is said.
        $errors = (Get-Content "$log.err" | Where-Object { $_ -notmatch "^erk: drawing on " }) -join "; "
        if ($errors) { throw "wrote to stderr: $errors" }
        $done.Add("ended with 0")
        [pscustomobject]@{ host = $case.host; passed = $true; steps = $done -join "; " }
    } catch {
        [pscustomobject]@{ host = $case.host; passed = $false
            steps = "$($done -join "; ") THEN $($_.Exception.Message) $(Get-Content -Raw "$log.err" -ErrorAction SilentlyContinue)" }
    } finally {
        if (-not $started.HasExited) { $started.Kill($true); $started.WaitForExit() }
        Remove-Item $log, "$log.err" -ErrorAction SilentlyContinue
    }
}

$title = "Merhaba Erk"
$cases = @(
    @{ host = "C"; exe = "$Hosts\c\counter.exe"; dir = "$Hosts\c"; arguments = @(); title = $title; counts = $true },
    @{ host = "Python"; exe = $Python; dir = "$Hosts\python"; arguments = @("examples\hello.py"); title = $title; counts = $true },
    @{ host = "Go"; exe = "$Hosts\go\bin\hello.exe"; dir = "$Hosts\go\bin"; arguments = @(); title = $title; counts = $true },
    @{ host = "Node"; exe = $Node; dir = "$Hosts\node\node"; arguments = @("examples\counter.ts"); title = $title; counts = $true },
    @{ host = "Bun"; exe = $Bun; dir = "$Hosts\node\node"; arguments = @("examples\counter.ts"); title = $title; counts = $true }
)
$scratch = $null
if ($Shell) {
    # The examples' page as files, with a sheet to save.
    $scratch = New-Item -ItemType Directory (Join-Path ([System.IO.Path]::GetTempPath()) "erk-devtools-$PID")
    $sheet = Join-Path $scratch "page.css"
    Set-Content -Encoding utf8NoBOM $sheet "#send { margin-left: 0; }"
    Set-Content -Encoding utf8NoBOM (Join-Path $scratch "page.html") @"
<link rel="stylesheet" href="page.css">
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
"@
    $cases = @(@{ host = "Rust"; exe = (Resolve-Path $Shell).Path; dir = "$scratch"; arguments = @("--watch", "page.html")
            title = "Erk — page.html"; counts = $false; sheet = $sheet }) + $cases
}
if ($Only) { $cases = @($cases | Where-Object { $Only -contains $_.host }) }

if ($PythonPath) { $env:PYTHONPATH = (Resolve-Path $PythonPath).Path }
# The examples find their package beside them: Python's by its path.
$env:PYTHONPATH = @("$Hosts\python", $env:PYTHONPATH | Where-Object { $_ }) -join ";"
$env:PYTHONIOENCODING = "utf-8"

$results = @()
try {
    foreach ($case in $cases) {
        $result = Test-Host $case
        $results += $result
        Write-Host "$(if ($result.passed) { "pass" } else { "FAIL" })  $($result.host): $($result.steps)"
    }
} finally {
    if ($scratch) { Remove-Item -Recurse -Force $scratch }
}
$failed = @($results | Where-Object { -not $_.passed }).Count
"$($results.Count - $failed) of $($results.Count) hosts passed"
exit [int]($failed -gt 0)
