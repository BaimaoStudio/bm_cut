//! Shell discovery and Windows Search run on background COM apartments.
mod app_origin;
use super::{Entry, Kind};
use image::ImageEncoder;
use std::{ffi::c_void, path::Path};
use windows::{
    core::{w, Interface, Owned, BSTR, GUID, PCWSTR, PWSTR},
    Win32::{
        Foundation::{HWND, RECT, SIZE},
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        },
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
            WICBitmapUsePremultipliedAlpha, WICConvertBitmapSource,
        },
        Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath},
        System::{
            Com::{
                CLSIDFromProgID, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                IDispatch, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, DISPATCH_FLAGS,
                DISPATCH_METHOD, DISPPARAMS,
            },
            Variant::VARIANT,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::{
                BHID_EnumItems, Common::ITEMIDLIST, FOLDERID_AppsFolder, IEnumShellItems,
                ILGetSize, IShellItem, IShellItem2, IShellItemImageFactory, SHCreateItemFromIDList,
                SHCreateItemFromParsingName, SHGetIDListFromObject, SHGetKnownFolderItem,
                SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW, ShellExecuteW,
                KF_FLAG_DEFAULT, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SIGDN,
                SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIIGBF_ICONONLY,
            },
            WindowsAndMessaging::{GetForegroundWindow, SW_SHOWNORMAL},
        },
    },
};

struct Apartment(bool);
impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // A Tauri worker may already belong to another initialized apartment.
        if hr.0 == 0x80010106u32 as i32 {
            return Ok(Self(false));
        }
        hr.ok()?;
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
fn shell_string(result: windows::core::Result<PWSTR>) -> Option<String> {
    let value = result.ok()?;
    let text = unsafe { value.to_string().ok() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    text.filter(|s| !s.is_empty())
}
fn shell_name(item: &IShellItem, form: SIGDN) -> Option<String> {
    shell_string(unsafe { item.GetDisplayName(form) })
}

pub(super) struct ShellApp {
    pub(super) pidl: Box<[u8]>,
    icon: std::sync::OnceLock<Option<Vec<u8>>>,
}

impl ShellApp {
    pub(super) fn icon_png(&self) -> Option<Vec<u8>> {
        self.icon.get_or_init(|| self.read_icon()).clone()
    }

    fn read_icon(&self) -> Option<Vec<u8>> {
        let _apt = Apartment::enter().ok()?;
        let images = unsafe { SHCreateItemFromIDList(self.pidl.as_ptr().cast()) }.ok()?;
        shell_icon_png(&images)
    }
}

pub(super) fn file_icon_png(path: &str) -> Option<Vec<u8>> {
    let _apt = Apartment::enter().ok()?;
    let name = wide(path);
    let images = unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }.ok()?;
    shell_icon_png(&images)
}

fn shell_icon_png(images: &IShellItemImageFactory) -> Option<Vec<u8>> {
    // Use the Explorer icon, including per-file and customized folder icons.
    // WIC converts its premultiplied BGRA to straight RGBA for the transparent PNG.
    const SIZE_PX: i32 = 64;
    unsafe {
        let size = SIZE {
            cx: SIZE_PX,
            cy: SIZE_PX,
        };
        let bitmap = Owned::new(images.GetImage(size, SIIGBF_ICONONLY).ok()?);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let source = wic
            .CreateBitmapFromHBITMAP(*bitmap, Default::default(), WICBitmapUsePremultipliedAlpha)
            .ok()?;
        let rgba = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &source).ok()?;
        let (mut width, mut height) = (0, 0);
        rgba.GetSize(&mut width, &mut height).ok()?;
        if !(1..=SIZE_PX as u32).contains(&width) || !(1..=SIZE_PX as u32).contains(&height) {
            return None;
        }
        let mut pixels = vec![0; (width * height * 4) as usize];
        rgba.CopyPixels(std::ptr::null(), width * 4, &mut pixels)
            .ok()?;
        if !pixels.chunks_exact(4).any(|p| p[3] != 0) {
            return None;
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
            .ok()?;
        Some(png)
    }
}

