"""Drive a disposable Win32 foreground window and measure real global shortcut delivery."""
import ctypes as c
from ctypes import wintypes as w
import json
import os
import sys
import threading
import time

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
u = c.windll.user32
u.SetProcessDpiAwarenessContext(c.c_void_p(-4))
H = w.HWND


def api(name, result, *args):
    fn = getattr(u, name)
    fn.restype, fn.argtypes = result, args
    return fn


create = api("CreateWindowExW", H, w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD,
             c.c_int, c.c_int, c.c_int, c.c_int, H, w.HMENU, w.HINSTANCE, c.c_void_p)
position = api("SetWindowPos", w.BOOL, H, H, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT)
foreground = api("GetForegroundWindow", H)
window_pid = api("GetWindowThreadProcessId", w.DWORD, H, c.POINTER(w.DWORD))
root_window = api("GetAncestor", H, H, w.UINT)
from_point = api("WindowFromPoint", H, w.POINT)
get_rect = api("GetWindowRect", w.BOOL, H, c.POINTER(w.RECT))
get_dpi = api("GetDpiForWindow", w.UINT, H)
get_layout = api("GetKeyboardLayout", H, w.DWORD)
get_name = api("GetWindowTextW", c.c_int, H, w.LPWSTR, c.c_int)
post = api("PostMessageW", w.BOOL, H, w.UINT, w.WPARAM, w.LPARAM)
show = api("ShowWindow", w.BOOL, H, c.c_int)
key = api("keybd_event", None, w.BYTE, w.BYTE, w.DWORD, c.c_size_t)
mouse = api("mouse_event", None, w.DWORD, w.DWORD, w.DWORD, w.DWORD, c.c_size_t)
position_cursor = api("SetCursorPos", w.BOOL, c.c_int, c.c_int)
ready = threading.Event()
window = None
original = w.POINT()
u.GetCursorPos(c.byref(original))
screens = []


@c.WINFUNCTYPE(w.BOOL, H, w.HDC, c.POINTER(w.RECT), w.LPARAM)
def monitor(_, __, bounds, ___):
    r = bounds.contents
    screens.append([r.left, r.top, r.right, r.bottom])
    return True


u.EnumDisplayMonitors(None, None, monitor, 0)


def gui():
    global window
    proc_type = c.WINFUNCTYPE(c.c_ssize_t, H, w.UINT, w.WPARAM, w.LPARAM)
    class WindowClass(c.Structure):
        _fields_ = [("style",w.UINT),("proc",proc_type),("class_extra",c.c_int),("window_extra",c.c_int),
                    ("module",w.HINSTANCE),("icon",H),("cursor",H),("brush",H),("menu",w.LPCWSTR),("name",w.LPCWSTR)]
    default_proc = api("DefWindowProcW",c.c_ssize_t,H,w.UINT,w.WPARAM,w.LPARAM)
    @proc_type
    def callback(hwnd, msg, wp, lp):
        if msg == 0x8001:
            own = c.windll.kernel32.GetCurrentThreadId()
            front = window_pid(foreground(), None)
            attached = front and own != front and u.AttachThreadInput(own, front, True)
            try:
                api("BringWindowToTop",w.BOOL,H)(hwnd)
                api("SetForegroundWindow",w.BOOL,H)(hwnd)
                api("SetActiveWindow",H,H)(hwnd)
                api("SetFocus",H,H)(hwnd)
            finally:
                if attached: u.AttachThreadInput(own, front, False)
            return 0
        return default_proc(hwnd,msg,wp,lp)
    c.windll.kernel32.GetModuleHandleW.restype = w.HINSTANCE
    module = c.windll.kernel32.GetModuleHandleW(None)
    klass = WindowClass(0,callback,0,0,module,None,None,6,None,"QuickSearchTestWindow")
    u.RegisterClassW(c.byref(klass))
    window = create(0x80, klass.name, "随手台搜索联调", 0x00CF0000, 0, 0, 250, 115, None, None, module, None)
    ready.set()
    msg = w.MSG()
    while u.GetMessageW(c.byref(msg), None, 0, 0) > 0:
        u.TranslateMessage(c.byref(msg))
        u.DispatchMessageW(c.byref(msg))


