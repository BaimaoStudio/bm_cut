use image::{AnimationDecoder, GenericImageView, ImageDecoder};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, String>;
const ITEM_SELECT: &str = "SELECT id,kind,text,name,path,thumbnail,source,updated_at,size,width,height,important,source_app,paste_app,pasted_at,title FROM items";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AppInfo {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub count: i64,
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
#[derive(Clone, Debug)]
pub enum Input {
    Text(String, String),
    File(PathBuf, String),
    Image(Vec<u8>, String, String),
    VirtualFile(Vec<u8>, String, String),
    Url(String, String),
    Bookmark(String),
    Bitmap(Vec<Vec<u8>>, String),
}
impl Input {
    pub fn name(&self) -> String {
        match self {
            Self::Text(..) => "剪贴板文字".into(),
            Self::File(p, _) => p.file_name().unwrap_or_default().to_string_lossy().into(),
            Self::Image(_, n, _) | Self::VirtualFile(_, n, _) => n.clone(),
            Self::Url(u, _) => u.clone(),
            Self::Bookmark(u) => u.clone(),
            Self::Bitmap(..) => "剪贴板图片.png".into(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub text: Option<String>,
    pub name: String,
    pub title: Option<String>,
    pub path: Option<String>,
    pub thumbnail: Option<String>,
    pub source: String,
    pub updated_at: i64,
    pub size: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub important: bool,
    pub source_app: Option<AppInfo>,
    pub paste_app: Option<AppInfo>,
    pub pasted_at: Option<i64>,
    pub collection_ids: Vec<String>,
}
pub struct Store {
    pub root: PathBuf,
    pub(crate) db: Mutex<Connection>,
}
impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(root.join("media")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("thumbs")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("icons")).map_err(|e| e.to_string())?;
        let db = Connection::open(root.join("shelf.sqlite3")).map_err(|e| e.to_string())?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON;
          CREATE TABLE IF NOT EXISTS items(id TEXT PRIMARY KEY,kind TEXT NOT NULL,text TEXT,name TEXT NOT NULL,path TEXT,thumbnail TEXT,source TEXT NOT NULL,updated_at INTEGER NOT NULL,size INTEGER NOT NULL,width INTEGER,height INTEGER,important INTEGER NOT NULL DEFAULT 0,hash TEXT NOT NULL UNIQUE);
          CREATE INDEX IF NOT EXISTS items_recent ON items(updated_at DESC);
          CREATE TABLE IF NOT EXISTS collections(id TEXT PRIMARY KEY,name TEXT NOT NULL COLLATE NOCASE UNIQUE,created_at INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS item_collections(item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,PRIMARY KEY(item_id,collection_id));
          CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);").map_err(|e|e.to_string())?;
        let columns: Vec<String> = db
            .prepare("PRAGMA table_info(items)")
            .map_err(|e| e.to_string())?
            .query_map([], |r| r.get(1))
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| e.to_string())?;
        for (column, definition) in [
            ("source_app", "source_app TEXT"),
            ("paste_app", "paste_app TEXT"),
            ("pasted_at", "pasted_at INTEGER"),
            ("title", "title TEXT"),
        ] {
            if !columns.iter().any(|name| name == column) {
                db.execute(&format!("ALTER TABLE items ADD COLUMN {definition}"), [])
                    .map_err(|e| e.to_string())?;
            }
        }
        crate::workspace::migrate(&db)?;
        crate::editor_drafts::migrate(&db)?;
        Ok(Self {
            root,
            db: Mutex::new(db),
        })
    }
    fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
        Ok(Item {
            id: row.get(0)?,
            kind: row.get(1)?,
            text: row.get(2)?,
            name: row.get(3)?,
            path: row.get(4)?,
            thumbnail: row.get(5)?,
            source: row.get(6)?,
            updated_at: row.get(7)?,
            size: row.get(8)?,
            width: row.get(9)?,
            height: row.get(10)?,
            important: row.get(11)?,
            source_app: row
                .get::<_, Option<String>>(12)?
                .and_then(|v| serde_json::from_str(&v).ok()),
            paste_app: row
                .get::<_, Option<String>>(13)?
                .and_then(|v| serde_json::from_str(&v).ok()),
            pasted_at: row.get(14)?,
            title: row.get(15)?,
            collection_ids: vec![],
        })
    }
    pub fn list(&self) -> Result<Vec<Item>> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let mut stmt = db
            .prepare(&format!("{ITEM_SELECT} ORDER BY updated_at DESC,id DESC"))
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], Self::row).map_err(|e| e.to_string())?;
        let mut items = rows
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut memberships = std::collections::HashMap::<String, Vec<String>>::new();
        let mut query = db
            .prepare("SELECT item_id,collection_id FROM item_collections")
            .map_err(|e| e.to_string())?;
        for membership in query
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?
        {
            let (id, collection) = membership.map_err(|e| e.to_string())?;
            memberships.entry(id).or_default().push(collection);
        }
        for item in &mut items {
            item.collection_ids = memberships.remove(&item.id).unwrap_or_default();
        }
        Ok(items)
    }
    pub fn get(&self, id: &str) -> Result<Item> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let mut item = db
            .query_row(&format!("{ITEM_SELECT} WHERE id=?1"), [id], Self::row)
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or("内容已不存在")?;
        let mut query = db.prepare("SELECT collection_id FROM item_collections WHERE item_id=?1 ORDER BY collection_id").map_err(|e|e.to_string())?;
        item.collection_ids = query
            .query_map([id], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(item)
    }
    pub fn collections(&self) -> Result<Vec<Collection>> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let mut query = db.prepare("SELECT c.id,c.name,COUNT(ic.item_id) FROM collections c LEFT JOIN item_collections ic ON ic.collection_id=c.id GROUP BY c.id ORDER BY c.created_at,c.id").map_err(|e|e.to_string())?;
        let collections = query
            .query_map([], |row| {
                Ok(Collection {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    count: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string());
        collections
    }
    pub fn save_collection(&self, id: Option<&str>, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 24 {
            return Err("合集名称需要 1–24 个字".into());
        }
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let id = id
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let result = db.execute("INSERT INTO collections(id,name,created_at) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET name=excluded.name",params![id,name,now()]);
        result.map_err(|_| "合集名称已存在".to_string())?;
        Ok(id)
    }
    pub fn delete_collection(&self, id: &str) -> Result<()> {
        self.db
            .lock()
            .map_err(|e| e.to_string())?
            .execute("DELETE FROM collections WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn set_collection(&self, ids: &[String], collection: &str, value: bool) -> Result<()> {
        let mut db = self.db.lock().map_err(|e| e.to_string())?;
        let transaction = db.transaction().map_err(|e| e.to_string())?;
        if !transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM collections WHERE id=?1)",
                [collection],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|e| e.to_string())?
        {
            return Err("合集已不存在".into());
        }
        for id in ids {
            if value {
                transaction.execute("INSERT OR IGNORE INTO item_collections(item_id,collection_id) SELECT id,?2 FROM items WHERE id=?1",params![id,collection]).map_err(|e|e.to_string())?;
            } else {
                transaction
                    .execute(
                        "DELETE FROM item_collections WHERE item_id=?1 AND collection_id=?2",
                        params![id, collection],
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        transaction.commit().map_err(|e| e.to_string())
    }
    fn title_value(title: Option<&str>) -> Result<Option<String>> {
        let title = title.unwrap_or_default().trim();
        if title.chars().count() > 120 {
            return Err("标题最多 120 个字".into());
        }
        Ok((!title.is_empty()).then(|| title.to_owned()))
    }
    pub fn add_collection_text(
        &self,
        collection: &str,
        text: &str,
        title: Option<&str>,
    ) -> Result<Item> {
        if text.trim().is_empty() {
            return Err("请输入文字内容".into());
        }
        let hash = format!("text:{:x}", Sha256::digest(text.as_bytes()));
        let title = Self::title_value(title)?;
        let mut db = self.db.lock().map_err(|e| e.to_string())?;
        let transaction = db.transaction().map_err(|e| e.to_string())?;
        if !transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM collections WHERE id=?1)",
                [collection],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|e| e.to_string())?
        {
            return Err("合集已不存在，文字未保存".into());
        }
        let latest: i64 = transaction
            .query_row("SELECT COALESCE(MAX(updated_at),0) FROM items", [], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())?;
        let updated = now().max(latest + 1);
        let existing: Option<String> = transaction
            .query_row("SELECT id FROM items WHERE hash=?1", [&hash], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        let id = if let Some(id) = existing {
            transaction
                .execute(
                    "UPDATE items SET updated_at=?1,source='手动输入',source_app=NULL,title=COALESCE(?3,title) WHERE id=?2",
                    params![updated, id, title],
                )
                .map_err(|e| e.to_string())?;
            id
        } else {
            let id = Uuid::new_v4().to_string();
            let name: String = text.chars().take(60).collect();
            transaction.execute(
                "INSERT INTO items(id,kind,text,name,source,updated_at,size,hash,title) VALUES(?1,'text',?2,?3,'手动输入',?4,?5,?6,?7)",
                params![id,text,name,updated,text.len() as i64,hash,title],
            ).map_err(|e| e.to_string())?;
            id
        };
        transaction
            .execute(
                "INSERT OR IGNORE INTO item_collections(item_id,collection_id) VALUES(?1,?2)",
                params![id, collection],
            )
            .map_err(|e| e.to_string())?;
        transaction.commit().map_err(|e| e.to_string())?;
        drop(db);
        self.get(&id)
    }
    pub fn update_item(
        &self,
        id: &str,
        title: Option<&str>,
        text: Option<&str>,
        expected_title: Option<&str>,
        expected_text: Option<&str>,
    ) -> Result<Item> {
        let title = Self::title_value(title)?;
        let mut db = self.db.lock().map_err(|e| e.to_string())?;
        let transaction = db.transaction().map_err(|e| e.to_string())?;
        let current = transaction
            .query_row(&format!("{ITEM_SELECT} WHERE id=?1"), [id], Self::row)
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or("内容已不存在，本次修改未保存")?;
        if current.title.as_deref() != expected_title || current.text.as_deref() != expected_text {
            return Err("内容已被更新，请重新打开编辑。本次修改尚未保存".into());
        }
        if current.kind != "text" && text.is_some() {
            return Err("图片和文件仅支持修改标题".into());
        }
        let latest: i64 = transaction
            .query_row("SELECT COALESCE(MAX(updated_at),0) FROM items", [], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())?;
        let updated = now().max(latest + 1);
        if current.kind == "text" {
            let text = text.ok_or("请输入文字内容")?;
            if text.trim().is_empty() {
                return Err("请输入文字内容".into());
            }
            let hash = format!("text:{:x}", Sha256::digest(text.as_bytes()));
            let duplicate: bool = transaction
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM items WHERE hash=?1 AND id<>?2)",
                    params![hash, id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if duplicate {
                return Err("已有相同正文，请编辑那条内容。本次修改尚未保存".into());
            }
            let changed = current.text.as_deref() != Some(text);
            let name: String = text.chars().take(60).collect();
            transaction.execute("UPDATE items SET title=?1,text=?2,name=?3,size=?4,hash=?5,updated_at=?6,source=CASE WHEN ?7 THEN '手动输入' ELSE source END,source_app=CASE WHEN ?7 THEN NULL ELSE source_app END WHERE id=?8",params![title,text,name,text.len() as i64,hash,updated,changed,id]).map_err(|e|e.to_string())?;
        } else {
            transaction
                .execute(
                    "UPDATE items SET title=?1,updated_at=?2 WHERE id=?3",
                    params![title, updated, id],
                )
                .map_err(|e| e.to_string())?;
        }
        transaction.commit().map_err(|e| e.to_string())?;
        drop(db);
        self.get(id)
    }
    pub fn setting(&self, key: &str, default: &str) -> Result<String> {
        Ok(self
            .db
            .lock()
            .map_err(|e| e.to_string())?
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| default.to_string()))
    }
    fn assign_import_collection(&self, id: &str, collection: &str) -> Result<bool> {
        let count=self.db.lock().map_err(|e|e.to_string())?.execute("INSERT OR IGNORE INTO item_collections(item_id,collection_id) SELECT i.id,c.id FROM items i,collections c WHERE i.id=?1 AND c.id=?2",params![id,collection]).map_err(|e|e.to_string())?;
        Ok(count > 0)
    }
    pub fn save_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db.lock().map_err(|e|e.to_string())?.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value]).map_err(|e|e.to_string())?;
        Ok(())
    }
    pub fn touch(&self, id: &str, pasted: Option<&AppInfo>) -> Result<()> {
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let latest: i64 = db
            .query_row("SELECT COALESCE(MAX(updated_at),0) FROM items", [], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())?;
        if let Some(app) = pasted {
            db.execute(
                "UPDATE items SET updated_at=?1,paste_app=?2,pasted_at=?3 WHERE id=?4",
                params![
                    now().max(latest + 1),
                    serde_json::to_string(app).map_err(|e| e.to_string())?,
                    now(),
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
        } else {
            db.execute(
                "UPDATE items SET updated_at=?1 WHERE id=?2",
                params![now().max(latest + 1), id],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn refresh_long_thumbnails(&self) -> Result<bool> {
        let mut changed = false;
        for item in self.list()? {
            if !is_long_image(item.width.unwrap_or(0), item.height.unwrap_or(0)) {
                continue;
            }
            let target = self.root.join("thumbs").join(format!("{}-v2.png", item.id));
            if item.thumbnail.as_deref() == Some(target.to_string_lossy().as_ref())
                && target.is_file()
            {
                continue;
            }
            let Some(path) = item.path.as_deref() else {
                continue;
            };
            let Ok(image) = decode(Path::new(path)) else {
                continue;
            };
            preview_image(&image)
                .save(&target)
                .map_err(|e| e.to_string())?;
            let updated = self
                .db
                .lock()
                .map_err(|e| e.to_string())?
                .execute(
                    "UPDATE items SET thumbnail=?1 WHERE id=?2",
                    params![target.to_string_lossy(), item.id],
                )
                .map_err(|e| e.to_string())?;
            if updated > 0 {
                let old = self.root.join("thumbs").join(format!("{}.png", item.id));
                if item.thumbnail.as_deref() == Some(old.to_string_lossy().as_ref()) {
                    let _ = fs::remove_file(old);
                }
                changed = true;
            } else {
                let _ = fs::remove_file(target);
            }
        }
        Ok(changed)
    }
    pub fn important(&self, id: &str, value: bool) -> Result<()> {
        self.db
            .lock()
            .map_err(|e| e.to_string())?
            .execute(
                "UPDATE items SET important=?1 WHERE id=?2",
                params![value, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn delete(&self, id: &str) -> Result<()> {
        let item = self.get(id)?;
        // Only application-managed assets are eligible for deletion.
        for p in [&item.path, &item.thumbnail].into_iter().flatten() {
            let path = Path::new(p);
            let allowed = path.starts_with(self.root.join("media"))
                || path.starts_with(self.root.join("thumbs"));
            if !allowed {
                return Err("拒绝删除暂存目录以外的文件".into());
            }
            if path.exists() {
                let actual = path.canonicalize().map_err(|e| e.to_string())?;
                let media = self
                    .root
                    .join("media")
                    .canonicalize()
                    .map_err(|e| e.to_string())?;
                let thumbs = self
                    .root
                    .join("thumbs")
                    .canonicalize()
                    .map_err(|e| e.to_string())?;
                if !actual.starts_with(media) && !actual.starts_with(thumbs) {
                    return Err("拒绝删除暂存目录以外的文件".into());
                }
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            if let Some(parent) = path.parent() {
                if parent.parent() == Some(self.root.join("media").as_path()) {
                    let _ = fs::remove_dir(parent);
                }
            }
        }
        self.db
            .lock()
            .map_err(|e| e.to_string())?
            .execute("DELETE FROM items WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn import(&self, input: &Input, progress: impl Fn(f64)) -> Result<Item> {
        self.import_with_context(input, None, None, progress)
    }
    pub fn import_with_context(
        &self,
        input: &Input,
        origin: Option<&AppInfo>,
        collection: Option<&str>,
        progress: impl Fn(f64),
    ) -> Result<Item> {
        let id = Uuid::new_v4().to_string();
        let mut item = Item {
            id: id.clone(),
            kind: "text".into(),
            text: None,
            name: String::new(),
            title: None,
            path: None,
            thumbnail: None,
            source: String::new(),
            updated_at: now(),
            size: 0,
            width: None,
            height: None,
            important: false,
            source_app: origin.cloned(),
            paste_app: None,
            pasted_at: None,
            collection_ids: vec![],
        };
        let hash;
        let mut staged = None;
        match input {
            Input::Bookmark(_) => return Err("请使用网页收藏入口".into()),
            Input::Text(text, source) => {
                if text.is_empty() {
                    return Err("没有可收集的文字".into());
                }
                item.text = Some(text.clone());
                item.name = text.chars().take(60).collect();
                item.source = source.clone();
                item.size = text.len() as i64;
                hash = format!("text:{:x}", Sha256::digest(text.as_bytes()));
            }
            _ => {
                let temp = self.root.join("media").join(format!(".{id}.part"));
                let imported = (|| -> Result<(String, String)> {
                    let (name, source) = match input {
                        Input::File(path, source) => {
                            if !path.is_file() {
                                return Err("只能暂存文件；来源可能已移动、删除或是文件夹".into());
                            }
                            let total = fs::metadata(path).map_err(|e| e.to_string())?.len();
                            let mut from = fs::File::open(path).map_err(|e| e.to_string())?;
                            let mut to = fs::File::create(&temp).map_err(|e| e.to_string())?;
                            let mut buffer = vec![0; 1024 * 1024];
                            let mut copied = 0u64;
                            loop {
                                let n = from.read(&mut buffer).map_err(|e| e.to_string())?;
                                if n == 0 {
                                    break;
                                }
                                to.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
                                copied += n as u64;
                                progress(copied as f64 / total.max(1) as f64);
                            }
                            (
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_string(),
                                source.clone(),
                            )
                        }
                        Input::VirtualFile(bytes, name, source) => {
                            fs::write(&temp, bytes).map_err(|e| e.to_string())?;
                            (name.clone(), source.clone())
                        }
                        Input::Image(bytes, name, source) => {
                            if name == "剪贴板图片.bmp" {
                                let image =
                                    image::load_from_memory(bytes).map_err(|e| e.to_string())?;
                                image
                                    .save_with_format(&temp, image::ImageFormat::Png)
                                    .map_err(|e| e.to_string())?;
                                ("剪贴板图片.png".into(), source.clone())
                            } else {
                                fs::write(&temp, bytes).map_err(|e| e.to_string())?;
                                (name.clone(), source.clone())
                            }
                        }
                        Input::Bitmap(candidates, source) => {
                            let image = candidates
                                .iter()
                                .find_map(|bytes| decode_bytes(bytes).ok())
                                .ok_or("来源位图无法读取，请尝试重新复制图片")?;
                            image
                                .save_with_format(&temp, image::ImageFormat::Png)
                                .map_err(|e| e.to_string())?;
                            ("剪贴板图片.png".into(), source.clone())
                        }
                        Input::Url(url, source) => {
                            let parsed = url::Url::parse(url).map_err(|_| "图片链接无效")?;
                            if !matches!(parsed.scheme(), "https" | "http") {
                                return Err("此来源未提供可读取的图片数据或 HTTP 图片地址".into());
                            }
                            let client = reqwest::blocking::Client::builder()
                                .timeout(std::time::Duration::from_secs(30))
                                .build()
                                .map_err(|e| e.to_string())?;
                            let response = client
                                .get(parsed.clone())
                                .send()
                                .and_then(|r| r.error_for_status())
                                .map_err(|e| format!("图片下载失败，可能需要登录：{e}"))?;
                            let mut to = fs::File::create(&temp).map_err(|e| e.to_string())?;
                            let length =
                                std::io::copy(&mut response.take(100 * 1024 * 1024 + 1), &mut to)
                                    .map_err(|e| e.to_string())?;
                            if length > 100 * 1024 * 1024 {
                                return Err("图片超过 100 MB，请下载后以文件拖入".into());
                            }
                            let filename = parsed
                                .path_segments()
                                .and_then(|mut s| s.next_back())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("网页图片.png");
                            (filename.to_owned(), source.clone())
                        }
                        _ => unreachable!(),
                    };
                    Ok((name, source))
                })();
                let (name, source) = match imported {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = fs::remove_file(&temp);
                        return Err(e);
                    }
                };
                item.name = safe_name(&name);
                item.source = source;
                item.kind = "file".into();
                item.size = fs::metadata(&temp).map_err(|e| e.to_string())?.len() as i64;
                let decoded = decode(&temp);
                if let Ok(image) = decoded {
                    let (w, h) = image.dimensions();
                    item.kind = "image".into();
                    item.width = Some(w);
                    item.height = Some(h);
                    let mut digest = Sha256::new();
                    digest.update(w.to_le_bytes());
                    digest.update(h.to_le_bytes());
                    digest.update(image.to_rgba8().as_raw());
                    hash = if animated_image(&temp) {
                        file_digest(&temp, "animation")?
                    } else {
                        format!("image:{:x}", digest.finalize())
                    };
                    let thumb = self.root.join("thumbs").join(format!("{id}-v2.png"));
                    preview_image(&image)
                        .save(&thumb)
                        .map_err(|e| e.to_string())?;
                    item.thumbnail = Some(thumb.to_string_lossy().into());
                    if Path::new(&item.name).extension().is_none() {
                        item.name.push_str(".png");
                    }
                } else {
                    if matches!(input, Input::Url(..))
                        || (matches!(input, Input::Image(..))
                            && is_image_path(Path::new(&item.name)))
                    {
                        let _ = fs::remove_file(&temp);
                        return Err("来源未返回可解码的图片，请从原应用复制图片后重试".into());
                    }
                    let mut file = fs::File::open(&temp).map_err(|e| e.to_string())?;
                    let mut digest = Sha256::new();
                    let mut buffer = [0u8; 65536];
                    loop {
                        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
                        if n == 0 {
                            break;
                        }
                        digest.update(&buffer[..n]);
                    }
                    hash = format!("file:{:x}", digest.finalize());
                    if is_image_path(Path::new(&item.name)) {
                        item.kind = "image".into();
                    }
                }
                staged = Some(temp);
            }
        }
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let latest: i64 = db
            .query_row("SELECT COALESCE(MAX(updated_at),0) FROM items", [], |row| {
                row.get(0)
            })
            .map_err(|e| e.to_string())?;
        item.updated_at = now().max(latest + 1);
        let existing: Option<String> = db
            .query_row("SELECT id FROM items WHERE hash=?1", [&hash], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(existing) = existing {
            db.execute(
                "UPDATE items SET updated_at=?1,source=?2,source_app=COALESCE(?4,source_app) WHERE id=?3",
                params![item.updated_at, item.source, existing,origin.and_then(|v|serde_json::to_string(v).ok())],
            )
            .map_err(|e| e.to_string())?;
            drop(db);
            if let Some(temp) = staged {
                let _ = fs::remove_file(temp);
            }
            if let Some(thumb) = item.thumbnail {
                let _ = fs::remove_file(thumb);
            }
            if let Some(collection) = collection {
                self.assign_import_collection(&existing, collection)?;
            }
            return self.get(&existing);
        }
        if let Some(temp) = staged {
            let folder = self.root.join("media").join(&id);
            fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let dest = folder.join(&item.name);
            fs::rename(temp, &dest).map_err(|e| e.to_string())?;
            item.path = Some(dest.to_string_lossy().into());
        }
        db.execute("INSERT INTO items(id,kind,text,name,path,thumbnail,source,updated_at,size,width,height,important,hash,source_app) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",params![item.id,item.kind,item.text,item.name,item.path,item.thumbnail,item.source,item.updated_at,item.size,item.width,item.height,item.important,hash,origin.and_then(|v|serde_json::to_string(v).ok())]).map_err(|e|e.to_string())?;
        drop(db);
        if let Some(collection) = collection {
            if self.assign_import_collection(&item.id, collection)? {
                item.collection_ids.push(collection.into());
            }
        }
        progress(1.0);
        Ok(item)
    }
}
fn is_long_image(width: u32, height: u32) -> bool {
    width > 0 && height as f64 / width as f64 >= 2.2
}
fn file_digest(path: &Path, prefix: &str) -> Result<String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{prefix}:{:x}", digest.finalize()))
}
fn animated_image(path: &Path) -> bool {
    let format = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.format());
    let open = || fs::File::open(path).map(std::io::BufReader::new);
    match format {
        Some(image::ImageFormat::Gif) => {
            let Ok(file) = open() else { return true };
            let Ok(mut decoder) = image::codecs::gif::GifDecoder::new(file) else {
                return true;
            };
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(32 * 1024 * 1024);
            if decoder.set_limits(limits).is_err() {
                return true;
            }
            let mut frames = decoder.into_frames();
            if !matches!(frames.next(), Some(Ok(_))) {
                return true;
            }
            frames.next().is_some()
        }
        Some(image::ImageFormat::WebP) => open()
            .ok()
            .and_then(|file| image::codecs::webp::WebPDecoder::new(file).ok())
            .is_none_or(|decoder| decoder.has_animation()),
        Some(image::ImageFormat::Png) => open()
            .ok()
            .and_then(|file| image::codecs::png::PngDecoder::new(file).ok())
            .and_then(|decoder| decoder.is_apng().ok())
            .unwrap_or(true),
        _ => false,
    }
}
fn preview_image(image: &image::DynamicImage) -> image::DynamicImage {
    let (width, height) = image.dimensions();
    if is_long_image(width, height) {
        // Preserve readable detail at the beginning of a long screenshot. The
        // managed original remains untouched and is used by the full viewer.
        image
            .crop_imm(0, 0, width, height.min((width as f64 * 1.35).ceil() as u32))
            .thumbnail(480, 648)
    } else {
        image.thumbnail(640, 420)
    }
}
pub fn decode(path: &Path) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}
pub fn decode_bytes(bytes: &[u8]) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}
pub fn safe_name(name: &str) -> String {
    let value: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(160)
        .collect();
    let value = value.trim_matches(|c| c == ' ' || c == '.');
    if value.is_empty() {
        "暂存文件".into()
    } else {
        value.into()
    }
}
pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "png"
                    | "jpg"
                    | "jpeg"
                    | "webp"
                    | "gif"
                    | "bmp"
                    | "tif"
                    | "tiff"
                    | "ico"
                    | "avif"
                    | "heic"
                    | "heif"
                    | "svg"
            )
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edited_prompt_keeps_identity_membership_and_important_and_updates_dedup_hash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let store = Store::open(root.clone()).unwrap();
        let collection = store.save_collection(None, "Prompt").unwrap();
        let item = store
            .add_collection_text(&collection, "old prompt", Some("旧标题"))
            .unwrap();
        store.important(&item.id, true).unwrap();
        let body = "  修改后的 Prompt\n保留换行。\n";
        let edited = store
            .update_item(
                &item.id,
                Some("  新标题  "),
                Some(body),
                item.title.as_deref(),
                item.text.as_deref(),
            )
            .unwrap();
        assert_eq!(edited.id, item.id);
        assert_eq!(edited.title.as_deref(), Some("新标题"));
        assert_eq!(edited.text.as_deref(), Some(body));
        assert!(edited.important);
        assert_eq!(edited.collection_ids, vec![collection]);
        assert_eq!(edited.size, body.len() as i64);
        let copied = store
            .import(&Input::Text(body.into(), "剪贴板".into()), |_| {})
            .unwrap();
        assert_eq!(copied.id, item.id);
        assert_eq!(copied.title, edited.title);
        let old = store
            .import(&Input::Text("old prompt".into(), "剪贴板".into()), |_| {})
            .unwrap();
        assert_ne!(old.id, item.id);
        drop(store);
        let restored = Store::open(root).unwrap().get(&item.id).unwrap();
        assert_eq!(restored.text.as_deref(), Some(body));
        assert_eq!(restored.title, edited.title);
    }
    #[test]
    fn duplicate_blank_or_stale_edits_leave_both_items_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let collection = store.save_collection(None, "Prompt").unwrap();
        let a = store
            .add_collection_text(&collection, "first", Some("A"))
            .unwrap();
        let b = store
            .add_collection_text(&collection, "second", Some("B"))
            .unwrap();
        assert!(store
            .update_item(
                &a.id,
                Some("changed"),
                Some("second"),
                Some("A"),
                Some("first")
            )
            .unwrap_err()
            .contains("相同正文"));
        assert!(store
            .update_item(
                &a.id,
                Some("changed"),
                Some(" \n\t"),
                Some("A"),
                Some("first")
            )
            .is_err());
        assert!(store
            .update_item(
                &a.id,
                Some("changed"),
                Some("valid"),
                Some("stale title"),
                Some("first")
            )
            .is_err());
        assert!(store
            .update_item(
                &a.id,
                Some("changed"),
                Some("valid"),
                Some("A"),
                Some("stale body")
            )
            .is_err());
        assert!(store
            .update_item(
                &a.id,
                Some(&"字".repeat(121)),
                Some("valid"),
                Some("A"),
                Some("first")
            )
            .is_err());
        assert!(store
            .update_item("missing", None, Some("valid"), None, None)
            .is_err());
        for original in [a, b] {
            let unchanged = store.get(&original.id).unwrap();
            assert_eq!(unchanged.text, original.text);
            assert_eq!(unchanged.title, original.title);
            assert_eq!(unchanged.updated_at, original.updated_at);
        }
    }
    #[test]
    fn file_titles_do_not_rename_or_rewrite_source_or_managed_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("original.txt");
        fs::write(&source, "original bytes").unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let item = store
            .import(&Input::File(source.clone(), "添加文件".into()), |_| {})
            .unwrap();
        let edited = store
            .update_item(&item.id, Some("参考资料"), None, None, None)
            .unwrap();
        assert_eq!(edited.name, item.name);
        assert_eq!(edited.path, item.path);
        assert_eq!(edited.source, item.source);
        assert_eq!(fs::read_to_string(&source).unwrap(), "original bytes");
        assert_eq!(
            fs::read_to_string(edited.path.as_ref().unwrap()).unwrap(),
            "original bytes"
        );
        assert!(store
            .update_item(
                &item.id,
                Some("bad"),
                Some("overwrite"),
                Some("参考资料"),
                None
            )
            .is_err());
        let cleared = store
            .update_item(&item.id, Some("  "), None, Some("参考资料"), None)
            .unwrap();
        assert!(cleared.title.is_none());
        assert_eq!(cleared.name, "original.txt");
    }
    #[test]
    fn collecting_the_same_text_preserves_or_explicitly_replaces_its_title() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let collection = store.save_collection(None, "Prompt").unwrap();
        let first = store
            .add_collection_text(&collection, "same", Some("标题"))
            .unwrap();
        let again = store
            .add_collection_text(&collection, "same", Some("  "))
            .unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.title, first.title);
        let renamed = store
            .add_collection_text(&collection, "same", Some("新标题"))
            .unwrap();
        assert_eq!(renamed.id, first.id);
        assert_eq!(renamed.title.as_deref(), Some("新标题"));
        assert_eq!(store.list().unwrap().len(), 1);
        let cleared = store
            .update_item(&first.id, None, Some("same"), Some("新标题"), Some("same"))
            .unwrap();
        assert!(cleared.title.is_none());
    }
    #[test]
    fn typed_collection_text_preserves_whitespace_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let store = Store::open(root.clone()).unwrap();
        let collection = store.save_collection(None, "常用文字").unwrap();
        let text = "  周五 14:30 评审\n带上交互稿。\n";
        let item = store.add_collection_text(&collection, text, None).unwrap();
        assert_eq!(item.text.as_deref(), Some(text));
        assert_eq!(item.source, "手动输入");
        assert_eq!(item.collection_ids, vec![collection.clone()]);
        assert_eq!(store.collections().unwrap()[0].count, 1);
        drop(store);
        let restored = Store::open(root).unwrap().get(&item.id).unwrap();
        assert_eq!(restored.text.as_deref(), Some(text));
        assert_eq!(restored.collection_ids, vec![collection]);
    }
    #[test]
    fn typed_text_deduplicates_clipboard_text_without_losing_memberships_or_important() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let first = store.save_collection(None, "工作").unwrap();
        let second = store.save_collection(None, "常用").unwrap();
        let origin = AppInfo {
            id: "editor".into(),
            name: "Editor".into(),
            icon: None,
        };
        let text = "same\ntext";
        let original = store
            .import_with_context(
                &Input::Text(text.into(), "剪贴板".into()),
                Some(&origin),
                Some(&first),
                |_| {},
            )
            .unwrap();
        store.important(&original.id, true).unwrap();
        store
            .import(&Input::Text("newer".into(), "test".into()), |_| {})
            .unwrap();
        let saved = store.add_collection_text(&second, text, None).unwrap();
        assert_eq!(saved.id, original.id);
        assert!(saved.important);
        assert!(saved.collection_ids.contains(&first) && saved.collection_ids.contains(&second));
        assert_eq!(saved.source, "手动输入");
        assert!(saved.source_app.is_none());
        assert_eq!(store.list().unwrap()[0].id, saved.id);
        store.add_collection_text(&second, text, None).unwrap();
        assert_eq!(store.list().unwrap().len(), 2);
        assert_eq!(
            store
                .collections()
                .unwrap()
                .iter()
                .find(|c| c.id == second)
                .unwrap()
                .count,
            1
        );
    }
    #[test]
    fn invalid_typed_text_does_not_create_or_reorder_items() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let collection = store.save_collection(None, "暂存").unwrap();
        assert!(store
            .add_collection_text(&collection, " \n\t", None)
            .is_err());
        assert!(store
            .add_collection_text("missing", "new text", None)
            .is_err());
        assert!(store.list().unwrap().is_empty());
        let original = store
            .add_collection_text(&collection, "keep", None)
            .unwrap();
        store.delete_collection(&collection).unwrap();
        assert!(store
            .add_collection_text(&collection, "keep", None)
            .is_err());
        let kept = store.get(&original.id).unwrap();
        assert_eq!(kept.updated_at, original.updated_at);
        assert!(kept.collection_ids.is_empty());
        assert!(store
            .add_collection_text(&collection, "orphan", None)
            .is_err());
        assert_eq!(store.list().unwrap().len(), 1);
    }
    #[test]
    fn animated_images_with_the_same_first_frame_are_not_merged() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let red = || image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]));
        let mut ids = vec![];
        for (name, color) in [
            ("blue.gif", [0, 0, 255, 255]),
            ("green.gif", [0, 255, 0, 255]),
        ] {
            let path = dir.path().join(name);
            {
                let mut encoder =
                    image::codecs::gif::GifEncoder::new(fs::File::create(&path).unwrap());
                encoder
                    .encode_frames([
                        image::Frame::new(red()),
                        image::Frame::new(image::RgbaImage::from_pixel(8, 8, image::Rgba(color))),
                    ])
                    .unwrap();
            }
            ids.push(
                store
                    .import(&Input::File(path, "test".into()), |_| {})
                    .unwrap()
                    .id,
            );
        }
        assert_ne!(ids[0], ids[1]);
        assert_eq!(
            store
                .import(
                    &Input::File(dir.path().join("blue.gif"), "again".into()),
                    |_| {}
                )
                .unwrap()
                .id,
            ids[0]
        );
        let still = dir.path().join("still.gif");
        {
            let mut encoder =
                image::codecs::gif::GifEncoder::new(fs::File::create(&still).unwrap());
            encoder.encode_frame(image::Frame::new(red())).unwrap();
        }
        let png = dir.path().join("still.png");
        red().save(&png).unwrap();
        let a = store
            .import(&Input::File(still, "test".into()), |_| {})
            .unwrap();
        let b = store
            .import(&Input::File(png, "test".into()), |_| {})
            .unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(store.list().unwrap().len(), 3);
    }
    #[test]
    fn dedup_keeps_memberships_and_important_updates_origin_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let store = Store::open(root.clone()).unwrap();
        let a = AppInfo {
            id: "a".into(),
            name: "Editor A".into(),
            icon: None,
        };
        let b = AppInfo {
            id: "b".into(),
            name: "Browser B".into(),
            icon: None,
        };
        let c1 = store.save_collection(None, "项目资料").unwrap();
        let c2 = store.save_collection(None, "参考").unwrap();
        let input = Input::Text("same\ncontent".into(), "clipboard".into());
        let first = store
            .import_with_context(&input, Some(&a), Some(&c1), |_| {})
            .unwrap();
        store.important(&first.id, true).unwrap();
        store.touch(&first.id, Some(&a)).unwrap();
        store
            .import(&Input::Text("newer".into(), "test".into()), |_| {})
            .unwrap();
        let again = store
            .import_with_context(&input, Some(&b), Some(&c2), |_| {})
            .unwrap();
        assert_eq!(first.id, again.id);
        assert_eq!(store.list().unwrap()[0].id, first.id);
        assert!(again.important);
        assert_eq!(again.source_app, Some(b));
        assert_eq!(again.paste_app, Some(a));
        assert!(again.pasted_at.is_some());
        assert!(again.collection_ids.contains(&c1) && again.collection_ids.contains(&c2));
        assert_eq!(
            store
                .collections()
                .unwrap()
                .iter()
                .find(|c| c.id == c1)
                .unwrap()
                .count,
            1
        );
        drop(store);
        let store = Store::open(root).unwrap();
        assert_eq!(store.get(&first.id).unwrap().collection_ids.len(), 2);
        store.delete_collection(&c1).unwrap();
        assert!(store.get(&first.id).unwrap().important);
        assert_eq!(store.get(&first.id).unwrap().collection_ids, vec![c2]);
        assert_eq!(store.list().unwrap().len(), 2);
    }
    #[test]
    fn collection_names_are_validated_and_membership_removal_never_deletes_content() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        assert!(store.save_collection(None, " ").is_err());
        assert!(store.save_collection(None, &"x".repeat(25)).is_err());
        let id = store.save_collection(None, "Notes").unwrap();
        assert!(store.save_collection(None, "notes").is_err());
        store.save_collection(Some(&id), "素材").unwrap();
        let item = store
            .import(&Input::Text("kept".into(), "test".into()), |_| {})
            .unwrap();
        store.set_collection(&[item.id.clone()], &id, true).unwrap();
        store
            .set_collection(&[item.id.clone()], &id, false)
            .unwrap();
        assert!(store.get(&item.id).unwrap().collection_ids.is_empty());
        let after = store
            .import_with_context(
                &Input::Text("orphan destination".into(), "test".into()),
                None,
                Some("deleted-collection"),
                |_| {},
            )
            .unwrap();
        assert!(after.collection_ids.is_empty());
        assert_eq!(store.list().unwrap().len(), 2);
    }
    #[test]
    fn legacy_database_is_migrated_without_losing_existing_text() {
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("shelf.sqlite3")).unwrap();
        db.execute_batch("CREATE TABLE items(id TEXT PRIMARY KEY,kind TEXT NOT NULL,text TEXT,name TEXT NOT NULL,path TEXT,thumbnail TEXT,source TEXT NOT NULL,updated_at INTEGER NOT NULL,size INTEGER NOT NULL,width INTEGER,height INTEGER,important INTEGER NOT NULL DEFAULT 0,hash TEXT NOT NULL UNIQUE); INSERT INTO items(id,kind,text,name,source,updated_at,size,hash) VALUES('old','text','original','original','clipboard',1,8,'old-hash');").unwrap();
        drop(db);
        let store = Store::open(dir.path().into()).unwrap();
        let old = store.get("old").unwrap();
        assert_eq!(old.text.as_deref(), Some("original"));
        assert!(old.source_app.is_none());
        assert!(old.collection_ids.is_empty());
        store.save_setting("shortcut", "Ctrl+Shift+K").unwrap();
        drop(store);
        assert_eq!(
            Store::open(dir.path().into())
                .unwrap()
                .setting("shortcut", "default")
                .unwrap(),
            "Ctrl+Shift+K"
        );
    }
    #[test]
    fn long_preview_keeps_readable_top_and_original_and_migrates_old_thumbnails() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let source = dir.path().join("long.png");
        let mut image = image::RgbaImage::from_pixel(400, 4000, image::Rgba([0, 0, 255, 255]));
        for (_, y, pixel) in image.enumerate_pixels_mut() {
            if y < 600 {
                *pixel = image::Rgba([255, 0, 0, 255]);
            }
        }
        image.save(&source).unwrap();
        let original = fs::read(&source).unwrap();
        let item = store
            .import(&Input::File(source, "test".into()), |_| {})
            .unwrap();
        let preview = image::open(item.thumbnail.as_ref().unwrap()).unwrap();
        assert!(preview.width() >= 300);
        assert!(preview.height() < 700);
        assert_eq!(preview.to_rgba8().get_pixel(20, 20).0, [255, 0, 0, 255]);
        assert_eq!(fs::read(item.path.as_ref().unwrap()).unwrap(), original);
        let old = store.root.join("thumbs").join(format!("{}.png", item.id));
        image::open(item.path.as_ref().unwrap())
            .unwrap()
            .thumbnail(480, 320)
            .save(&old)
            .unwrap();
        store
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE items SET thumbnail=?1 WHERE id=?2",
                params![old.to_string_lossy(), item.id],
            )
            .unwrap();
        assert!(store.refresh_long_thumbnails().unwrap());
        assert!(!old.exists());
        assert!(!store.refresh_long_thumbnails().unwrap());
    }
    #[test]
    fn virtual_images_preserve_original_bytes_without_a_decoder() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        let bytes = b"<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'/>";
        let item = store
            .import(
                &Input::VirtualFile(bytes.to_vec(), "image.svg".into(), "drop".into()),
                |_| {},
            )
            .unwrap();
        assert_eq!(item.kind, "image");
        assert_eq!(fs::read(item.path.unwrap()).unwrap(), bytes);
        assert!(item.thumbnail.is_none());
    }
    #[test]
    fn bitmap_fallback_is_materialized_as_png() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        let mut data = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 4)
            .write_to(&mut data, image::ImageFormat::Bmp)
            .unwrap();
        let item = store
            .import(
                &Input::Bitmap(
                    vec![b"invalid bitmap".to_vec(), data.into_inner()],
                    "clipboard".into(),
                ),
                |_| {},
            )
            .unwrap();
        assert!(item.path.as_ref().unwrap().ends_with(".png"));
        assert!(fs::read(item.path.unwrap())
            .unwrap()
            .starts_with(b"\x89PNG"));
    }
    #[test]
    fn duplicate_names_do_not_overwrite_and_recopies_move_to_top() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("same.txt"), "one").unwrap();
        fs::write(b.join("same.txt"), "two").unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let first = store
            .import(&Input::File(a.join("same.txt"), "test".into()), |_| {})
            .unwrap();
        let second = store
            .import(&Input::File(b.join("same.txt"), "test".into()), |_| {})
            .unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(
            fs::read_to_string(first.path.as_ref().unwrap()).unwrap(),
            "one"
        );
        store
            .import(&Input::File(a.join("same.txt"), "again".into()), |_| {})
            .unwrap();
        assert_eq!(store.list().unwrap()[0].id, first.id);
    }
    #[test]
    fn non_image_downloads_leave_no_items() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                )
                .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        assert!(store
            .import(
                &Input::Url(format!("http://{address}/image"), "test".into()),
                |_| {}
            )
            .is_err());
        handle.join().unwrap();
        assert!(store.list().unwrap().is_empty());
        assert_eq!(fs::read_dir(dir.path().join("media")).unwrap().count(), 0);
    }
    #[test]
    fn preserves_text_and_deduplicates() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        let a = store
            .import(
                &Input::Text("  hello\n世界\n".into(), "test".into()),
                |_| {},
            )
            .unwrap();
        let b = store
            .import(
                &Input::Text("  hello\n世界\n".into(), "again".into()),
                |_| {},
            )
            .unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(b.text.unwrap(), "  hello\n世界\n");
    }
    #[test]
    fn file_copies_never_modify_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("same.txt");
        fs::write(&source, "original").unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let item = store
            .import(&Input::File(source.clone(), "drop".into()), |_| {})
            .unwrap();
        assert_ne!(item.path.as_deref().unwrap(), source.to_str().unwrap());
        store.delete(&item.id).unwrap();
        assert_eq!(fs::read_to_string(source).unwrap(), "original");
    }
    #[test]
    fn image_content_dedup_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255]))
            .save(&source)
            .unwrap();
        let root = dir.path().join("app");
        let store = Store::open(root.clone()).unwrap();
        let a = store
            .import(&Input::File(source, "clipboard".into()), |_| {})
            .unwrap();
        let b = store
            .import(
                &Input::Image(
                    fs::read(a.path.as_ref().unwrap()).unwrap(),
                    "b.png".into(),
                    "drop".into(),
                ),
                |_| {},
            )
            .unwrap();
        assert_eq!(a.id, b.id);
        drop(store);
        assert_eq!(Store::open(root).unwrap().list().unwrap().len(), 1);
    }
}
