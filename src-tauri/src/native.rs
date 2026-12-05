//! Windows message-driven clipboard and OLE integration; all COM access stays on STA threads.
use crate::{
    enqueue_context,
    native_keyboard::{self, ESCAPE_PRESSED, MODIFIER_TAP},
    store::{is_image_path, Input, Item},
    AppState, ImportRequest,
};

#[cfg(test)]
#[path = "native_tests.rs"]
mod integration_tests;
#[path = "native_monitors.rs"]
mod monitors;
use base64::Engine;
use monitors::{Action, Display};
use std::{
    cell::RefCell,
    ffi::c_void,
    io::Cursor,
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicIsize, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};
use windows::{
    core::{implement, Ref, Result as WinResult},
    Win32::{
        Foundation::{HWND, POINTL},
        System::{
            Com::{
                IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_GDI, TYMED_HGLOBAL, TYMED_ISTREAM,
            },
            Ole::{
                IDropTarget, IDropTarget_Impl, OleGetClipboard, OleInitialize, RegisterDragDrop,
                ReleaseStgMedium, RevokeDragDrop, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::WindowsAndMessaging::{LoadCursorW, IDC_ARROW},
    },
};

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Point {
    x: i32,
    y: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(C)]
#[derive(Default)]
struct MonitorInfo {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
}
#[repr(C)]
struct WndClass {
    style: u32,
    proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
    class_extra: i32,
    window_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    brush: isize,
    menu: *const u16,
    name: *const u16,
}
#[repr(C)]
#[derive(Default)]
struct Message {
    hwnd: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: Point,
    private: u32,
}
#[repr(C)]
#[derive(Default)]
struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    width_bytes: i32,
    planes: u16,
    bits_pixel: u16,
    bits: *mut c_void,
}
#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WndClass) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *const c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(msg: *mut Message, hwnd: isize, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Message) -> i32;
    fn DispatchMessageW(msg: *const Message) -> isize;
    fn SetTimer(hwnd: isize, id: usize, ms: u32, callback: usize) -> usize;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
    fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn KillTimer(hwnd: isize, id: usize) -> i32;
    fn ShowWindowAsync(hwnd: isize, command: i32) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn GetForegroundWindow() -> isize;
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetClassNameW(hwnd: isize, name: *mut u16, count: i32) -> i32;
    fn GetDpiForWindow(hwnd: isize) -> u32;
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    fn AddClipboardFormatListener(hwnd: isize) -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn GetClipboardSequenceNumber() -> u32;
    fn OpenClipboard(hwnd: isize) -> i32;
    fn EmptyClipboard() -> i32;
    fn CloseClipboard() -> i32;
    fn SetClipboardData(format: u32, memory: isize) -> isize;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn RegisterHotKey(hwnd: isize, id: i32, modifiers: u32, key: u32) -> i32;
    fn UnregisterHotKey(hwnd: isize, id: i32) -> i32;
    fn EnumChildWindows(
        hwnd: isize,
        callback: unsafe extern "system" fn(isize, isize) -> i32,
        lparam: isize,
    ) -> i32;
    fn GetDC(hwnd: isize) -> isize;
    fn ReleaseDC(hwnd: isize, dc: isize) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GlobalSize(memory: isize) -> usize;
    fn GlobalLock(memory: isize) -> *mut c_void;
    fn GlobalUnlock(memory: isize) -> i32;
    fn GlobalAlloc(flags: u32, size: usize) -> isize;
    fn GlobalFree(memory: isize) -> isize;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> isize;
    fn GetObjectW(object: isize, size: i32, buffer: *mut c_void) -> i32;
    fn GetDIBits(
        dc: isize,
        bitmap: isize,
        start: u32,
        lines: u32,
        bits: *mut c_void,
        info: *mut c_void,
        usage: u32,
    ) -> i32;
}
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
static MAIN: AtomicIsize = AtomicIsize::new(0);
thread_local! {static DOCK:RefCell<Option<Dock>>=const{RefCell::new(None)};}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
fn format(name: &str) -> u16 {
    unsafe { RegisterClipboardFormatW(wide(name).as_ptr()) as u16 }
}
fn point_inside(point: Point, rect: Rect) -> bool {
    point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
}
unsafe fn cursor() -> Option<Point> {
    let mut point = Point::default();
    (GetCursorPos(&mut point) != 0).then_some(point)
}
fn main_handle(app: &tauri::AppHandle) -> isize {
    app.get_webview_window("main")
        .and_then(|w| w.hwnd().ok())
        .map(|h| h.0 as isize)
        .unwrap_or(0)
}
struct Dock {
    app: tauri::AppHandle,
    control: isize,
    edges: Vec<monitors::Edge>,
    layout: Option<(Display, Rect)>,
    layout_managing: bool,
    open: bool,
    closing_since: Option<Instant>,
    clock: Instant,
    metrics: Instant,
    last_foreground: isize,
    clipboard_seq: u32,
    clipboard_retries: u8,
    focus_timer: Instant,
    focus_query: Instant,
    mouse_down: bool,
    hotkey_initialized: bool,
    hotkey_ids: [i32; 2],
    capture_armed: bool,
}
impl Dock {
    fn new(app: tauri::AppHandle, control: isize) -> Self {
        Self {
            app,
            control,
            edges: vec![],
            layout: None,
            layout_managing: false,
            open: false,
            closing_since: None,
            clock: Instant::now(),
            metrics: Instant::now() - Duration::from_secs(2),
            last_foreground: 0,
            clipboard_seq: 0,
            clipboard_retries: 0,
            focus_timer: Instant::now() - Duration::from_secs(1),
            focus_query: Instant::now() - Duration::from_secs(1),
            mouse_down: false,
            hotkey_initialized: false,
            hotkey_ids: [0; 2],
            capture_armed: false,
        }
    }
    fn anchor(&self) -> Option<Display> {
        let id = self.layout?.0.id;
        self.edges
            .iter()
            .find(|e| e.display.id == id)
            .map(|e| e.display)
    }
    fn target(&self, point: Option<Point>) -> Option<Display> {
        monitors::at(&self.edges, point)
            .or_else(|| self.anchor())
            .or_else(|| monitors::fallback(&self.edges))
    }
    unsafe fn place(&mut self, display: Display, verify: bool) -> bool {
        let rect = display.panel(self.layout_managing);
        let main = MAIN.load(Ordering::Relaxed);
        let mut actual = Rect::default();
        if self.layout == Some((display, rect))
            && (!verify || (GetWindowRect(main, &mut actual) != 0 && actual == rect))
        {
            return true;
        }
        if !monitors::position(main, rect) {
            return false;
        }
        // A per-monitor DPI change may apply Windows' suggested rectangle during the move.
        if GetWindowRect(main, &mut actual) != 0
            && actual != rect
            && !monitors::position(main, rect)
        {
            return false;
        }
        crate::native_frame::clip(
            main,
            rect.right - rect.left,
            rect.bottom - rect.top,
            display.scale(),
        );
        self.layout = Some((display, rect));
        true
    }
    unsafe fn reveal_on(&mut self, display: Display) {
        if self.place(display, false) {
            self.begin(true);
        }
    }
    unsafe fn keyboard_toggle(&mut self, point: Option<Point>) {
        let Some(display) = self.target(point) else {
            return;
        };
        match monitors::shortcut(self.anchor().filter(|_| self.open).map(|d| d.id), display) {
            Action::Close => self.dismiss(true),
            Action::Open(display) => {
                self.app
                    .state::<Arc<AppState>>()
                    .dock
                    .lock()
                    .unwrap()
                    .keyboard_latched = true;
                self.reveal_on(display);
            }
        }
    }
    fn shortcut_capturing(&self) -> bool {
        self.app
            .state::<Arc<AppState>>()
            .dock
            .lock()
            .unwrap()
            .shortcut_capturing
    }
    unsafe fn escape_pressed(&mut self, foreground: isize) {
        // Keyboard reveal leaves the original app focused. When our window has
        // focus, let its own Escape handling dismiss menus and dialogs.
        if !self.open || crate::native_apps::pid_of(foreground).is_none() {
            return;
        }
        let keyboard_latched = self
            .app
            .state::<Arc<AppState>>()
            .dock
            .lock()
            .unwrap()
            .keyboard_latched;
        if keyboard_latched {
            self.dismiss(true);
        }
    }
    unsafe fn registered_hotkey(&mut self, id: i32, point: Option<Point>) {
        use crate::interaction::Binding;
        let Some(target) = [Binding::Drawer, Binding::Search]
            .into_iter()
            .find(|t| self.hotkey_ids[t.index()] != 0 && self.hotkey_ids[t.index()] == id)
        else {
            return;
        };
        if self.shortcut_capturing() {
            return;
        }
        match target {
            Binding::Drawer => self.keyboard_toggle(point),
            Binding::Search => {
                if let Err(error) = crate::search::present(&self.app, true) {
                    let _ = self.app.emit_to("main", "operation-error", error);
                }
            }
        }
    }
    unsafe fn register_shortcut(
        &mut self,
        target: crate::interaction::Binding,
        value: &str,
        persist: bool,
    ) -> Result<String, String> {
        use crate::interaction::{Shortcut, ShortcutState};
        let shortcut = target.parse_shortcut(value)?;
        let normalized = shortcut.name().to_owned();
        let app = self.app.clone();
        let state = app.state::<Arc<AppState>>();
        let index = target.index();
        let other = target.other().index();
        let current = self.hotkey_ids[index];
        if current != 0 && state.shortcuts[index].lock().unwrap().shortcut == normalized {
            return Ok(normalized);
        }
        if self.hotkey_ids[other] != 0
            && state.shortcuts[other].lock().unwrap().shortcut == normalized
        {
            return Err("这个组合键已用于随手台的另一个快捷键".into());
        }
        let id = if let Shortcut::KeyChord { modifiers, key, .. } = shortcut {
            let base = 0x4b10 + 2 * index as i32;
            let id = if current == base { base + 1 } else { base };
            if RegisterHotKey(self.control, id, modifiers | 0x4000, key) == 0 {
                return Err("快捷键已被系统或其他应用占用，请换一个".into());
            }
            id
        } else {
            // The keyboard hook already handles the modifier-only drawer shortcut.
            0
        };
        if persist {
            if let Err(error) = state.store.save_setting(target.key(), &normalized) {
                if id != 0 {
                    UnregisterHotKey(self.control, id);
                }
                return Err(error);
            }
        }
        if current != 0 {
            UnregisterHotKey(self.control, current);
        }
        self.hotkey_ids[index] = id;
        let shortcut = ShortcutState {
            shortcut: normalized.clone(),
            error: None,
        };
        *state.shortcuts[index].lock().unwrap() = shortcut.clone();
        let _ = app.emit_to("main", target.event(), shortcut);
        Ok(normalized)
    }
    unsafe fn tick(&mut self) {
        let main = MAIN.load(Ordering::Relaxed);
        if main == 0 {
            return;
        }
        let app = self.app.clone();
        let state = app.state::<Arc<AppState>>();
        let (capturing, capture_binding) = {
            let dock = state.dock.lock().unwrap();
            (dock.shortcut_capturing, dock.capture_binding)
        };
        if !self.hotkey_initialized {
            self.hotkey_initialized = true;
            for target in [
                crate::interaction::Binding::Drawer,
                crate::interaction::Binding::Search,
            ] {
                let shortcut = state.shortcuts[target.index()]
                    .lock()
                    .unwrap()
                    .shortcut
                    .clone();
                if let Err(error) = self.register_shortcut(target, &shortcut, false) {
                    let mut setting = state.shortcuts[target.index()].lock().unwrap();
                    setting.error = Some(error);
                    let _ = app.emit_to("main", target.event(), setting.clone());
                }
            }
        }
        let shortcut_request = state.shortcut_requests.lock().unwrap().pop_front();
        if let Some((target, value, response)) = shortcut_request {
            let _ = response.send(self.register_shortcut(target, &value, true));
        }
        if capturing && GetForegroundWindow() == main {
            let key = std::iter::once(0x20)
                .chain(0x30..=0x39)
                .chain(0x41..=0x5a)
                .chain(0x70..=0x87)
                .find(|key| GetAsyncKeyState(*key) < 0);
            if GetAsyncKeyState(0x1b) < 0 {
                state.dock.lock().unwrap().shortcut_capturing = false;
                let _ = app.emit_to("main", "shortcut-capture-ended", ());
            } else if key.is_none() {
                self.capture_armed = true;
            } else if self.capture_armed
                && (GetAsyncKeyState(0x5b) < 0 || GetAsyncKeyState(0x5c) < 0)
            {
                self.capture_armed = false;
                let _ = app.emit_to("main", "shortcut-record-error", "请使用 Ctrl 或 Alt 组合键");
            } else if self.capture_armed
                && (GetAsyncKeyState(0x11) < 0 || GetAsyncKeyState(0x12) < 0)
            {
                self.capture_armed = false;
                let key = key.unwrap();
                let mut parts = Vec::new();
                if GetAsyncKeyState(0x11) < 0 {
                    parts.push("Ctrl".to_string());
                }
                if GetAsyncKeyState(0x12) < 0 {
                    parts.push("Alt".to_string());
                }
                if GetAsyncKeyState(0x10) < 0 {
                    parts.push("Shift".to_string());
                }
                parts.push(match key {
                    0x20 => "Space".into(),
                    0x70..=0x87 => format!("F{}", key - 0x6f),
                    _ => char::from_u32(key as u32).unwrap().to_string(),
                });
                state.dock.lock().unwrap().shortcut_capturing = false;
                match self.register_shortcut(capture_binding, &parts.join("+"), true) {
                    Ok(_) => {
                        let _ = app.emit_to("main", "shortcut-capture-ended", ());
                    }
                    Err(error) => {
                        state.dock.lock().unwrap().shortcut_capturing = true;
                        let _ = app.emit_to("main", "shortcut-record-error", error);
                    }
                }
            }
        } else if !capturing {
            self.capture_armed = false;
        }
        if self.focus_timer.elapsed() >= Duration::from_millis(100) {
            self.focus_timer = Instant::now();
            if let Some(mut candidate) = crate::native_apps::focus_candidate() {
                let mut target = state.target.lock().unwrap();
                let changed = target.window != candidate.window
                    || target.pid != candidate.pid
                    || target.focus != candidate.focus;
                if changed {
                    if target.pid == candidate.pid {
                        candidate.app = target.app.clone();
                    }
                    *target = candidate;
                    let _ = app.emit_to("main", "interaction-context", target.context());
                }
                if changed || self.focus_query.elapsed() >= Duration::from_millis(300) {
                    self.focus_query = Instant::now();
                    let _ = state.focus_queue.send(target.clone());
                }
            }
        }
        let point = cursor();
        let managing = state.dock.lock().unwrap().managing;
        let refresh_metrics = self.metrics.elapsed() >= Duration::from_millis(500)
            || self.layout_managing != managing;
        if refresh_metrics {
            self.layout_managing = managing;
            self.metrics = Instant::now();
            monitors::refresh(&mut self.edges, &self.app);
            // Keep an open or closing panel on its own display, unless that display was removed.
            if let Some(display) = self.anchor().or_else(|| self.target(point)) {
                self.place(display, true);
            }
        }
        let foreground = GetForegroundWindow();
        if refresh_metrics || foreground != self.last_foreground {
            self.last_foreground = foreground;
            monitors::update_fullscreen(&mut self.edges, main, foreground);
        }
        let app = self.app.clone();
        let state = app.state::<Arc<AppState>>();
        let mut flags = state.dock.lock().unwrap();
        let reveal = flags.reveal.take();
        let force_close = std::mem::take(&mut flags.force_close);
        if reveal == Some(crate::DrawerReveal::Explicit) && !force_close {
            flags.keyboard_latched = true;
        }
        let held = flags.hold;
        let editing = flags.editing;
        let source_dragging = flags.dragging;
        let drop_hover = flags.drop_hover;
        let mut keyboard_latched = flags.keyboard_latched;
        let file_drag = flags.dragging || flags.drop_hover;
        drop(flags);
        // Window positioning can synchronously send messages to the UI thread.
        // Never hold the shared state mutex while calling Win32 window APIs.
        let mut main_rect = Rect::default();
        GetWindowRect(main, &mut main_rect);
        let left_down = GetAsyncKeyState(1) < 0;
        let mouse_down = left_down || [2, 4].iter().any(|key| GetAsyncKeyState(*key) < 0);
        // Keep tracking the physical edge while the strip is hidden so
        // fullscreen changes cannot masquerade as leaving and re-entering.
        let hit =
            point.and_then(|p| monitors::at(&self.edges, Some(p)).filter(|d| d.hit(p, mouse_down)));
        let on_sensor =
            hit.filter(|_| !left_down || file_drag || !crate::native_apps::window_is_moving());
        let inside_panel = point.is_some_and(|p| point_inside(p, main_rect));
        let outside_click = mouse_down && !self.mouse_down && !inside_panel && hit.is_none();
        self.mouse_down = mouse_down;
        if force_close {
            self.dismiss(true);
            return;
        }
        if let Some(reason) = reveal {
            let p = match reason {
                crate::DrawerReveal::Explicit => point,
                crate::DrawerReveal::DragHover { x, y } => Some(Point { x, y }),
            };
            if let Some(display) = self.target(p) {
                self.reveal_on(display);
            }
        } else if outside_click
            && self.open
            && !source_dragging
            && !drop_hover
            && (keyboard_latched || !held)
        {
            self.dismiss(false);
            keyboard_latched = false;
        }
        let protected = held || editing || source_dragging || drop_hover || keyboard_latched;
        let anchor = self.layout.map(|(d, _)| d.id);
        let on_panel = (self.open || self.closing_since.is_some()) && inside_panel;
        // A queued explicit reveal already selected its display. Use the new window's
        // hit geometry on the next tick instead of considering the previous position.
        if reveal.is_none() {
            match monitors::hover(
                &mut self.edges,
                self.clock.elapsed().as_millis() as u64,
                anchor.filter(|_| self.open),
                on_sensor.map(|d| d.id),
                anchor.filter(|_| on_panel),
                protected,
            ) {
                Some(Action::Open(display)) => self.reveal_on(display),
                Some(Action::Close) => self.begin(false),
                None => {}
            }
        }
        if self
            .closing_since
            .is_some_and(|start| start.elapsed() >= Duration::from_millis(180))
        {
            self.closing_since = None;
            ShowWindowAsync(main, 0);
        }
    }
    unsafe fn dismiss(&mut self, immediately: bool) {
        {
            let state = self.app.state::<Arc<AppState>>();
            let mut flags = state.dock.lock().unwrap();
            flags.keyboard_latched = false;
            flags.editing = false;
            flags.shortcut_capturing = false;
        }
        monitors::dismiss(
            &mut self.edges,
            cursor(),
            self.layout.filter(|_| self.open || self.closing_since.is_some()),
        );
        self.begin(false);
        if immediately && self.closing_since.take().is_some() {
            ShowWindowAsync(MAIN.load(Ordering::Relaxed), 0);
        }
    }
    unsafe fn begin(&mut self, value: bool) {
        if self.open == value {
            return;
        }
        self.open = value;
        self.closing_since = (!value).then(Instant::now);
        self.app
            .state::<Arc<AppState>>()
            .dock
            .lock()
            .unwrap()
            .expanded = value;
        if value {
            let main = MAIN.load(Ordering::Relaxed);
            if let Some(mut candidate) = crate::native_apps::focus_candidate() {
                let state = self.app.state::<Arc<AppState>>();
                let mut target = state.target.lock().unwrap();
                if target.window != candidate.window
                    || target.pid != candidate.pid
                    || target.focus != candidate.focus
                {
                    if target.pid == candidate.pid {
                        candidate.app = target.app.clone();
                    }
                    *target = candidate;
                }
                let _ = state.focus_queue.send(target.clone());
            }
            // Keep HWND and WebView geometry fixed. Moving/re-clipping the HWND on
            // every frame invalidated the transparent WebView surface on Windows.
            // Only the inner surface animates, using a compositor transform.
            ShowWindowAsync(main, 4);
        }
        let _ = self.app.emit_to("main", "dock-state-changed", value);
    }
    unsafe fn clipboard(&mut self) {
        let seq = GetClipboardSequenceNumber();
        if seq == self.clipboard_seq {
            return;
        }
        self.clipboard_seq = seq;
        if self
            .app
            .state::<Arc<AppState>>()
            .dock
            .lock()
            .unwrap()
            .paused
            || IsClipboardFormatAvailable(format("BmCut.InternalCopy") as u32) != 0
        {
            return;
        }
        // OleGetClipboard supplies an IDataObject for both bitmap and copied image-file formats.
        match OleGetClipboard() {
            Ok(object) => {
                self.clipboard_retries = 0;
                for input in object_inputs(&object, true) {
                    enqueue_context(
                        &self.app,
                        ImportRequest {
                            input,
                            origin_pid: crate::native_apps::clipboard_pid(),
                            collection: None,
                            important: false,
                            is_drop: false,
                        },
                    );
                }
            }
            Err(_) => {
                self.clipboard_seq = 0;
                if self.clipboard_retries < 4 {
                    self.clipboard_retries += 1;
                    SetTimer(self.control, 2, 120, 0);
                }
            }
        }
    }
}
unsafe fn key_event(message: u32, w: usize, l: isize, point: Option<Point>) {
    DOCK.with(|dock| {
        if let Ok(mut dock) = dock.try_borrow_mut() {
            if let Some(dock) = dock.as_mut() {
                match message {
                    MODIFIER_TAP if !dock.shortcut_capturing() => dock.keyboard_toggle(point),
                    ESCAPE_PRESSED => dock.escape_pressed(l),
                    0x312 => dock.registered_hotkey(w as i32, point),
                    _ => {}
                }
            }
        }
    });
}
unsafe extern "system" fn window_proc(hwnd: isize, message: u32, w: usize, l: isize) -> isize {
    match message {
        0x312 | MODIFIER_TAP | ESCAPE_PRESSED => {
            // Also service keyboard messages dispatched by nested OLE message loops.
            key_event(message, w, l, cursor());
            0
        }
        0x113 => {
            if w == 2 {
                KillTimer(hwnd, 2);
            }
            DOCK.with(|dock| {
                if let Some(dock) = dock
                    .try_borrow_mut()
                    .ok()
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                {
                    if w == 2 {
                        dock.clipboard();
                    } else {
                        dock.tick();
                    }
                }
            });
            0
        }
        0x31D => {
            DOCK.with(|dock| {
                if let Some(dock) = dock
                    .try_borrow_mut()
                    .ok()
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                {
                    dock.clipboard_retries = 0;
                    dock.clipboard();
                }
            });
            0
        }
        0x21 => 3, // MA_NOACTIVATE: the sensor never takes focus.
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}
pub fn start(app: tauri::AppHandle) {
    MAIN.store(main_handle(&app), Ordering::Relaxed);
    let _ = APP.set(app.clone());
    std::thread::Builder::new()
        .name("shelf-native-sta".into())
        .spawn(move || unsafe {
            if let Err(error) = OleInitialize(None) {
                log::error!("OLE initialize: {error}");
                return;
            }
            let name = wide("BmCut.TopSensor");
            let instance = GetModuleHandleW(ptr::null());
            // A class cursor replaces the previous window's cursor on entry.
            let cursor = LoadCursorW(None, IDC_ARROW).map_or(0, |cursor| cursor.0 as isize);
            let class = WndClass {
                style: 0,
                proc: Some(window_proc),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: 0,
                cursor,
                brush: CreateSolidBrush(0x00b0aaa0),
                menu: ptr::null(),
                name: name.as_ptr(),
            };
            RegisterClassW(&class);
            // Hotkeys, clipboard notifications and timers must survive a monitor being unplugged.
            let control = CreateWindowExW(
                0,
                name.as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                -3, // HWND_MESSAGE
                0,
                instance,
                ptr::null(),
            );
            if control == 0 {
                log::error!("Failed to create dock message window");
                return;
            }
            AddClipboardFormatListener(control);
            DOCK.with(|value| *value.borrow_mut() = Some(Dock::new(app, control)));
            native_keyboard::start(control);
            SetTimer(control, 1, 16, 0);
            DOCK.with(|value| {
                if let Some(dock) = value.borrow_mut().as_mut() {
                    dock.tick();
                    if std::env::var("BM_CUT_SKIP_INITIAL_CLIPBOARD").as_deref() != Ok("1") {
                        dock.clipboard();
                    }
                }
            });
            let mut message = Message::default();
            while GetMessageW(&mut message, 0, 0, 0) > 0 {
                if message.hwnd == control
                    && matches!(message.message, 0x312 | MODIFIER_TAP | ESCAPE_PRESSED)
                {
                    // MSG.pt is a signed screen coordinate captured when the key message was posted.
                    key_event(
                        message.message,
                        message.wparam,
                        message.lparam,
                        Some(message.point),
                    );
                    continue;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        })
        .expect("native thread");
}

#[implement(IDropTarget)]
struct DropReceiver {
    app: tauri::AppHandle,
    origin: std::sync::Mutex<Option<u32>>,
    position_time: std::sync::Mutex<Instant>,
}
impl DropReceiver {
    fn new(app: tauri::AppHandle) -> Self {
        Self {
            app,
            origin: std::sync::Mutex::new(None),
            position_time: std::sync::Mutex::new(Instant::now() - Duration::from_secs(1)),
        }
    }
}
impl DropReceiver_Impl {
    fn position(&self, point: &POINTL) {
        unsafe {
            let mut time = self.position_time.lock().unwrap();
            if time.elapsed() < Duration::from_millis(24) {
                return;
            }
            *time = Instant::now();
            let main = MAIN.load(Ordering::Relaxed);
            let mut rect = Rect::default();
            GetWindowRect(main, &mut rect);
            let scale = GetDpiForWindow(main).max(96) as f64 / 96.0;
            let _=self.app.emit_to("main","drop-position",serde_json::json!({"x":(point.x-rect.left) as f64/scale,"y":(point.y-rect.top) as f64/scale}));
        }
    }
    fn hover(&self, point: Option<&POINTL>) {
        let value = point.is_some();
        let state = self.app.state::<Arc<AppState>>();
        let mut flags = state.dock.lock().unwrap();
        flags.drop_hover = value;
        if let Some(p) = point {
            if flags.reveal != Some(crate::DrawerReveal::Explicit) {
                flags.reveal = Some(crate::DrawerReveal::DragHover { x: p.x, y: p.y });
            }
        }
        drop(flags);
        let _ = self.app.emit("drop-hover", value);
    }
}
impl IDropTarget_Impl for DropReceiver_Impl {
    fn DragEnter(
        &self,
        _data: Ref<'_, IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        *self.origin.lock().unwrap() = crate::native_apps::foreground_pid();
        self.hover(Some(point));
        self.position(point);
        unsafe {
            if !effect.is_null() {
                *effect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }
    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        self.position(point);
        unsafe {
            if !effect.is_null() {
                *effect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> WinResult<()> {
        self.hover(None);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let inputs = unsafe {
            data.as_ref()
                .map(|data| object_inputs(data, false))
                .unwrap_or_default()
        };
        unsafe {
            if !effect.is_null() {
                *effect = if inputs.is_empty() {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_COPY
                };
            }
        }
        if inputs.is_empty() {
            let _ = self.app.emit(
                "operation-error",
                "此来源没有提供可读取的图片或文件。可尝试在原应用中复制图片。",
            );
        }
        // Use the actual release coordinates, never the throttled hover position.
        let shared = {
            let state = self.app.state::<Arc<AppState>>();
            let flags = state.dock.lock().unwrap();
            flags.expanded && flags.managing && flags.shared_zone.is_some_and(|zone| unsafe {
                let main = MAIN.load(Ordering::Relaxed);
                let mut rect = Rect::default();
                if GetWindowRect(main, &mut rect) == 0 { return false; }
                let scale = GetDpiForWindow(main).max(96) as f64 / 96.0;
                zone.contains((point.x-rect.left) as f64/scale, (point.y-rect.top) as f64/scale)
            })
        };
        if shared && !inputs.is_empty() {
            crate::shared::accept_drop(self.app.clone(),inputs);
            self.hover(None);
            return Ok(());
        }
        for input in inputs {
            let state = self.app.state::<Arc<AppState>>();
            let flags = state.dock.lock().unwrap();
            let collection = flags.active_collection.clone();
            let important = flags.drop_important;
            drop(flags);
            enqueue_context(
                &self.app,
                ImportRequest {
                    input,
                    origin_pid: *self.origin.lock().unwrap(),
                    collection,
                    important,
                    is_drop: true,
                },
            );
        }
        self.hover(None);
        Ok(())
    }
}
pub fn register_panel_drop(app: &tauri::AppHandle) {
    let app = app.clone();
    let handle = app.clone();
    let _ = handle.run_on_main_thread(move || unsafe {
        let _ = OleInitialize(None);
        let main = main_handle(&app);
        if main == 0 {
            return;
        }
        let mut children = vec![main];
        unsafe extern "system" fn collect(hwnd: isize, param: isize) -> i32 {
            (*(param as *mut Vec<isize>)).push(hwnd);
            1
        }
        EnumChildWindows(main, collect, &mut children as *mut _ as isize);
        let target: IDropTarget = DropReceiver::new(app.clone()).into();
        for hwnd in children {
            let hwnd = HWND(hwnd as *mut c_void);
            let _ = RevokeDragDrop(hwnd);
            if let Err(e) = RegisterDragDrop(hwnd, &target) {
                log::warn!("panel drop registration: {e}");
            }
        }
    });
}

const MAX_TRANSFER: usize = 100 * 1024 * 1024;
unsafe fn medium_bytes(object: &IDataObject, kind: u16, index: i32) -> Option<Vec<u8>> {
    let fmt = FORMATETC {
        cfFormat: kind,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: TYMED_HGLOBAL.0 as u32 | TYMED_ISTREAM.0 as u32,
    };
    let mut medium = object.GetData(&fmt).ok()?;
    let result = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let handle = medium.u.hGlobal.0 as isize;
        let size = GlobalSize(handle);
        if size == 0 || size > MAX_TRANSFER {
            None
        } else {
            let data = GlobalLock(handle);
            if data.is_null() {
                None
            } else {
                let bytes = std::slice::from_raw_parts(data as *const u8, size).to_vec();
                GlobalUnlock(handle);
                Some(bytes)
            }
        }
    } else if medium.tymed == TYMED_ISTREAM.0 as u32 {
        if let Some(stream) = medium.u.pstm.as_ref() {
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 65536];
            loop {
                let mut count = 0u32;
                let result = stream.Read(
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    Some(&mut count),
                );
                if result.is_err() || count == 0 {
                    break;
                }
                bytes.extend_from_slice(&buffer[..count as usize]);
                if bytes.len() > MAX_TRANSFER {
                    bytes.clear();
                    break;
                }
            }
            if bytes.is_empty() {
                None
            } else {
                Some(bytes)
            }
        } else {
            None
        }
    } else {
        None
    };
    ReleaseStgMedium(&mut medium);
    result
}
fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(offset..offset + 4)?.try_into().ok()?,
    ))
}
fn utf16(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}
pub(crate) fn drop_paths(bytes: &[u8]) -> Vec<PathBuf> {
    let Some(offset) = u32_at(bytes, 0).map(|n| n as usize) else {
        return vec![];
    };
    let Some(data) = bytes.get(offset..) else {
        return vec![];
    };
    if u32_at(bytes, 16) == Some(1) {
        let units: Vec<u16> = data
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        units
            .split(|u| *u == 0)
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(String::from_utf16_lossy(s)))
            .collect()
    } else {
        data.split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(String::from_utf8_lossy(s).to_string()))
            .collect()
    }
}
pub(crate) fn virtual_names(bytes: &[u8]) -> Vec<String> {
    let count = u32_at(bytes, 0).unwrap_or(0).min(4096) as usize;
    (0..count)
        .filter_map(|i| bytes.get(4 + i * 592 + 72..4 + (i + 1) * 592).map(utf16))
        .collect()
}
pub(crate) fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let header = u32_at(dib, 0)? as usize;
    if header < 40 || header > dib.len() {
        return None;
    }
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let palette = if bits <= 8 {
        u32_at(dib, 32).filter(|n| *n != 0).unwrap_or(1 << bits) as usize * 4
    } else {
        0
    };
    let masks = if header == 40 && matches!(u32_at(dib, 16), Some(3) | Some(6)) {
        if u32_at(dib, 16) == Some(6) {
            16
        } else {
            12
        }
    } else {
        0
    };
    let offset = 14 + header + palette + masks;
    if offset > dib.len() + 14 {
        return None;
    }
    let mut bmp = vec![0u8; 14];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&(offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}
