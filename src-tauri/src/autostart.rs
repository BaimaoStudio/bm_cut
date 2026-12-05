pub const BACKGROUND_ARG: &str = "--background";

#[cfg(windows)]
mod windows {
    use super::BACKGROUND_ARG;
    use std::{ffi::OsString, io, path::Path};
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY},
        RegKey,
    };

    // Tauri's NSIS uninstaller removes the Run value named after the product.
    const NAME: &str = "随手台";
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn disabled_by_windows(root: &RegKey) -> io::Result<bool> {
        let value = optional(
            root.open_subkey_with_flags(APPROVED, KEY_QUERY_VALUE)
                .and_then(|key| key.get_raw_value(NAME)),
        )?;
        Ok(value.is_some_and(|v| v.vtype == REG_BINARY && matches!(v.bytes.first(), Some(3 | 7))))
    }

    fn remove_value(root: &RegKey, path: &str) -> io::Result<()> {
        optional(
            root.open_subkey_with_flags(path, KEY_SET_VALUE)
                .and_then(|key| key.delete_value(NAME)),
        )?;
        Ok(())
    }

    fn commands(exe: &Path) -> (OsString, OsString) {
        let mut command = OsString::from("\"");
        command.push(exe);
        command.push("\"");
        let mut background = command.clone();
        background.push(" ");
        background.push(BACKGROUND_ARG);
        (command, background)
    }

    fn migrate(root: &RegKey, exe: &Path) -> io::Result<()> {
        let (legacy, background) = commands(exe);
        let Some(run) = optional(root.open_subkey_with_flags(RUN, KEY_QUERY_VALUE))? else {
            return Ok(());
        };
        let registered: Option<OsString> = optional(run.get_value(NAME))?;
        if registered.is_some_and(|value| value.eq_ignore_ascii_case(&legacy)) {
            root.open_subkey_with_flags(RUN, KEY_SET_VALUE)?
                .set_value(NAME, &background)?;
        }
        Ok(())
    }

    fn entry(root: &RegKey, exe: &Path, change: Option<bool>) -> io::Result<bool> {
        let (legacy, background) = commands(exe);

        match change {
            Some(true) => {
                let (run, _) = root.create_subkey_with_flags(RUN, KEY_SET_VALUE)?;
                run.set_value(NAME, &background)?;
                if disabled_by_windows(root)? {
                    remove_value(root, APPROVED)?;
                }
            }
            Some(false) => remove_value(root, RUN)?,
            None => {}
        }

        let registered: Option<OsString> = optional(
            root.open_subkey_with_flags(RUN, KEY_QUERY_VALUE)
                .and_then(|key| key.get_value(NAME)),
        )?;
        Ok(registered.is_some_and(|value| {
            value.eq_ignore_ascii_case(&legacy) || value.eq_ignore_ascii_case(&background)
        }) && !disabled_by_windows(root)?)
    }

    pub(super) fn migrate_background_arg() -> io::Result<()> {
        migrate(
            &RegKey::predef(HKEY_CURRENT_USER),
            &std::env::current_exe()?,
        )
    }

    pub(super) fn access(change: Option<bool>) -> io::Result<bool> {
        entry(
            &RegKey::predef(HKEY_CURRENT_USER),
            &std::env::current_exe()?,
            change,
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use winreg::RegValue;

        #[test]
        fn round_trip_and_external_disable_in_a_private_hive() -> io::Result<()> {
            let dir = tempfile::tempdir()?;
            let file = dir.path().join("startup.dat");
            let root = RegKey::load_app_key(&file, true)?;
            let exe = Path::new(r"C:\Program Files\随手台\bm-cut.exe");
            assert!(!entry(&root, exe, None)?);
            assert!(root.open_subkey(RUN).is_err());
            assert!(entry(&root, exe, Some(true))?);
            drop(root);
            let root = RegKey::load_app_key(&file, true)?;
            assert!(entry(&root, exe, None)?);
            assert_eq!(
                root.open_subkey(RUN)?.get_value::<String, _>(NAME)?,
                format!("\"{}\" --background", exe.display())
            );
            let (approved, _) = root.create_subkey(APPROVED)?;
            approved.set_raw_value(
                NAME,
                &RegValue {
                    vtype: REG_BINARY,
                    bytes: (&[3u8; 12][..]).into(),
                },
            )?;
            assert!(!entry(&root, exe, None)?);
            assert!(entry(&root, exe, Some(true))?);
            assert!(!entry(&root, exe, Some(false))?);
            assert!(!entry(&root, exe, Some(false))?);
            Ok(())
        }

        #[test]
        fn migration_only_changes_matching_legacy_entries_and_preserves_disabled_status(
        ) -> io::Result<()> {
            let dir = tempfile::tempdir()?;
            let root = RegKey::load_app_key(dir.path().join("startup.dat"), true)?;
            let exe = Path::new(r"C:\Program Files\随手台\bm-cut.exe");
            migrate(&root, exe)?;
            assert!(root.open_subkey(RUN).is_err());

            let (run, _) = root.create_subkey(RUN)?;
            let other = "\"D:\\old\\bm-cut.exe\"";
            run.set_value(NAME, &other)?;
            migrate(&root, exe)?;
            assert_eq!(run.get_value::<String, _>(NAME)?, other);

            let (legacy, background) = commands(exe);
            run.set_value(NAME, &legacy)?;
            assert!(entry(&root, exe, None)?);
            let (approved, _) = root.create_subkey(APPROVED)?;
            approved.set_raw_value(
                NAME,
                &RegValue {
                    vtype: REG_BINARY,
                    bytes: (&[3u8; 12][..]).into(),
                },
            )?;
            migrate(&root, exe)?;
            migrate(&root, exe)?;
            assert_eq!(run.get_value::<OsString, _>(NAME)?, background);
            assert!(!entry(&root, exe, None)?);
            Ok(())
        }
    }
}

