use super::*;

// A folder is published as one encrypted index after all parts are uploaded.
// Older clients ignore its non-UUID catalog key. Only relative names go in the index.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Member {
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>, // None denotes a directory, including empty ones.
}

fn portable(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with([' ', '.'])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        })
}

fn node(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path).map_err(io_err)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err("请先移除文件夹中的链接或挂载点".into());
        }
    }
    if !m.is_dir() && !m.is_file() {
        return Err("文件夹中包含链接或特殊文件，请移除后重试".into());
    }
    Ok(m)
}

impl SharedEntry {
    pub(super) fn valid_folder(&self) -> bool {
        if !portable(&self.name) || self.members.len() > 10000 {
            return false;
        }
        let mut seen = HashSet::new();
        let mut dirs = HashSet::from([""]);
        let mut total = 0;
        for m in &self.members {
            let (parent, name) = m.path.rsplit_once('/').unwrap_or(("", &m.path));
            if m.path.starts_with('/')
                || !dirs.contains(parent)
                || !portable(name)
                || !seen.insert(m.path.to_lowercase())
            {
                return false;
            }
            match &m.sha256 {
                None if m.size == 0 => {
                    dirs.insert(&m.path);
                }
                Some(hash)
                    if hash.len() == 64
                        && hash.bytes().all(|c| c.is_ascii_hexdigit())
                        && m.size <= MAX_FILE =>
                {
                    total += m.size
                }
                _ => return false,
            }
        }
        total == self.size
    }
    // Derive keys locally so an index cannot refer to another entry's data.
    pub(super) fn part_id(&self, i: usize) -> String {
        let hash = Sha256::digest(format!("{}/{i}", self.id));
        Uuid::from_bytes(hash[..16].try_into().unwrap()).to_string()
    }
    pub(super) fn member_file(&self, i: usize) -> Result<Self> {
        let m = self.members.get(i).ok_or(INVALID)?;
        let name = m.path.rsplit('/').next().ok_or(INVALID)?.to_string();
        Ok(Self {
            id: self.part_id(i),
            kind: if store::is_image_path(Path::new(&name)) {
                "image"
            } else {
                "file"
            }
            .into(),
            name,
            title: None,
            summary: String::new(),
            thumbnail: None,
            size: m.size,
            sent_at: self.sent_at,
            sha256: m.sha256.clone().ok_or(INVALID)?,
            members: vec![],
        })
    }
}

impl Space {
    pub(super) fn prepare_folder(&self, root: &Path, mut meta: SharedEntry) -> Result<String> {
        node(root)?;
        if self
            .dir
            .canonicalize()
            .map_err(io_err)?
            .starts_with(root.canonicalize().map_err(io_err)?)
        {
            return Err("请选择不包含随手台共享缓存的文件夹".into());
        }
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("请选择具名文件夹")?;
        if !portable(name) || name != meta.name {
            return Err("文件夹名称不适合跨设备保存，请重命名".into());
        }
        meta.kind = "folder".into();
        meta.id = format!("folder-{}", meta.id);
        let parts = tempfile::tempdir_in(&self.dir).map_err(io_err)?;
        let mut dirs = vec![String::new()];
        while let Some(parent) = dirs.pop() {
            for entry in fs::read_dir(root.join(&parent)).map_err(io_err)? {
                let entry = entry.map_err(io_err)?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| "文件名无法识别")?;
                if matches!(name.as_str(), ".DS_Store" | "Thumbs.db") {
                    continue;
                }
                if !portable(&name) {
                    return Err(format!("名称无法跨设备保存：{name}"));
                }
                if meta.members.len() >= 10000 {
                    return Err("文件夹超过 10000 项，请分批发送".into());
                }
                let path = if parent.is_empty() {
                    name
                } else {
                    format!("{parent}/{name}")
                };
                let info = node(&entry.path())?;
                let (size, sha256) = if info.is_dir() {
                    dirs.push(path.clone());
                    (0, None)
                } else {
                    check_size(info.len()).map_err(|e| format!("{path}：{e}"))?;
                    let (tmp, size, hash) =
                        self.encrypt_data(File::open(entry.path()).map_err(io_err)?)?;
                    tmp.persist(parts.path().join(meta.part_id(meta.members.len())))
                        .map_err(|e| io_err(e.error))?;
                    (size, Some(hash))
                };
                meta.size += size;
                meta.members.push(Member { path, size, sha256 });
            }
        }
        if !meta.valid_folder() {
            return Err("文件夹中存在跨设备同名冲突，请重命名后发送".into());
        }
        fs::rename(parts.path(), self.path("parts", &meta.id)).map_err(io_err)?;
        self.queue(meta)
    }
    pub(super) fn upload_folder(&self, meta: &SharedEntry, progress: Progress) -> Result<()> {
        let mut done = 0;
        for (i, m) in meta.members.iter().enumerate() {
            if m.sha256.is_none() {
                continue;
            }
            let id = meta.part_id(i);
            let cb = progress.clone();
            let size = m.size;
            let total = meta.size.max(1);
            self.cloud.put(
                "data",
                &id,
                &self.path("parts", &meta.id).join(&id),
                Arc::new(move |p| cb((done as f64 + p * size as f64) / total as f64)),
            )?;
            done += size;
        }
        progress(1.);
        Ok(())
    }
    pub(super) fn save_folder(
        &self,
        meta: &SharedEntry,
        selected: Option<usize>,
        parent: &Path,
        progress: impl Fn(f64),
    ) -> Result<PathBuf> {
        let (name, prefix) = match selected {
            None => (meta.name.as_str(), String::new()),
            Some(i) => {
                let m = meta
                    .members
                    .get(i)
                    .filter(|m| m.sha256.is_none())
                    .ok_or(INVALID)?;
                (
                    m.path.rsplit('/').next().ok_or(INVALID)?,
                    format!("{}/", m.path),
                )
            }
        };
        let dest = parent.join(name);
        let ensure_available = || -> Result<()> {
            if dest.try_exists().map_err(io_err)? {
                return Err("已有同名文件夹或文件，请选择其他保存位置".into());
            }
            Ok(())
        };
        ensure_available()?;
        let temp = tempfile::tempdir_in(parent).map_err(io_err)?;
        let files: Vec<_> = meta
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| Some((i, m, m.path.strip_prefix(&prefix)?)))
            .collect();
        let total = files.iter().map(|(_, m, _)| m.size).sum::<u64>().max(1);
        let mut done = 0;
        for (i, m, rel) in files {
            let dest = temp.path().join(rel);
            if m.sha256.is_none() {
                fs::create_dir(dest).map_err(io_err)?
            } else {
                let item = meta.member_file(i)?;
                let file = self.download(&item, temp.path(), |p| {
                    progress((done as f64 + p * m.size as f64) / total as f64)
                })?;
                file.persist_noclobber(dest).map_err(|e| io_err(e.error))?;
                done += m.size;
            }
        }
        ensure_available()?;
        fs::rename(temp.path(), &dest).map_err(io_err)?;
        progress(1.);
        Ok(dest)
    }
}
