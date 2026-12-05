mod autostart;
mod codex_quota;
mod dwell;
mod editor_drafts;
mod interaction;
#[cfg(any(target_os = "macos", test))]
mod macos_monitors;
#[cfg(target_os = "macos")]
mod macos_paste;
#[cfg(windows)]
mod native;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod native;
#[cfg(windows)]
mod native_apps;
#[cfg(windows)]
mod native_frame;
#[cfg(windows)]
mod native_keyboard;
mod search;
mod shared;
mod store;
mod workspace;
use interaction::{Binding, InteractionContext, PasteTarget, ShortcutState};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
};
use store::{Collection, Input, Item, Store};
use tauri::{Emitter, Manager};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawerReveal {
    Explicit,
    #[cfg(windows)]
    DragHover { x: i32, y: i32 },
}

#[derive(Default)]
pub struct DockState {
    pub hold: bool,
    pub editing: bool,
    pub dragging: bool,
    pub drop_hover: bool,
    pub paused: bool,
    reveal: Option<DrawerReveal>,
    pub force_close: bool,
    pub expanded: bool,
    pub keyboard_latched: bool,
    pub active_collection: Option<String>,
    pub drop_important: bool,
    pub shortcut_capturing: bool,
    pub capture_binding: Binding,
    pub managing: bool,
    pub shared_view: bool,
    pub shared_zone: Option<shared::DropZone>,
}

