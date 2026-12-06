use super::*;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Default, Clone)]
struct Memory {
    objects: Arc<Mutex<HashMap<(String, String), Vec<u8>>>>,
    offline: Arc<AtomicBool>,
    fail_post: Arc<AtomicBool>,
}
impl Cloud for Memory {
    fn list(&self) -> Result<Vec<(String, i64)>> {
        if self.offline.load(Ordering::Relaxed) {
            return Err("offline".into());
        }
        Ok(self
            .objects
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.0 == "entries")
            .map(|k| (k.1.clone(), store::now()))
            .collect())
    }
    fn get(&self, part: &str, id: &str) -> Result<Box<dyn Read>> {
        let bytes = self
            .objects
            .lock()
            .unwrap()
            .get(&(part.into(), id.into()))
            .cloned()
            .ok_or("missing")?;
        Ok(Box::new(Cursor::new(bytes)))
    }
    fn put(&self, part: &str, id: &str, path: &Path, progress: Progress) -> Result<()> {
        if part == "entries" && self.fail_post.load(Ordering::Relaxed) {
            return Err("failed".into());
        }
        let mut objects = self.objects.lock().unwrap();
        let key = (part.into(), id.into());
        if let Some(previous) = objects.get(&key) {
            return kodo::verify_existing(File::open(path).unwrap(), previous.as_slice());
        }
        objects.insert(key, fs::read(path).unwrap());
        progress(1.0);
        Ok(())
    }
    fn delete(&self, part: &str, id: &str) -> Result<()> {
        self.objects
            .lock()
            .unwrap()
            .remove(&(part.into(), id.into()));
        Ok(())
    }
}
fn nop() -> Progress {
    Arc::new(|_| {})
}
#[test]
fn bounds_and_explicit_drop() {
    assert!(check_size(104857600).is_ok());
    assert!(check_size(104857601).is_err());
    for id in [
        "../outside",
        "",
        "entries/1",
        "public/data",
        "00000000000000000000000000000000",
    ] {
        assert!(!valid_id(id))
    }
    let z: DropZone =
        serde_json::from_str(r#"{"left":30,"right":80,"top":20,"bottom":130}"#).unwrap();
    assert!(z.contains(30., 20.));
    assert!(!z.contains(80., 20.));
    assert!(!z.contains(29., 40.));
    let dir = tempfile::tempdir().unwrap();
    let large = dir.path().join("large.bin");
    File::create(&large).unwrap().set_len(MAX_FILE + 1).unwrap();
    let a = Space::open(
        dir.path().into(),
        age::pq::Identity::generate(),
        Box::new(Memory::default()),
    )
    .unwrap();
    assert_eq!(
        a.prepare(Input::File(large, String::new()), None)
            .unwrap_err(),
        TOO_BIG
    );
    assert!(a.snapshot().unwrap().tasks.is_empty());
}
#[test]
fn independent_entries_retry_and_restart() -> Result<()> {
    let root = tempfile::tempdir().unwrap();
    let key = age::pq::Identity::generate();
    let cloud = Memory::default();
    let open =
        |name: &str| Space::open(root.path().join(name), key.clone(), Box::new(cloud.clone()));
    let a = open("a")?;
    let b = open("b")?;
    let id = a.prepare(
        Input::Text("机密笔记\n下一行".into(), String::new()),
        Some("自定义标题".into()),
    )?;
    let other = b.prepare(
        Input::VirtualFile(vec![1, 2, 3], "资料.zip".into(), "本地路径".into()),
        None,
    )?;
    cloud.fail_post.store(true, Ordering::Relaxed);
    assert!(a.execute(&id, nop()).is_err());
    assert!(cloud.list()?.is_empty());
    assert!(a.snapshot()?.tasks[0].error.is_some());
    drop(a);
    cloud.fail_post.store(false, Ordering::Relaxed);
    let a = open("a")?;
    a.retry(&id)?;
    assert!(a.retry(&id).is_err());
    std::thread::scope(|s| {
        let first = s.spawn(|| a.execute(&id, nop()));
        let second = s.spawn(|| b.execute(&other, nop()));
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
    });
    a.refresh()?;
    b.refresh()?;
    assert_eq!(b.snapshot()?.items.len(), 2);
    assert_eq!(a.snapshot()?.items.len(), 2);
    for blob in cloud.objects.lock().unwrap().values() {
        let ciphertext = String::from_utf8_lossy(blob);
        assert!(
            !ciphertext.contains("自定义标题")
                && !ciphertext.contains("机密笔记")
                && !ciphertext.contains("资料.zip")
        );
    }
    let local = b.download(&b.entry(&id)?, root.path(), |_| {})?;
    assert_eq!(
        fs::read_to_string(local.path()).unwrap(),
        "机密笔记\n下一行"
    );
    let localfile = a.download(&a.entry(&other)?, root.path(), |_| {})?;
    assert_eq!(fs::read(localfile.path()).unwrap(), [1, 2, 3]);
    let bad = Space::open(
        root.path().join("x"),
        age::pq::Identity::generate(),
        Box::new(cloud.clone()),
    )?;
    assert!(bad.refresh().is_err());
    assert!(bad.snapshot()?.items.is_empty());
    cloud.offline.store(true, Ordering::Relaxed);
    assert!(b.refresh().is_err());
    assert_eq!(b.snapshot()?.items.len(), 2);
    cloud.offline.store(false, Ordering::Relaxed);
    let blob = cloud
        .objects
        .lock()
        .unwrap()
        .get_mut(&("data".into(), id.clone()))
        .unwrap()
        .pop();
    assert!(blob.is_some());
    assert!(b.download(&b.entry(&id)?, root.path(), |_| {}).is_err());
    b.schedule_remove(&id)?;
    b.execute(&id, nop())?;
    a.refresh()?;
    assert_eq!(a.snapshot()?.items.len(), 1);
    assert_eq!(
        fs::read_to_string(local.path()).unwrap(),
        "机密笔记\n下一行"
    );
    assert!(b.schedule_remove("../outside").is_err());
    let interrupted = a.prepare(Input::Text("未完成".into(), String::new()), None)?;
    drop(a);
    let a = open("a")?;
    assert!(a.snapshot()?.tasks[0].error.is_some());
    a.retry(&interrupted)?;
    a.execute(&interrupted, nop())?;
    Ok(())
}

#[test]
#[ignore = "uses private Kodo configuration, random test prefix only"]
fn live_kodo_roundtrip() -> Result<()> {
    live_test(false)
}
#[test]
#[ignore = "100 MiB private Kodo upload and verified download under a fresh test prefix"]
fn live_kodo_limit() -> Result<()> {
    live_test(true)
}
fn live_test(large: bool) -> Result<()> {
    let config = std::env::var_os("BM_CUT_SHARED_TEST_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/shared-space.local.json")
        });
    let dir = tempfile::tempdir().unwrap();
    let run = Uuid::new_v4();
    let make = || -> Result<_> {
        let (mut cloud, key) = kodo::Kodo::open(&config)?;
        cloud.isolate(run);
        Ok((cloud, key))
    };
    let (cloud, key) = make()?;
    let a = Space::open(dir.path().join("a"), key, Box::new(cloud))?;
    let (cloud, key) = make()?;
    let b = Space::open(dir.path().join("b"), key, Box::new(cloud))?;
    let (check, _) = make()?;
    let input = if large {
        let file = dir.path().join("100MB.bin");
        File::create(&file).unwrap().set_len(MAX_FILE).unwrap();
        Input::File(file, String::new())
    } else {
        Input::Text("共享空间联调 123\n第二行".into(), String::new())
    };
    let id = a.prepare(input, Some("双端测试".into()))?;
    let result = (|| -> Result<()> {
        check.list().map_err(|e| format!("list: {e}"))?;
        a.execute(&id, nop()).map_err(|e| format!("publish: {e}"))?;
        for part in ["entries", "data"] {
            check
                .check_retention(part, &id)
                .map_err(|e| format!("stat: {e}"))?;
        }
        b.refresh().map_err(|e| format!("refresh: {e}"))?;
        let meta = b.entry(&id)?;
        let f = b
            .download(&meta, dir.path(), |_| {})
            .map_err(|e| format!("download: {e}"))?;
        if large {
            if f.as_file().metadata().unwrap().len() != MAX_FILE {
                return Err("文件大小不一致".into());
            }
        } else if fs::read_to_string(f.path()).unwrap() != "共享空间联调 123\n第二行" {
            return Err("内容不一致".into());
        }
        b.schedule_remove(&id)?;
        b.execute(&id, nop())?;
        a.refresh()?;
        if !a.snapshot()?.items.is_empty() {
            return Err("移除未同步".into());
        }
        Ok(())
    })();
    let mut ok = true;
    for part in ["entries", "data"] {
        if check.delete(part, &id).is_err() {
            ok = false;
        }
    }
    if !ok {
        eprintln!("检查测试对象清理 {run}/{id}")
    }
    result?;
    if !ok || !check.list()?.is_empty() {
        return Err("测试清理未完成".into());
    }
    Ok(())
}

