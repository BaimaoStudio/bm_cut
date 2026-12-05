//! Provision once on the private build machine. Never regenerate an existing space identity.
use age::secrecy::ExposeSecret;
use std::{fs, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../config/shared-space.local.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&config)?)?;
    for name in [
        "QINIU_ACCESS_KEY",
        "QINIU_SECRET_KEY",
        "QINIU_BUCKET",
        "QINIU_DOMAIN",
        "QINIU_ZONE",
        "QINIU_UPLOAD_HOST",
    ] {
        if data[name].as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err(format!("配置缺少 {name}").into());
        }
    }
    if let Some(existing) = data["SPACE_IDENTITY"].as_str().filter(|s| !s.is_empty()) {
        existing
            .parse::<age::pq::Identity>()
            .map_err(|_| "空间密钥格式无效，请恢复备份")?;
        return Ok(());
    }
    let key = age::pq::Identity::generate().to_string();
    data["SPACE_IDENTITY"] = serde_json::Value::String(key.expose_secret().to_owned());
    let mut tmp = tempfile::NamedTempFile::new_in(config.parent().unwrap())?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), &data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(config)?;
    println!("已初始化共享空间，请妥善保管私用配置。");
    Ok(())
}
