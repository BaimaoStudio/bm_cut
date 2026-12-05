mod index;
mod matching;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use crate::{store::Store, AppState};
use index::{Index, Root};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

type Result<T> = std::result::Result<T, String>;
pub const WINDOW: &str = "quick-search";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    App,
    File,
    Folder,
    Setting,
    Text,
    Image,
    Attachment,
    Todo,
    Bookmark,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::File => "file",
            Self::Folder => "folder",
            Self::Setting => "setting",
            Self::Text => "text",
            Self::Image => "image",
            Self::Attachment => "attachment",
            Self::Todo => "todo",
            Self::Bookmark => "bookmark",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        [
            Self::App,
            Self::File,
            Self::Folder,
            Self::Setting,
            Self::Text,
            Self::Image,
            Self::Attachment,
            Self::Todo,
            Self::Bookmark,
        ]
        .into_iter()
        .find(|k| k.name() == s)
    }
    fn category(self) -> Category {
        match self {
            Self::App => Category::Apps,
            Self::File | Self::Folder => Category::Files,
            Self::Setting => Category::Settings,
            _ => Category::Shelf,
        }
    }
}
#[derive(Clone)]
struct Entry {
    kind: Kind,
    system_app: bool,
    locator: String,
    title: String,
    detail: String,
    aliases: Vec<String>,
    body_match: bool,
    #[cfg(windows)]
    shell_app: Option<Arc<windows::ShellApp>>,
}
impl Entry {
    fn new(
        kind: Kind,
        locator: impl Into<String>,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            system_app: false,
            locator: locator.into(),
            title: title.into(),
            detail: detail.into(),
            aliases: vec![],
            body_match: false,
            #[cfg(windows)]
            shell_app: None,
        }
    }
    fn file(path: &str, directory: bool) -> Self {
        let title = Path::new(path)
            .file_name()
            .map(|v| v.to_string_lossy())
            .unwrap_or_else(|| path.into());
        Self::new(
            if directory { Kind::Folder } else { Kind::File },
            path,
            title,
            path,
        )
    }
    fn id(&self) -> String {
        entry_id(self.kind, &self.locator)
    }
    fn rank(&self, query: &str, terms: &[&str]) -> Option<u8> {
        std::iter::once(&self.title)
            .chain(&self.aliases)
            .filter_map(|text| matching::name_rank(text, query, terms))
            .min()
            .or(self.body_match.then_some(4))
    }
}
fn entry_id(kind: Kind, locator: &str) -> String {
    if matches!(kind, Kind::File | Kind::Folder) {
        format!("file:{}", index::path_key(Path::new(locator)))
    } else {
        format!("{}:{locator}", kind.name())
    }
}
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    All,
    Apps,
    Files,
    Settings,
    Shelf,
}
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Apps,
    Settings,
    Shelf,
    Custom,
    Windows,
    Recent,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    id: String,
    kind: Kind,
    system_app: bool,
    title: String,
    detail: String,
    rank: u8,
    uses: u32,
    last: i64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    request_id: u64,
    hits: Vec<Hit>,
}

#[cfg(target_os = "macos")]
use macos::SETTINGS;
#[cfg(not(target_os = "macos"))]
const SETTINGS: &[(&str, &str, &[&str])] = &[
    (
        "display",
        "显示",
        &["屏幕", "显示器", "分辨率", "亮度", "display"],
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
    (
        "windowsupdate",
        "Windows 更新",
        &["更新", "系统更新", "update"],
    ),
    (
        "defaultapps",
        "默认应用",
        &["默认程序", "默认浏览器", "default apps"],
    ),
];
fn settings() -> &'static [Entry] {
    static CATALOG: OnceLock<Vec<Entry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        SETTINGS
            .iter()
            .map(|(id, title, aliases)| {
                let detail = if cfg!(target_os = "macos") { "系统设置" } else { "Windows 设置" };
                let mut entry = Entry::new(Kind::Setting, *id, *title, detail);
                entry.aliases = aliases.iter().map(|s| s.to_string()).collect();
                for name in std::iter::once(title).chain(aliases.iter()) {
                    entry.aliases.extend(matching::spellings(name));
                }
                entry.aliases.sort_unstable();
                entry.aliases.dedup();
                entry
            })
            .collect()
    })
}