threading.Thread(target=gui, daemon=True).start()
ready.wait()


def info():
    hwnd = foreground()
    rect = w.RECT()
    pid = w.DWORD()
    get_rect(hwnd, c.byref(rect))
    thread = window_pid(hwnd, c.byref(pid))
    caption = c.create_unicode_buffer(128)
    get_name(hwnd, caption, len(caption))
    return {"searchWindow": caption.value == "快速搜索 · 随手台", "hwnd": hwnd, "pid": pid.value, "dpi": get_dpi(hwnd), "language": (get_layout(thread) or 0) & 0xffff,
            "rect": [rect.left, rect.top, rect.right, rect.bottom]}


def focus(screen, click):
    left, top, _, bottom = screens[screen]
    x, y = left + 45, bottom - 245
    position(window, H(-1), x, y, 255, 120, 0x50)
    show(window, 4)
    time.sleep(.04)
    position(window, H(-1), x, y, 255, 120, 0x50)
    if not click:
        post(window, 0x8001, 0, 0)
        time.sleep(.025)
        if foreground() == window: return info()
    for attempt in range(60):
        if attempt % 12 == 0:
            position(window, H(-1), x, y, 255, 120, 0x50)
        bounds = w.RECT()
        get_rect(window, c.byref(bounds))
        point = w.POINT((bounds.left+bounds.right)//2, (bounds.top+bounds.bottom)//2)
        if root_window(from_point(point), 2) == window:
            break
        time.sleep(.015)
    else:
        raise RuntimeError(f"测试窗口未处于点击位置 (实际窗口 {bounds.left},{bounds.top}, 命中 {from_point(point)}, 目标 {window})")
    if click or foreground() != window:
        actual = w.POINT()
        for _ in range(20):
            position_cursor(point.x, point.y)
            time.sleep(.012)
            u.GetCursorPos(c.byref(actual))
            if root_window(from_point(actual), 2) == window: break
        else:
            raise RuntimeError(f"鼠标未到达测试窗口 (目标 {point.x},{point.y}，实际 {actual.x},{actual.y})")
        mouse(2, 0, 0, 0, 0)
        mouse(4, 0, 0, 0, 0)
    for attempt in range(80):
        if attempt % 10 == 0: post(window, 0x8001, 0, 0)
        if foreground() == window:
            state = info()
            position(window, H(-2), 0, 0, 0, 0, 0x13)
            return state
        time.sleep(.01)
    raise RuntimeError(f"测试窗口未获得焦点 (测试 HWND={window}, 前台={info()})")


def chord(keys):
    stamp = 0
    for v in keys:
        stamp = time.time_ns() / 1_000_000
        key(v, 0, 0, 0)
    time.sleep(.036)
    for v in reversed(keys):
        key(v, 0, 2, 0)
    return stamp


for line in sys.stdin:
    try:
        req = json.loads(line)
        if req["op"] == "focus":
            result = focus(req.get("screen", 0), req.get("click", False))
        elif req["op"] == "key":
            target = info()
            if (req.get("pid") and target["pid"] != req["pid"]) or (req.get("hwnd") and target["hwnd"] != req["hwnd"]):
                raise RuntimeError("前台窗口与测试目标不符")
            result = chord(req["keys"])
        elif req["op"] == "info":
            result = info()
        elif req["op"] == "screens":
            result = screens
        elif req["op"] == "closeMatch":
            # Only the specifically named test tab/window may be closed.
            hwnd = foreground()
            title = c.create_unicode_buffer(1024)
            get_name(hwnd, title, len(title))
            result = all(part in title.value for part in req["parts"])
            if result:
                if req.get("tab"):
                    chord([0x11, 0x57])
                else:
                    post(hwnd, 0x10, 0, 0)
        elif req["op"] == "exit":
            break
        else:
            raise ValueError("未知测试操作")
        print(json.dumps({"value": result}, ensure_ascii=False), flush=True)
    except Exception as error:
        print(json.dumps({"error": str(error)}, ensure_ascii=False), flush=True)
position_cursor(original.x, original.y)
post(window, 0x10, 0, 0)

