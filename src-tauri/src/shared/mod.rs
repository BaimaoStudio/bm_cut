mod commands;
mod folder;
mod kodo;
pub use commands::*;
use folder::Member;
#[cfg(test)]
mod tests;

use crate::store::{self, Input, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const PREFIX: &str = "bm-cut/shared/v1/";
const MAX_FILE: u64 = 100 * 1024 * 1024;
const MAX_META: u64 = 4 * 1024 * 1024;
const TOO_BIG: &str = "单个文件不能超过 100 MB";
const INVALID: &str = "共享内容校验失败，请刷新后重试";
const BUSY: &str = "共享空间正在忙，请稍后重试";
type Progress = Arc<dyn Fn(f64) + Send + Sync>;
trait Cloud: Send + Sync {
    fn list(&self) -> Result<Vec<(String, i64)>>;
    fn put(&self, part: &str, id: &str, path: &Path, callback: Progress) -> Result<()>;
    fn get(&self, part: &str, id: &str) -> Result<Box<dyn Read>>;
    fn delete(&self, part: &str, id: &str) -> Result<()>;
}
fn valid_id(id: &str) -> bool {
    let id = id.strip_prefix("folder-").unwrap_or(id);
    Uuid::parse_str(id).is_ok_and(|v| v.to_string() == id)
}
fn io_err(_: std::io::Error) -> String {
    "无法读写本机文件，请检查文件位置和可用空间".into()
}
fn db_err(_: rusqlite::Error) -> String {
    "无法读写共享空间缓存".into()
}
fn check_size(size: u64) -> Result<()> {
    if size > MAX_FILE {
        Err(TOO_BIG.into())
    } else {
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SharedEntry {
    id: String,
    kind: String,
    name: String,
    title: Option<String>,
    summary: String,
    thumbnail: Option<String>,
    size: u64,
    sent_at: i64,
    sha256: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    members: Vec<Member>,
}
impl SharedEntry {
    fn valid(&self, id: &str) -> bool {
        self.id == id
            && valid_id(id)
            && (if id.starts_with("folder-") {
                self.kind == "folder" && self.valid_folder()
            } else {
                matches!(self.kind.as_str(), "text" | "image" | "file")
                    && self.members.is_empty()
                    && self.size <= MAX_FILE
                    && self.sha256.len() == 64
            })
            && self.name == store::safe_name(&self.name)
            && self.title.as_ref().is_none_or(|s| s.len() <= 1024)
            && self.summary.len() <= 1024
            && self
                .thumbnail
                .as_ref()
                .is_none_or(|s| s.len() <= 96 * 1024 && STANDARD.decode(s).is_ok())
    }
}
#[derive(Clone, Serialize)]
pub struct Transfer {
    id: String,
    name: String,
    action: String,
    error: Option<String>,
}
#[derive(Serialize)]
pub struct Snapshot {
    items: Vec<SharedEntry>,
    tasks: Vec<Transfer>,
    last_sync: i64,
}
struct Space {
    dir: PathBuf,
    db: Mutex<Connection>,
    identity: age::pq::Identity,
    cloud: Box<dyn Cloud>,
    catalog: Mutex<()>,
    transfers: Mutex<()>,
}
impl Space {
    fn open(dir: PathBuf, identity: age::pq::Identity, cloud: Box<dyn Cloud>) -> Result<Self> {
        fs::create_dir_all(&dir).map_err(io_err)?;
        let db = Connection::open(dir.join("shared.sqlite3")).map_err(db_err)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;
          CREATE TABLE IF NOT EXISTS entries(id TEXT PRIMARY KEY, meta TEXT NOT NULL, sent INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS tasks(id TEXT PRIMARY KEY, name TEXT NOT NULL, action TEXT NOT NULL, error TEXT);
          CREATE TABLE IF NOT EXISTS sync(id INTEGER PRIMARY KEY, stamp INTEGER NOT NULL);
          UPDATE tasks SET error='上次传输已中断，可继续重试' WHERE error IS NULL;").map_err(db_err)?;
        Ok(Self {
            dir,
            db: Mutex::new(db),
            identity,
            cloud,
            catalog: Mutex::new(()),
            transfers: Mutex::new(()),
        })
    }
    fn db(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db.lock().map_err(|_| BUSY.into())
    }
    fn path(&self, part: &str, id: &str) -> PathBuf {
        debug_assert!(valid_id(id));
        self.dir.join(format!("{id}.{part}"))
    }
    fn snapshot(&self) -> Result<Snapshot> {
        let db = self.db()?;
        let mut stmt = db
            .prepare("SELECT meta FROM entries ORDER BY sent DESC,id")
            .map_err(db_err)?;
        let items = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(db_err)?
            .map(|v| serde_json::from_str(&v.map_err(db_err)?).map_err(|_| INVALID.to_string()))
            .collect::<Result<Vec<_>>>()?;
        let mut stmt = db
            .prepare("SELECT id,name,action,error FROM tasks ORDER BY rowid DESC")
            .map_err(db_err)?;
        let tasks = stmt
            .query_map([], |r| {
                Ok(Transfer {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    action: r.get(2)?,
                    error: r.get(3)?,
                })
            })
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?;
        let last_sync = db
            .query_row("SELECT COALESCE(MAX(stamp),0) FROM sync", [], |r| r.get(0))
            .map_err(db_err)?;
        Ok(Snapshot {
            items,
            tasks,
            last_sync,
        })
    }
    fn entry(&self, id: &str) -> Result<SharedEntry> {
        if !valid_id(id) {
            return Err(INVALID.into());
        }
        let data: String = self
            .db()?
            .query_row("SELECT meta FROM entries WHERE id=?1", [id], |r| r.get(0))
            .optional()
            .map_err(db_err)?
            .ok_or("条目已移除，请刷新列表")?;
        let entry: SharedEntry = serde_json::from_str(&data).map_err(|_| INVALID)?;
        if !entry.valid(id) {
            return Err(INVALID.into());
        }
        Ok(entry)
    }
    fn store_entry(db: &Connection, entry: &SharedEntry) -> Result<()> {
        db.execute(
            "INSERT OR REPLACE INTO entries(id,meta,sent) VALUES(?1,?2,?3)",
            params![
                entry.id,
                serde_json::to_string(entry).map_err(|_| INVALID)?,
                entry.sent_at
            ],
        )
        .map_err(db_err)?;
        Ok(())
    }
    fn read_meta(&self, id: &str, reader: impl Read) -> Result<SharedEntry> {
        let mut encrypted = vec![];
        reader
            .take(MAX_META + 1)
            .read_to_end(&mut encrypted)
            .map_err(|_| INVALID)?;
        if encrypted.len() as u64 > MAX_META {
            return Err(INVALID.into());
        }
        let plain = age::decrypt(&self.identity, &encrypted).map_err(|_| INVALID)?;
        let meta: SharedEntry = serde_json::from_slice(&plain).map_err(|_| INVALID)?;
        if !meta.valid(id) {
            return Err(INVALID.into());
        }
        Ok(meta)
    }
    // Never reconcile removals from a partial or failed enumeration.
    fn refresh(&self) -> Result<()> {
        let _guard = self.catalog.lock().map_err(|_| BUSY)?;
        let remote = self.cloud.list()?;
        let cached: HashSet<String> = {
            let db = self.db()?;
            let mut query = db.prepare("SELECT id FROM entries").map_err(db_err)?;
            let result = query
                .query_map([], |r| r.get(0))
                .map_err(db_err)?
                .collect::<rusqlite::Result<_>>()
                .map_err(db_err)?;
            result
        };
        let mut seen = HashSet::new();
        let mut added = vec![];
        let mut failed = None;
        for (id, stamp) in remote {
            if !valid_id(&id) || !seen.insert(id.clone()) {
                continue;
            }
            if !cached.contains(&id) {
                match self
                    .cloud
                    .get("entries", &id)
                    .and_then(|r| self.read_meta(&id, r))
                {
                    Ok(mut meta) => {
                        meta.sent_at = stamp;
                        added.push(meta)
                    }
                    Err(e) => {
                        failed = Some(e);
                    }
                }
            }
        }
        let mut db = self.db()?;
        let tx = db.transaction().map_err(db_err)?;
        for entry in added {
            Self::store_entry(&tx, &entry)?;
        }
        if failed.is_none() {
            for id in cached.difference(&seen) {
                tx.execute("DELETE FROM entries WHERE id=?1 AND NOT EXISTS (SELECT 1 FROM tasks WHERE id=?1 AND action='remove')", [id])
                    .map_err(db_err)?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO sync(id,stamp) VALUES(1,?1)",
                [store::now()],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        if let Some(e) = failed {
            return Err(e);
        }
        Ok(())
    }
    fn prepare(&self, input: Input, title: Option<String>) -> Result<String> {
        let mut meta = SharedEntry {
            id: Uuid::new_v4().to_string(),
            name: store::safe_name(&input.name()),
            title,
            kind: "file".into(),
            summary: String::new(),
            thumbnail: None,
            size: 0,
            sent_at: store::now(),
            sha256: String::new(),
            members: vec![],
        };
        let source: Box<dyn Read> = match input {
            Input::Text(text, _) | Input::Bookmark(text) | Input::Url(text, _) => {
                if text.trim().is_empty() {
                    return Err("请输入要发送的文字".into());
                }
                check_size(text.len() as u64)?;
                meta.name = "共享文字.txt".into();
                meta.kind = "text".into();
                meta.summary = text.chars().take(180).collect();
                Box::new(Cursor::new(text.into_bytes()))
            }
            Input::File(path, _) => {
                if path.is_dir() {
                    return self.prepare_folder(&path, meta);
                }
                if !path.is_file() {
                    return Err("请选择有效文件或文件夹".into());
                }
                let f = File::open(&path).map_err(io_err)?;
                check_size(f.metadata().map_err(io_err)?.len())?;
                if let Ok(image) = store::decode(&path) {
                    set_preview(&mut meta, &image)?;
                }
                Box::new(f)
            }
            Input::VirtualFile(bytes, _, _) | Input::Image(bytes, _, _) => {
                check_size(bytes.len() as u64)?;
                if let Ok(image) = store::decode_bytes(&bytes) {
                    set_preview(&mut meta, &image)?
                }
                Box::new(Cursor::new(bytes))
            }
            Input::Bitmap(candidates, _) => {
                let image = candidates
                    .iter()
                    .find_map(|b| store::decode_bytes(b).ok())
                    .ok_or("无法读取拖入图片")?;
                set_preview(&mut meta, &image)?;
                let mut bytes = Cursor::new(Vec::new());
                image
                    .write_to(&mut bytes, image::ImageFormat::Png)
                    .map_err(|_| "无法转换图片")?;
                check_size(bytes.get_ref().len() as u64)?;
                Box::new(Cursor::new(bytes.into_inner()))
            }
        };
        let (tmp, size, hash) = self.encrypt_data(source)?;
        meta.size = size;
        meta.sha256 = hash;
        tmp.persist(self.path("data", &meta.id))
            .map_err(|e| io_err(e.error))?;
        self.queue(meta)
    }
    fn encrypt_data(&self, mut source: impl Read) -> Result<(NamedTempFile, u64, String)> {
        let mut size = 0;
        let tmp = NamedTempFile::new_in(&self.dir).map_err(io_err)?;
        let recipient = self.identity.to_public();
        let enc =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .map_err(|_| "无法加密共享文件")?;
        let mut out = enc.wrap_output(tmp.as_file()).map_err(io_err)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 128 * 1024];
        loop {
            let n = source.read(&mut buf).map_err(io_err)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            check_size(size)?;
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(io_err)?;
        }
        out.finish().map_err(io_err)?;
        Ok((tmp, size, format!("{:x}", hash.finalize())))
    }
    fn queue(&self, meta: SharedEntry) -> Result<String> {
        let result = self.write_task(&meta);
        if result.is_err() {
            self.clean(&meta.id)
        }
        result.map(|_| meta.id)
    }
    fn write_task(&self, meta: &SharedEntry) -> Result<()> {
        let recipient = self.identity.to_public();
        if !meta.valid(&meta.id) {
            return Err(INVALID.into());
        }
        let encrypted = age::encrypt(&recipient, &serde_json::to_vec(&meta).map_err(|_| INVALID)?)
            .map_err(|_| "无法加密共享信息")?;
        if encrypted.len() as u64 > MAX_META {
            return Err("文件夹目录信息过大，请分批发送".into());
        }
        let mut record = NamedTempFile::new_in(&self.dir).map_err(io_err)?;
        record.write_all(&encrypted).map_err(io_err)?;
        let id = &meta.id;
        record
            .persist(self.path("entries", id))
            .map_err(|e| io_err(e.error))
            .and_then(|_| {
                self.db()?
                    .execute(
                        "INSERT INTO tasks(id,name,action) VALUES(?1,?2,'send')",
                        params![id, meta.title.as_deref().unwrap_or(&meta.name)],
                    )
                    .map_err(db_err)?;
                Ok(())
            })
    }
    fn clean(&self, id: &str) {
        if id.starts_with("folder-") {
            let _ = fs::remove_dir_all(self.path("parts", id));
        }
        for part in ["entries", "data"] {
            let _ = fs::remove_file(self.path(part, id));
        }
    }
    fn schedule_remove(&self, id: &str) -> Result<()> {
        let meta = self.entry(id)?;
        self.db()?
            .execute(
                "INSERT INTO tasks(id,name,action) VALUES(?1,?2,'remove')",
                params![id, meta.name],
            )
            .map_err(|_| "该条目已有传输任务，请稍后重试")?;
        Ok(())
    }
    fn retry(&self, id: &str) -> Result<()> {
        if !valid_id(id)
            || self
                .db()?
                .execute(
                    "UPDATE tasks SET error=NULL WHERE id=?1 AND error IS NOT NULL",
                    [id],
                )
                .map_err(db_err)?
                != 1
        {
            return Err("该任务已完成或正在处理".into());
        }
        Ok(())
    }
    fn execute(&self, id: &str, progress: Progress) -> Result<()> {
        let _transfer = self.transfers.lock().map_err(|_| BUSY)?;
        if !valid_id(id) {
            return Err(INVALID.into());
        }
        let action: String = self
            .db()?
            .query_row(
                "SELECT action FROM tasks WHERE id=?1 AND error IS NULL",
                [id],
                |r| r.get(0),
            )
            .map_err(|_| "该任务不存在")?;
        let result = (|| -> Result<()> {
            if action == "send" {
                let file = self.path("entries", id);
                let mut meta = self.read_meta(id, File::open(&file).map_err(io_err)?)?;
                if meta.kind == "folder" {
                    self.upload_folder(&meta, progress)?;
                } else {
                    self.cloud
                        .put("data", id, &self.path("data", id), progress)?;
                }
                let _guard = self.catalog.lock().map_err(|_| BUSY)?;
                self.cloud.put("entries", id, &file, Arc::new(|_| {}))?;
                meta.sent_at = store::now();
                let mut db = self.db()?;
                let tx = db.transaction().map_err(db_err)?;
                Self::store_entry(&tx, &meta)?;
                tx.execute("DELETE FROM tasks WHERE id=?1", [id])
                    .map_err(db_err)?;
                tx.commit().map_err(db_err)?;
                self.clean(id);
            } else {
                let _guard = self.catalog.lock().map_err(|_| BUSY)?;
                let folder = if id.starts_with("folder-") {
                    Some(self.entry(id)?)
                } else {
                    None
                };
                self.cloud.delete("entries", id)?;
                if let Some(meta) = folder {
                    for (i, m) in meta.members.iter().enumerate() {
                        if m.sha256.is_some() {
                            self.cloud.delete("data", &meta.part_id(i))?;
                        }
                    }
                } else {
                    self.cloud.delete("data", id)?;
                }
                let mut db = self.db()?;
                let tx = db.transaction().map_err(db_err)?;
                tx.execute("DELETE FROM entries WHERE id=?1", [id])
                    .map_err(db_err)?;
                tx.execute("DELETE FROM tasks WHERE id=?1", [id])
                    .map_err(db_err)?;
                tx.commit().map_err(db_err)?;
            }
            Ok(())
        })();
        if let Err(e) = &result {
            self.db()?
                .execute("UPDATE tasks SET error=?2 WHERE id=?1", params![id, e])
                .map_err(db_err)?;
        }
        result
    }
    fn download(
        &self,
        meta: &SharedEntry,
        dir: &Path,
        progress: impl Fn(f64),
    ) -> Result<NamedTempFile> {
        let mut out = NamedTempFile::new_in(dir).map_err(io_err)?;
        let response = self.cloud.get("data", &meta.id)?;
        let dec =
            age::Decryptor::new(response.take(meta.size + 1024 * 1024)).map_err(|_| INVALID)?;
        let mut reader = dec
            .decrypt(std::iter::once(&self.identity as &dyn age::Identity))
            .map_err(|_| INVALID)?;
        let mut hash = Sha256::new();
        let mut size = 0u64;
        let mut buf = vec![0u8; 128 * 1024];
        let mut percent = 0;
        loop {
            let n = reader.read(&mut buf).map_err(|_| INVALID)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > meta.size {
                return Err(INVALID.into());
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(io_err)?;
            let p = size * 100 / meta.size.max(1);
            if p != percent {
                percent = p;
                progress(p as f64 / 100.0);
            }
        }
        if size != meta.size || format!("{:x}", hash.finalize()) != meta.sha256 {
            return Err(INVALID.into());
        }
        out.as_file().sync_all().map_err(io_err)?;
        Ok(out)
    }
}
fn set_preview(meta: &mut SharedEntry, image: &image::DynamicImage) -> Result<()> {
    let mut bytes = Cursor::new(Vec::new());
    image
        .thumbnail(112, 96)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|_| "无法生成缩略图")?;
    meta.kind = "image".into();
    if bytes.get_ref().len() < 70 * 1024 {
        meta.thumbnail = Some(STANDARD.encode(bytes.get_ref()))
    }
    Ok(())
}
