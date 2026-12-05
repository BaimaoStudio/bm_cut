using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public static class ShelfSensor
{
    private const int ClassCursor = -12;
    private const int ArrowCursor = 32512;

    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr previous, string className, string title);

    private delegate bool MonitorCallback(IntPtr monitor, IntPtr dc, ref Rect bounds, IntPtr data);
    [DllImport("user32.dll")]
    private static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonitorCallback callback, IntPtr data);
    [DllImport("user32.dll")]
    private static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")]
    private static extern short GetAsyncKeyState(int key);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);

    [DllImport("user32.dll")]
    private static extern IntPtr GetClassLongPtrW(IntPtr window, int index);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr LoadCursor(IntPtr module, IntPtr name);

    [DllImport("user32.dll")]
    private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr window);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr window, out Rect bounds);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr window);

    [DllImport("user32.dll")]
    private static extern bool GetCursorPos(out Point point);

    [DllImport("user32.dll")]
    private static extern bool SetCursorPos(int x, int y);

    [DllImport("user32.dll")]
    private static extern IntPtr WindowFromPoint(Point point);

    public static bool UsesArrow(uint processId)
    {
        var window = FindOwnedWindow("BmCut.TopSensor", null, processId);
        var arrow = LoadCursor(IntPtr.Zero, new IntPtr(ArrowCursor));
        return window != IntPtr.Zero && arrow != IntPtr.Zero
            && GetClassLongPtrW(window, ClassCursor) == arrow;
    }

    public static int StripCount(uint processId)
    {
        int count = 0;
        IntPtr w = IntPtr.Zero;
        while ((w = FindWindowEx(IntPtr.Zero, w, "BmCut.TopSensor", null)) != IntPtr.Zero) {
            uint owner;
            GetWindowThreadProcessId(w, out owner);
            if (owner == processId) count++;
        }
        return count;
    }

    public static void VerifyHover(uint processId)
    {
        var previousContext = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try
        {
            var sensor = FindOwnedWindow("BmCut.TopSensor", null, processId);
            var drawer = FindOwnedWindow("Tauri Window", "\u968f\u624b\u53f0", processId);
            Rect edge;
            Point original;
            if (!IsWindowVisible(sensor) || !GetWindowRect(sensor, out edge)
                || drawer == IntPtr.Zero || !GetCursorPos(out original))
            {
                throw new InvalidOperationException("The sensor and drawer must be ready on the desktop.");
            }

            var belowStrip = new Point {
                X = (edge.Left + edge.Right) / 2,
                Y = edge.Bottom + (int)Math.Ceiling(2.0 * GetDpiForWindow(sensor) / 96)
            };
            var screen = Displays().Find(r => r.Left <= belowStrip.X && belowStrip.X < r.Right && r.Top == edge.Top);
            if (screen.Bottom <= screen.Top) throw new InvalidOperationException("Cannot locate the strip's display.");
            var away = new Point { X = belowStrip.X, Y = screen.Bottom - 8 };
            var last = original;
            try
            {
                MovePointer(ref last, away);
                WaitForDrawer(drawer, false, away);
                var foreground = GetForegroundWindow();
                MovePointer(ref last, belowStrip);
                if (WindowFromPoint(belowStrip) == sensor)
                    throw new InvalidOperationException("The tolerance area must leave clicks with the window below.");
                WaitForDrawer(drawer, true, belowStrip);
                // Cross the real strip and hold through multiple 500 ms metrics refreshes.
                var top = new Point { X = belowStrip.X, Y = edge.Top };
                MovePointer(ref last, top);
                var timer = Stopwatch.StartNew();
                do
                {
                    if (!PointerAt(top))
                        throw new InvalidOperationException("The mouse moved during the hover test.");
                    if (!IsWindowVisible(drawer))
                        throw new InvalidOperationException("The drawer closed under a stationary pointer.");
                    if (GetForegroundWindow() != foreground)
                        throw new InvalidOperationException("The foreground changed during passive hover.");
                    Thread.Sleep(16);
                } while (timer.ElapsedMilliseconds < 1300);
                MovePointer(ref last, away);
                WaitForDrawer(drawer, false, away);
            }
            finally
            {
                if (PointerAt(last)) SetCursorPos(original.X, original.Y);
            }
        }
        finally
        {
            if (previousContext != IntPtr.Zero) SetThreadDpiAwarenessContext(previousContext);
        }
    }

    private static IntPtr FindOwnedWindow(string className, string title, uint processId)
    {
        var window = IntPtr.Zero;
        while ((window = FindWindowEx(IntPtr.Zero, window, className, title)) != IntPtr.Zero)
        {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == processId) break;
        }
        return window;
    }

    // key = 0 for the modifier tap, or the virtual key of a registered Ctrl + Alt chord.
    public static int VerifyMonitors(uint processId, byte key)
    {
        var context = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try
        {
            var screens = Displays();
            if (StripCount(processId) != screens.Count)
                throw new InvalidOperationException("Expected one native top strip per display.");
            if (screens.Count < 2) return screens.Count;
            var drawer = FindOwnedWindow("Tauri Window", "\u968f\u624b\u53f0", processId);
            Point original;
            if (drawer == IntPtr.Zero || !GetCursorPos(out original) || IsWindowVisible(drawer))
                throw new InvalidOperationException("Start with the test drawer hidden.");
            var last = original;
            try
            {
                foreach (var screen in screens)
                {
                    var top = CenterAt(screen, screen.Top);
                    MovePointer(ref last, top);
                    WaitOnScreen(drawer, screen, last, "top-edge hover");
                    MovePointer(ref last, CenterAt(screen, screen.Bottom - 50));
                    WaitForDrawer(drawer, false, last);
                }
                var first = screens[0];
                var second = screens[1];
                MovePointer(ref last, CenterAt(first, first.Bottom - 50));
                PressDrawerKey(key);
                WaitOnScreen(drawer, first, last, "shortcut opens a closed drawer");
                MovePointer(ref last, CenterAt(second, second.Bottom - 50));
                Thread.Sleep(750);
                WaitOnScreen(drawer, first, last, "ordinary pointer motion preserves the open screen");
                PressDrawerKey(key);
                WaitOnScreen(drawer, second, last, "shortcut moves an open drawer");
                PressDrawerKey(key);
                WaitForDrawer(drawer, false, last);
                PressDrawerKey(key);
                WaitOnScreen(drawer, second, last, "shortcut reopens the drawer on the second screen");
                MovePointer(ref last, CenterAt(first, first.Top));
                WaitOnScreen(drawer, first, last, "top-edge hover moves an open drawer");
                PressDrawerKey(key);
                WaitForDrawer(drawer, false, last);
            }
            finally
            {
                if (PointerAt(last)) SetCursorPos(original.X, original.Y);
            }
            return screens.Count;
        }
        finally
        {
            if (context != IntPtr.Zero) SetThreadDpiAwarenessContext(context);
        }
    }

    private static List<Rect> Displays()
    {
        var screens = new List<Rect>();
        MonitorCallback collect = delegate(IntPtr m, IntPtr dc, ref Rect r, IntPtr data)
            { screens.Add(r); return true; };
        if (!EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, collect, IntPtr.Zero))
            throw new InvalidOperationException("Cannot enumerate displays.");
        return screens;
    }

    private static Point CenterAt(Rect r, int y)
    {
        return new Point { X = r.Left + (r.Right - r.Left) / 2, Y = y };
    }

    private static void PressDrawerKey(byte key)
    {
        foreach (int modifier in new int[] { 1, 2, 4, 0x10, 0x11, 0x12, 0x5b, 0x5c })
            if (GetAsyncKeyState(modifier) < 0) throw new InvalidOperationException("Input is in use. Stopped the monitor test.");
        keybd_event(0xa2, 0x1d, 0, UIntPtr.Zero); // Left Ctrl
        keybd_event(0xa4, 0x38, 0, UIntPtr.Zero); // Left Alt
        if (key != 0) {
            keybd_event(key, 0, 0, UIntPtr.Zero);
            keybd_event(key, 0, 2, UIntPtr.Zero);
        }
        keybd_event(0xa4, 0x38, 2, UIntPtr.Zero);
        keybd_event(0xa2, 0x1d, 2, UIntPtr.Zero);
    }

    private static void WaitOnScreen(IntPtr drawer, Rect monitor, Point pointer, string step)
    {
        var timer = Stopwatch.StartNew();
        Rect r = new Rect();
        do
        {
            if (!PointerAt(pointer)) throw new InvalidOperationException("The mouse moved during the monitor test.");
            if (IsWindowVisible(drawer) && GetWindowRect(drawer, out r) && r.Top == monitor.Top
                && r.Left >= monitor.Left && r.Right <= monitor.Right && r.Bottom <= monitor.Bottom
                && Math.Abs((r.Left + r.Right) - (monitor.Left + monitor.Right)) <= 2) {
                Console.WriteLine("{0}: screen ({1},{2}), drawer ({3},{4})", step, monitor.Left, monitor.Top, r.Left, r.Top);
                return;
            }
            Thread.Sleep(16);
        } while (timer.ElapsedMilliseconds < 3000);
        throw new InvalidOperationException(String.Format("{0}: expected display ({1},{2}), last drawer at ({3},{4}), visible={5}.",
            step, monitor.Left, monitor.Top, r.Left, r.Top, IsWindowVisible(drawer)));
    }

    private static bool PointerAt(Point expected)
    {
        Point current;
        return GetCursorPos(out current) && current.X == expected.X && current.Y == expected.Y;
    }

    private static void MovePointer(ref Point previous, Point next)
    {
        if (!PointerAt(previous) || !SetCursorPos(next.X, next.Y))
            throw new InvalidOperationException("The mouse moved during the hover test.");
        previous = next;
    }

    private static void WaitForDrawer(IntPtr drawer, bool visible, Point pointer)
    {
        var timer = Stopwatch.StartNew();
        do
        {
            if (!PointerAt(pointer))
                throw new InvalidOperationException("The mouse moved during the hover test.");
            if (IsWindowVisible(drawer) == visible) return;
            Thread.Sleep(20);
        } while (timer.ElapsedMilliseconds < 3000);
        throw new InvalidOperationException(visible
            ? "Hovering just below the sensor strip did not open the drawer."
            : "The drawer did not close after leaving the panel.");
    }
}
