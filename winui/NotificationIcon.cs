using System.Runtime.InteropServices;

namespace RustyPreview;

// The callback is installed only on this preview's own WinUI window.
internal sealed class NotificationIcon : IDisposable
{
    internal sealed record Choice(string Label, string Action, string Value = "", bool Checked = false);
    private const uint Callback = 0x8000 + 115;
    private const uint Add = 0, Modify = 1, Delete = 2, SetFocus = 3, SetVersion = 4;
    private const uint Message = 1, Icon = 2, Tip = 4, ShowTip = 0x80;
    private const nuint SubclassId = 0x54524159;
    private readonly nint hwnd;
    private readonly SubclassProc subclass;
    private readonly Action<Choice> dispatch;
    private readonly uint taskbarCreated;
    private IReadOnlyList<Choice> menu = [];
    private string tip = "Rusty Tray · Click to search";
    private bool attached, disposed;
    private nint icon;
    internal bool Available { get; private set; }

    internal NotificationIcon(nint window, Action<Choice> dispatch)
    {
        hwnd = window;
        this.dispatch = dispatch;
        subclass = WindowMessage;
        taskbarCreated = RegisterWindowMessageW("TaskbarCreated");
    }

    private IconData Data(uint flags) => new()
    {
        Size = (uint)Marshal.SizeOf<IconData>(), Hwnd = hwnd, Id = 1, Flags = flags, CallbackMessage = Callback,
        Icon = icon, Tip = tip, Info = "", Title = "", Version = 4
    };

    internal bool Install()
    {
        if (disposed) return false;
        if (Available) return true;
        if (!attached) attached = SetWindowSubclass(hwnd, subclass, SubclassId, 0);
        if (!attached || taskbarCreated == 0) return false;
        if (icon == 0)
            icon = LoadImageW(0, Path.Combine(AppContext.BaseDirectory, "App.ico"), 1,
                GetSystemMetrics(49), GetSystemMetrics(50), 0x10);
        if (icon == 0) return false;
        var data = Data(Message | Icon | Tip | ShowTip);
        if (!Shell_NotifyIconW(Add, ref data)) return false;
        Available = Shell_NotifyIconW(SetVersion, ref data);
        if (!Available) Shell_NotifyIconW(Delete, ref data);
        return Available;
    }

    internal void Update(string tooltip, IReadOnlyList<Choice> choices)
    {
        menu = choices;
        if (tip == tooltip) return;
        tip = tooltip;
        if (!Available) return;
        var data = Data(Tip | ShowTip);
        if (Shell_NotifyIconW(Modify, ref data)) return;
        Available = false;
        Shell_NotifyIconW(Delete, ref data);
        if (!Install()) dispatch(new("", "unavailable"));
    }

    private nint WindowMessage(nint window, uint message, nuint wParam, nint lParam, nuint id, nuint data)
    {
        if (!disposed && message == Callback && Available)
        {
            int type = (int)(lParam & 0xffff);
            if (type is 0x400 or 0x401) dispatch(new("", "search"));
            else if (type == 0x7B) ShowMenu(wParam);
            return 0;
        }
        if (!disposed && taskbarCreated != 0 && message == taskbarCreated)
        {
            Available = false;
            if (!Install()) dispatch(new("", "unavailable"));
        }
        return DefSubclassProc(window, message, wParam, lParam);
    }

    private void ShowMenu(nuint coordinates)
    {
        var popup = CreatePopupMenu();
        if (popup == 0) { dispatch(new("", "search")); return; }
        var choices = menu;
        try
        {
            for (int i = 0; i < choices.Count; i++)
            {
                var choice = choices[i];
                uint flags = choice.Action == "-" ? 0x800u : choice.Checked ? 8u : 0u;
                AppendMenuW(popup, flags, (nuint)i + 1, choice.Label.Replace("&", "&&"));
            }
            var point = new Point { X = (short)coordinates, Y = (short)(coordinates >> 16) };
            if (point.X == -1 && point.Y == -1) GetCursorPos(out point);
            SetForegroundWindow(hwnd);
            int selected = TrackPopupMenu(popup, 0x182, point.X, point.Y, 0, hwnd, 0);
            PostMessageW(hwnd, 0, 0, 0);
            if (selected > 0 && selected <= choices.Count) dispatch(choices[selected - 1]);
            else if (!disposed)
            {
                var data = Data(0);
                Shell_NotifyIconW(SetFocus, ref data);
            }
        }
        finally { DestroyMenu(popup); }
    }

    public void Dispose()
    {
        if (disposed) return;
        disposed = true;
        var data = Data(0);
        if (Available) Shell_NotifyIconW(Delete, ref data);
        if (attached) RemoveWindowSubclass(hwnd, subclass, SubclassId);
        if (icon != 0) DestroyIcon(icon);
        Available = false;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct IconData
    {
        public uint Size;
        public nint Hwnd;
        public uint Id, Flags, CallbackMessage;
        public nint Icon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Tip;
        public uint State, StateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Info;
        public uint Version;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string Title;
        public uint InfoFlags;
        public Guid Guid;
        public nint BalloonIcon;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    private delegate nint SubclassProc(nint hwnd, uint msg, nuint wp, nint lp, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool SetWindowSubclass(nint hwnd, SubclassProc callback, nuint id, nuint data);
    [DllImport("comctl32.dll")] private static extern bool RemoveWindowSubclass(nint hwnd, SubclassProc callback, nuint id);
    [DllImport("comctl32.dll")] private static extern nint DefSubclassProc(nint hwnd, uint msg, nuint wp, nint lp);
    [DllImport("shell32.dll", ExactSpelling = true)] private static extern bool Shell_NotifyIconW(uint op, ref IconData data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] private static extern uint RegisterWindowMessageW(string name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] private static extern nint LoadImageW(nint module, string path, uint type, int cx, int cy, uint flags);
    [DllImport("user32.dll")] private static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] private static extern bool DestroyIcon(nint icon);
    [DllImport("user32.dll")] private static extern nint CreatePopupMenu();
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] private static extern bool AppendMenuW(nint menu, uint flags, nuint id, string label);
    [DllImport("user32.dll")] private static extern int TrackPopupMenu(nint menu, uint flags, int x, int y, int reserved, nint hwnd, nint rect);
    [DllImport("user32.dll")] private static extern bool DestroyMenu(nint menu);
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(nint hwnd);
    [DllImport("user32.dll", ExactSpelling = true)] private static extern bool PostMessageW(nint hwnd, uint msg, nuint wp, nint lp);
    [DllImport("user32.dll")] internal static extern bool AllowSetForegroundWindow(uint processId);
}
