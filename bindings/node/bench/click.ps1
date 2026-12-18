# The real clicks of bench/run.mjs on Windows: read lines from stdin and
# answer each on stdout.
#
#   aim    find the window titled -Title, raise it above the others and
#          put the cursor in the middle of its client area: "ok" or why not
#   click <us>
#          after <us> microseconds, waited by watching the clock rather
#          than sleeping (a sleep ends on the system's timer tick, the same
#          tick a JavaScript timer of the window's ends on, while a person's
#          click falls anywhere between ticks), a left click where the
#          cursor is, only if the cursor is still over that window (never a
#          click on something else): "ok <ns>",
#          <ns> the moment the click went in on the performance counter's
#          clock in nanoseconds, or why not
#   now    the performance counter's clock now, in nanoseconds: the caller
#          learns how its own clock stands to it
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File click.ps1 -Title <title>
param([Parameter(Mandatory)][string]$Title)

Add-Type @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;

public static class ErkClick {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out RECT rect);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr window, ref POINT point);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT point);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT point);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);

  static IntPtr target = IntPtr.Zero;

  public static string Aim(string title) {
    target = FindWindowW(null, title);
    if (target == IntPtr.Zero) return "no window titled " + title;
    RECT rect;
    GetClientRect(target, out rect);
    POINT middle = new POINT { X = (rect.Right - rect.Left) / 2, Y = (rect.Bottom - rect.Top) / 2 };
    ClientToScreen(target, ref middle);
    // Above every other window: Windows may refuse to bring forward the
    // window of a process that is not in front, never to raise it so.
    SetWindowPos(target, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040); // TOPMOST; NOSIZE, NOMOVE, SHOWWINDOW
    SetForegroundWindow(target);
    SetCursorPos(middle.X, middle.Y);
    return Over() ? "ok" : "the window is covered";
  }

  static bool Over() {
    POINT at;
    if (target == IntPtr.Zero || !GetCursorPos(out at)) return false;
    IntPtr under = WindowFromPoint(at);
    return under != IntPtr.Zero && GetAncestor(under, 2) == target; // GA_ROOT
  }

  public static string Click(long micros) {
    long until = Stopwatch.GetTimestamp() + micros * Stopwatch.Frequency / 1000000L;
    while (Stopwatch.GetTimestamp() < until) { }
    if (!Over()) return "the cursor is not over the window";
    // A move first, there and back: the window learns where the cursor is
    // from moves, and SetCursorPos alone sends none.
    mouse_event(0x0001, 1, 0, 0, UIntPtr.Zero); // move
    mouse_event(0x0001, -1, 0, 0, UIntPtr.Zero);
    if (!Over()) return "the cursor is not over the window";
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); // left down
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); // left up
    return "ok " + Now();
  }

  public static string Now() {
    long ticks = Stopwatch.GetTimestamp(), hz = Stopwatch.Frequency;
    return (ticks / hz * 1000000000L + ticks % hz * 1000000000L / hz).ToString();
  }
}
"@

[Console]::Out.WriteLine("ready")
[Console]::Out.Flush()
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $words = $line.Split(" ")
  switch ($words[0]) {
    "aim" { $answer = [ErkClick]::Aim($Title) }
    "click" { $answer = [ErkClick]::Click([long]$words[1]) }
    "now" { $answer = [ErkClick]::Now() }
    default { $answer = "unknown: $line" }
  }
  [Console]::Out.WriteLine($answer)
  [Console]::Out.Flush()
}