impl DockState {
    pub fn request_open(&mut self) {
        self.force_close = false;
        self.reveal = Some(DrawerReveal::Explicit);
    }
}
#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub input: Input,
    pub origin_pid: Option<u32>,
    pub collection: Option<String>,
    pub important: bool,
    pub is_drop: bool,
}
pub struct AppState {
    pub store: Store,
    pub queue: mpsc::Sender<(String, ImportRequest)>,
    pub failed: Mutex<HashMap<String, ImportRequest>>,
    pub dock: Arc<Mutex<DockState>>,
    pub target: Mutex<PasteTarget>,
    pub focus_queue: mpsc::Sender<PasteTarget>,
    pub shortcuts: [Mutex<ShortcutState>; 2],
    pub shortcut_requests: Mutex<VecDeque<(Binding, String, mpsc::Sender<Result<String, String>>)>>,
    pub output_lock: Mutex<()>,
}
#[derive(Clone, Serialize)]
pub struct Job {
    id: String,
    name: String,
    phase: String,
    message: Option<String>,
    progress: Option<f64>,
}
pub fn enqueue(app: &tauri::AppHandle, input: Input) {
    enqueue_context(
        app,
        ImportRequest {
            input,
            origin_pid: None,
            collection: None,
            important: false,
            is_drop: false,
        },
    );
}
pub fn enqueue_context(app: &tauri::AppHandle, request: ImportRequest) {
    if let Input::Bookmark(url) = &request.input {
        let _ = app.emit_to("main", "bookmark-capture", url);
        if let Some(state) = app.try_state::<Arc<AppState>>() {
            state.dock.lock().unwrap().request_open();
        }
        return;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let _ = app.emit(
        "import-job",
        Job {
            id: id.clone(),
            name: request.input.name(),
            phase: "queued".into(),
            message: None,
            progress: None,
        },
    );
    if let Some(state) = app.try_state::<Arc<AppState>>() {
        let _ = state.queue.send((id, request));
    }
}

#[tauri::command]
async fn list_items(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<Item>, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.store.list())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
fn get_item(id: String, state: tauri::State<'_, Arc<AppState>>) -> Result<Item, String> {
    state.store.get(&id)
}
#[tauri::command]
fn hide_drawer(state: tauri::State<'_, Arc<AppState>>) {
    state.dock.lock().unwrap().force_close = true;
}
#[tauri::command]
fn list_collections(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<Collection>, String> {
    state.store.collections()
}
#[tauri::command]
fn save_collection(
    id: Option<String>,
    name: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let id = state.store.save_collection(id.as_deref(), &name)?;
    let _ = app.emit("collections-changed", ());
    Ok(id)
}
#[tauri::command]
fn delete_collection(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    state.store.delete_collection(&id)?;
    {
        let mut flags = state.dock.lock().unwrap();
        if flags.active_collection.as_deref() == Some(&id) {
            flags.active_collection = None;
        }
    }
    let _ = app.emit("collections-changed", ());
    let _ = app.emit("items-changed", ());
    Ok(())
}
#[tauri::command]
fn set_collection(
    ids: Vec<String>,
    collection: String,
    value: bool,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    state.store.set_collection(&ids, &collection, value)?;
    let _ = app.emit("items-changed", ());
    let _ = app.emit("collections-changed", ());
    Ok(())
}
#[tauri::command]
fn set_active_collection(
    id: Option<String>,
    important: Option<bool>,
    state: tauri::State<'_, Arc<AppState>>,
) {
    let mut flags = state.dock.lock().unwrap();
    flags.active_collection = id;
    flags.drop_important = important.unwrap_or(false);
}
#[tauri::command]
fn paste_access(request: bool) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        if request && !macos_paste::trusted() {
            macos_paste::request_access();
            native::open(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
                false,
            )?;
        }
        return Ok(macos_paste::trusted());
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = request;
        Ok(true)
    }
}
#[tauri::command]
fn get_interaction_context(state: tauri::State<'_, Arc<AppState>>) -> InteractionContext {
    state.target.lock().unwrap().context()
}
#[tauri::command]
fn get_shortcut(target: Option<Binding>, state: tauri::State<'_, Arc<AppState>>) -> ShortcutState {
    state.shortcuts[target.unwrap_or_default().index()]
        .lock()
        .unwrap()
        .clone()
}
#[tauri::command]
async fn set_shortcut(
    shortcut: String,
    target: Option<Binding>,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<ShortcutState, String> {
    let target = target.unwrap_or_default();
    let shortcut = target.parse_shortcut(&shortcut)?.name().to_owned();
    state.dock.lock().unwrap().shortcut_capturing = false;
    let (send, receive) = mpsc::channel();
    state
        .shortcut_requests
        .lock()
        .unwrap()
        .push_back((target, shortcut, send));
    let shortcut = tauri::async_runtime::spawn_blocking(move || {
        receive
            .recv_timeout(std::time::Duration::from_secs(3))
            .map_err(|_| "快捷键注册超时".to_string())?
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(ShortcutState {
        shortcut,
        error: None,
    })
}
#[tauri::command]
fn set_shortcut_capture(
    value: bool,
    target: Option<Binding>,
    state: tauri::State<'_, Arc<AppState>>,
) {
    let mut flags = state.dock.lock().unwrap();
    flags.shortcut_capturing = value;
    if value {
        flags.capture_binding = target.unwrap_or_default();
        flags.keyboard_latched = true;
    }
}
#[derive(Serialize)]
struct Activation {
    action: String,
    target: Option<store::AppInfo>,
}
#[tauri::command]
async fn activate_item(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<Activation, String> {
    let target = state.target.lock().unwrap().clone();
    let item = state.store.get(&id)?;
    if item.kind == "image" && !target.context().can_paste {
        open_image_viewer(id, state, app).await?;
        return Ok(Activation {
            action: "preview".into(),
            target: None,
        });
    }
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _output = state.output_lock.lock().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        let clipboard_sequence = native::copy_item(&app, &item)?;
        #[cfg(windows)]
        native::copy_item(&app, &item)?;
        #[cfg(windows)]
        let clipboard_sequence = native_apps::clipboard_sequence();
        state.store.touch(&item.id, None)?;
        let result = if target.context().can_paste {
            state.dock.lock().unwrap().force_close = true;
            #[cfg(windows)]
            let paste = native_apps::paste_back(&target, clipboard_sequence);
            #[cfg(target_os = "macos")]
            let paste = macos_paste::paste_back(&target, clipboard_sequence);
            #[cfg(any(windows, target_os = "macos"))]
            if let Err(error) = paste {
                state.dock.lock().unwrap().request_open();
                *state.target.lock().unwrap() = PasteTarget::default();
                let _ = app.emit_to("main", "interaction-context", InteractionContext::default());
                let _ = app.emit("items-changed", ());
                return Err(error);
            }
            #[cfg(windows)]
            let destination = target
                .app
                .or_else(|| native_apps::app_info(&state.store.root, target.pid));
            #[cfg(not(windows))]
            let destination = target.app;
            if let Some(destination) = &destination {
                state.store.touch(&item.id, Some(destination))?;
            }
            Ok(Activation {
                action: "pasted".into(),
                target: destination,
            })
        } else {
            Ok(Activation {
                action: "copied".into(),
                target: None,
            })
        };
        let _ = app.emit("items-changed", ());
        result
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn open_image_viewer(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let item = state.store.get(&id)?;
    if item.kind != "image"
        || !item
            .path
            .as_ref()
            .is_some_and(|path| std::path::Path::new(path).is_file())
    {
        return Err("图片已失效，请重新收集".into());
    }
    if let Some(window) = app.get_webview_window("image-viewer") {
        window
            .emit("viewer-item-changed", &item)
            .map_err(|e| e.to_string())?;
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    } else {
        let monitor = app
            .get_webview_window("main")
            .and_then(|w| w.current_monitor().ok().flatten());
        let (width, height) = monitor
            .map(|m| {
                (
                    m.size().width as f64 / m.scale_factor(),
                    m.size().height as f64 / m.scale_factor(),
                )
            })
            .unwrap_or((1600.0, 1000.0));
        tauri::WebviewWindowBuilder::new(
            &app,
            "image-viewer",
            tauri::WebviewUrl::App(format!("index.html?viewer={id}").into()),
        )
        .title("图片预览 · 随手台")
        .inner_size((width * 0.86).min(1280.0), (height * 0.86).min(920.0))
        .min_inner_size(640.0, 420.0)
        .decorations(false)
        .shadow(true)
        .resizable(true)
        .center()
        .disable_drag_drop_handler()
        .build()
        .map_err(|e| e.to_string())?;
    }
    state.dock.lock().unwrap().force_close = true;
    *state.target.lock().unwrap() = PasteTarget::default();
    let _ = app.emit_to("main", "interaction-context", InteractionContext::default());
    Ok(())
}
#[tauri::command]
async fn open_text_editor(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    use sha2::Digest;
    let item = state.store.get(&id)?;
    if item.kind != "text" {
        return Err("此内容仅支持编辑标题".into());
    }
    let label = format!("text-editor-{:x}", sha2::Sha256::digest(id.as_bytes()));
    let window = if let Some(window) = app.get_webview_window(&label) {
        window
    } else {
        let monitor = app
            .get_webview_window("main")
            .and_then(|w| w.current_monitor().ok().flatten());
        let (available_width, available_height) = monitor
            .map(|m| {
                (
                    m.work_area().size.width as f64 / m.scale_factor(),
                    m.work_area().size.height as f64 / m.scale_factor(),
                )
            })
            .unwrap_or((1440.0, 900.0));
        let width = (available_width - 64.0).clamp(360.0, 1000.0);
        let height = (available_height - 64.0).clamp(320.0, 760.0);
        let query: String = url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
        tauri::WebviewWindowBuilder::new(
            &app,
            label.clone(),
            tauri::WebviewUrl::App(format!("index.html?editor={query}").into()),
        )
        .title("文字编辑 · 随手台")
        .inner_size(width, height)
        .min_inner_size(width.min(640.0), height.min(480.0))
        .decorations(false)
        .shadow(true)
        .resizable(true)
        .skip_taskbar(false)
        .background_color(tauri::utils::config::Color(36, 38, 41, 255))
        .center()
        .disable_drag_drop_handler()
        .build()
        .or_else(|error| app.get_webview_window(&label).ok_or(error))
        .map_err(|e| e.to_string())?
    };
    window.unminimize().map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    state.dock.lock().unwrap().force_close = true;
    *state.target.lock().unwrap() = PasteTarget::default();
    let _ = app.emit_to("main", "interaction-context", InteractionContext::default());
    Ok(())
}
#[tauri::command]
async fn delete_item(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.store.delete(&id))
        .await
        .map_err(|e| e.to_string())??;
    let _ = app.emit("items-changed", ());
    Ok(())
}
#[tauri::command]
fn mark_important(
    id: String,
    value: bool,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    state.store.important(&id, value)?;
    let _ = app.emit("items-changed", ());
    Ok(())
}
#[tauri::command]
fn import_files(
    paths: Vec<String>,
    collection: Option<String>,
    important: Option<bool>,
    app: tauri::AppHandle,
) {
    for path in paths {
        enqueue_context(
            &app,
            ImportRequest {
                input: Input::File(PathBuf::from(path), "添加文件".into()),
                origin_pid: None,
                collection: collection.clone(),
                important: important.unwrap_or(false),
                is_drop: false,
            },
        );
    }
}
#[tauri::command]
async fn add_collection_text(
    collection: String,
    text: String,
    title: Option<String>,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<Item, String> {
    let state = state.inner().clone();
    let item = tauri::async_runtime::spawn_blocking(move || {
        state
            .store
            .add_collection_text(&collection, &text, title.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = app.emit("items-changed", ());
    let _ = app.emit("collections-changed", ());
    Ok(item)
}
#[tauri::command]
async fn get_editor_draft(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<Option<editor_drafts::EditorDraft>, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.store.editor_draft(&id))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn put_editor_draft(
    draft: editor_drafts::EditorDraft,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.store.put_editor_draft(&draft))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn clear_editor_draft(
    id: String,
    through_revision: i64,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        state.store.clear_editor_draft(&id, through_revision)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn update_item(
    id: String,
    title: Option<String>,
    text: Option<String>,
    expected_title: Option<String>,
    expected_text: Option<String>,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<Item, String> {
    let state = state.inner().clone();
    let item = tauri::async_runtime::spawn_blocking(move || {
        state.store.update_item(
            &id,
            title.as_deref(),
            text.as_deref(),
            expected_title.as_deref(),
            expected_text.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = app.emit("items-changed", ());
    Ok(item)
}
#[tauri::command]
fn retry_import(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let input = state
        .failed
        .lock()
        .map_err(|e| e.to_string())?
        .remove(&id)
        .ok_or("此任务已失效，请重新拖入")?;
    enqueue_context(&app, input);
    Ok(())
}
#[tauri::command]
fn set_dock_hold(value: bool, state: tauri::State<'_, Arc<AppState>>) {
    state.dock.lock().unwrap().hold = value;
}
#[tauri::command]
fn get_dock_hold(state: tauri::State<'_, Arc<AppState>>) -> bool {
    state.dock.lock().unwrap().hold
}
#[tauri::command]
fn show_drawer(state: tauri::State<'_, Arc<AppState>>) {
    state.dock.lock().unwrap().request_open();
}
#[tauri::command]
fn set_editing(value: bool, state: tauri::State<'_, Arc<AppState>>) {
    state.dock.lock().unwrap().editing = value;
}
#[tauri::command]
fn set_monitoring(enabled: bool, state: tauri::State<'_, Arc<AppState>>, app: tauri::AppHandle) {
    state.dock.lock().unwrap().paused = !enabled;
    let _ = app.emit("monitoring-changed", enabled);
}
#[tauri::command]
fn get_monitoring(state: tauri::State<'_, Arc<AppState>>) -> bool {
    !state.dock.lock().unwrap().paused
}
#[tauri::command]
async fn copy_item(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _output = state.output_lock.lock().map_err(|e| e.to_string())?;
        let item = state.store.get(&id)?;
        #[cfg(any(windows, target_os = "macos"))]
        {
            native::copy_item(&app, &item)?;
        }
        state.store.touch(&item.id, None)?;
        let _ = app.emit("items-changed", ());
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn start_native_drag(
    ids: Vec<String>,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let items = ids
        .iter()
        .map(|id| state.store.get(id))
        .collect::<Result<Vec<_>, _>>()?;
    let paths: Vec<PathBuf> = items
        .iter()
        .filter_map(|i| i.path.as_ref().map(PathBuf::from))
        .collect();
    if paths.is_empty() {
        return Err("文字请使用复制操作".into());
    }
    let thumbnail = items
        .iter()
        .find_map(|i| i.thumbnail.as_ref().map(PathBuf::from));
    let app2 = app.clone();
    app.run_on_main_thread(move || {
        #[cfg(any(windows, target_os = "macos"))]
        if let Err(error) = native::drag_out(&app2, paths, thumbnail) {
            let _ = app2.emit("operation-error", error);
        }
    })
    .map_err(|e| e.to_string())
}
#[tauri::command]
fn ui_ready(_app: tauri::AppHandle, state: tauri::State<'_, Arc<AppState>>) -> bool {
    #[cfg(windows)]
    native::register_panel_drop(&_app);
    let dock = state.dock.lock().unwrap();
    dock.expanded
}

pub fn run() {
    let _ = env_logger::try_init();
    let builder = tauri::Builder::default();
    #[cfg(any(windows, target_os = "macos"))]
    let builder = builder.register_asynchronous_uri_scheme_protocol("search-icon", search::search_icon);
    // Debug-only data directories can run beside the installed app for native QA.
    let isolated = cfg!(debug_assertions) && std::env::var_os("BM_CUT_DATA_DIR").is_some();
    let background = std::env::args_os()
        .skip(1)
        .any(|arg| arg == autostart::BACKGROUND_ARG);
    let mut initial_dock = DockState::default();
    if std::env::var("BM_CUT_SHOW_ON_START").as_deref() == Ok("1") {
        initial_dock.request_open();
        initial_dock.hold = true;
    } else if !background && !isolated {
        initial_dock.request_open();
    }
    let dock = Arc::new(Mutex::new(initial_dock));
    let builder = if isolated {
        builder
    } else {
        let dock = dock.clone();
        builder.plugin(tauri_plugin_single_instance::init(move |_, args, _| {
            if !args.iter().skip(1).any(|arg| arg == autostart::BACKGROUND_ARG) {
                dock.lock().unwrap().request_open();
            }
        }))
    };
    builder
        .manage(shared::Shared::default())
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            if window.label() == search::WINDOW {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            } else if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    if let Some(state) = window.try_state::<Arc<AppState>>() {
                        state.dock.lock().unwrap().force_close = true;
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(target_os = "macos")]
            shared::import_shared_config,
            shared::shared_list,
            shared::shared_send,
            shared::shared_send_image,
            shared::shared_retry,
            shared::shared_remove,
            shared::shared_receive,
            shared::shared_close_preview,
            shared::shared_drop_zone,
            search::search_source,
            search::search_roots,
            search::change_search_root,
            search::clear_search_history,
            search::show_quick_search,
            search::hide_quick_search,
            search::use_search_result,
            search::search_todo_located,
            autostart::get_autostart,
            autostart::set_autostart,
            codex_quota::get_codex_quota,
            workspace::list_todos,
            workspace::save_todo,
            workspace::complete_todo,
            workspace::delete_todo,
            workspace::list_bookmarks,
            workspace::save_bookmark,
            workspace::delete_bookmark,
            workspace::open_webpage,
            workspace::add_quick_text,
            workspace::set_panel_mode,
            list_items,
            list_collections,
            save_collection,
            delete_collection,
            set_collection,
            set_active_collection,
            get_interaction_context,
            paste_access,
            get_shortcut,
            set_shortcut,
            set_shortcut_capture,
            activate_item,
            get_item,
            open_image_viewer,
            open_text_editor,
            hide_drawer,
            delete_item,
            mark_important,
            import_files,
            add_collection_text,
            update_item,
            get_editor_draft,
            put_editor_draft,
            clear_editor_draft,
            retry_import,
            set_dock_hold,
            get_dock_hold,
            show_drawer,
            set_editing,
            set_monitoring,
            get_monitoring,
            copy_item,
            start_native_drag,
            ui_ready
        ])
        .setup(move |app| {
            let root = std::env::var_os("BM_CUT_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or(app.path().app_local_data_dir()?);
            let (tx, rx) = mpsc::channel::<(String, ImportRequest)>();
            let (focus_tx, _focus_rx) = mpsc::channel();
            let store = Store::open(root.clone()).map_err(std::io::Error::other)?;
            let shortcut = store
                .setting(Binding::Drawer.key(), Binding::Drawer.default_shortcut())
                .map_err(std::io::Error::other)?;
            let search_shortcut = store
                .setting(Binding::Search.key(), Binding::Search.default_shortcut())
                .map_err(std::io::Error::other)?;
            let search_app = app.handle().clone();
            app.manage(
                search::Search::open(&root, move || {
                    let _ = search_app.emit_to(search::WINDOW, "search-index-changed", ());
                })
                .map_err(std::io::Error::other)?,
            );
            let state = Arc::new(AppState {
                store,
                queue: tx,
                failed: Mutex::new(HashMap::new()),
                dock: dock.clone(),
                target: Mutex::new(PasteTarget::default()),
                focus_queue: focus_tx,
                shortcuts: [shortcut, search_shortcut].map(|shortcut| {
                    Mutex::new(ShortcutState {
                        shortcut,
                        error: None,
                    })
                }),
                shortcut_requests: Mutex::new(VecDeque::new()),
                output_lock: Mutex::new(()),
            });
            app.manage(state.clone());
            let assets = app.asset_protocol_scope();
            assets.allow_directory(root.join("media"), true)?;
            assets.allow_directory(root.join("thumbs"), true)?;
            assets.allow_directory(root.join("icons"), true)?;
            #[cfg(windows)]
            native_apps::start_focus_worker(app.handle().clone(), state.clone(), _focus_rx);
            let preview_state = state.clone();
            let preview_handle = app.handle().clone();
            std::thread::Builder::new()
                .name("shelf-thumbnail-upgrade".into())
                .spawn(move || {
                    if matches!(preview_state.store.refresh_long_thumbnails(), Ok(true)) {
                        let _ = preview_handle.emit_to("main", "items-changed", ());
                    }
                })?;
            #[cfg(windows)]
            if !isolated {
                autostart::migrate_background_arg();
            }
            let handle = app.handle().clone();
            std::thread::Builder::new()
                .name("shelf-import".into())
                .spawn(move || {
                    for (id, request) in rx {
                        let input = &request.input;
                        let name = input.name();
                        let _ = handle.emit(
                            "import-job",
                            Job {
                                id: id.clone(),
                                name: name.clone(),
                                phase: "working".into(),
                                message: None,
                                progress: Some(0.0),
                            },
                        );
                        let mut last = std::time::Instant::now();
                        // Throttle progress events without touching the GUI thread.
                        let progress = Mutex::new(&mut last);
                        #[cfg(windows)]
                        let origin = request
                            .origin_pid
                            .and_then(|pid| native_apps::app_info(&state.store.root, pid));
                        #[cfg(not(windows))]
                        let origin = None;
                        let result = state.store.import_with_context(
                            input,
                            origin.as_ref(),
                            request.collection.as_deref(),
                            |p| {
                                let mut time = progress.lock().unwrap();
                                if time.elapsed().as_millis() > 120 || p >= 1.0 {
                                    **time = std::time::Instant::now();
                                    let _ = handle.emit(
                                        "import-job",
                                        Job {
                                            id: id.clone(),
                                            name: name.clone(),
                                            phase: "working".into(),
                                            message: None,
                                            progress: Some(p),
                                        },
                                    );
                                }
                            },
                        );
                        match result {
                            Ok(item) => {
                                if request.important {
                                    let _ = state.store.important(&item.id, true);
                                }
                                let _ = handle.emit("items-changed", ());
                                let _ = handle.emit("collections-changed", ());
                                if request.is_drop {
                                    let _ = handle.emit_to("main", "drop-committed", ());
                                }
                                let _ = handle.emit(
                                    "import-job",
                                    Job {
                                        id,
                                        name,
                                        phase: "done".into(),
                                        message: None,
                                        progress: Some(1.0),
                                    },
                                );
                            }
                            Err(e) => {
                                let mut failed = state.failed.lock().unwrap();
                                if failed.len() >= 20 {
                                    failed.clear();
                                }
                                failed.insert(id.clone(), request);
                                let _ = handle.emit(
                                    "import-job",
                                    Job {
                                        id,
                                        name,
                                        phase: "failed".into(),
                                        message: Some(e),
                                        progress: None,
                                    },
                                );
                            }
                        }
                    }
                })?;
            setup_tray(app)?;
            #[cfg(windows)]
            native::start(app.handle().clone());
            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                native::start(app.handle().clone())?;
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("随手台启动失败");
}
fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    use tauri::{
        menu::{Menu, MenuItem},
        tray::TrayIconBuilder,
    };
    let open = MenuItem::with_id(app, "open", "打开随手台", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "暂停 / 恢复剪贴板记录", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", "退出", true, None::<&str>)?;
    let search = MenuItem::with_id(app, "quick-search", "快速搜索", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &search, &pause, &exit])?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("随手台 · 碰顶即用")
        .menu(&menu)
        .on_menu_event(|app, event| {
            let state = app.state::<Arc<AppState>>();
            match event.id.as_ref() {
                "open" => state.dock.lock().unwrap().request_open(),
                "quick-search" => {
                    if let Err(e) = search::present(app, false) {
                        log::warn!("打开搜索失败: {e}");
                    }
                }
                "pause" => {
                    let mut dock = state.dock.lock().unwrap();
                    dock.paused = !dock.paused;
                    let _ = app.emit("monitoring-changed", !dock.paused);
                }
                "exit" => app.exit(0),
                _ => {}
            }
        })
        .build(app)?;
    Ok(())
}
