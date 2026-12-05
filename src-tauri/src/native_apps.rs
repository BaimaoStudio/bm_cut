//! Application identity, editable-focus detection and deliberate paste-back.
use crate::{interaction::PasteTarget, store::AppInfo, AppState};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    ffi::c_void,
    path::Path,
    ptr,
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::Emitter;
use windows::{
    core::{BOOL, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HWND},
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
            },
            DataExchange::{GetClipboardOwner, GetClipboardSequenceNumber},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationTextPattern2,
                IUIAutomationValuePattern, UIA_ComboBoxControlTypeId, UIA_EditControlTypeId,
                UIA_TextPattern2Id, UIA_ValuePatternId,
            },
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
                KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
            },
            WindowsAndMessaging::{
                GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW,
                GetWindowThreadProcessId, IsWindow, SetForegroundWindow, GUITHREADINFO, GWL_STYLE,
            },
        },
    },
};

#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    x: i32,
    y: i32,
    colors: u32,
    important: u32,
    palette: u32,
}
#[link(name = "shell32")]
extern "system" {
    fn ExtractIconExW(
        path: *const u16,
        index: i32,
        large: *mut isize,
        small: *mut isize,
        count: u32,
    ) -> u32;
}
#[link(name = "user32")]
extern "system" {
    fn DrawIconEx(
        dc: isize,
        x: i32,
        y: i32,
        icon: isize,
        width: i32,
        height: i32,
        step: u32,
        brush: isize,
        flags: u32,
    ) -> i32;
    fn DestroyIcon(icon: isize) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn CreateDIBSection(
        dc: isize,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: isize,
        offset: u32,
    ) -> isize;
    fn SelectObject(dc: isize, object: isize) -> isize;
    fn DeleteObject(object: isize) -> i32;
    fn DeleteDC(dc: isize) -> i32;
}
static APPS: OnceLock<Mutex<HashMap<String, AppInfo>>> = OnceLock::new();
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
pub fn pid_of(window: isize) -> Option<u32> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(HWND(window as *mut c_void), Some(&mut pid));
        (pid != 0 && pid != std::process::id()).then_some(pid)
    }
}
pub fn foreground_pid() -> Option<u32> {
    unsafe { pid_of(GetForegroundWindow().0 as isize) }
}
pub fn window_is_moving() -> bool {
    unsafe {
        let window = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(window, None);
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread, &mut gui).is_ok() && gui.flags.0 & 2 != 0
    }
}
pub fn clipboard_pid() -> Option<u32> {
    unsafe { GetClipboardOwner().ok().and_then(|w| pid_of(w.0 as isize)) }
}
pub fn clipboard_sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