#[test]
fn folder_roundtrip_and_retry() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("项目");
    for sub in ["设计/空目录", "资料"] {
        fs::create_dir_all(root.join(sub)).unwrap();
    }
    for (name, value) in [
        ("设计/说明.txt", "设计稿"),
        ("资料/说明.txt", "原文"),
        ("空文件", ""),
        (".DS_Store", "ignore"),
    ] {
        fs::write(root.join(name), value).unwrap();
    }
    let key = age::pq::Identity::generate();
    let cloud = Memory::default();
    let open =
        |name: &str| Space::open(dir.path().join(name), key.clone(), Box::new(cloud.clone()));
    let a = open("a")?;
    let b = open("b")?;
    let id = a.prepare(Input::File(root.clone(), String::new()), None)?;
    fs::write(root.join("设计/说明.txt"), "后续修改").unwrap();
    cloud.fail_post.store(true, Ordering::Relaxed);
    assert!(a.execute(&id, nop()).is_err());
    b.refresh()?;
    assert!(b.snapshot()?.items.is_empty());
    drop(a);
    let a = open("a")?;
    cloud.fail_post.store(false, Ordering::Relaxed);
    a.retry(&id)?;
    a.execute(&id, nop())?;
    b.refresh()?;
    assert_eq!(b.snapshot()?.items.len(), 1);
    let meta = b.entry(&id)?;
    assert_eq!(meta.kind, "folder");
    assert_eq!(meta.members.len(), 6);
    assert_eq!(meta.size, 15);
    for blob in cloud.objects.lock().unwrap().values() {
        assert!(!String::from_utf8_lossy(blob).contains("说明.txt"));
    }
    let saved = b.save_folder(&meta, None, &b.dir, |_| {})?;
    assert!(saved.join("设计/空目录").is_dir());
    assert_eq!(
        fs::read_to_string(saved.join("设计/说明.txt")).unwrap(),
        "设计稿"
    );
    assert_eq!(
        fs::read_to_string(saved.join("资料/说明.txt")).unwrap(),
        "原文"
    );
    assert_eq!(fs::metadata(saved.join("空文件")).unwrap().len(), 0);
    assert!(b.save_folder(&meta, None, &b.dir, |_| {}).is_err());
    let index = |path: &str| meta.members.iter().position(|m| m.path == path).unwrap();
    let sub = b.save_folder(&meta, Some(index("设计")), &b.dir, |_| {})?;
    assert!(sub.join("空目录").is_dir());
    let file = meta.member_file(index("资料/说明.txt"))?;
    assert_eq!(
        fs::read_to_string(b.download(&file, &b.dir, |_| {})?.path()).unwrap(),
        "原文"
    );
    let mut invalid = meta.clone();
    for bad in [
        "../escape",
        "/outside",
        "C:/test",
        "..\\evil",
        "NUL",
        "a/../b",
        "./file",
        "no-parent/test",
    ] {
        invalid.members[0].path = bad.into();
        assert!(!invalid.valid(&id), "{bad}");
    }
    cloud
        .objects
        .lock()
        .unwrap()
        .get_mut(&("data".into(), file.id))
        .unwrap()
        .pop();
    assert!(b.save_folder(&meta, None, &a.dir, |_| {}).is_err());
    assert!(!a.dir.join("项目").exists());
    b.schedule_remove(&id)?;
    b.execute(&id, nop())?;
    a.refresh()?;
    assert!(a.snapshot()?.items.is_empty());
    assert!(cloud.objects.lock().unwrap().is_empty());
    assert!(saved.is_dir());
    Ok(())
}

