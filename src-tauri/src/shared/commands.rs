use super::*;
use crate::{store::Item, AppState};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Copy, Deserialize)]
pub struct DropZone {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}
impl DropZone {
    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}
#[tauri::command]
pub fn shared_drop_zone(zone: Option<DropZone>, state: tauri::State<'_, Arc<AppState>>) {
    state.dock.lock().unwrap().shared_zone = zone;
}

#[derive(Default)]
pub struct Shared(
    Mutex<Option<Arc<Space>>>,
    Mutex<Option<(String, NamedTempFile)>>,
);
#[tauri::command]
pub fn shared_close_preview(id: String, shared: tauri::State<'_, Shared>) {
    if let Ok(mut slot) = shared.1.lock() {
        if slot.as_ref().is_some_and(|(current, _)| current == &id) {
            *slot = None;
        }
    }
}
fn space(app: &AppHandle) -> Result<Arc<Space>> {
    let shared = app.state::<Shared>();
    let mut cached = shared.0.lock().map_err(|_| BUSY)?;
    if let Some(space) = cached.as_ref() {
        return Ok(space.clone());
    }
    let root = app.state::<Arc<AppState>>().store.root.clone();
    #[cfg(debug_assertions)]
    let config =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../config/shared-space.local.json");
    #[cfg(not(debug_assertions))]
    let config = app
        .path()
        .resource_dir()
        .map_err(|_| "无法定位共享配置")?
        .join("shared-space.local.json");
    // Keep device-specific configuration outside the signed app bundle.
    #[cfg(target_os = "macos")]
    let config = if root.join("shared-space.local.json").is_file() {
        root.join("shared-space.local.json")
    } else {
        config
    };
    let (cloud, identity) = kodo::Kodo::open(&config)?;
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(identity.to_public().to_string().as_bytes())
    );
    let dir = root.join("shared").join(&fingerprint[..16]);
    #[cfg(debug_assertions)]
    let cloud = {
        let mut c = cloud;
        if std::env::var_os("BM_CUT_DATA_DIR").is_some() {
            let id = std::env::var("BM_CUT_SHARED_TEST_ID")
                .ok()
                .and_then(|v| Uuid::parse_str(&v).ok())
                .ok_or("隔离调试模式未连接共享空间")?;
            c.isolate(id);
        }
        c
    };
    let space = Arc::new(Space::open(dir, identity, Box::new(cloud))?);
    *cached = Some(space.clone());
    Ok(space)
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn import_shared_config(window: tauri::WebviewWindow, app: AppHandle) -> Result<bool> {
    if window.label() != "main" {
        return Err("请从随手台主窗口导入".into());
    }
    blocking(move || {
        let Some(file) = app
            .dialog()
            .file()
            .set_title("选择原设备的 shared-space.local.json")
            .add_filter("共享空间配置", &["json"])
            .blocking_pick_file()
        else {
            return Ok(false);
        };
        let path = file.into_path().map_err(|_| "请选择本机配置文件")?;
        let root = &app.state::<Arc<AppState>>().store.root;
        let mut temp = NamedTempFile::new_in(root).map_err(io_err)?;
        let source = File::open(path).map_err(io_err)?;
        if !source.metadata().map_err(io_err)?.is_file() {
            return Err("请选择配置文件".into());
        }
        if std::io::copy(&mut source.take(65537), &mut temp).map_err(io_err)? > 65536 {
            return Err("配置文件过大".into());
        }
        kodo::Kodo::open(temp.path())?;
        temp.persist_noclobber(root.join("shared-space.local.json"))
            .map_err(|_| "无法写入配置，请检查已有的 shared-space.local.json")?;
        Ok(true)
    })
    .await
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| "共享任务意外中断".to_string())?
}
fn changed(app: &AppHandle) {
    let _ = app.emit_to("main", "shared-changed", ());
}
fn launch(app: AppHandle, space: Arc<Space>, id: String) {
    changed(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let progress_app = app.clone();
        let progress_id = id.clone();
        let result = space.execute(
            &id,
            Arc::new(move |value| {
                let _ = progress_app.emit_to(
                    "main",
                    "shared-progress",
                    serde_json::json!({"id":progress_id,"progress":value*0.96}),
                );
            }),
        );
        changed(&app);
        let _ = app.emit_to(
            "main",
            "shared-finished",
            serde_json::json!({"id":id,"error":result.err()}),
        );
    });
}
fn send_inputs(app: &AppHandle, inputs: Vec<(Input, Option<String>)>) -> Result<usize> {
    if inputs.is_empty() {
        return Err("没有可发送的内容".into());
    }
    let space = space(app)?;
    let mut sent = 0;
    let mut errors = vec![];
    for (input, title) in inputs {
        match space.prepare(input, title) {
            Ok(id) => {
                launch(app.clone(), space.clone(), id);
                sent += 1
            }
            Err(e) => errors.push(e),
        }
    }
    if !errors.is_empty() {
        if sent == 0 {
            return Err(errors.remove(0));
        }
        return Err(format!(
            "已加入 {sent} 项，另有 {} 项未发送。{}",
            errors.len(),
            errors[0]
        ));
    }
    Ok(sent)
}
pub fn accept_drop(app: AppHandle, inputs: Vec<Input>) {
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = send_inputs(&app, inputs.into_iter().map(|i| (i, None)).collect()) {
            let _ = app.emit_to("main", "operation-error", e);
        }
    });
}