pub fn applications() -> Result<Vec<Entry>, String> {
    let enumerate = || -> windows::core::Result<Vec<Entry>> {
        let _apt = Apartment::enter()?;
        unsafe {
            let folder: IShellItem =
                SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let provisioned = app_origin::provisioned_families();
            let mut entries = Vec::new();
            loop {
                let mut next = [None];
                items.Next(&mut next, None)?;
                let Some(item) = next[0].take() else { break };
                if let (Some(title), Some(locator)) = (
                    shell_name(&item, SIGDN_NORMALDISPLAY),
                    shell_name(&item, SIGDN_DESKTOPABSOLUTEPARSING),
                ) {
                    // AppsFolder parsing names can be AppUserModelIDs or known-folder aliases.
                    // Keep the Shell's absolute PIDL for both desktop and packaged applications.
                    if let Ok(raw) = SHGetIDListFromObject(&item) {
                        let pidl = Pidl(raw);
                        let size = ILGetSize(Some(pidl.0)) as usize;
                        if size >= 2 {
                            let properties = item.cast::<IShellItem2>().ok();
                            let property = |key| {
                                properties
                                    .as_ref()
                                    .and_then(|item| shell_string(item.GetString(key)))
                            };
                            let target = property(&PKEY_Link_TargetParsingPath);
                            let arguments = property(&PKEY_Link_Arguments);
                            let system_app = app_origin::is_system_app(
                                &locator,
                                target.as_deref(),
                                arguments.as_deref(),
                                &provisioned,
                            );
                            let detail = target.as_deref().unwrap_or(&locator).to_owned();
                            let mut entry = Entry::new(Kind::App, locator, title, detail);
                            entry.system_app = system_app;
                            entry.aliases = super::matching::app_aliases(&entry, target.as_deref());
                            let bytes = std::slice::from_raw_parts(pidl.0.cast::<u8>(), size);
                            entry.shell_app = Some(std::sync::Arc::new(ShellApp {
                                pidl: bytes.into(),
                                icon: Default::default(),
                            }));
                            entries.push(entry);
                        }
                    }
                }
            }
            let mut names = std::collections::HashMap::new();
            for entry in &entries {
                *names.entry(entry.title.to_lowercase()).or_insert(0usize) += 1;
            }
            for entry in &mut entries {
                let source = if entry.system_app {
                    "Windows 系统应用"
                } else {
                    "已安装应用"
                };
                entry.detail = if names[&entry.title.to_lowercase()] == 1 {
                    source.into()
                } else {
                    format!("{source} · {}", entry.detail)
                };
            }
            Ok(entries)
        }
    };
    enumerate().map_err(|e| format!("读取 Windows 应用目录失败 · {e}"))
}

fn dispatch(class: PCWSTR) -> windows::core::Result<IDispatch> {
    unsafe { CoCreateInstance(&CLSIDFromProgID(class)?, None, CLSCTX_INPROC_SERVER) }
}
fn call(
    object: &IDispatch,
    name: PCWSTR,
    flags: DISPATCH_FLAGS,
    mut args: Vec<VARIANT>,
) -> windows::core::Result<VARIANT> {
    let mut id = 0;
    args.reverse();
    let params = DISPPARAMS {
        rgvarg: args.as_mut_ptr(),
        cArgs: args.len() as u32,
        ..Default::default()
    };
    let mut result = VARIANT::default();
    unsafe {
        object.GetIDsOfNames(&GUID::zeroed(), &name, 1, 0x400, &mut id)?;
        object.Invoke(
            id,
            &GUID::zeroed(),
            0x400,
            flags,
            &params,
            Some(&mut result),
            None,
            None,
        )?;
    }
    Ok(result)
}