#[test]
fn empty_folder_and_invalid_children() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let a = Space::open(
        dir.path().join("client"),
        age::pq::Identity::generate(),
        Box::new(Memory::default()),
    )?;
    let root = dir.path().join("empty");
    fs::create_dir(&root).unwrap();
    let prepare = || a.prepare(Input::File(root.clone(), String::new()), None);
    let id = prepare()?;
    a.execute(&id, nop())?;
    assert!(a
        .save_folder(&a.entry(&id)?, None, &a.dir, |_| {})?
        .is_dir());
    let big = root.join("large");
    File::create(&big).unwrap().set_len(MAX_FILE + 1).unwrap();
    assert!(prepare().unwrap_err().contains(TOO_BIG));
    fs::remove_file(big).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), root.join("cycle")).unwrap();
        assert!(prepare().is_err());
    }
    assert!(a.snapshot()?.tasks.is_empty());
    Ok(())
}

#[test]
fn retries_require_identical_ciphertext() {
    let data = vec![7u8; 70000];
    assert!(kodo::verify_existing(&data[..], &data[..]).is_ok());
    assert!(kodo::verify_existing(&data[..], &data[..69999]).is_err());
    assert!(kodo::verify_existing(&data[..69999], &data[..]).is_err());
    let mut changed = data.clone();
    changed[68000] = 0;
    assert!(kodo::verify_existing(&data[..], &changed[..]).is_err());
}