unsafe fn icon_pixels(exe: &str) -> Option<image::RgbaImage> {
    let mut icon = 0isize;
    if ExtractIconExW(wide(exe).as_ptr(), 0, &mut icon, ptr::null_mut(), 1) == 0 || icon == 0 {
        return None;
    }
    let dc = CreateCompatibleDC(0);
    if dc == 0 {
        DestroyIcon(icon);
        return None;
    }
    let info = BitmapInfo {
        size: 40,
        width: 32,
        height: -32,
        planes: 1,
        bits: 32,
        compression: 0,
        image_size: 4096,
        x: 0,
        y: 0,
        colors: 0,
        important: 0,
        palette: 0,
    };
    let mut pixels = ptr::null_mut();
    let bitmap = CreateDIBSection(dc, &info, 0, &mut pixels, 0, 0);
    if bitmap == 0 || pixels.is_null() {
        DeleteDC(dc);
        DestroyIcon(icon);
        return None;
    }
    let previous = SelectObject(dc, bitmap);
    let mut renders = Vec::new();
    for background in [0u8, 255] {
        let buffer = std::slice::from_raw_parts_mut(pixels as *mut u8, 4096);
        for pixel in buffer.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[background, background, background, 255]);
        }
        DrawIconEx(dc, 0, 0, icon, 32, 32, 0, 0, 3);
        renders.push(buffer.to_vec());
    }
    SelectObject(dc, previous);
    DeleteObject(bitmap);
    DeleteDC(dc);
    DestroyIcon(icon);
    let mut rgba = vec![0u8; 4096];
    for ((black, white), out) in renders[0]
        .chunks_exact(4)
        .zip(renders[1].chunks_exact(4))
        .zip(rgba.chunks_exact_mut(4))
    {
        let alpha = 255
            - white[..3]
                .iter()
                .zip(&black[..3])
                .map(|(w, b)| w.saturating_sub(*b))
                .max()
                .unwrap_or(255);
        out[3] = alpha;
        if alpha > 0 {
            for channel in 0..3 {
                out[channel] = ((black[2 - channel] as u32 * 255 / alpha as u32).min(255)) as u8;
            }
        }
    }
    if !rgba.chunks_exact(4).any(|pixel| pixel[3] > 0) {
        return None;
    }
    image::RgbaImage::from_raw(32, 32, rgba)
}
fn executable(pid: u32) -> Option<String> {
    unsafe {
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&path[..length as usize]))
    }
}
fn parent_pid(pid: u32) -> Option<u32> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let result = (|| {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            Process32FirstW(snapshot, &mut entry).ok()?;
            loop {
                if entry.th32ProcessID == pid {
                    return (entry.th32ParentProcessID != 0 && entry.th32ParentProcessID != pid)
                        .then_some(entry.th32ParentProcessID);
                }
                Process32NextW(snapshot, &mut entry).ok()?;
            }
        })();
        let _ = CloseHandle(snapshot);
        result
    }
}
pub fn app_info(root: &Path, pid: u32) -> Option<AppInfo> {
    unsafe {
        let mut pid = pid;
        let mut exe = executable(pid)?;
        // Attribute WebView-owned clipboard data to its host application. Engine
        // processes share an executable across otherwise unrelated desktop apps.
        for _ in 0..8 {
            if !Path::new(&exe)
                .file_stem()?
                .to_string_lossy()
                .eq_ignore_ascii_case("msedgewebview2")
            {
                break;
            }
            let Some(parent) = parent_pid(pid) else {
                break;
            };
            let Some(host) = executable(parent) else {
                break;
            };
            pid = parent;
            exe = host;
        }
        let key = exe.to_lowercase();
        let cache = APPS.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(app) = cache.lock().ok()?.get(&key).cloned() {
            return Some(app);
        }
        let stem = Path::new(&exe).file_stem()?.to_string_lossy().to_string();
        let name = match stem.to_lowercase().as_str() {
            "chrome" => "Chrome",
            "bm-cut" => "随手台",
            "msedge" => "Edge",
            "explorer" => "资源管理器",
            "code" => "VS Code",
            "notepad" => "记事本",
            "snippingtool" | "screenclippinghost" => "截图工具",
            "winword" => "Word",
            "excel" => "Excel",
            "powerpnt" => "PowerPoint",
            _ => &stem,
        }
        .to_string();
        let id = format!("{:x}", Sha256::digest(key.as_bytes()));
        let icon = root.join("icons").join(format!("{id}.png"));
        if !icon.is_file() {
            if let Some(image) = icon_pixels(&exe) {
                let temporary = root
                    .join("icons")
                    .join(format!(".{id}-{}.png", uuid::Uuid::new_v4()));
                if image.save(&temporary).is_ok() {
                    let _ = std::fs::rename(&temporary, &icon);
                    let _ = std::fs::remove_file(temporary);
                }
            }
        }
        let app = AppInfo {
            id,
            name,
            icon: icon.is_file().then(|| icon.to_string_lossy().to_string()),
        };
        cache.lock().ok()?.insert(key, app.clone());
        Some(app)
    }
}

