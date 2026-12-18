# The real clicks of bench/run.mjs on Windows: read lines from stdin and
# answer each on stdout.
#
#   aim    find the window titled -Title, raise it above the others and
#          put the cursor in the middle of its client area: "ok" or why not
#   click  a left click where the cursor is, only if the cursor is still
#          over that window (never a click on something else): "ok" or why
#          not
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File click.ps1 -Title <title>
param([Parameter(Mandatory)][string]$Title)

Add-Type @"
using System;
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
  [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);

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

  public static string Click() {
    if (!Over()) return "the cursor is not over the window";
    mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); // left down
    mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); // left up
    return "ok";
  }
}
"@

[Console]::Out.WriteLine("ready")
[Console]::Out.Flush()
while ($null -ne ($line = [Console]::In.ReadLine())) {
  switch ($line) {
    "aim" { $answer = [ErkClick]::Aim($Title) }
    "click" { $answer = [ErkClick]::Click() }
    default { $answer = "unknown: $line" }
  }
  [Console]::Out.WriteLine($answer)
  [Console]::Out.Flush()
}
