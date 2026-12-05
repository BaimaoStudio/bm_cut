use super::{Entry, Kind};
use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn display_path(path: &Path) -> String {
    let name = path.to_string_lossy();
    if let Some(unc) = name.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    name.strip_prefix(r"\\?\").unwrap_or(&name).to_string()
}
pub fn path_key(path: &Path) -> String {
    #[cfg(target_os = "macos")]
    return display_path(path);
    #[cfg(not(target_os = "macos"))]
    display_path(path).replace('/', "\\").to_lowercase()
}

#[derive(Clone, Serialize)]
pub struct Root {
    pub path: String,
    pub status: String,
    #[serde(skip)]
    token: String,
}
enum Change {
    Roots,
    Disk(notify::Result<Event>),
    Stop,
}

pub struct Index {
    db_path: PathBuf,
    excluded: PathBuf,
    changes: Sender<Change>,
    stopping: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Index {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.stopping.store(true, Ordering::Release);
            let _ = self.changes.send(Change::Stop);
            let _ = worker.join();
        }
    }
}
impl Index {
    pub fn open(data: &Path, publish: impl Fn() + Send + 'static) -> Result<Self> {
        let (changes, receiver) = mpsc::channel();
        let excluded = data.canonicalize().map_err(message)?;
        let mut index = Self {
            db_path: data.join("search.sqlite3"),
            excluded,
            changes,
            stopping: Arc::default(),
            worker: None,
        };
        let mut db = index.db()?;
        db.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS roots(path TEXT PRIMARY KEY COLLATE NOCASE, token TEXT NOT NULL, status TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS files(root TEXT NOT NULL REFERENCES roots(path) ON DELETE CASCADE,
              key TEXT NOT NULL, path TEXT NOT NULL, name TEXT NOT NULL, folder INTEGER NOT NULL, pass TEXT NOT NULL,
              PRIMARY KEY(root,key));
            CREATE TABLE IF NOT EXISTS history(id TEXT PRIMARY KEY, kind TEXT NOT NULL, locator TEXT NOT NULL,
              uses INTEGER NOT NULL, last INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS history_recent ON history(last DESC);").map_err(message)?;
        let tx = db.transaction().map_err(message)?;
        let rebuild: bool = tx
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE name='file_names')",
                [],
                |r| r.get(0),
            )
            .map_err(message)?;
        tx.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS file_names USING fts5(name,content='files',content_rowid='rowid',tokenize='trigram');
            CREATE TRIGGER IF NOT EXISTS file_name_insert AFTER INSERT ON files BEGIN
              INSERT INTO file_names(rowid,name) VALUES(new.rowid,new.name); END;
            CREATE TRIGGER IF NOT EXISTS file_name_delete AFTER DELETE ON files BEGIN
              INSERT INTO file_names(file_names,rowid,name) VALUES('delete',old.rowid,old.name); END;
            CREATE TRIGGER IF NOT EXISTS file_name_update AFTER UPDATE OF name ON files WHEN old.name<>new.name BEGIN
              INSERT INTO file_names(file_names,rowid,name) VALUES('delete',old.rowid,old.name);
              INSERT INTO file_names(rowid,name) VALUES(new.rowid,new.name); END;").map_err(message)?;
        if rebuild {
            tx.execute("INSERT INTO file_names(file_names) VALUES('rebuild')", [])
                .map_err(message)?;
        }
        tx.commit().map_err(message)?;
        let worker = Self {
            db_path: index.db_path.clone(),
            excluded: index.excluded.clone(),
            changes: index.changes.clone(),
            stopping: index.stopping.clone(),
            worker: None,
        };
        index.worker = Some(
            std::thread::Builder::new()
                .name("search-directory-index".into())
                .spawn(move || {
                    // Keep the WAL open between reads, including when a watched root contains our own database.
                    let _connection = db;
                    worker.run(receiver, publish);
                })
                .map_err(message)?,
        );
        Ok(index)
    }
    pub fn db(&self) -> Result<Connection> {
        let db = Connection::open(&self.db_path).map_err(message)?;
        db.busy_timeout(Duration::from_secs(4)).map_err(message)?;
        db.pragma_update(None, "foreign_keys", true)
            .map_err(message)?;
        Ok(db)
    }
    pub fn roots(&self) -> Result<Vec<Root>> {
        let db = self.db()?;
        let mut stmt = db
            .prepare("SELECT path,status,token FROM roots ORDER BY path COLLATE NOCASE")
            .map_err(message)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Root {
                    path: r.get(0)?,
                    status: r.get(1)?,
                    token: r.get(2)?,
                })
            })
            .map_err(message)?;
        rows.collect::<rusqlite::Result<_>>().map_err(message)
    }
    pub fn configure(&self, action: &str, path: &str) -> Result<()> {
        let db = self.db()?;
        let token = uuid::Uuid::new_v4().to_string();
        // macOS exposes the same temporary directories via /var and /private/var.
        // Keep the stored path usable when an indexed directory is no longer present.
        #[cfg(target_os = "macos")]
        let canonical = (action != "add")
            .then(|| Path::new(path).canonicalize().ok())
            .flatten();
        #[cfg(target_os = "macos")]
        let path = canonical.as_deref().and_then(Path::to_str).unwrap_or(path);
        match action {
            "add" => {
                let canonical = Path::new(path)
                    .canonicalize()
                    .map_err(|e| format!("无法读取目录 · {e}"))?;
                let display = display_path(&canonical);
                if !canonical.is_dir()
                    || canonical.starts_with(&self.excluded)
                    || !is_local(&display)
                {
                    return Err("请选择本机可访问的工作目录".into());
                }
                db.execute(
                    "INSERT INTO roots(path,token,status) VALUES(?1,?2,'等待索引')
                    ON CONFLICT(path) DO UPDATE SET token=excluded.token,status=excluded.status",
                    params![display, token],
                )
                .map_err(message)?;
            }
            "remove" => {
                db.execute("DELETE FROM roots WHERE path=?1", [path])
                    .map_err(message)?;
            }
            "rescan" => {
                let changed = db
                    .execute(
                        "UPDATE roots SET token=?2,status='等待索引' WHERE path=?1",
                        params![path, token],
                    )
                    .map_err(message)?;
                if changed == 0 {
                    return Err("此目录已移除".into());
                }
            }
            _ => return Err("未知目录操作".into()),
        }
        self.changes.send(Change::Roots).map_err(message)
    }
    pub fn files(&self, query: &str) -> Result<Vec<Entry>> {
        let db = self.db()?;
        let words = super::matching::terms(query);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut args = vec![query.to_string()];
        let mut predicates = Vec::new();
        let mut trigrams = Vec::new();
        for word in words {
            args.push(word.to_owned());
            predicates.push(format!("instr(f.name,?{})>0", args.len()));
            if word.chars().take(3).count() == 3 {
                trigrams.push(format!("\"{}\"", word.replace('"', "\"\"")));
            }
        }
        if !trigrams.is_empty() {
            args.push(trigrams.join(" AND "));
            predicates.push(format!(
                "f.rowid IN (SELECT rowid FROM file_names WHERE file_names MATCH ?{})",
                args.len()
            ));
        }
        let filter = predicates.join(" AND ");
        let sql = format!(
            "SELECT f.path,f.folder FROM files f JOIN roots r ON r.path=f.root
            LEFT JOIN history h ON h.id='file:' || f.key
            WHERE r.status NOT LIKE '目录离线%' AND {filter} GROUP BY f.key
            ORDER BY CASE WHEN f.name=?1 THEN 0 WHEN instr(f.name,?1)=1 THEN 1 WHEN instr(f.name,?1)>1 THEN 2 ELSE 3 END,
            coalesce(h.uses,0) DESC,coalesce(h.last,0) DESC,f.name,f.key LIMIT 100"
        );
        let mut stmt = db.prepare(&sql).map_err(message)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| {
                Ok(Entry::file(&r.get::<_, String>(0)?, r.get(1)?))
            })
            .map_err(message)?;
        rows.collect::<rusqlite::Result<_>>().map_err(message)
    }
    pub fn usage(&self) -> Result<Vec<(Kind, String, u32, i64)>> {
        let db = self.db()?;
        let mut stmt = db
            .prepare("SELECT kind,locator,uses,last FROM history ORDER BY last DESC,id")
            .map_err(message)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(message)?;
        let mut result = Vec::new();
        for row in rows {
            let (kind, key, count, last) = row.map_err(message)?;
            if let Some(kind) = Kind::parse(&kind) {
                result.push((kind, key, count, last));
            }
        }
        Ok(result)
    }
    pub fn used(&self, entry: &Entry) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction().map_err(message)?;
        tx.execute("INSERT INTO history(id,kind,locator,uses,last) VALUES(?1,?2,?3,1,?4)
            ON CONFLICT(id) DO UPDATE SET uses=uses+1,last=excluded.last,kind=excluded.kind,locator=excluded.locator",
            params![entry.id(),entry.kind.name(),entry.locator,crate::store::now()]).map_err(message)?;
        tx.execute("DELETE FROM history WHERE id IN (SELECT id FROM history ORDER BY last DESC,id LIMIT -1 OFFSET 128)", []).map_err(message)?;
        tx.commit().map_err(message)
    }
    pub fn clear_history(&self) -> Result<()> {
        self.db()?
            .execute("DELETE FROM history", [])
            .map_err(message)?;
        Ok(())
    }
    fn status(&self, root: &Root, value: &str) -> Result<()> {
        self.db()?
            .execute(
                "UPDATE roots SET status=?3 WHERE path=?1 AND token=?2",
                params![root.path, root.token, value],
            )
            .map_err(message)?;
        Ok(())
    }
    fn run(self, rx: Receiver<Change>, publish: impl Fn()) {
        let tx = self.changes.clone();
        let names = EventKindMask::CREATE | EventKindMask::REMOVE | EventKindMask::MODIFY_NAME;
        let excluded = PathBuf::from(display_path(&self.excluded));
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<Event>| {
                if event.as_ref().is_ok_and(|e| {
                    !e.need_rescan()
                        && !e.paths.is_empty()
                        && e.paths
                            .iter()
                            .all(|p| Path::new(&display_path(p)).starts_with(&excluded))
                }) {
                    return;
                }
                let _ = tx.send(Change::Disk(event));
            },
            Config::default().with_event_kinds(names),
        )
        .ok();
        let mut installed = HashMap::new();
        let mut dirty = true;
        let mut pending = Vec::new();
        while !self.stopping.load(Ordering::Acquire) {
            if dirty {
                match self.sync_roots(&mut watcher, &mut installed) {
                    Ok(true) => publish(),
                    Ok(false) => {}
                    Err(e) => log::warn!("搜索目录索引: {e}"),
                }
                dirty = false;
            }
            if !pending.is_empty() {
                match self.changed(&mut pending, &mut installed) {
                    Ok(()) => publish(),
                    Err(e) => log::warn!("搜索目录更新: {e}"),
                }
                dirty = true;
                continue;
            }
            match rx.recv_timeout(Duration::from_secs(15)) {
                Ok(first) => {
                    for change in std::iter::once(first).chain(rx.try_iter().take(2048)) {
                        match change {
                            Change::Roots => dirty = true,
                            Change::Disk(e) => pending.push(e),
                            Change::Stop => return,
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    dirty = true;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    fn sync_roots(
        &self,
        watcher: &mut Option<RecommendedWatcher>,
        installed: &mut HashMap<String, String>,
    ) -> Result<bool> {
        let roots = self.roots()?;
        let mut changed = false;
        installed.retain(|path, _| {
            if roots.iter().any(|r| &r.path == path) {
                return true;
            }
            changed = true;
            if let Some(w) = watcher.as_mut() {
                let _ = w.unwatch(Path::new(path));
            }
            false
        });
        for root in roots {
            let path = Path::new(&root.path);
            if installed.get(&root.path) == Some(&root.token) && path.is_dir() {
                continue;
            }
            if let Some(w) = watcher.as_mut() {
                let _ = w.unwatch(path);
            }
            let watching = watcher
                .as_mut()
                .is_some_and(|w| w.watch(path, RecursiveMode::Recursive).is_ok());
            let status = self.scan(&root, path, true)?;
            if let Some(status) = status {
                changed = true;
                let offline = status.starts_with("目录离线");
                let label = if !watching && !offline {
                    format!("{status} · 监听不可用，将定期重扫")
                } else {
                    status
                };
                self.status(&root, &label)?;
                if watching && !offline {
                    installed.insert(root.path.clone(), root.token);
                } else {
                    installed.remove(&root.path);
                }
            }
        }
        Ok(changed)
    }
    fn changed(
        &self,
        events: &mut Vec<notify::Result<Event>>,
        installed: &mut HashMap<String, String>,
    ) -> Result<()> {
        let roots = self.roots()?;
        let mut paths = HashSet::new();
        for event in events.drain(..) {
            match event {
                Ok(event) if !event.need_rescan() => paths.extend(event.paths),
                _ => {
                    for token in installed.values_mut() {
                        token.clear();
                    }
                    return Ok(());
                }
            }
        }
        for root in roots {
            let base = Path::new(&root.path);
            let mut affected: Vec<_> = paths
                .iter()
                .filter(|p| p.starts_with(base) && !self.excludes(p))
                .collect();
            affected.sort_by_key(|p| p.components().count());
            let mut handled: Vec<&Path> = vec![];
            for path in affected {
                if handled.iter().any(|parent| path.starts_with(parent)) {
                    continue;
                }
                if path == base {
                    if let Some(token) = installed.get_mut(&root.path) {
                        token.clear();
                    }
                    break;
                }
                if let Some(status) = self.scan(&root, path, false)? {
                    if status != "已就绪" {
                        self.status(&root, &status)?;
                    }
                }
                handled.push(path);
            }
        }
        Ok(())
    }
    fn excludes(&self, p: &Path) -> bool {
        // Watch notifications use ordinary drive paths, canonicalize() uses extended paths.
        let data = display_path(&self.excluded);
        Path::new(&display_path(p)).starts_with(data)
    }
    fn scan(&self, root: &Root, start: &Path, full: bool) -> Result<Option<String>> {
        let mut db = self.db()?;
        let pass = uuid::Uuid::new_v4().to_string();
        if full {
            self.status(root, "正在索引")?;
        }
        let mut pending = vec![start.to_path_buf()];
        let mut batch = Vec::new();
        let mut denied = 0;
        let mut checkpoint = Instant::now();
        while let Some(path) = pending.pop() {
            if self.stopping.load(Ordering::Acquire) {
                return Ok(None);
            }
            if self.excludes(&path) {
                continue;
            }
            match fs::symlink_metadata(&path) {
                Ok(meta) if !reparse(&meta) => {
                    let folder = meta.is_dir();
                    batch.push((path.clone(), folder));
                    if folder {
                        match fs::read_dir(&path) {
                            Ok(entries) => {
                                for entry in entries {
                                    match entry {
                                        Ok(child) => pending.push(child.path()),
                                        Err(_) => denied += 1,
                                    }
                                }
                            }
                            Err(e) if full && path == start => {
                                return Ok(Some(format!("目录离线或无权访问 · {e}")))
                            }
                            Err(_) => denied += 1,
                        }
                    }
                }
                Err(e) if full && path == start => {
                    return Ok(Some(format!("目录离线或无权访问 · {e}")))
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => denied += 1,
                _ => {}
            }
            if batch.len() >= 256 || checkpoint.elapsed() > Duration::from_millis(100) {
                if !write_batch(&mut db, root, &pass, &mut batch)? {
                    return Ok(None);
                }
                checkpoint = Instant::now();
            }
        }
        if !write_batch(&mut db, root, &pass, &mut batch)? {
            return Ok(None);
        }
        let key = path_key(start);
        let separator = if cfg!(target_os = "macos") { '/' } else { '\\' };
        let prefix = format!("{}{separator}", key.trim_end_matches(separator));
        // A partial scan only expires rows under the changed path. A token change cancels stale work.
        db.execute("DELETE FROM files WHERE root=?1 AND pass<>?2 AND (?3 OR key=?4 OR substr(key,1,length(?5))=?5)
            AND EXISTS(SELECT 1 FROM roots WHERE path=?1 AND token=?6)",params![root.path,pass,full,key,prefix,root.token]).map_err(message)?;
        Ok(Some(if denied > 0 {
            format!("部分目录无权访问 · {denied} 项")
        } else {
            "已就绪".into()
        }))
    }
}
fn write_batch(
    db: &mut Connection,
    root: &Root,
    pass: &str,
    batch: &mut Vec<(PathBuf, bool)>,
) -> Result<bool> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(message)?;
    let active: Option<i32> = tx
        .query_row(
            "SELECT 1 FROM roots WHERE path=?1 AND token=?2",
            params![root.path, root.token],
            |r| r.get(0),
        )
        .optional()
        .map_err(message)?;
    if active.is_none() {
        return Ok(false);
    }
    {
        let mut stmt = tx.prepare_cached("INSERT INTO files(root,key,path,name,folder,pass) VALUES(?1,?2,?3,?4,?5,?6)
            ON CONFLICT(root,key) DO UPDATE SET path=excluded.path,name=excluded.name,folder=excluded.folder,pass=excluded.pass").map_err(message)?;
        for (path, folder) in batch.drain(..) {
            let title = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .to_lowercase();
            stmt.execute(params![
                root.path,
                path_key(&path),
                display_path(&path),
                title,
                folder,
                pass
            ])
            .map_err(message)?;
        }
    }
    tx.commit().map_err(message)?;
    Ok(true)
}
#[cfg(windows)]
fn reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}
#[cfg(windows)]
pub(super) fn is_local(path: &str) -> bool {
    use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetDriveTypeW};
    let Some(drive) = path.get(..3).filter(|s| s.as_bytes()[1..] == *b":\\") else {
        return false;
    };
    let wide: Vec<_> = drive.encode_utf16().chain(Some(0)).collect();
    matches!(
        unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) },
        2 | 3 | 5 | 6
    )
}
#[cfg(not(windows))]
fn is_local(path: &str) -> bool {
    Path::new(path).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indexing_a_parent_ignores_changes_inside_the_search_database_directory() {
        let parent = tempfile::tempdir().unwrap();
        let data = parent.path().join("shelf-data");
        fs::create_dir(&data).unwrap();
        let (tx, rx) = mpsc::channel();
        let index = Index::open(&data, move || {
            let _ = tx.send(());
        })
        .unwrap();
        index
            .configure("add", &display_path(parent.path()))
            .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for n in 0..10 {
            fs::write(data.join(format!("private-{n}.txt")), b"x").unwrap();
            assert!(index.files("private-").unwrap().is_empty());
        }
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        fs::write(parent.path().join("public-note.txt"), b"x").unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(index.files("public-note").unwrap().len(), 1);
    }
    #[test]
    fn an_overflow_reconciles_missing_entries() {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("补回文件.txt"), b"a").unwrap();
        let index = Index::open(data.path(), || {}).unwrap();
        index
            .configure("add", &display_path(folder.path()))
            .unwrap();
        let wait = |check: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(8);
            while !check() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(25));
            }
        };
        wait(&|| index.roots().unwrap().iter().any(|r| r.status == "已就绪"));
        index
            .db()
            .unwrap()
            .execute("DELETE FROM files WHERE name='补回文件.txt'", [])
            .unwrap();
        assert!(index.files("补回文件").unwrap().is_empty());
        let overflow = Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan);
        index.changes.send(Change::Disk(Ok(overflow))).unwrap();
        wait(&|| index.files("补回文件").unwrap().len() == 1);
    }
}