#[cfg(windows)]
pub fn migrate_background_arg() {
    if let Err(error) = windows::migrate_background_arg() {
        log::warn!("无法更新随手台开机启动项: {error}");
    }
}

#[cfg(target_os = "macos")]
fn macos_access(change: Option<bool>) -> Result<bool, String> {
    use std::{env, fs, path::PathBuf};
    let label = "com.bmcut.shelf";
    let dir = PathBuf::from(env::var_os("HOME").ok_or("找不到用户目录")?)
        .join("Library/LaunchAgents");
    let path = dir.join(format!("{label}.plist"));
    let error = |e: std::io::Error| e.to_string();
    match change {
        Some(true) => {
            let exe = env::current_exe().map_err(error)?;
            let exe = exe.to_str().ok_or("应用路径无法读取")?;
            let mut item = plist::Dictionary::new();
            item.insert("Label".into(), label.into());
            item.insert("RunAtLoad".into(), true.into());
            item.insert("ProgramArguments".into(), plist::Value::Array(vec![exe.into(), BACKGROUND_ARG.into()]));
            fs::create_dir_all(&dir).map_err(error)?;
            let file = tempfile::NamedTempFile::new_in(&dir).map_err(error)?;
            plist::to_writer_xml(file.as_file(), &item).map_err(|e| e.to_string())?;
            file.persist(&path).map_err(|e| e.to_string())?;
        }
        Some(false) if path.is_file() => fs::remove_file(&path).map_err(error)?,
        _ => {}
    }
    Ok(path.is_file())
}

fn access(change: Option<bool>) -> Result<bool, String> {
    #[cfg(windows)]
    return windows::access(change).map_err(|e| format!("无法访问 Windows 启动项（{e}）"));
    #[cfg(target_os = "macos")]
    return macos_access(change);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = change;
        Err("开机自启仅支持 Windows 桌面版".into())
    }
}

#[tauri::command]
pub fn get_autostart() -> Result<bool, String> {
    access(None)
}

#[tauri::command]
pub fn set_autostart(enabled: bool) -> Result<bool, String> {
    access(Some(enabled))
}