fn shelf_entries(store: &Store, needle: &str, by_id: bool) -> Result<Vec<Entry>> {
    // A reader on the shelf's WAL cannot hold up clipboard imports or editor autosaves.
    let db = Connection::open_with_flags(
        store.root.join("shelf.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| e.to_string())?;
    let words = if by_id {
        vec![needle]
    } else {
        matching::terms(needle)
    };
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let filter = |fields: &[&str]| {
        if by_id {
            return "id=?1".to_owned();
        }
        (1..=words.len())
            .map(|slot| {
                let expressions = fields
                    .iter()
                    .map(|field| format!("instr(lower({field}),?{slot})>0"))
                    .collect::<Vec<_>>()
                    .join(" OR ");
                format!("({expressions})")
            })
            .collect::<Vec<_>>()
            .join(" AND ")
    };
    let item_filter = filter(&["name", "title", "text"]);
    let page_filter = filter(&["title", "url"]);
    let sql = format!("SELECT CASE kind WHEN 'file' THEN 'attachment' ELSE kind END, id,
        coalesce(nullif(title,''),name), source, name FROM items WHERE {item_filter}
        UNION ALL SELECT 'todo',id,title,CASE completed WHEN 1 THEN '已完成待办' ELSE '待办' END,coalesce(url,'')
        FROM todos WHERE {page_filter}
        UNION ALL SELECT 'bookmark',id,title,url,url FROM bookmarks WHERE {page_filter}");
    let mut stmt = db.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(words), |r| {
            let kind: String = r.get(0)?;
            Ok((
                kind,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut entries = vec![];
    for row in rows {
        let (kind, id, title, detail, alias) = row.map_err(|e| e.to_string())?;
        if let Some(kind) = Kind::parse(&kind) {
            let mut entry = Entry::new(kind, id, title, detail);
            if matches!(kind, Kind::Text | Kind::Image | Kind::Attachment) && alias != entry.title {
                entry.detail = format!("{} · {}", entry.detail, alias);
            }
            entry.aliases.push(alias);
            entry.body_match = !by_id;
            entries.push(entry);
        }
    }
    Ok(entries)
}

type Apps = (Mutex<Option<Result<Vec<Entry>>>>, Condvar);
type Acknowledgements = HashMap<String, tokio::sync::oneshot::Sender<Result<()>>>;
#[derive(Default)]
struct Current {
    id: u64,
    entries: HashMap<String, Entry>,
}
pub struct Search {
    index: Result<Index>,
    apps: Arc<Apps>,
    current: Mutex<Current>,
    system_worker: tokio::sync::Semaphore,
    navigation: Mutex<Acknowledgements>,
    #[cfg(windows)]
    previous_window: Mutex<Option<(isize, u32)>>,
}
impl Search {
    pub fn open(data: &Path, publish: impl Fn() + Send + 'static) -> Result<Self> {
        let apps: Arc<Apps> = Default::default();
        #[cfg(any(windows, target_os = "macos"))]
        {
            let cache = Arc::downgrade(&apps);
            std::thread::Builder::new()
                .name("search-applications".into())
                .spawn(move || {
                    while let Some(cache) = cache.upgrade() {
                        #[cfg(windows)]
                        let result = windows::applications();
                        #[cfg(target_os = "macos")]
                        let result = macos::applications();
                        let mut snapshot = cache.0.lock().unwrap();
                        if result.is_ok() || !matches!(snapshot.as_ref(), Some(Ok(_))) {
                            *snapshot = Some(result);
                        }
                        cache.1.notify_all();
                        drop(snapshot);
                        drop(cache);
                        std::thread::sleep(Duration::from_secs(120));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            index: Index::open(data, publish),
            apps,
            current: Mutex::default(),
            system_worker: tokio::sync::Semaphore::new(1),
            navigation: Mutex::default(),
            #[cfg(windows)]
            previous_window: Mutex::default(),
        })
    }
    fn index(&self) -> Result<&Index> {
        self.index
            .as_ref()
            .map_err(|e| format!("本地搜索索引不可用 · {e}"))
    }
    fn app_entries(&self) -> Result<Vec<Entry>> {
        let snapshot = self.apps.0.lock().unwrap();
        let (snapshot, _) = self
            .apps
            .1
            .wait_timeout_while(snapshot, Duration::from_secs(3), |s| s.is_none())
            .unwrap();
        snapshot
            .clone()
            .unwrap_or_else(|| Err("正在读取应用目录，请稍后重试".into()))
    }
    #[cfg(any(windows, target_os = "macos"))]
    fn result_icon_png(&self, store: &Store, path: &str) -> Option<Vec<u8>> {
        let id = percent_encoding::percent_decode_str(path.strip_prefix('/')?)
            .decode_utf8()
            .ok()?;
        // Resolve only a published result and release the query lock before any Shell or SQLite call.
        let entry = self.current.lock().ok()?.entries.get(id.as_ref())?.clone();
        #[cfg(target_os = "macos")]
        match entry.kind {
            Kind::App | Kind::File | Kind::Folder => macos::icon(&entry.locator),
            Kind::Attachment => macos::icon(&store.get(&entry.locator).ok()?.path?),
            _ => None,
        }
        #[cfg(windows)]
        match entry.kind {
            Kind::App => entry.shell_app?.icon_png(),
            Kind::File | Kind::Folder => windows::file_icon_png(&entry.locator),
            Kind::Attachment => windows::file_icon_png(&store.get(&entry.locator).ok()?.path?),
            _ => None,
        }
    }
    fn begin(&self, id: u64) -> bool {
        let mut current = self.current.lock().unwrap();
        if id > current.id {
            current.entries.clear();
            current.id = id;
        }
        current.id == id
    }
    fn query(
        &self,
        store: &Store,
        id: u64,
        source: Source,
        category: Category,
        needle: &str,
    ) -> Result<Batch> {
        let usage = self.index().and_then(Index::usage);
        let usage = if source == Source::Recent {
            usage?
        } else {
            usage.unwrap_or_default()
        };
        let counts: HashMap<_, _> = usage
            .iter()
            .map(|(kind, loc, uses, last)| (entry_id(*kind, loc), (*uses, *last)))
            .collect();
        let rows = match source {
            Source::Recent => {
                let mut recent = vec![];
                let mut apps = None;
                for (kind, locator, _, _) in usage {
                    if category != Category::All && kind.category() != category {
                        continue;
                    }
                    let entry = match kind {
                        Kind::App => apps
                            .get_or_insert_with(|| self.app_entries().unwrap_or_default())
                            .iter()
                            .find(|e| e.locator == locator)
                            .cloned(),
                        Kind::Setting => settings().iter().find(|e| e.locator == locator).cloned(),
                        Kind::File | Kind::Folder => std::fs::metadata(&locator)
                            .ok()
                            .map(|meta| Entry::file(&locator, meta.is_dir())),
                        _ => shelf_entries(store, &locator, true)?
                            .into_iter()
                            .find(|e| e.kind == kind),
                    };
                    if let Some(entry) = entry {
                        recent.push(entry);
                    }
                    if recent.len() >= 40 {
                        break;
                    }
                }
                recent
            }
            Source::Apps => self.app_entries()?,
            Source::Settings => settings().to_vec(),
            Source::Shelf => shelf_entries(store, needle, false)?,
            Source::Custom => self.index()?.files(needle)?,
            #[cfg(windows)]
            Source::Windows => windows::indexed_files(needle)?,
            #[cfg(target_os = "macos")]
            Source::Windows => macos::indexed_files(needle)?,
            #[cfg(not(any(windows, target_os = "macos")))]
            Source::Windows => vec![],
        };
        let mut unique = HashMap::new();
        let terms = matching::terms(needle);
        let ime_spelling = match source {
            Source::Apps | Source::Settings => matching::ime_spelling(needle),
            _ => None,
        };
        for entry in rows {
            if category != Category::All && entry.kind.category() != category {
                continue;
            }
            let rank = entry.rank(needle, &terms).or_else(|| {
                let spelling = ime_spelling.as_deref()?;
                entry
                    .aliases
                    .iter()
                    .filter_map(|alias| matching::name_rank(alias, spelling, &[]))
                    .min()
            });
            let Some(rank) = rank else { continue };
            let key = entry.id();
            let (uses, last) = counts.get(&key).copied().unwrap_or_default();
            let hit = Hit {
                id: key.clone(),
                kind: entry.kind,
                system_app: entry.system_app,
                title: entry.title.clone(),
                detail: entry.detail.clone(),
                rank,
                uses,
                last,
            };
            unique.insert(key, (hit, entry));
        }
        let mut sorted: Vec<_> = unique.into_values().collect();
        sorted.sort_by(|(a, _), (b, _)| {
            if source == Source::Recent {
                b.last.cmp(&a.last).then(a.id.cmp(&b.id))
            } else {
                a.system_app
                    .cmp(&b.system_app)
                    .then(a.rank.cmp(&b.rank))
                    .then(b.uses.cmp(&a.uses))
                    .then(b.last.cmp(&a.last))
                    .then(a.title.cmp(&b.title))
                    .then(a.id.cmp(&b.id))
            }
        });
        let mut current = self.current.lock().unwrap();
        let mut hits = vec![];
        if current.id == id {
            for (hit, entry) in sorted.into_iter().take(60) {
                current.entries.insert(hit.id.clone(), entry);
                hits.push(hit);
            }
        }
        Ok(Batch {
            request_id: id,
            hits,
        })
    }
}
#[cfg(any(windows, target_os = "macos"))]
pub fn search_icon(
    context: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let app = context.app_handle().clone();
    let allowed = context.webview_label() == WINDOW && request.method() == tauri::http::Method::GET;
    // Keep bursts of file icons from occupying the blocking workers used by search sources.
    static ICON_WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    tauri::async_runtime::spawn(async move {
        let png = if allowed {
            let _permit = ICON_WORKERS.acquire().await.expect("icon queue stays open");
            tauri::async_runtime::spawn_blocking(move || {
                let state = app.try_state::<Arc<AppState>>()?;
                app.try_state::<Search>()?
                    .result_icon_png(&state.store, request.uri().path())
            })
            .await
            .ok()
            .flatten()
        } else {
            None
        };
        let builder = tauri::http::Response::builder();
        let response = match png {
            Some(bytes) => builder
                .header("Content-Type", "image/png")
                .header("Cache-Control", "private, max-age=120")
                .body(bytes),
            None => builder
                .status(404)
                .header("Cache-Control", "no-store")
                .body(Vec::new()),
        };
        responder.respond(response.expect("static search icon response headers"));
    });
}

fn require_window(window: &WebviewWindow, label: &str) -> Result<()> {
    if window.label() == label {
        Ok(())
    } else {
        Err("此操作需要从对应窗口发起".into())
    }
}
#[tauri::command]
pub async fn search_source(
    window: WebviewWindow,
    app: AppHandle,
    request_id: u64,
    source: Source,
    category: Category,
    query: String,
) -> Result<Batch> {
    require_window(&window, WINDOW)?;
    let search = app.state::<Search>();
    let empty = || Batch {
        request_id,
        hits: vec![],
    };
    let query = query.trim().to_lowercase();
    if !search.begin(request_id) || (query.is_empty() != (source == Source::Recent)) {
        return Ok(empty());
    }
    let _permit = if source == Source::Windows {
        Some(
            search
                .system_worker
                .acquire()
                .await
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    if !search.begin(request_id) {
        return Ok(empty());
    }
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.state::<Search>().query(
            &handle.state::<Arc<AppState>>().store,
            request_id,
            source,
            category,
            &query,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn search_roots(app: AppHandle) -> Result<Vec<Root>> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Search>().index()?.roots())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn change_search_root(
    window: WebviewWindow,
    app: AppHandle,
    action: String,
    path: String,
) -> Result<()> {
    require_window(&window, WINDOW)?;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Search>().index()?.configure(&action, &path)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn clear_search_history(window: WebviewWindow, search: State<'_, Search>) -> Result<()> {
    require_window(&window, WINDOW)?;
    search.index()?.clear_history()
}
#[tauri::command]
pub fn hide_quick_search(window: WebviewWindow, restore_focus: Option<bool>) -> Result<()> {
    require_window(&window, WINDOW)?;
    dismiss(&window, restore_focus.unwrap_or(true))
}
fn dismiss(window: &WebviewWindow, restore: bool) -> Result<()> {
    #[cfg(not(windows))]
    let _ = restore;
    #[cfg(windows)]
    {
        let previous = window
            .state::<Search>()
            .previous_window
            .lock()
            .unwrap()
            .take();
        if restore {
            if let (Some(previous), Ok(hwnd)) = (previous, window.hwnd()) {
                windows::restore_foreground(hwnd.0 as isize, previous);
            }
        }
    }
    window.hide().map_err(|e| e.to_string())
}
pub fn present(app: &AppHandle, toggle: bool) -> Result<()> {
    let window = app.get_webview_window(WINDOW).ok_or("搜索窗口尚未就绪")?;
    let visible = window.is_visible().unwrap_or(false);
    if toggle && visible {
        return dismiss(&window, true);
    }
    #[cfg(target_os = "macos")]
    if let Some(monitor) = app.cursor_position().ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
    {
        let area = monitor.work_area();
        let (x, y, w, h) = placement(
            area.position.x, area.position.y, area.size.width as i32,
            area.size.height as i32, monitor.scale_factor(),
        );
        window.set_size(tauri::PhysicalSize::new(w, h)).map_err(|e| e.to_string())?;
        window.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    } else {
        window.center().map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    if !visible {
        *app.state::<Search>().previous_window.lock().unwrap() = windows::foreground_identity();
    }
    #[cfg(windows)]
    if let Some((area, scale)) = windows::foreground_work_area() {
        let (x, y, w, h) = placement(
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            scale,
        );
        window
            .set_position(tauri::PhysicalPosition::new(x, y))
            .map_err(|e| e.to_string())?;
        window
            .set_size(tauri::PhysicalSize::new(w, h))
            .map_err(|e| e.to_string())?;
    }
    window
        .emit("quick-search-open", ())
        .map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    window.as_ref().set_focus().map_err(|e| e.to_string())
}
fn placement(left: i32, top: i32, width: i32, height: i32, scale: f64) -> (i32, i32, u32, u32) {
    let inset = (16.0 * scale).round() as i32;
    let w = ((690.0 * scale).round() as i32)
        .min(width - 2 * inset)
        .max(1);
    let h = ((448.0 * scale).round() as i32)
        .min(height - 2 * inset)
        .max(1);
    (
        left + (width - w) / 2,
        top + (height - h) / 3,
        w as u32,
        h as u32,
    )
}
#[tauri::command]
pub fn show_quick_search(app: AppHandle) -> Result<()> {
    present(&app, false)
}

#[derive(Clone, Serialize)]
struct Locate {
    ticket: String,
    id: String,
}
async fn locate_todo(app: &AppHandle, id: &str) -> Result<()> {
    let search = app.state::<Search>();
    let ticket = uuid::Uuid::new_v4().to_string();
    let (send, receive) = tokio::sync::oneshot::channel();
    search
        .navigation
        .lock()
        .unwrap()
        .insert(ticket.clone(), send);
    let result = async {
        app.emit_to(
            "main",
            "locate-search-todo",
            Locate {
                ticket: ticket.clone(),
                id: id.into(),
            },
        )
        .map_err(|e| e.to_string())?;
        tokio::time::timeout(Duration::from_secs(3), receive)
            .await
            .map_err(|_| "工作台暂时没有响应，请重试".to_string())?
            .map_err(|e| e.to_string())?
    }
    .await;
    search.navigation.lock().unwrap().remove(&ticket);
    result?;
    let state = app.state::<Arc<AppState>>();
    state.dock.lock().unwrap().request_open();
    let main = app.get_webview_window("main").ok_or("工作台窗口尚未就绪")?;
    main.show().map_err(|e| e.to_string())?;
    main.set_focus().map_err(|e| e.to_string())
}
#[tauri::command]
pub fn search_todo_located(
    window: WebviewWindow,
    search: State<'_, Search>,
    ticket: String,
    error: Option<String>,
) -> Result<()> {
    require_window(&window, "main")?;
    if let Some(reply) = search.navigation.lock().unwrap().remove(&ticket) {
        let _ = reply.send(error.map_or(Ok(()), Err));
    }
    Ok(())
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Open,
    Reveal,
}
#[tauri::command]
pub async fn use_search_result(
    window: WebviewWindow,
    app: AppHandle,
    request_id: u64,
    id: String,
    action: Action,
) -> Result<()> {
    require_window(&window, WINDOW)?;
    let service = app.state::<Search>();
    let entry = {
        let current = service.current.lock().unwrap();
        if current.id != request_id {
            return Err("搜索结果已更新，请重新选择".into());
        }
        current
            .entries
            .get(&id)
            .cloned()
            .ok_or("此结果已失效，请重新搜索")?
    };
    let state = app.state::<Arc<AppState>>();
    let locate = action == Action::Reveal;
    if locate && !matches!(entry.kind, Kind::File | Kind::Folder | Kind::Attachment) {
        return Err("此项目没有文件位置".into());
    }
    match entry.kind {
        Kind::Text => crate::copy_item(entry.locator.clone(), state, app.clone()).await?,
        Kind::Image => crate::open_image_viewer(entry.locator.clone(), state, app.clone()).await?,
        Kind::Todo => locate_todo(&app, &entry.locator).await?,
        _ => {
            let target = entry.clone();
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || -> Result<()> {
                let state = handle.state::<Arc<AppState>>();
                let locator = match target.kind {
                    Kind::Bookmark => {
                        let url: Option<String> = state
                            .store
                            .db
                            .lock()
                            .map_err(|e| e.to_string())?
                            .query_row(
                                "SELECT url FROM bookmarks WHERE id=?1",
                                [target.locator],
                                |r| r.get(0),
                            )
                            .optional()
                            .map_err(|e| e.to_string())?;
                        return crate::workspace::open_webpage(url.ok_or("此收藏已删除")?);
                    }
                    #[cfg(target_os = "macos")]
                    Kind::Setting => macos::settings_url(&target.locator)?,
                    #[cfg(not(target_os = "macos"))]
                    Kind::Setting => format!("ms-settings:{}", target.locator),
                    Kind::Attachment => state
                        .store
                        .get(&target.locator)?
                        .path
                        .ok_or("收集的文件已失效")?,
                    _ => target.locator,
                };
                if matches!(target.kind, Kind::File | Kind::Folder | Kind::Attachment)
                    && !Path::new(&locator).exists()
                {
                    return Err("此项目已移动、删除或当前无法访问".into());
                }
                #[cfg(windows)]
                {
                    let shell_id = target.shell_app.as_ref().map(|app| app.pidl.as_ref());
                    windows::open_target(&locator, shell_id, locate)?;
                }
                #[cfg(target_os = "macos")]
                crate::native::open(&locator, locate)?;
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())??;
        }
    }
    if let Err(e) = service.index().and_then(|index| index.used(&entry)) {
        log::warn!("保存最近使用失败: {e}");
    }
    Ok(())
}
#[cfg(test)]
mod tests;
