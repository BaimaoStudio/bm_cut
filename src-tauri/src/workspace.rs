use crate::{
    store::{now, Input, Item, Result, Store},
    AppState,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::sync::Arc;
use tauri::Emitter;

#[derive(Clone, Debug, Serialize)]
pub struct Todo {
    pub id: String,
    pub title: String,
    pub scheduled_for: Option<String>,
    pub completed: bool,
    pub url: Option<String>,
    pub updated_at: i64,
    pub created_at: i64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub group: String,
    pub updated_at: i64,
}

pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS todos(id TEXT PRIMARY KEY,title TEXT NOT NULL,scheduled_for TEXT,completed INTEGER NOT NULL DEFAULT 0,url TEXT,updated_at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS bookmarks(id TEXT PRIMARY KEY,title TEXT NOT NULL,url TEXT NOT NULL UNIQUE,category TEXT NOT NULL DEFAULT 'later',updated_at INTEGER NOT NULL);
      CREATE INDEX IF NOT EXISTS todos_schedule ON todos(completed,scheduled_for);").map_err(|e|e.to_string())?;
    let mut query = db
        .prepare("PRAGMA table_info(todos)")
        .map_err(|e| e.to_string())?;
    let columns = query
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    if !columns.iter().any(|column| column == "created_at") {
        db.execute_batch("ALTER TABLE todos ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0; UPDATE todos SET created_at=updated_at;").map_err(|e|e.to_string())?;
    }
    Ok(())
}
fn title(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 120 {
        return Err("标题需要 1–120 个字".into());
    }
    Ok(value.to_string())
}
pub fn web_url(value: &str) -> Result<String> {
    let url = url::Url::parse(value.trim()).map_err(|_| "请输入完整的 http 或 https 网址")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("仅支持不含账号密码的 http / https 网址".into());
    }
    if value.len() > 8192 {
        return Err("网址过长".into());
    }
    Ok(url.to_string())
}
fn date(value: Option<&str>) -> Result<Option<String>> {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let valid = || -> Option<()> {
        let bytes = value.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        if !bytes
            .iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        {
            return None;
        }
        let y = value[..4].parse::<u32>().ok()?;
        let m = value[5..7].parse::<usize>().ok()?;
        let d = value[8..].parse::<u32>().ok()?;
        if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) {
            return None;
        }
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let days = [
            31,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        (d >= 1 && d <= days[m - 1]).then_some(())
    };
    valid().ok_or("日期无效")?;
    Ok(Some(value.to_string()))
}
impl Store {
    pub fn todos(&self) -> Result<Vec<Todo>> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let mut query=db.prepare("SELECT id,title,scheduled_for,completed,url,updated_at,created_at FROM todos ORDER BY created_at DESC,rowid DESC").map_err(|e|e.to_string())?;
        let rows = query
            .query_map([], |r| {
                Ok(Todo {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    scheduled_for: r.get(2)?,
                    completed: r.get(3)?,
                    url: r.get(4)?,
                    updated_at: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
    pub fn save_todo(
        &self,
        id: Option<&str>,
        name: &str,
        scheduled: Option<&str>,
        url: Option<&str>,
    ) -> Result<String> {
        let name = title(name)?;
        let scheduled = date(scheduled)?;
        let url = url.filter(|v| !v.is_empty()).map(web_url).transpose()?;
        let db = self.db.lock().map_err(|e| e.to_string())?;
        if let Some(id) = id {
            if db
                .execute(
                    "UPDATE todos SET title=?2,scheduled_for=?3,url=?4,updated_at=?5 WHERE id=?1",
                    params![id, name, scheduled, url, now()],
                )
                .map_err(|e| e.to_string())?
                != 1
            {
                return Err("待办已不存在，请刷新后重试".into());
            }
            Ok(id.into())
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            db.execute(
                "INSERT INTO todos(id,title,scheduled_for,url,updated_at,created_at) VALUES(?1,?2,?3,?4,?5,?5)",
                params![id, name, scheduled, url, now()],
            )
            .map_err(|e| e.to_string())?;
            Ok(id)
        }
    }
    pub fn complete_todo(&self, id: &str, value: bool) -> Result<()> {
        let n = self
            .db
            .lock()
            .map_err(|e| e.to_string())?
            .execute(
                "UPDATE todos SET completed=?2,updated_at=?3 WHERE id=?1",
                params![id, value, now()],
            )
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("待办已不存在".into());
        }
        Ok(())
    }
    pub fn delete_todo(&self, id: &str) -> Result<()> {
        self.db
            .lock()
            .map_err(|e| e.to_string())?
            .execute("DELETE FROM todos WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let mut query=db.prepare("SELECT id,title,url,category,updated_at FROM bookmarks ORDER BY updated_at DESC,id").map_err(|e|e.to_string())?;
        let rows = query
            .query_map([], |r| {
                Ok(Bookmark {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    url: r.get(2)?,
                    group: r.get(3)?,
                    updated_at: r.get(4)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
    pub fn save_bookmark(
        &self,
        id: Option<&str>,
        name: &str,
        url: &str,
        group: &str,
        todo_date: Option<&str>,
        add_todo: bool,
    ) -> Result<String> {
        let name = title(name)?;
        let url = web_url(url)?;
        let scheduled = date(todo_date)?;
        if !matches!(group, "later" | "pinned") {
            return Err("网页分组无效".into());
        }
        let mut db = self.db.lock().map_err(|e| e.to_string())?;
        let tx = db.transaction().map_err(|e| e.to_string())?;
        let existing: Option<String> = tx
            .query_row("SELECT id FROM bookmarks WHERE url=?1", [&url], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        if id.is_some()
            && existing
                .as_deref()
                .is_some_and(|existing| Some(existing) != id)
        {
            return Err("这个网址已经收藏过，请编辑已有网页".into());
        }
        let key = id
            .map(str::to_string)
            .or(existing)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if id.is_some() {
            if tx
                .execute(
                    "UPDATE bookmarks SET title=?2,url=?3,category=?4,updated_at=?5 WHERE id=?1",
                    params![key, name, url, group, now()],
                )
                .map_err(|e| e.to_string())?
                != 1
            {
                return Err("网页已不存在，请刷新后重试".into());
            }
        } else {
            tx.execute("INSERT INTO bookmarks(id,title,url,category,updated_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET title=excluded.title,category=excluded.category,updated_at=excluded.updated_at",params![key,name,url,group,now()]).map_err(|e|e.to_string())?;
        }
        if add_todo || scheduled.is_some() {
            let duplicate:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM todos WHERE url=?1 AND scheduled_for IS ?2 AND completed=0)",params![url,scheduled],|r|r.get(0)).map_err(|e|e.to_string())?;
            if !duplicate {
                tx.execute("INSERT INTO todos(id,title,scheduled_for,url,updated_at,created_at) VALUES(?1,?2,?3,?4,?5,?5)",params![uuid::Uuid::new_v4().to_string(),name,scheduled,url,now()]).map_err(|e|e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(key)
    }
    pub fn delete_bookmark(&self, id: &str) -> Result<()> {
        self.db
            .lock()
            .map_err(|e| e.to_string())?
            .execute("DELETE FROM bookmarks WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
#[tauri::command]
pub fn list_todos(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<Todo>> {
    state.store.todos()
}
#[tauri::command]
pub fn save_todo(
    id: Option<String>,
    title: String,
    scheduled_for: Option<String>,
    url: Option<String>,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<String> {
    let id = state.store.save_todo(
        id.as_deref(),
        &title,
        scheduled_for.as_deref(),
        url.as_deref(),
    )?;
    let _ = app.emit("workspace-changed", ());
    Ok(id)
}
#[tauri::command]
pub fn complete_todo(
    id: String,
    value: bool,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<()> {
    state.store.complete_todo(&id, value)?;
    let _ = app.emit("workspace-changed", ());
    Ok(())
}
#[tauri::command]
pub fn delete_todo(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<()> {
    state.store.delete_todo(&id)?;
    let _ = app.emit("workspace-changed", ());
    Ok(())
}
#[tauri::command]
pub fn list_bookmarks(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<Bookmark>> {
    state.store.bookmarks()
}
#[tauri::command]
pub fn save_bookmark(
    id: Option<String>,
    title: String,
    url: String,
    group: String,
    todo_date: Option<String>,
    add_todo: Option<bool>,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<String> {
    let id = state.store.save_bookmark(
        id.as_deref(),
        &title,
        &url,
        &group,
        todo_date.as_deref(),
        add_todo.unwrap_or(false),
    )?;
    let _ = app.emit("workspace-changed", ());
    Ok(id)
}
#[tauri::command]
pub fn delete_bookmark(
    id: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<()> {
    state.store.delete_bookmark(&id)?;
    let _ = app.emit("workspace-changed", ());
    Ok(())
}
#[tauri::command]
pub fn open_webpage(url: String) -> Result<()> {
    let url = web_url(&url)?;
    #[cfg(target_os = "macos")]
    crate::native::open(&url, false)?;
    #[cfg(windows)]
    unsafe {
        use windows::{
            core::{w, PCWSTR},
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        };
        let wide: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
        if ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
        .0 as isize
            <= 32
        {
            return Err("默认浏览器未能打开，请检查系统默认应用".into());
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn add_quick_text(
    text: String,
    state: tauri::State<'_, Arc<AppState>>,
    app: tauri::AppHandle,
) -> Result<Item> {
    if text.trim().is_empty() {
        return Err("请输入文字".into());
    }
    let state = state.inner().clone();
    let item = tauri::async_runtime::spawn_blocking(move || {
        state
            .store
            .import(&Input::Text(text, "手动输入".into()), |_| {})
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = app.emit("items-changed", ());
    Ok(item)
}
#[tauri::command]
pub fn set_panel_mode(
    managing: bool,
    shared: Option<bool>,
    state: tauri::State<'_, Arc<AppState>>,
) {
    let mut dock = state.dock.lock().unwrap();
    dock.managing = managing;
    dock.shared_view = managing && shared.unwrap_or(false);
    if !dock.shared_view {
        dock.shared_zone = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persists_migrates_and_saves_linked_todo_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        store
            .save_bookmark(
                None,
                "参考",
                "https://example.com",
                "later",
                Some("2026-11-19"),
                false,
            )
            .unwrap();
        store
            .save_bookmark(
                None,
                "参考更新",
                "https://example.com/",
                "pinned",
                Some("2026-11-19"),
                false,
            )
            .unwrap();
        assert_eq!(store.bookmarks().unwrap().len(), 1);
        assert_eq!(store.todos().unwrap().len(), 1);
        assert!(store
            .save_bookmark(
                None,
                "错误",
                "https://another.example.com",
                "later",
                Some("2026-02-30"),
                false
            )
            .is_err());
        assert_eq!(store.bookmarks().unwrap().len(), 1);
        let id = store.todos().unwrap()[0].id.clone();
        store.complete_todo(&id, true).unwrap();
        store.complete_todo(&id, false).unwrap();
        drop(store);
        let reopened = Store::open(dir.path().into()).unwrap();
        assert!(!reopened.todos().unwrap()[0].completed);
        assert_eq!(reopened.bookmarks().unwrap()[0].group, "pinned");
    }
    #[test]
    fn rejects_unsafe_urls_and_invalid_dates() {
        for url in [
            "javascript:alert(1)",
            "file:///c:/windows",
            "https://user:pass@example.com",
            "not a url",
        ] {
            assert!(web_url(url).is_err());
        }
        assert!(date(Some("2024-02-29")).is_ok());
        assert!(date(Some("2026-02-29")).is_err());
        assert!(date(Some("2026-11-31")).is_err());
    }
    #[test]
    fn completing_tasks_keeps_their_position_and_plain_linked_tasks_need_no_date() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        store.save_todo(None, "第一件事", None, None).unwrap();
        let second = store.save_todo(None, "第二件事", None, None).unwrap();
        let before = store
            .todos()
            .unwrap()
            .iter()
            .map(|todo| todo.id.clone())
            .collect::<Vec<_>>();
        store.complete_todo(&second, true).unwrap();
        let after = store.todos().unwrap();
        assert_eq!(
            before,
            after.iter().map(|todo| todo.id.clone()).collect::<Vec<_>>()
        );
        assert!(after[0].completed);
        store
            .save_bookmark(
                None,
                "参考网页",
                "https://example.com/simple",
                "later",
                None,
                true,
            )
            .unwrap();
        store
            .save_bookmark(
                None,
                "参考网页",
                "https://example.com/simple",
                "later",
                None,
                true,
            )
            .unwrap();
        let linked = store
            .todos()
            .unwrap()
            .into_iter()
            .filter(|todo| todo.url.is_some())
            .collect::<Vec<_>>();
        assert_eq!(linked.len(), 1);
        assert!(linked[0].scheduled_for.is_none());
    }
}