pub fn focus_candidate() -> Option<PasteTarget> {
    unsafe {
        let window = GetForegroundWindow();
        let pid = pid_of(window.0 as isize)?;
        let thread = GetWindowThreadProcessId(window, None);
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(thread, &mut gui).is_err() {
            return Some(PasteTarget {
                window: window.0 as isize,
                pid,
                ..Default::default()
            });
        }
        let mut class = [0u16; 128];
        let length = GetClassNameW(gui.hwndFocus, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..length]).to_lowercase();
        let editable = !gui.hwndCaret.0.is_null()
            || class == "edit"
            || class.contains("richedit")
            || class == "scintilla";
        let password = (class == "edit" || class.contains("richedit"))
            && GetWindowLongPtrW(gui.hwndFocus, GWL_STYLE) & 0x800 != 0;
        Some(PasteTarget {
            window: window.0 as isize,
            focus: gui.hwndFocus.0 as isize,
            pid,
            editable,
            password,
            app: None,
        })
    }
}
pub fn start_focus_worker(
    app: tauri::AppHandle,
    state: Arc<AppState>,
    receiver: mpsc::Receiver<PasteTarget>,
) {
    std::thread::Builder::new()
        .name("shelf-focus-mta".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let automation: Option<IUIAutomation> =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
            while let Ok(first) = receiver.recv() {
                let mut candidate = receiver.try_iter().last().unwrap_or(first);
                if GetForegroundWindow().0 as isize != candidate.window {
                    continue;
                }
                candidate.app = app_info(&state.store.root, candidate.pid);
                let mut verified = false;
                if let Some(automation) = &automation {
                    if let Ok(element) = automation.GetFocusedElement() {
                        let element_pid = element
                            .CurrentProcessId()
                            .ok()
                            .and_then(|pid| u32::try_from(pid).ok());
                        let same_application = element_pid == Some(candidate.pid)
                            || (GetForegroundWindow().0 as isize == candidate.window
                                && element_pid
                                    .and_then(|pid| app_info(&state.store.root, pid))
                                    .zip(candidate.app.as_ref())
                                    .is_some_and(|(element, window)| element.id == window.id));
                        if same_application {
                            if let Ok(kind) = element.CurrentControlType() {
                                verified = true;
                                let mut editable = kind == UIA_EditControlTypeId
                                    || kind == UIA_ComboBoxControlTypeId;
                                if editable {
                                    if let Ok(value) = element
                                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(
                                            UIA_ValuePatternId,
                                        )
                                    {
                                        editable =
                                            !value.CurrentIsReadOnly().unwrap_or(BOOL(1)).as_bool();
                                    }
                                }
                                if !editable {
                                    if let Ok(text) = element
                                        .GetCurrentPatternAs::<IUIAutomationTextPattern2>(
                                            UIA_TextPattern2Id,
                                        )
                                    {
                                        let mut active = BOOL(0);
                                        editable = text.GetCaretRange(&mut active).is_ok()
                                            && active.as_bool();
                                    }
                                }
                                candidate.editable = editable
                                    && element.CurrentIsEnabled().unwrap_or(BOOL(0)).as_bool();
                                candidate.password =
                                    element.CurrentIsPassword().unwrap_or(BOOL(1)).as_bool();
                            }
                        }
                    }
                }
                let mut target = state.target.lock().unwrap();
                if target.window == candidate.window
                    && target.pid == candidate.pid
                    && target.focus == candidate.focus
                {
                    if !verified {
                        candidate.editable = target.editable || candidate.editable;
                        candidate.password = target.password || candidate.password;
                    }
                    let before = serde_json::to_string(&target.context()).ok();
                    *target = candidate;
                    if before != serde_json::to_string(&target.context()).ok() {
                        let _ = app.emit_to("main", "interaction-context", target.context());
                    }
                }
            }
        })
        .expect("focus worker");
}
pub fn paste_back(target: &PasteTarget, expected_clipboard: u32) -> Result<(), String> {
    unsafe {
        let window = HWND(target.window as *mut c_void);
        if !target.editable
            || target.password
            || !IsWindow(Some(window)).as_bool()
            || pid_of(target.window) != Some(target.pid)
        {
            return Err("原输入位置已失效，内容已复制".into());
        }
        let start = Instant::now();
        while [0x10, 0x11, 0x12, 0x5b, 0x5c]
            .iter()
            .any(|key| GetAsyncKeyState(*key) < 0)
        {
            if start.elapsed() > Duration::from_secs(3) {
                return Err("请松开修饰键后再粘贴，内容已复制".into());
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        let foreground = GetForegroundWindow();
        if GetClipboardSequenceNumber() != expected_clipboard {
            return Err("剪贴板已变化，请重新选择要粘贴的内容".into());
        }
        if foreground != window && pid_of(foreground.0 as isize).is_some() {
            return Err("输入位置已改变，内容已复制".into());
        }
        if GetForegroundWindow() != window && !SetForegroundWindow(window).as_bool() {
            return Err("无法返回原应用，内容已复制".into());
        }
        let start = Instant::now();
        while GetForegroundWindow() != window {
            if start.elapsed() > Duration::from_millis(350) {
                return Err("原应用未接受焦点，内容已复制".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let keys = [
            key(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
            key(VIRTUAL_KEY(0x56), KEYBD_EVENT_FLAGS(0)),
            key(VIRTUAL_KEY(0x56), KEYEVENTF_KEYUP),
            key(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        let sent = SendInput(&keys, std::mem::size_of::<INPUT>() as i32);
        if sent != 4 {
            if sent > 0 {
                SendInput(
                    &[
                        key(VIRTUAL_KEY(0x56), KEYEVENTF_KEYUP),
                        key(VK_CONTROL, KEYEVENTF_KEYUP),
                    ],
                    std::mem::size_of::<INPUT>() as i32,
                );
            }
            return Err("目标应用未接受粘贴，内容已复制；可能需要相同权限".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_destination_is_rejected_before_focus_or_keyboard_input() {
        let target = PasteTarget {
            window: 0,
            pid: 12345,
            editable: true,
            ..Default::default()
        };
        assert!(paste_back(&target, 0)
            .unwrap_err()
            .contains("原输入位置已失效"));
    }
}
