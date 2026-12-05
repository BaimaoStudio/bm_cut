use super::{matching, Entry, Kind, Result};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;
use std::{
    io::{BufRead, BufReader, Cursor},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) const SETTINGS: &[(&str, &str, &[&str])] = &[
    (
        "display",
        "显示器",
        &["显示", "屏幕", "分辨率", "亮度", "display"],
    ),
    (
        "sound",
        "声音",
        &["音量", "扬声器", "麦克风", "sound", "volume"],
    ),
    ("bluetooth", "蓝牙", &["bluetooth", "设备"]),
    (
        "network-wifi",
        "Wi-Fi",
        &[
            "wifi",
            "wi‑fi",
            "wi fi",
            "wlan",
            "无线网络",
            "无线网",
            "网络",
        ],
    ),
    ("update", "软件更新", &["系统更新", "update", "macOS"]),
    ("privacy", "隐私与安全性", &["隐私", "权限", "privacy"]),
    ("keyboard", "键盘", &["快捷键", "输入法", "keyboard"]),
];

pub(super) fn settings_url(id: &str) -> Result<String> {
    let pane = match id {
        "display" => "com.apple.Displays-Settings.extension",
        "sound" => "com.apple.Sound-Settings.extension",
        "bluetooth" => "com.apple.BluetoothSettings",
        "network-wifi" => "com.apple.wifi-settings-extension",
        "update" => "com.apple.Software-Update-Settings.extension",
        "privacy" => "com.apple.settings.PrivacySecurity.extension",
        "keyboard" => "com.apple.Keyboard-Settings.extension",
        _ => return Err("系统设置项目已变更".into()),
    };
    Ok(format!("x-apple.systempreferences:{pane}"))
}

pub(super) fn applications() -> Result<Vec<Entry>> {
    let mut apps = Vec::new();
    let mut dirs = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Library/CoreServices/Applications"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("Applications"));
    }
    for dir in dirs {
        scan(&dir, &mut apps, 2);
    }
    Ok(apps)
}

fn scan(dir: &Path, apps: &mut Vec<Entry>, depth: u8) {
    let Ok(files) = dir.read_dir() else { return };
    for file in files.flatten() {
        let path = file.path();
        if file.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.extension().is_some_and(|ext| ext == "app") && path.is_dir() {
            let system = path.starts_with("/System");
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let name = match stem.as_ref() {
                "Calculator" => "计算器",
                "Terminal" => "终端",
                "Safari" => "Safari 浏览器",
                "Mail" => "邮件",
                "System Settings" => "系统设置",
                "TextEdit" => "文本编辑",
                "Activity Monitor" => "活动监视器",
                "Notes" => "备忘录",
                "Preview" => "预览",
                "Calendar" => "日历",
                "WeChat" => "微信",
                "Messages" => "信息",
                "Photos" => "照片",
                "Reminders" => "提醒事项",
                _ => &stem,
            };
            let mut app = Entry::new(
                Kind::App,
                path.to_string_lossy(),
                name,
                if system {
                    "系统应用"
                } else {
                    "应用程序"
                },
            );
            app.system_app = system;
            app.aliases = matching::app_aliases(&app, None);
            app.aliases.push(stem.into_owned());
            apps.push(app);
        } else if depth > 0 && file.file_type().is_ok_and(|ty| ty.is_dir()) {
            scan(&path, apps, depth - 1);
        }
    }
}

pub(super) fn indexed_files(query: &str) -> Result<Vec<Entry>> {
    // Spotlight receives one literal filename predicate per term, never shell input.
    let predicate = matching::terms(query)
        .into_iter()
        .take(12)
        .map(|term| {
            let escaped = term
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('*', "\\*")
                .replace('?', "\\?");
            format!("kMDItemFSName == \"*{escaped}*\"cd")
        })
        .collect::<Vec<_>>()
        .join(" && ");
    if predicate.is_empty() {
        return Ok(vec![]);
    }
    let mut child = Command::new("/usr/bin/mdfind")
        .args(["-0", &predicate])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut entries = vec![];
    let output = child.stdout.take().ok_or("无法读取 Spotlight 搜索结果")?;
    for record in BufReader::new(output)
        .split(0)
        .take(200)
        .map_while(std::result::Result::ok)
    {
        let Ok(value) = String::from_utf8(record) else {
            continue;
        };
        let path = Path::new(&value);
        if !path.is_absolute() || path.extension().is_some_and(|s| s == "app") {
            continue;
        }
        entries.push(Entry::file(&value, path.is_dir()));
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(entries)
}

pub(super) fn icon(path: &str) -> Option<Vec<u8>> {
    autoreleasepool(|_| {
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        let bytes = image.TIFFRepresentation()?.to_vec();
        let thumbnail = crate::store::decode_bytes(&bytes).ok()?.thumbnail(64, 64);
        let mut out = Cursor::new(Vec::new());
        thumbnail.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    })
}