fn like_literal(query: &str) -> String {
    let mut literal = String::new();
    for c in query.chars() {
        match c {
            '\'' => literal.push_str("''"),
            '[' => literal.push_str("[[]"),
            '%' => literal.push_str("[%]"),
            '_' => literal.push_str("[_]"),
            _ => literal.push(c),
        }
    }
    literal
}
pub fn indexed_files(query: &str) -> Result<Vec<Entry>, String> {
    let read = || -> windows::core::Result<Vec<Entry>> {
        let _apt = Apartment::enter()?;
        let connection = dispatch(w!("ADODB.Connection"))?;
        call(
            &connection,
            w!("Open"),
            DISPATCH_METHOD,
            vec![VARIANT::from(
                "Provider=Search.CollatorDSO;Extended Properties='Application=Windows';",
            )],
        )?;
        let literal = like_literal(query);
        // Prefix matches get a separate budget so broad substring matches cannot crowd them out.
        let mut entries = Vec::new();
        let terms = super::matching::terms(query);
        if terms.is_empty() {
            return Ok(entries);
        }
        let all_terms = terms
            .iter()
            .map(|term| format!("System.FileName LIKE '%{}%'", like_literal(term)))
            .collect::<Vec<_>>()
            .join(" AND ");
        for predicate in [format!("System.FileName LIKE '{literal}%'"), all_terms] {
            let sql = format!("SELECT TOP 100 System.ItemUrl,System.FileAttributes FROM SYSTEMINDEX WHERE SCOPE='file:' AND {predicate} ORDER BY System.FileName");
            let rows = dispatch(w!("ADODB.Recordset"))?;
            call(
                &rows,
                w!("Open"),
                DISPATCH_METHOD,
                vec![
                    VARIANT::from(sql.as_str()),
                    VARIANT::from(connection.clone()),
                    0i32.into(),
                    1i32.into(),
                    1i32.into(),
                ],
            )?;
            let eof = call(
                &rows,
                w!("EOF"),
                windows::Win32::System::Com::DISPATCH_PROPERTYGET,
                vec![],
            )?;
            if !bool::try_from(&eof)? {
                // Win32 filenames cannot contain these field and row separators.
                let value = call(
                    &rows,
                    w!("GetString"),
                    DISPATCH_METHOD,
                    vec![
                        2i32.into(),
                        (-1i32).into(),
                        "\u{1f}".into(),
                        "\u{1e}".into(),
                        "".into(),
                    ],
                )?;
                let table = BSTR::try_from(&value)?.to_string();
                for row in table.split('\u{1e}') {
                    if let Some((uri, attributes)) = row.split_once('\u{1f}') {
                        // System.ItemPathDisplay may contain localized shell names ("公用桌面").
                        // The local file crawl URL stores the literal path, including %, # and spaces.
                        if let Some(raw) = uri.strip_prefix("file:") {
                            let path = raw.strip_prefix("///").unwrap_or(raw).replace('/', "\\");
                            if super::index::is_local(&path) {
                                let directory = attributes
                                    .parse::<u32>()
                                    .map(|v| v & 16 != 0)
                                    .unwrap_or_else(|_| Path::new(&path).is_dir());
                                entries.push(Entry::file(&path, directory));
                            }
                        }
                    }
                }
            }
            call(&rows, w!("Close"), DISPATCH_METHOD, vec![])?;
            if entries.len() >= 50 {
                break;
            }
        }
        Ok(entries)
    };
    read().map_err(|e| format!("Windows 文件索引暂不可用 · {e}"))
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

struct Pidl(*mut ITEMIDLIST);
impl Pidl {
    fn parse(value: &str) -> Result<Self, String> {
        let name = wide(value);
        let mut item = std::ptr::null_mut();
        unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut item, 0, None) }
            .map_err(|e| format!("Windows 找不到此项目 · {e}"))?;
        Ok(Self(item))
    }
}
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast::<c_void>())) }
    }
}
pub fn open_target(value: &str, shell_id: Option<&[u8]>, reveal: bool) -> Result<(), String> {
    let _apt = Apartment::enter().map_err(|e| e.to_string())?;
    if reveal {
        let pidl = Pidl::parse(value)?;
        unsafe { SHOpenFolderAndSelectItems(pidl.0, None, 0) }
            .map_err(|e| format!("打开所在位置失败 · {e}"))?;
    } else if let Some(bytes) = shell_id {
        let mut launch = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC,
            lpIDList: bytes.as_ptr().cast_mut().cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut launch) }.map_err(|e| format!("启动应用失败 · {e}"))?;
    } else {
        let name = wide(value);
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(name.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(format!(
                "Windows 无法打开此项目 · 错误 {}",
                result.0 as isize
            ));
        }
    }
    Ok(())
}

pub fn foreground_identity() -> Option<(isize, u32)> {
    use ::windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        (pid != 0).then_some((window.0 as isize, pid))
    }
}
pub fn restore_foreground(search: isize, previous: (isize, u32)) {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
    };
    unsafe {
        let window = HWND(previous.0 as *mut c_void);
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if GetForegroundWindow().0 as isize == search
            && IsWindow(Some(window)).as_bool()
            && pid == previous.1
        {
            let _ = SetForegroundWindow(window);
        }
    }
}

pub fn foreground_work_area() -> Option<(RECT, f64)> {
    unsafe {
        let foreground: HWND = GetForegroundWindow();
        let monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        Some((info.rcWork, f64::from(x.max(96)) / 96.0))
    }
}