#[test]
#[ignore = "uses private Kodo configuration, random test prefix only"]
fn live_folder_roundtrip() -> Result<()> {
    let config = std::env::var_os("BM_CUT_SHARED_TEST_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/shared-space.local.json")
        });
    let dir = tempfile::tempdir().unwrap();
    let run = Uuid::new_v4();
    let make = || -> Result<_> {
        let (mut cloud, key) = kodo::Kodo::open(&config)?;
        cloud.isolate(run);
        Ok((cloud, key))
    };
    let (cloud, key) = make()?;
    let a = Space::open(dir.path().join("sender"), key, Box::new(cloud))?;
    let (cloud, key) = make()?;
    let b = Space::open(dir.path().join("receiver"), key, Box::new(cloud))?;
    let (check, _) = make()?;
    let root = dir.path().join("示例目录");
    fs::create_dir_all(root.join("子目录/空目录")).unwrap();
    fs::write(root.join("示例.txt"), b"root").unwrap();
    fs::write(root.join("子目录/示例.txt"), b"nested").unwrap();
    let id = a.prepare(Input::File(root, String::new()), None)?;
    let index = a.read_meta(&id, File::open(a.path("entries", &id)).unwrap())?;
    let result = (|| -> Result<()> {
        a.execute(&id, nop()).map_err(|e| format!("publish: {e}"))?;
        b.refresh().map_err(|e| format!("sync: {e}"))?;
        let meta = b.entry(&id)?;
        let saved = b
            .save_folder(&meta, None, &b.dir, |_| {})
            .map_err(|e| format!("download: {e}"))?;
        if !saved.join("子目录/空目录").is_dir()
            || fs::read(saved.join("示例.txt")).map_err(io_err)? != b"root"
            || fs::read(saved.join("子目录/示例.txt")).map_err(io_err)? != b"nested"
        {
            return Err("下载目录结构或内容不一致".into());
        }
        b.schedule_remove(&id)?;
        b.execute(&id, nop())?;
        a.refresh()?;
        if !a.snapshot()?.items.is_empty() {
            return Err("移除未同步".into());
        }
        Ok(())
    })();
    let mut clean = check.delete("entries", &id).is_ok();
    for (i, m) in index.members.iter().enumerate() {
        if m.sha256.is_some() {
            clean &= check.delete("data", &index.part_id(i)).is_ok();
        }
    }
    if !clean || !check.list()?.is_empty() {
        return Err(format!("测试清理未完成 {run}/{id}"));
    }
    result
}