#[tauri::command]
pub async fn shared_list(refresh: bool, app: AppHandle) -> Result<Snapshot> {
    blocking(move || {
        let space = space(&app)?;
        if refresh {
            space.refresh()?
        }
        space.snapshot()
    })
    .await
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    Text { text: String },
    Files { paths: Vec<PathBuf> },
    Local { ids: Vec<String> },
}
#[tauri::command]
pub async fn shared_send(source: Source, app: AppHandle) -> Result<usize> {
    blocking(move || {
        let state = app.state::<Arc<AppState>>();
        let inputs = match source {
            Source::Text { text } => vec![(Input::Text(text, String::new()), None)],
            Source::Files { paths } => paths
                .into_iter()
                .map(|p| (Input::File(p, String::new()), None))
                .collect(),
            Source::Local { ids } => ids
                .into_iter()
                .map(|id| {
                    let item = state.store.get(&id)?;
                    let input = if let Some(text) = item.text {
                        Input::Text(text, String::new())
                    } else {
                        Input::File(item.path.ok_or("本机原件已失效")?.into(), String::new())
                    };
                    Ok((input, item.title))
                })
                .collect::<Result<Vec<_>>>()?,
        };
        send_inputs(&app, inputs)
    })
    .await
}
#[tauri::command]
pub async fn shared_send_image(request: tauri::ipc::Request<'_>, app: AppHandle) -> Result<usize> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("未读取到截图".into());
    };
    check_size(bytes.len() as u64)?;
    let bytes = bytes.clone();
    blocking(move || {
        let kind = image::guess_format(&bytes).map_err(|_| "无法读取粘贴的图片")?;
        let ext = kind.extensions_str().first().copied().unwrap_or("png");
        send_inputs(
            &app,
            vec![(
                Input::Image(bytes, format!("剪贴板图片.{ext}"), String::new()),
                None,
            )],
        )
    })
    .await
}
#[tauri::command]
pub async fn shared_remove(id: String, app: AppHandle) -> Result<()> {
    blocking(move || {
        let space = space(&app)?;
        space.schedule_remove(&id)?;
        launch(app, space, id);
        Ok(())
    })
    .await
}
#[tauri::command]
pub async fn shared_retry(id: String, app: AppHandle) -> Result<()> {
    blocking(move || {
        let space = space(&app)?;
        space.retry(&id)?;
        launch(app, space, id);
        Ok(())
    })
    .await
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Copy,
    Preview,
    Save,
    Collect,
}
#[tauri::command]
pub async fn shared_receive(
    id: String,
    action: Action,
    member: Option<usize>,
    app: AppHandle,
) -> Result<Option<String>> {
    blocking(move || {
        let space = space(&app)?;
        let meta = space.entry(&id)?;
        let meta = if meta.kind == "folder" {
            if member.is_some_and(|i| meta.members.get(i).is_some_and(|m| m.sha256.is_some())) {
                meta.member_file(member.unwrap())?
            } else {
                if action != Action::Save || member.is_some_and(|i| i >= meta.members.len()) {
                    return Err(INVALID.into());
                }
                let Some(choice) = app
                    .dialog()
                    .file()
                    .set_title("选择文件夹的保存位置")
                    .blocking_pick_folder()
                else {
                    return Ok(None);
                };
                let parent = choice.into_path().map_err(|_| "请选择本机保存位置")?;
                space.save_folder(&meta, member, &parent, |progress| {
                    let _ = app.emit_to(
                        "main",
                        "shared-progress",
                        serde_json::json!({"id":id,"progress":progress}),
                    );
                })?;
                return Ok(Some("文件夹已保存到本机".into()));
            }
        } else if member.is_some() {
            return Err(INVALID.into());
        } else {
            meta
        };
        let state = app.state::<Arc<AppState>>();
        let save = if action == Action::Save {
            let choice = app
                .dialog()
                .file()
                .set_file_name(&meta.name)
                .blocking_save_file();
            let Some(choice) = choice else {
                return Ok(None);
            };
            Some(choice.into_path().map_err(|_| "请选择本机保存位置")?)
        } else {
            None
        };
        let dir = save.as_ref().and_then(|p| p.parent()).unwrap_or(&space.dir);
        let file = space.download(&meta, dir, |progress| {
            let _ = app.emit_to(
                "main",
                "shared-progress",
                serde_json::json!({"id":id,"progress":progress}),
            );
        })?;
        if let Some(path) = save {
            file.persist(&path).map_err(|e| io_err(e.error))?;
            return Ok(Some("已另存到本机".into()));
        }
        let text = if meta.kind == "text" {
            Some(fs::read_to_string(file.path()).map_err(io_err)?)
        } else {
            None
        };
        match action {
            Action::Save => unreachable!(),
            Action::Copy => {
                if meta.kind == "file" {
                    return Err("请使用另存为".into());
                }
                let _guard = state.output_lock.lock().map_err(|_| BUSY)?;
                let item = Item {
                    id,
                    kind: meta.kind,
                    text,
                    name: meta.name,
                    title: meta.title,
                    path: Some(file.path().to_string_lossy().into()),
                    thumbnail: None,
                    source: "共享空间".into(),
                    updated_at: meta.sent_at,
                    size: meta.size as i64,
                    width: None,
                    height: None,
                    source_app: None,
                    paste_app: None,
                    pasted_at: None,
                    important: false,
                    collection_ids: vec![],
                };
                #[cfg(any(windows, target_os = "macos"))]
                crate::native::copy_item(&app, &item)?;
                Ok(Some("已复制".into()))
            }
            Action::Preview => {
                if let Some(text) = text {
                    return Ok(Some(text));
                }
                if meta.kind != "image" {
                    return Err("此文件无法预览".into());
                }
                let image = store::decode(file.path())?;
                let mut preview = tempfile::Builder::new()
                    .prefix("shared-")
                    .suffix(".png")
                    .tempfile_in(state.store.root.join("thumbs"))
                    .map_err(io_err)?;
                image
                    .write_to(preview.as_file_mut(), image::ImageFormat::Png)
                    .map_err(|_| "无法生成预览")?;
                preview.as_file_mut().flush().map_err(io_err)?;
                let path = preview.path().to_string_lossy().into_owned();
                *app.state::<Shared>().1.lock().map_err(|_| BUSY)? = Some((id, preview));
                Ok(Some(path))
            }
            Action::Collect => {
                let temp = tempfile::tempdir_in(&space.dir).map_err(io_err)?;
                let source = "共享空间".to_string();
                let input = if let Some(text) = text {
                    Input::Text(text, source)
                } else {
                    let dest = temp.path().join(&meta.name);
                    file.persist_noclobber(&dest).map_err(|e| io_err(e.error))?;
                    Input::File(dest, source)
                };
                state.store.import(&input, |_| {})?;
                let _ = app.emit_to("main", "items-changed", ());
                Ok(Some("已加入本地收集".into()))
            }
        }
    })
    .await
}
