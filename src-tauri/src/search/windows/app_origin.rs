use super::wide;
use std::{collections::HashSet, path::Path};
use windows::{
    core::{HSTRING, PCWSTR},
    ApplicationModel::{AppInfo, PackageSignatureKind},
    Win32::System::ApplicationInstallationAndServicing::SfcIsFileProtected,
};
use winreg::{
    enums::{HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_WOW64_64KEY},
    RegKey,
};

// The provisioning catalog describes the machine image even after a Store update.
// Only recognized Windows bundles use this signal, so OEM and enterprise apps stay installed apps.
pub(super) fn provisioned_families() -> HashSet<String> {
    let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Applications",
        KEY_ENUMERATE_SUB_KEYS | KEY_WOW64_64KEY,
    ) else {
        return HashSet::new();
    };
    key.enum_keys()
        .filter_map(Result::ok)
        .filter_map(|full_name| {
            let (name, rest) = full_name.split_once('_')?;
            let (_, publisher) = rest.rsplit_once('_')?;
            Some(format!("{name}_{publisher}").to_ascii_lowercase())
        })
        .collect()
}

fn windows_package(id: &str, family: &str, provisioned: &HashSet<String>) -> bool {
    let family = family.to_ascii_lowercase();
    if let Some(name) = family.strip_suffix("_8wekyb3d8bbwe") {
        // Core Windows apps can carry a Store signature once updated or reinstalled.
        match name {
            "microsoft.windowscalculator"
            | "microsoft.windowsnotepad"
            | "microsoft.paint"
            | "microsoft.mspaint"
            | "microsoft.screensketch"
            | "microsoft.windowsstore"
            | "microsoft.storepurchaseapp"
            | "microsoft.windows.photos"
            | "microsoft.windowscamera"
            | "microsoft.windowsalarms"
            | "microsoft.windowssoundrecorder"
            | "microsoft.windowsterminal"
            | "microsoft.sechealthui"
            | "microsoft.windowsmaps"
            | "microsoft.zunemusic"
            | "microsoft.zunevideo"
            | "microsoft.microsoftstickynotes"
            | "microsoft.windowsfeedbackhub"
            | "microsoft.yourphone"
            | "microsoft.gethelp"
            | "microsoft.getstarted"
            | "microsoft.people"
            | "microsoft.windowscommunicationsapps"
            | "microsoftcorporationii.quickassist" => return true,
            "microsoft.bingnews"
            | "microsoft.bingweather"
            | "microsoft.gamingapp"
            | "microsoft.xboxapp"
            | "microsoft.xboxgamingoverlay"
            | "microsoft.microsoftsolitairecollection"
            | "microsoft.microsoftofficehub"
            | "microsoft.todos"
            | "microsoft.outlookforwindows"
            | "microsoft.windows.devhome"
            | "microsoft.powerautomatedesktop"
                if provisioned.contains(&family) =>
            {
                return true
            }
            _ => {}
        }
    }
    if family == "clipchamp.clipchamp_yxz26nhyzhsrt" && provisioned.contains(&family) {
        return true;
    }
    AppInfo::GetFromAppUserModelId(&HSTRING::from(id))
        .and_then(|app| app.Package())
        .and_then(|package| package.SignatureKind())
        .is_ok_and(|signature| signature == PackageSignatureKind::System)
}

fn protected_file(path: &Path) -> bool {
    let Some(name) = path.to_str() else {
        return false;
    };
    if !path.is_absolute() || name.starts_with(r"\\") {
        return false;
    }
    let name = wide(name);
    unsafe { SfcIsFileProtected(Default::default(), PCWSTR(name.as_ptr())).as_bool() }
}

