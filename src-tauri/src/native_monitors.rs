//! The drawer is shared, but each Windows monitor owns its top strip and hover timer.
use super::*;
use windows::Win32::{
    Graphics::Gdi::HMONITOR,
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};

#[link(name = "user32")]
extern "system" {
    fn EnumDisplayMonitors(
        dc: isize,
        clip: *const Rect,
        callback: unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32,
        data: isize,
    ) -> i32;
    fn DestroyWindow(hwnd: isize) -> i32;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Display {
    pub id: isize,
    pub bounds: Rect,
    work: Rect,
    dpi: u32,
    primary: bool,
}

impl Display {
    pub fn scale(self) -> f64 {
        f64::from(self.dpi) / 96.0
    }

    fn centered(self, width: i32, height: i32) -> Rect {
        let width = width.clamp(1, (self.bounds.right - self.bounds.left).max(1));
        let left = self.bounds.left + (self.bounds.right - self.bounds.left - width) / 2;
        Rect {
            left,
            top: self.bounds.top,
            right: left + width,
            bottom: self.bounds.top + height.max(1),
        }
    }

    pub fn strip(self) -> Rect {
        self.centered(
            (240.0 * self.scale()).round() as i32,
            (3.0 * self.scale()).ceil() as i32,
        )
    }

    pub fn hit(self, p: Point, button_down: bool) -> bool {
        let mut rect = self.strip();
        if !button_down {
            // Mouse tolerance below the strip must leave clicks with the window beneath it.
            rect.bottom = self
                .bounds
                .bottom
                .min(rect.top + (10.0 * self.scale()).ceil() as i32);
        }
        point_inside(p, rect)
    }

    pub fn panel(self, managing: bool) -> Rect {
        let px = |value: f64| (value * self.scale()).round() as i32;
        let width = px(1200.0).min(self.bounds.right - self.bounds.left - px(40.0));
        let height = px(if managing { 560.0 } else { 420.0 })
            .min(self.work.bottom - self.work.top - px(24.0));
        self.centered(width, height)
    }

    fn covered_by(self, rect: Rect) -> bool {
        rect.left <= self.bounds.left
            && rect.top <= self.bounds.top
            && rect.right >= self.bounds.right
            && rect.bottom >= self.bounds.bottom
    }
}

pub(super) struct Edge {
    pub display: Display,
    hwnd: isize,
    fullscreen: bool,
    dwell: crate::dwell::Dwell,
}
impl Drop for Edge {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            unsafe {
                let _ = RevokeDragDrop(HWND(self.hwnd as *mut c_void));
                DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe fn create_strip(app: &tauri::AppHandle, rect: Rect) -> isize {
    let hwnd = CreateWindowExW(
        0x08000000 | 0x80 | 0x8,
        wide("BmCut.TopSensor").as_ptr(),
        wide("随手台感应边").as_ptr(),
        0x80000000,
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
        0,
        0,
        GetModuleHandleW(ptr::null()),
        ptr::null(),
    );
    if hwnd != 0 {
        let target: IDropTarget = DropReceiver::new(app.clone()).into();
        if let Err(e) = RegisterDragDrop(HWND(hwnd as *mut c_void), &target) {
            log::warn!("sensor drop: {e}");
        }
    }
    hwnd
}

pub(super) unsafe fn position(hwnd: isize, r: Rect) -> bool {
    SetWindowPos(
        hwnd,
        -1,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        0x10,
    ) != 0
}

pub(super) unsafe fn refresh(edges: &mut Vec<Edge>, app: &tauri::AppHandle) {
    unsafe extern "system" fn collect(id: isize, _: isize, _: *mut Rect, data: isize) -> i32 {
        let mut info = MonitorInfo {
            size: std::mem::size_of::<MonitorInfo>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(id, &mut info) != 0 {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(
                HMONITOR(id as *mut c_void),
                MDT_EFFECTIVE_DPI,
                &mut x,
                &mut y,
            );
            (*(data as *mut Vec<Display>)).push(Display {
                id,
                bounds: info.monitor,
                work: info.work,
                dpi: x.max(96),
                primary: info.flags & 1 != 0,
            });
        }
        1
    }
    let mut displays = Vec::<Display>::new();
    if EnumDisplayMonitors(0, ptr::null(), collect, &mut displays as *mut _ as isize) == 0
        || displays.is_empty()
    {
        return;
    }
    edges.retain(|e| displays.iter().any(|d| d.id == e.display.id));
    for display in displays {
        if let Some(edge) = edges.iter_mut().find(|e| e.display.id == display.id) {
            if edge.hwnd == 0 {
                edge.hwnd = create_strip(app, display.strip());
            } else if edge.display.strip() != display.strip() {
                position(edge.hwnd, display.strip());
            }
            edge.display = display;
        } else {
            edges.push(Edge {
                display,
                hwnd: create_strip(app, display.strip()),
                fullscreen: false,
                dwell: Default::default(),
            });
        }
    }
}

pub(super) unsafe fn update_fullscreen(edges: &mut [Edge], main: isize, foreground: isize) {
    let mut rect = Rect::default();
    let mut class = [0u16; 64];
    let len = GetClassNameW(foreground, class.as_mut_ptr(), 64).max(0) as usize;
    let class = String::from_utf16_lossy(&class[..len]);
    let borderless = foreground != main
        && !edges.iter().any(|e| e.hwnd == foreground)
        && !matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
        && GetWindowRect(foreground, &mut rect) != 0
        && GetWindowLongPtrW(foreground, -16) & 0x00c00000 == 0;
    for edge in edges {
        edge.fullscreen = borderless && edge.display.covered_by(rect);
        if edge.hwnd != 0 && (IsWindowVisible(edge.hwnd) != 0) == edge.fullscreen {
            ShowWindowAsync(edge.hwnd, if edge.fullscreen { 0 } else { 4 });
        }
    }
}

pub(super) fn at(edges: &[Edge], point: Option<Point>) -> Option<Display> {
    let p = point?;
    edges
        .iter()
        .map(|e| e.display)
        .find(|d| point_inside(p, d.bounds))
}

pub(super) fn fallback(edges: &[Edge]) -> Option<Display> {
    edges
        .iter()
        .find(|e| e.display.primary)
        .or_else(|| edges.first())
        .map(|e| e.display)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Open(Display),
    Close,
}

pub(super) fn shortcut(open_on: Option<isize>, target: Display) -> Action {
    if open_on == Some(target.id) {
        Action::Close
    } else {
        Action::Open(target)
    }
}

pub(super) fn dismiss(edges: &mut [Edge], point: Option<Point>, panel: Option<(Display, Rect)>) {
    for edge in edges {
        let under_pointer = point.is_some_and(|p| {
            edge.display.hit(p, false)
                || panel.is_some_and(|(d, r)| d.id == edge.display.id && point_inside(p, r))
        });
        if under_pointer {
            edge.dwell.dismiss();
        } else {
            // A fresh hover on another edge must work even if the drawer was
            // closed and reopened with the keyboard between two timer ticks.
            edge.dwell = Default::default();
        }
    }
}

pub(super) fn hover(
    edges: &mut [Edge],
    now: u64,
    open_on: Option<isize>,
    edge_under_mouse: Option<isize>,
    panel_under_mouse: Option<isize>,
    protected: bool,
) -> Option<Action> {
    let mut action = None;
    for edge in edges {
        let id = Some(edge.display.id);
        match edge.dwell.decide(
            now,
            open_on == id,
            edge_under_mouse == id,
            panel_under_mouse == id,
            protected,
            edge.fullscreen,
        ) {
            Some(true) => action = Some(Action::Open(edge.display)),
            Some(false) if action.is_none() => action = Some(Action::Close),
            _ => {}
        }
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }
    fn displays() -> [Edge; 2] {
        // One screen sits up and to the left and uses 150% scaling.
        let bounds = [rect(0, 0, 1920, 1080), rect(-2560, -360, 0, 1080)];
        [0, 1].map(|i| Edge {
            display: Display {
                id: i as isize + 1,
                bounds: bounds[i],
                work: Rect {
                    bottom: bounds[i].bottom - 40,
                    ..bounds[i]
                },
                dpi: [96, 144][i],
                primary: i == 0,
            },
            hwnd: 0,
            fullscreen: false,
            dwell: Default::default(),
        })
    }

    #[test]
    fn each_display_uses_its_own_origin_scale_and_work_area() {
        let edges = displays();
        let [a, b] = [&edges[0].display, &edges[1].display];
        assert_eq!(a.panel(false), rect(360, 0, 1560, 420));
        assert_eq!(b.panel(true), rect(-2180, -360, -380, 480));
        assert_eq!(b.strip(), rect(-1460, -360, -1100, -355));
        assert!(b.hit(Point { x: -1280, y: -346 }, false));
        assert!(!b.hit(Point { x: -1280, y: -346 }, true));
        assert_eq!(at(&edges, Some(Point { x: -1, y: 0 })), Some(*b));
        assert_eq!(at(&edges, Some(Point { x: 0, y: 0 })), Some(*a));
        assert_eq!(at(&edges, None), None);
        let small = Display {
            bounds: rect(200, 100, 1100, 700),
            work: rect(200, 100, 1100, 650),
            ..*b
        };
        assert_eq!(small.panel(true), rect(230, 100, 1070, 614));
    }

    #[test]
    fn shortcut_opens_at_pointer_and_toggles_only_on_same_screen() {
        let [a, b] = displays().map(|e| e.display);
        assert_eq!(shortcut(None, b), Action::Open(b));
        assert_eq!(shortcut(Some(a.id), b), Action::Open(b));
        assert_eq!(shortcut(Some(b.id), b), Action::Close);
        assert_eq!(shortcut(Some(b.id), a), Action::Open(a));
    }

    #[test]
    fn immediate_keyboard_reopen_does_not_disarm_the_other_top_edge() {
        let mut e = displays();
        let [a, b] = [e[0].display, e[1].display];
        let at_a = Point { x: 960, y: 0 };
        dismiss(&mut e, Some(at_a), Some((a, a.panel(false))));
        // No timer tick has observed the pointer away from B since dismiss.
        assert_eq!(hover(&mut e, 160, Some(a.id), Some(b.id), None, true), None);
        assert_eq!(
            hover(&mut e, 290, Some(a.id), Some(b.id), None, true),
            Some(Action::Open(b))
        );
        dismiss(&mut e, Some(at_a), Some((a, a.panel(false))));
        assert_eq!(hover(&mut e, 310, None, Some(a.id), None, false), None);
        assert_eq!(hover(&mut e, 460, None, Some(a.id), None, false), None);
    }

    #[test]
    fn hover_time_does_not_carry_between_screens_or_move_on_pointer_transit() {
        let mut e = displays();
        let [a, b] = [e[0].display, e[1].display];
        assert_eq!(hover(&mut e, 0, None, Some(a.id), None, false), None);
        assert_eq!(hover(&mut e, 120, None, Some(b.id), None, false), None);
        assert_eq!(hover(&mut e, 249, None, Some(b.id), None, false), None);
        assert_eq!(
            hover(&mut e, 250, None, Some(b.id), None, false),
            Some(Action::Open(b))
        );
        assert_eq!(hover(&mut e, 260, Some(b.id), None, None, true), None);
        assert_eq!(hover(&mut e, 1260, Some(b.id), None, None, true), None);
        assert_eq!(
            hover(&mut e, 1300, Some(b.id), Some(a.id), None, true),
            None
        );
        assert_eq!(
            hover(&mut e, 1430, Some(b.id), Some(a.id), None, true),
            Some(Action::Open(a))
        );
    }

    #[test]
    fn fullscreen_suppresses_only_the_covered_edge_and_dismissal_needs_a_fresh_hover() {
        let mut e = displays();
        let [a, b] = [e[0].display, e[1].display];
        for edge in &mut e {
            edge.fullscreen = edge.display.covered_by(a.bounds);
        }
        assert!(e[0].fullscreen && !e[1].fullscreen);
        for t in [0, 200] {
            assert_eq!(hover(&mut e, t, None, Some(a.id), None, false), None);
        }
        assert_eq!(hover(&mut e, 250, None, Some(b.id), None, false), None);
        assert_eq!(
            hover(&mut e, 380, None, Some(b.id), None, false),
            Some(Action::Open(b))
        );
        for edge in &mut e {
            edge.dwell.dismiss();
        }
        assert_eq!(hover(&mut e, 600, None, Some(b.id), None, false), None);
        assert_eq!(hover(&mut e, 610, None, None, None, false), None);
        assert_eq!(hover(&mut e, 620, None, Some(b.id), None, false), None);
        assert_eq!(
            hover(&mut e, 750, None, Some(b.id), None, false),
            Some(Action::Open(b))
        );
    }
}
