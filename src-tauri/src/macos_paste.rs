//! Capture the original editor before the drawer takes focus. AX calls can block,
//! so keep them off the AppKit thread and re-check the exact element before ⌘V.
use crate::{interaction::PasteTarget, store::AppInfo, AppState};
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    dictionary::{CFDictionary, CFDictionaryRef},
    string::{CFString, CFStringRef},
};
use core_graphics::{
    event::{CGEvent, CGEventFlags, KeyCode},
    event_source::{CGEventSource, CGEventSourceStateID},
};
use objc2_app_kit::{NSPasteboard, NSRunningApplication, NSWorkspace};
use std::{
    ptr,
    sync::{mpsc, Arc},
    thread,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        key: CFStringRef,
        out: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
    fn AXUIElementIsAttributeSettable(element: CFTypeRef, key: CFStringRef, out: *mut u8) -> i32;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn request_access() {
    let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
    let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
    unsafe {
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef());
    }
}

fn attribute(element: &CFType, name: &str) -> Option<CFType> {
    let mut value = ptr::null();
    let key = CFString::new(name);
    unsafe {
        if AXUIElementCopyAttributeValue(
            element.as_CFTypeRef(),
            key.as_concrete_TypeRef(),
            &mut value,
        ) != 0
            || value.is_null()
        {
            return None;
        }
        Some(CFType::wrap_under_create_rule(value))
    }
}

fn focused_editor(pid: i32) -> Option<CFType> {
    let app = unsafe {
        let raw = AXUIElementCreateApplication(pid);
        if raw.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(raw, 0.25);
        CFType::wrap_under_create_rule(raw)
    };
    let field = attribute(&app, "AXFocusedUIElement")?;
    unsafe {
        AXUIElementSetMessagingTimeout(field.as_CFTypeRef(), 0.25);
    }
    let role = attribute(&field, "AXRole")?
        .downcast::<CFString>()?
        .to_string();
    let subrole = attribute(&field, "AXSubrole")
        .and_then(|v| v.downcast::<CFString>())
        .map(|v| v.to_string());
    if subrole.as_deref() == Some("AXSecureTextField")
        || attribute(&field, "AXProtectedContent")
            .and_then(|v| v.downcast::<CFBoolean>())
            .is_some_and(bool::from)
        || !matches!(
            role.as_str(),
            "AXTextField" | "AXTextArea" | "AXComboBox" | "AXWebArea" | "AXGroup"
        )
    {
        return None;
    }
    let editable = attribute(&field, "AXEditable")
        .and_then(|v| v.downcast::<CFBoolean>())
        .map(bool::from);
    let mut writable = 0;
    let key = CFString::new("AXValue");
    let settable = unsafe {
        AXUIElementIsAttributeSettable(
            field.as_CFTypeRef(),
            key.as_concrete_TypeRef(),
            &mut writable,
        ) == 0
            && writable != 0
    };
    editable.unwrap_or(settable).then_some(field)
}

pub type PasteRequest = (isize, mpsc::Sender<Result<(), String>>);

pub fn capture(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let (tx, rx) = mpsc::channel::<PasteRequest>();
    let mut target = state.target.lock().unwrap();
    *target = PasteTarget::default();
    let _ = app.emit_to("main", "interaction-context", target.context());
    let Some(front) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
        return;
    };
    let pid = front.processIdentifier();
    if pid <= 0 || pid as u32 == std::process::id() || !trusted() {
        return;
    }
    target.pid = pid as u32;
    let tx = Arc::new(tx);
    target.paste = Some(tx.clone());
    let app = app.clone();
    // The channel belongs to one reveal only. Closing/reopening the panel drops
    // the previous sender, so a slow AX response cannot replace a newer target.
    thread::spawn(move || {
        objc2::rc::autoreleasepool(|_| {
            let Some(field) = focused_editor(pid) else {
                return;
            };
            let state = app.state::<Arc<AppState>>();
            {
                let mut target = state.target.lock().unwrap();
                if !target
                    .paste
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &tx))
                {
                    return;
                }
                target.window = pid as isize;
                target.editable = true;
                target.app = Some(AppInfo {
                    id: front
                        .bundleIdentifier()
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| pid.to_string()),
                    name: front
                        .localizedName()
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "原应用".into()),
                    icon: None,
                });
                let _ = app.emit_to("main", "interaction-context", target.context());
            }
            drop(tx);
            if let Ok((sequence, reply)) = rx.recv() {
                let _ = reply.send(paste(&front, &field, sequence));
            }
        })
    });
}

const FALLBACK: &str = "已复制，原输入框不可用，请回到输入框按 ⌘V";

pub fn paste_back(target: &PasteTarget, sequence: isize) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    target
        .paste
        .as_ref()
        .ok_or(FALLBACK)?
        .send((sequence, tx))
        .map_err(|_| FALLBACK)?;
    rx.recv().map_err(|_| FALLBACK.to_string())?
}

fn paste(front: &NSRunningApplication, field: &CFType, sequence: isize) -> Result<(), String> {
    let pid = front.processIdentifier();
    let current = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .ok_or(FALLBACK)?
        .processIdentifier();
    if !trusted() || (current != pid && current as u32 != std::process::id()) {
        return Err(FALLBACK.into());
    }
    if !front.isActive()
        && !front.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty())
    {
        return Err(FALLBACK.into());
    }
    let modifiers = CGEventFlags::CGEventFlagShift
        | CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate;
    for _ in 0..30 {
        thread::sleep(Duration::from_millis(20));
        if !front.isActive() || unsafe { CGEventSourceFlagsState(0) } & modifiers.bits() != 0 {
            continue;
        }
        if focused_editor(pid).as_ref() != Some(field) || !front.isActive() {
            return Err(FALLBACK.into());
        }
        let source = CGEventSource::new(CGEventSourceStateID::Private).map_err(|_| FALLBACK)?;
        let down = CGEvent::new_keyboard_event(source.clone(), KeyCode::ANSI_V, true)
            .map_err(|_| FALLBACK)?;
        let up =
            CGEvent::new_keyboard_event(source, KeyCode::ANSI_V, false).map_err(|_| FALLBACK)?;
        if !front.isActive() || unsafe { CGEventSourceFlagsState(0) } & modifiers.bits() != 0 {
            return Err(FALLBACK.into());
        }
        if NSPasteboard::generalPasteboard().changeCount() != sequence {
            return Err("剪贴板已变化，已取消粘贴".into());
        }
        for event in [down, up] {
            event.set_flags(CGEventFlags::CGEventFlagCommand);
            event.post_to_pid(pid);
        }
        return Ok(());
    }
    Err(FALLBACK.into())
}