fn protected_argument(arguments: &str) -> bool {
    let args = arguments.trim_start();
    let first = if let Some(quoted) = args.strip_prefix('"') {
        quoted.split('"').next()
    } else {
        args.split_whitespace().next()
    };
    let Some(file) = first else { return false };
    let file = file.split(',').next().unwrap_or(file);
    if let Some((prefix, relative)) = file.split_once('\\') {
        if prefix.eq_ignore_ascii_case("%windir%") || prefix.eq_ignore_ascii_case("%systemroot%") {
            return std::env::var_os("SystemRoot")
                .is_some_and(|root| protected_file(&Path::new(&root).join(relative)));
        }
    }
    protected_file(Path::new(file))
}

pub(super) fn is_system_app(
    locator: &str,
    target: Option<&str>,
    arguments: Option<&str>,
    provisioned: &HashSet<String>,
) -> bool {
    let id = match locator.split_once('\\') {
        Some((folder, id))
            if folder.eq_ignore_ascii_case("shell:AppsFolder")
                || folder.eq_ignore_ascii_case("::{4234D49B-0245-4DF3-B780-3893943456E1}") =>
        {
            id
        }
        _ => locator,
    };
    if let Some((family, _)) = id.split_once('!') {
        if family.contains('_') && !family.contains(['\\', '/']) {
            return windows_package(id, family, provisioned);
        }
    }
    // These desktop Shell entries can have a virtual target or a separately serviced binary.
    if matches!(
        id.to_ascii_lowercase().as_str(),
        "microsoft.windows.explorer"
            | "microsoft.windows.controlpanel"
            | "microsoft.windows.shell.rundialog"
            | "microsoft.windows.administrativetools"
            | "msedge"
    ) {
        return true;
    }
    let path = Path::new(target.unwrap_or(locator));
    if !protected_file(path) {
        return false;
    }
    let host = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match (host.as_str(), arguments.filter(|s| !s.trim().is_empty())) {
        (
            "cmd.exe" | "powershell.exe" | "wscript.exe" | "cscript.exe" | "rundll32.exe"
            | "mmc.exe" | "mshta.exe" | "explorer.exe" | "control.exe" | "conhost.exe",
            Some(args),
        ) => protected_argument(args),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_identity_distinguishes_store_updates_and_separately_installed_software() {
        let provisioned = HashSet::from([
            "microsoft.todos_8wekyb3d8bbwe".into(),
            "contoso.editor_0123456789abc".into(),
        ]);
        for (identity, system) in [
            (
                r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                true,
            ),
            ("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", true),
            ("Microsoft.Todos_8wekyb3d8bbwe!App", true),
            ("Microsoft.WindowsCalculator_0123456789abc!App", false),
            ("Microsoft.Office.Desktop_8wekyb3d8bbwe!Word", false),
            ("Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe!App", false),
            ("OpenAI.Codex_2p2nqsd0c76g0!App", false),
            ("Contoso.Editor_0123456789abc!App", false),
            ("Microsoft.VisualStudioCode", false),
            ("Microsoft.Windows.Explorer", true),
            ("MSEdge", true),
            ("MSEdgeBeta", false),
        ] {
            assert_eq!(
                is_system_app(identity, None, None, &provisioned),
                system,
                "{identity}"
            );
        }
        assert!(!windows_package(
            "Microsoft.Todos_8wekyb3d8bbwe!App",
            "Microsoft.Todos_8wekyb3d8bbwe",
            &HashSet::new()
        ));
    }

    #[test]
    fn a_system_host_does_not_make_a_third_party_launcher_a_system_app() {
        let system =
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let args = Some(r#""D:\third party\launch.vbs""#);
        let provisioned = HashSet::new();
        for (file, arguments, expected) in [
            ("wscript.exe", args, false),
            ("cmd.exe", Some("/k developer-tools.cmd"), false),
            ("cmd.exe", None, true),
            ("mmc.exe", Some(r#""%windir%\System32\services.msc""#), true),
            ("mmc.exe", Some(r#""D:\vendor tools\console.msc""#), false),
        ] {
            assert_eq!(
                is_system_app(
                    "Microsoft.AutoGenerated.{example}",
                    system.join(file).to_str(),
                    arguments,
                    &provisioned
                ),
                expected,
                "{file} {arguments:?}"
            );
        }
    }
}
