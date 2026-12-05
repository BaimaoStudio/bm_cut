use crate::store::AppInfo;
use serde::Serialize;

const DRAWER_MODIFIER_SHORTCUT: &str = "Ctrl+左 Alt";

#[derive(Clone, Default)]
pub struct PasteTarget {
    #[cfg(target_os = "macos")]
    pub paste: Option<std::sync::Arc<std::sync::mpsc::Sender<crate::macos_paste::PasteRequest>>>,
    pub window: isize,
    pub focus: isize,
    pub pid: u32,
    pub editable: bool,
    pub password: bool,
    pub app: Option<AppInfo>,
}
#[derive(Clone, Default, Serialize)]
pub struct InteractionContext {
    pub can_paste: bool,
    pub target: Option<AppInfo>,
}
impl PasteTarget {
    pub fn context(&self) -> InteractionContext {
        InteractionContext {
            can_paste: self.editable && !self.password && self.window != 0,
            target: self.app.clone(),
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Binding {
    #[default]
    Drawer,
    Search,
}
impl Binding {
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn other(self) -> Self {
        if self == Self::Drawer {
            Self::Search
        } else {
            Self::Drawer
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Drawer => "shortcut",
            Self::Search => "search_shortcut",
        }
    }
    pub fn event(self) -> &'static str {
        match self {
            Self::Drawer => "shortcut-changed",
            Self::Search => "search-shortcut-changed",
        }
    }

    pub fn default_shortcut(self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Self::Drawer => "Ctrl+Alt+Space",
            #[cfg(not(target_os = "macos"))]
            Self::Drawer => DRAWER_MODIFIER_SHORTCUT,
            Self::Search => "Ctrl+Alt+K",
        }
    }

    pub fn parse_shortcut(self, value: &str) -> Result<Shortcut, String> {
        let modifier_tap = value.split_once('+').is_some_and(|(ctrl, alt)| {
            ctrl.trim().eq_ignore_ascii_case("Ctrl") && alt.trim().eq_ignore_ascii_case("左 Alt")
        });
        if modifier_tap && !cfg!(target_os = "macos") {
            return match self {
                Self::Drawer => Ok(Shortcut::ModifierTap),
                Self::Search => Err("这个组合键已用于随手台的另一个快捷键".into()),
            };
        }
        let (modifiers, key, name) = parse_key_chord(value)?;
        Ok(Shortcut::KeyChord {
            modifiers,
            key,
            name,
        })
    }
}

#[derive(Clone, Serialize)]
pub struct ShortcutState {
    pub shortcut: String,
    pub error: Option<String>,
}

pub enum Shortcut {
    ModifierTap,
    KeyChord {
        modifiers: u32,
        key: u32,
        name: String,
    },
}

impl Shortcut {
    pub fn name(&self) -> &str {
        match self {
            Self::ModifierTap => DRAWER_MODIFIER_SHORTCUT,
            Self::KeyChord { name, .. } => name,
        }
    }
}

fn parse_key_chord(value: &str) -> Result<(u32, u32, String), String> {
    let mut modifiers = 0u32;
    let mut key = None;
    for token in value.split('+').map(str::trim) {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= 2,
            "alt" => modifiers |= 1,
            "shift" => modifiers |= 4,
            #[cfg(target_os = "macos")]
            "cmd" | "command" => modifiers |= 8,
            token => {
                if key.is_some() {
                    return Err("快捷键只能包含一个普通按键".into());
                }
                key = Some(match token {
                    "space" => 0x20,
                    _ if token.len() == 1 && token.as_bytes()[0].is_ascii_alphanumeric() => {
                        token.as_bytes()[0].to_ascii_uppercase() as u32
                    }
                    _ if token.starts_with('f') => token[1..]
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (1..=24).contains(n))
                        .map(|n| 0x6f + n)
                        .ok_or("不支持这个快捷键")?,
                    _ => return Err("可使用字母、数字、空格或 F1–F24".into()),
                });
            }
        }
    }
    let key = key.ok_or("请选择一个普通按键")?;
    if modifiers & 11 == 0 {
        return Err("快捷键需要包含 Ctrl 或 Alt".into());
    }
    if key == 0x73 && modifiers == 1 {
        return Err("Alt+F4 是系统快捷键".into());
    }
    let mut normalized = Vec::new();
    if modifiers & 8 != 0 {
        normalized.push("Cmd".to_string())
    }
    if modifiers & 2 != 0 {
        normalized.push("Ctrl".to_string())
    }
    if modifiers & 1 != 0 {
        normalized.push("Alt".to_string())
    }
    if modifiers & 4 != 0 {
        normalized.push("Shift".to_string())
    }
    normalized.push(match key {
        0x20 => "Space".into(),
        0x70..=0x87 => format!("F{}", key - 0x6f),
        _ => char::from_u32(key).unwrap().to_string(),
    });
    Ok((modifiers, key, normalized.join("+")))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_are_normalized_and_invalid_or_destructive_chords_rejected() {
        assert_eq!(
            parse_key_chord("shift+control+k").unwrap(),
            (6, 75, "Ctrl+Shift+K".into())
        );
        assert_eq!(parse_key_chord("Ctrl+Alt+Space").unwrap().1, 32);
        for invalid in ["Alt+F4", "Ctrl+Alt", "K", "Ctrl+A+B", "Alt+F25", "Win+R"] {
            assert!(
                Binding::Drawer.parse_shortcut(invalid).is_err(),
                "{invalid}"
            );
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn modifier_tap_is_the_drawer_default_and_is_reserved_for_it() {
        let shortcut = Binding::Drawer.parse_shortcut("Ctrl + 左 Alt").unwrap();
        assert!(matches!(shortcut, Shortcut::ModifierTap));
        assert_eq!(shortcut.name(), Binding::Drawer.default_shortcut());
        assert!(Binding::Search.parse_shortcut(shortcut.name()).is_err());
        assert!(matches!(
            Binding::Search
                .parse_shortcut(Binding::Search.default_shortcut())
                .unwrap(),
            Shortcut::KeyChord { .. }
        ));
    }
}
