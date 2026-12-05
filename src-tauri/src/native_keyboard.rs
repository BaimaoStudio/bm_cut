//! Dispatch drawer gestures from the Windows keyboard event stream.
use std::{cell::RefCell, ffi::c_void, thread};
use windows::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CallNextHookEx, GetForegroundWindow, GetMessageW, PostMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, MSG,
        WH_KEYBOARD_LL, WM_APP,
    },
};

pub const MODIFIER_TAP: u32 = WM_APP + 1;
pub const ESCAPE_PRESSED: u32 = WM_APP + 2;

const CONTROL: u8 = 0x11;
const ALT: u8 = 0x12;
const ESCAPE: u8 = 0x1b;
const LEFT_CONTROL: u8 = 0xa2;
const RIGHT_CONTROL: u8 = 0xa3;
const LEFT_ALT: u8 = 0xa4;
const RIGHT_ALT: u8 = 0xa5;

#[derive(Debug, PartialEq, Eq)]
enum Gesture {
    ModifierTap,
    EscapePressed,
}

struct Keyboard {
    down: [bool; 256],
    modifier_tap_pending: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            down: [false; 256],
            modifier_tap_pending: false,
        }
    }
}

impl Keyboard {
    fn modifier_chord_held(&self) -> bool {
        self.down[usize::from(LEFT_ALT)]
            && (self.down[usize::from(LEFT_CONTROL)] || self.down[usize::from(RIGHT_CONTROL)])
    }

    fn update(&mut self, key: u8, down: bool) -> Option<Gesture> {
        let held_before = self.modifier_chord_held();
        if std::mem::replace(&mut self.down[usize::from(key)], down) == down {
            return None;
        }

        if !matches!(key, LEFT_CONTROL | RIGHT_CONTROL | LEFT_ALT) {
            if down {
                self.modifier_tap_pending = false;
            }
            return (key == ESCAPE && down).then_some(Gesture::EscapePressed);
        }

        match (held_before, self.modifier_chord_held()) {
            (false, true) => {
                self.modifier_tap_pending = self.down.iter().enumerate().all(|(key, &down)| {
                    !down || matches!(key as u8, LEFT_CONTROL | RIGHT_CONTROL | LEFT_ALT)
                });
                None
            }
            (true, false) => {
                std::mem::take(&mut self.modifier_tap_pending).then_some(Gesture::ModifierTap)
            }
            _ => None,
        }
    }
}

thread_local! {
    static HOOK: RefCell<Option<(isize, Keyboard)>> = const { RefCell::new(None) };
}

fn side_specific_key(key: u8, extended: bool) -> u8 {
    match key {
        CONTROL if extended => RIGHT_CONTROL,
        CONTROL => LEFT_CONTROL,
        ALT if extended => RIGHT_ALT,
        ALT => LEFT_ALT,
        _ => key,
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if let Ok(key) = u8::try_from(event.vkCode) {
            let key = side_specific_key(key, event.flags.contains(LLKHF_EXTENDED));
            let down = !event.flags.contains(LLKHF_UP);
            let gesture = HOOK.with(|hook| {
                let mut hook = hook.borrow_mut();
                let (sensor, keyboard) = hook.as_mut()?;
                keyboard.update(key, down).map(|gesture| (*sensor, gesture))
            });
            if let Some((sensor, gesture)) = gesture {
                let (message, lparam) = match gesture {
                    Gesture::ModifierTap => (MODIFIER_TAP, LPARAM(0)),
                    Gesture::EscapePressed => {
                        (ESCAPE_PRESSED, LPARAM(GetForegroundWindow().0 as isize))
                    }
                };
                let _ = PostMessageW(
                    Some(HWND(sensor as *mut c_void)),
                    message,
                    WPARAM(0),
                    lparam,
                );
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

pub fn start(sensor: isize) {
    // Keep the hook independent of clipboard, focus and window work on the dock thread.
    if let Err(error) = thread::Builder::new()
        .name("shelf-keyboard".into())
        .spawn(move || unsafe {
            let hook = GetModuleHandleW(None).and_then(|module| {
                SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(keyboard_proc),
                    Some(HINSTANCE(module.0)),
                    0,
                )
            });
            let hook = match hook {
                Ok(hook) => hook,
                Err(error) => {
                    log::error!("Keyboard hook: {error}");
                    return;
                }
            };
            HOOK.with(|state| *state.borrow_mut() = Some((sensor, Keyboard::default())));
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {}
            let _ = UnhookWindowsHookEx(hook);
        })
    {
        log::error!("Keyboard hook thread: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gestures(events: &[(u8, bool)]) -> Vec<Gesture> {
        let mut keyboard = Keyboard::default();
        events
            .iter()
            .filter_map(|&(key, down)| keyboard.update(key, down))
            .collect()
    }

    #[test]
    fn fast_taps_in_both_orders_fire_once_each_even_with_repeats() {
        assert_eq!(
            gestures(&[
                (LEFT_CONTROL, true),
                (LEFT_ALT, true),
                (LEFT_ALT, true),
                (LEFT_ALT, false),
                (LEFT_CONTROL, false),
                (LEFT_ALT, true),
                (RIGHT_CONTROL, true),
                (LEFT_ALT, false),
                (RIGHT_CONTROL, false),
            ]),
            [Gesture::ModifierTap, Gesture::ModifierTap]
        );
    }

    #[test]
    fn another_key_cancels_the_tap_even_if_released_before_the_modifiers() {
        assert!(gestures(&[
            (LEFT_CONTROL, true),
            (LEFT_ALT, true),
            (b' ', true),
            (b' ', false),
            (LEFT_ALT, false),
            (LEFT_CONTROL, false),
            (0x10, true),
            (LEFT_CONTROL, true),
            (LEFT_ALT, true),
            (0x10, false),
            (LEFT_CONTROL, false),
            (LEFT_ALT, false),
            (LEFT_CONTROL, true),
            (RIGHT_ALT, true),
            (RIGHT_ALT, false),
            (LEFT_CONTROL, false),
        ])
        .is_empty());
    }

    #[test]
    fn escape_fires_once_per_press_and_cancels_a_modifier_tap() {
        assert_eq!(
            gestures(&[
                (LEFT_CONTROL, true),
                (LEFT_ALT, true),
                (ESCAPE, true),
                (ESCAPE, true),
                (ESCAPE, false),
                (LEFT_ALT, false),
                (LEFT_CONTROL, false),
                (ESCAPE, true),
            ]),
            [Gesture::EscapePressed, Gesture::EscapePressed]
        );
    }
}