unsafe fn bitmap_bytes(object: &IDataObject) -> Option<Vec<u8>> {
    let fmt = FORMATETC {
        cfFormat: 2,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_GDI.0 as u32,
    };
    let mut medium = object.GetData(&fmt).ok()?;
    let bitmap = medium.u.hBitmap.0 as isize;
    let mut info = Bitmap::default();
    let mut result = None;
    if GetObjectW(
        bitmap,
        std::mem::size_of::<Bitmap>() as i32,
        &mut info as *mut _ as *mut c_void,
    ) != 0
        && info.width > 0
        && info.height > 0
    {
        let length = info.width as usize * info.height as usize * 4;
        if length < MAX_TRANSFER {
            let mut dib = vec![0u8; 40 + length];
            dib[0..4].copy_from_slice(&40u32.to_le_bytes());
            dib[4..8].copy_from_slice(&info.width.to_le_bytes());
            dib[8..12].copy_from_slice(&(-info.height).to_le_bytes());
            dib[12..14].copy_from_slice(&1u16.to_le_bytes());
            dib[14..16].copy_from_slice(&32u16.to_le_bytes());
            let dc = GetDC(0);
            if GetDIBits(
                dc,
                bitmap,
                0,
                info.height as u32,
                dib.as_mut_ptr().add(40).cast(),
                dib.as_mut_ptr().cast(),
                0,
            ) > 0
            {
                result = dib_to_bmp(&dib);
            }
            ReleaseDC(0, dc);
        }
    }
    ReleaseStgMedium(&mut medium);
    result
}
unsafe fn object_inputs(object: &IDataObject, clipboard: bool) -> Vec<Input> {
    let source = if clipboard { "剪贴板" } else { "拖入" }.to_string();
    if let Some(bytes) = medium_bytes(object, 15, -1) {
        return drop_paths(&bytes)
            .into_iter()
            .filter(|path| !clipboard || is_image_path(path))
            .map(|path| Input::File(path, source.clone()))
            .collect();
    }
    if let Some(descriptors) = medium_bytes(object, format("FileGroupDescriptorW"), -1) {
        let names = virtual_names(&descriptors);
        let inputs: Vec<_> = names
            .into_iter()
            .enumerate()
            .filter(|(_, name)| !clipboard || is_image_path(std::path::Path::new(name)))
            .filter_map(|(index, name)| {
                medium_bytes(object, format("FileContents"), index as i32)
                    .map(|bytes| Input::VirtualFile(bytes, name, source.clone()))
            })
            .collect();
        if !inputs.is_empty() {
            return inputs;
        }
    }
    for name in ["PNG", "image/png"] {
        if let Some(bytes) = medium_bytes(object, format(name), -1) {
            return vec![Input::Image(bytes, "剪贴板图片.png".into(), source)];
        }
    }
    let mut bitmaps = Vec::new();
    for fmt in [17u16, 8] {
        if let Some(dib) = medium_bytes(object, fmt, -1) {
            if let Some(bytes) = dib_to_bmp(&dib) {
                bitmaps.push(bytes);
            }
        }
    }
    if let Some(bytes) = bitmap_bytes(object) {
        bitmaps.push(bytes);
    }
    if !bitmaps.is_empty() {
        return vec![Input::Bitmap(bitmaps, source)];
    }
    if !clipboard {
        if let Some(bytes) = medium_bytes(object, format("HTML Format"), -1) {
            let html = String::from_utf8_lossy(&bytes);
            if let Some(url) = image_url(&html) {
                if url.starts_with("data:image/") {
                    if let Some((_, data)) = url.split_once(";base64,") {
                        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                            if bytes.len() <= MAX_TRANSFER {
                                return vec![Input::Image(bytes, "网页图片.png".into(), source)];
                            }
                        }
                    }
                } else {
                    return vec![Input::Url(url, source)];
                }
            }
            // An image offering a private/blob reference must report a failed image
            // drop, rather than silently adding its fallback URL as plain text.
            if regex::Regex::new(r"(?i)<img\b")
                .map(|pattern| pattern.is_match(&html))
                .unwrap_or(false)
            {
                return vec![];
            }
        }
        for name in ["UniformResourceLocatorW", "text/uri-list"] {
            if let Some(bytes) = medium_bytes(object, format(name), -1) {
                let value = if name.ends_with('W') {
                    utf16(&bytes)
                } else {
                    String::from_utf8_lossy(&bytes)
                        .trim_matches(char::from(0))
                        .trim()
                        .to_string()
                };
                if value.starts_with("http://") || value.starts_with("https://") {
                    return vec![Input::Bookmark(value)];
                }
            }
        }
    }
    if let Some(bytes) = medium_bytes(object, 13, -1) {
        let text = utf16(&bytes);
        if !text.is_empty() {
            if !clipboard && crate::workspace::web_url(&text).is_ok() {
                return vec![Input::Bookmark(text)];
            }
            return vec![Input::Text(text, source)];
        }
    }
    vec![]
}
pub(crate) fn image_url(html: &str) -> Option<String> {
    let pattern = regex::Regex::new(r#"(?is)<img\b[^>]*?\bsrc\s*=\s*["']([^"']+)["']"#).ok()?;
    let value = pattern
        .captures(html)?
        .get(1)?
        .as_str()
        .replace("&amp;", "&");
    if value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("data:image/")
    {
        Some(value)
    } else {
        let base = html
            .lines()
            .find_map(|line| line.strip_prefix("SourceURL:"))?;
        url::Url::parse(base.trim())
            .ok()?
            .join(&value)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .map(|url| url.to_string())
    }
}

unsafe fn put_clipboard(format: u32, bytes: &[u8]) -> Result<(), String> {
    let memory = GlobalAlloc(2, bytes.len());
    if memory == 0 {
        return Err("无法分配剪贴板内存".into());
    }
    let target = GlobalLock(memory);
    if target.is_null() {
        GlobalFree(memory);
        return Err("无法写入剪贴板".into());
    }
    ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len());
    GlobalUnlock(memory);
    if SetClipboardData(format, memory) == 0 {
        GlobalFree(memory);
        return Err("系统剪贴板忙，请稍后重试".into());
    }
    Ok(())
}
pub fn copy_item(app: &tauri::AppHandle, item: &Item) -> Result<(), String> {
    // Prepare data before touching the user's current clipboard.
    let mut payloads: Vec<(u32, Vec<u8>)> = Vec::new();
    if let Some(text) = &item.text {
        payloads.push((
            13,
            wide(text).into_iter().flat_map(u16::to_le_bytes).collect(),
        ));
    } else if let Some(path) = &item.path {
        let decoded = if item.kind == "image" {
            crate::store::decode(std::path::Path::new(path)).ok()
        } else {
            None
        };
        if let Some(image) = decoded {
            let mut png = Cursor::new(Vec::new());
            image
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            payloads.push((format("PNG") as u32, png.into_inner()));
            let pixels = image.to_rgba8();
            let mut dib = vec![0u8; 124];
            dib[0..4].copy_from_slice(&124u32.to_le_bytes());
            dib[4..8].copy_from_slice(&(pixels.width() as i32).to_le_bytes());
            dib[8..12].copy_from_slice(&(-(pixels.height() as i32)).to_le_bytes());
            dib[12..14].copy_from_slice(&1u16.to_le_bytes());
            dib[14..16].copy_from_slice(&32u16.to_le_bytes());
            dib[16..20].copy_from_slice(&3u32.to_le_bytes());
            for (offset, mask) in [
                (40, 0x00ff0000u32),
                (44, 0x0000ff00),
                (48, 0x000000ff),
                (52, 0xff000000),
                (56, 0x73524742),
            ] {
                dib[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
            }
            for pixel in pixels.pixels() {
                dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            }
            payloads.push((17, dib));
        } else {
            if !std::path::Path::new(path).is_file() {
                return Err("暂存文件已失效".into());
            }
            let mut data = vec![0u8; 20];
            data[0..4].copy_from_slice(&20u32.to_le_bytes());
            data[16..20].copy_from_slice(&1u32.to_le_bytes());
            let mut units = wide(path);
            units.push(0);
            data.extend(units.into_iter().flat_map(u16::to_le_bytes));
            payloads.push((15, data));
        }
    }
    if payloads.is_empty() {
        return Err("没有可复制的内容".into());
    }
    unsafe {
        if OpenClipboard(main_handle(app)) == 0 {
            return Err("系统剪贴板忙，请稍后重试".into());
        }
        let result = (|| {
            if EmptyClipboard() == 0 {
                return Err("无法清空系统剪贴板".into());
            }
            put_clipboard(format("BmCut.InternalCopy") as u32, b"shelf")?;
            for (kind, bytes) in payloads {
                put_clipboard(kind, &bytes)?;
            }
            Ok(())
        })();
        CloseClipboard();
        result
    }
}
pub fn drag_out(
    app: &tauri::AppHandle,
    paths: Vec<PathBuf>,
    thumbnail: Option<PathBuf>,
) -> Result<(), String> {
    if paths.iter().any(|p| !p.is_file()) {
        return Err("暂存文件已失效，请重新收集".into());
    }
    let state = app.state::<Arc<AppState>>();
    state.dock.lock().unwrap().dragging = true;
    let window = app.get_webview_window("main").ok_or("主窗口不可用")?;
    let preview = thumbnail
        .map(drag::Image::File)
        .unwrap_or_else(|| drag::Image::Raw(include_bytes!("../icons/32x32.png").to_vec()));
    let result = drag::start_drag(
        &window,
        drag::DragItem::Files(paths),
        preview,
        |_, _| {},
        drag::Options {
            mode: drag::DragMode::Copy,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string());
    state.dock.lock().unwrap().dragging = false;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_drop_paths() {
        let mut data = vec![0u8; 20];
        data[..4].copy_from_slice(&20u32.to_le_bytes());
        data[16..20].copy_from_slice(&1u32.to_le_bytes());
        for unit in "C:\\图片\\一.png\0D:\\two.jpg\0\0".encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            drop_paths(&data),
            vec![
                PathBuf::from("C:\\图片\\一.png"),
                PathBuf::from("D:\\two.jpg")
            ]
        );
        assert!(drop_paths(&[255, 255, 255, 255]).is_empty());
    }
    #[test]
    fn virtual_file_descriptors() {
        let mut bytes = vec![0u8; 4 + 592];
        bytes[..4].copy_from_slice(&1u32.to_le_bytes());
        for (i, u) in "参考图.png\0".encode_utf16().enumerate() {
            bytes[76 + i * 2..78 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        assert_eq!(virtual_names(&bytes), vec!["参考图.png"]);
    }
    #[test]
    fn dib_top_down_and_html() {
        let mut dib = vec![0u8; 44];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[40..44].copy_from_slice(&[1, 2, 3, 255]);
        let bmp = dib_to_bmp(&dib).unwrap();
        assert!(image::load_from_memory(&bmp).is_ok());
        assert_eq!(
            image_url("<img src='https://a/b.png?a=1&amp;b=2'>").unwrap(),
            "https://a/b.png?a=1&b=2"
        );
        assert!(image_url("<img src='blob:private'>").is_none());
    }
    #[test]
    fn negative_monitor_geometry() {
        assert!(point_inside(
            Point { x: -100, y: -10 },
            Rect {
                left: -1920,
                top: -100,
                right: 0,
                bottom: 1000
            }
        ));
        assert!(!point_inside(
            Point { x: 1, y: 1 },
            Rect {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1080
            }
        ));
    }
}
