use super::{Cloud, Progress, Result, MAX_FILE, PREFIX};
use base64::{engine::general_purpose::URL_SAFE, Engine};
use qiniu_credential::{Credential, HeaderMap, Method, Uri};
use qiniu_upload_token::{prelude::*, UploadPolicy};
use reqwest::blocking::{multipart, Client, Response};
use ring::hmac;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(super) struct Config {
    qiniu_access_key: String,
    qiniu_secret_key: String,
    qiniu_bucket: String,
    qiniu_domain: String,
    qiniu_zone: String,
    qiniu_upload_host: String,
    space_identity: String,
}
pub(super) struct Kodo {
    credential: Credential,
    bucket: String,
    domain: String,
    upload: String,
    client: Client,
    prefix: String,
}
const BAD_CONFIG: &str = "共享空间配置不完整，请使用正确的私用安装包";
const FORM: &str = "application/x-www-form-urlencoded";

fn endpoint(value: &str) -> Result<String> {
    let url = url::Url::parse(value.trim()).map_err(|_| BAD_CONFIG)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(BAD_CONFIG.into());
    }
    Ok(url.to_string().trim_end_matches('/').into())
}
impl Kodo {
    pub(super) fn open(path: &Path) -> Result<(Self, age::pq::Identity)> {
        let raw = fs::read(path).map_err(|_| {
            if cfg!(target_os = "macos") {
                "未配置共享空间，请导入原设备的配置文件"
            } else {
                "未配置共享空间，请安装私用版"
            }
        })?;
        let cfg: Config = serde_json::from_slice(&raw).map_err(|_| BAD_CONFIG)?;
        if cfg.qiniu_access_key.is_empty()
            || cfg.qiniu_secret_key.is_empty()
            || cfg.qiniu_bucket.is_empty()
            || !cfg
                .qiniu_bucket
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || cfg.qiniu_zone != "z2"
        {
            return Err(BAD_CONFIG.into());
        }
        let identity = cfg.space_identity.parse().map_err(|_| BAD_CONFIG)?;
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(45))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "无法启动共享空间网络服务")?;
        Ok((
            Self {
                credential: Credential::new(cfg.qiniu_access_key, cfg.qiniu_secret_key),
                bucket: cfg.qiniu_bucket,
                domain: endpoint(&cfg.qiniu_domain)?,
                upload: endpoint(&cfg.qiniu_upload_host)?,
                client,
                prefix: PREFIX.into(),
            },
            identity,
        ))
    }
    // Test clients can only address a private run-specific namespace, never the main list.
    #[cfg(any(test, debug_assertions))]
    pub(super) fn isolate(&mut self, run: uuid::Uuid) {
        self.prefix = format!("{PREFIX}checks/{run}/");
    }
    fn manage(&self, method: Method, url: &str) -> Result<Response> {
        let uri: Uri = url.parse().map_err(|_| BAD_CONFIG)?;
        let date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let mut headers = HeaderMap::new();
        headers.insert("content-type", FORM.parse().unwrap());
        headers.insert("x-qiniu-date", date.parse().unwrap());
        let auth = self
            .credential
            .authorization_v2_for_request(&method, &uri, &headers, b"");
        retry_read(|| {
            let req = if method == Method::POST {
                self.client.post(url).body("")
            } else {
                self.client.get(url)
            };
            req.header("Content-Type", FORM)
                .header("X-Qiniu-Date", &date)
                .header("Authorization", &auth)
                .send()
        })
    }
    fn key(&self, part: &str, id: &str) -> Result<String> {
        if !matches!(part, "entries" | "data") || !super::valid_id(id) {
            return Err("共享条目标识无效".into());
        }
        Ok(format!("{}{part}/{id}", self.prefix))
    }
    // Kodo's z2 S3 endpoint accepts signed path-style reads. Only sign keys from
    // key(), whose components are restricted to URL-safe ASCII.
    fn origin_read(&self, key: &str, timeout: Duration) -> reqwest::Result<Response> {
        const HOST: &str = "s3.cn-south-1.qiniucs.com";
        const HEADERS: &str = "host;x-amz-content-sha256;x-amz-date";
        let now = chrono::Utc::now();
        let date = now.format("%Y%m%d").to_string();
        let timestamp = now.format("%Y%m%dT%H%M%SZ");
        let path = format!("/{}/{key}", self.bucket);
        let payload = format!("{:x}", Sha256::digest([]));
        let canonical = format!(
            "GET\n{path}\n\nhost:{HOST}\nx-amz-content-sha256:{payload}\nx-amz-date:{timestamp}\n\n{HEADERS}\n{payload}"
        );
        let scope = format!("{date}/cn-south-1/s3/aws4_request");
        let message = format!(
            "AWS4-HMAC-SHA256\n{timestamp}\n{scope}\n{:x}",
            Sha256::digest(canonical)
        );
        let secret = format!("AWS4{}", self.credential.secret_key().as_str());
        let mut signing_key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
        for component in [date.as_str(), "cn-south-1", "s3", "aws4_request"] {
            let tag = hmac::sign(&signing_key, component.as_bytes());
            signing_key = hmac::Key::new(hmac::HMAC_SHA256, tag.as_ref());
        }
        let tag = hmac::sign(&signing_key, message.as_bytes());
        let signature: String = tag.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let access = self.credential.access_key().as_str();
        let auth = format!("AWS4-HMAC-SHA256 Credential={access}/{scope}, SignedHeaders={HEADERS}, Signature={signature}");
        self.client
            .get(format!("https://{HOST}{path}"))
            .header("x-amz-date", timestamp.to_string())
            .header("x-amz-content-sha256", payload)
            .header("Authorization", auth)
            .timeout(timeout)
            .send()
    }

    fn encoded(&self, part: &str, id: &str) -> Result<String> {
        Ok(URL_SAFE.encode(format!("{}:{}", self.bucket, self.key(part, id)?)))
    }
    #[cfg(test)]
    pub(super) fn check_retention(&self, part: &str, id: &str) -> Result<()> {
        let result = success(self.manage(
            Method::GET,
            &format!("https://rs.qiniuapi.com/stat/{}", self.encoded(part, id)?),
        )?)?;
        let info: serde_json::Value =
            serde_json::from_reader(result).map_err(|_| "读取生命周期失败")?;
        if info["expiration"].as_i64().unwrap_or(0) > 0
            || info["expirationTime"].as_i64().unwrap_or(0) > 0
        {
            return Err("测试条目存在过期时间".into());
        }
        Ok(())
    }
}
fn net_error(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "连接超时，请稍后重试"
    } else {
        "无法连接共享空间，请检查网络"
    }
    .into()
}
// Reads and removal of the same immutable key are idempotent. Never log signed URLs.
fn retry_read(send: impl Fn() -> reqwest::Result<Response>) -> Result<Response> {
    for delay in [300, 900] {
        match send() {
            Ok(r) if !r.status().is_server_error() => return Ok(r),
            Err(e) if e.is_timeout() || e.is_builder() => return Err(net_error(e)),
            _ => std::thread::sleep(Duration::from_millis(delay)),
        }
    }
    send().map_err(net_error)
}
pub(super) fn verify_existing(mut local: impl Read, mut remote: impl Read) -> Result<()> {
    let mut buf = vec![0; 65536];
    let mut other = vec![0; 65536];
    loop {
        let n = local.read(&mut buf).map_err(super::io_err)?;
        if n == 0 {
            return if matches!(remote.read(&mut other[..1]), Ok(0)) {
                Ok(())
            } else {
                Err(super::INVALID.into())
            };
        }
        remote
            .read_exact(&mut other[..n])
            .map_err(|_| super::INVALID)?;
        if buf[..n] != other[..n] {
            return Err(super::INVALID.into());
        }
    }
}
fn success(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(match status.as_u16() {
        401 | 403 => "共享空间授权失败，请检查私用配置和系统时间".into(),
        404 | 612 => "共享内容已被移除或暂时不可用".into(),
        413 => "文件超出上传限制".into(),
        code => format!("共享服务暂时不可用（{code}）"),
    })
}
#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    marker: Option<String>,
    #[serde(default)]
    items: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    key: String,
    #[serde(rename = "putTime")]
    time: i64,
}
struct Metered {
    file: File,
    read: u64,
    total: u64,
    callback: Progress,
    prev: u64,
}
impl Read for Metered {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buf)?;
        self.read += count as u64;
        let percent = self.read * 100 / self.total.max(1);
        if self.prev != percent {
            (self.callback)(self.read as f64 / self.total.max(1) as f64);
            self.prev = percent;
        }
        Ok(count)
    }
}
impl Cloud for Kodo {
    fn list(&self) -> Result<Vec<(String, i64)>> {
        let prefix = format!("{}entries/", self.prefix);
        let mut marker = String::new();
        let mut result = vec![];
        let mut seen = std::collections::HashSet::new();
        loop {
            let mut url = url::Url::parse("https://rsf.qiniuapi.com/list").unwrap();
            url.query_pairs_mut()
                .append_pair("bucket", &self.bucket)
                .append_pair("prefix", &prefix)
                .append_pair("limit", "1000")
                .append_pair("marker", &marker);
            let response = success(self.manage(Method::GET, url.as_str())?)?;
            let page: Page = serde_json::from_reader(response.take(4 * 1024 * 1024))
                .map_err(|_| "共享列表响应不完整")?;
            for entry in page.items {
                if let Some(id) = entry
                    .key
                    .strip_prefix(&prefix)
                    .filter(|id| super::valid_id(id))
                {
                    result.push((id.to_string(), entry.time / 10_000));
                }
            }
            marker = page.marker.unwrap_or_default();
            if marker.is_empty() {
                break;
            }
            if !seen.insert(marker.clone()) {
                return Err("共享列表分页异常".into());
            }
        }
        result.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        Ok(result)
    }
    fn put(&self, part: &str, id: &str, path: &Path, callback: Progress) -> Result<()> {
        let key = self.key(part, id)?;
        let file = File::open(path).map_err(|_| "本机上传副本不存在")?;
        let total = file.metadata().map_err(|_| "无法读取上传副本")?.len();
        if total > MAX_FILE + 1024 * 1024 {
            return Err("加密文件超出限制".into());
        }
        let token = UploadPolicy::new_for_object(
            self.bucket.clone(),
            key.clone(),
            Duration::from_secs(3600),
        )
        .insert_only()
        .file_size_limitation(..=total)
        .build_token(self.credential.clone(), Default::default())
        .to_token_string(Default::default())
        .map_err(|_| BAD_CONFIG)?
        .into_owned();
        let data = Metered {
            file,
            total,
            read: 0,
            callback,
            prev: 0,
        };
        let form = multipart::Form::new()
            .text("token", token)
            .text("key", key.clone())
            .part(
                "file",
                multipart::Part::reader_with_length(data, total).file_name("object.bin"),
            );
        let response = self
            .client
            .post(&self.upload)
            .timeout(Duration::from_secs(900))
            .multipart(form)
            .send()
            .map_err(net_error)?;
        // Insert-only uploads may have succeeded before a lost response or a
        // later part failed. Never treat a duplicate key alone as success.
        if response.status().as_u16() == 614 {
            return verify_existing(
                File::open(path).map_err(super::io_err)?,
                self.get(part, id)?,
            );
        }
        let response = success(response)?;
        let receipt: serde_json::Value =
            serde_json::from_reader(response.take(8192)).map_err(|_| "未收到上传回执")?;
        if receipt["key"].as_str() != Some(key.as_str()) {
            return Err("上传回执不匹配".into());
        }
        Ok(())
    }
    fn get(&self, part: &str, id: &str) -> Result<Box<dyn Read>> {
        let key = self.key(part, id)?;
        let uri: Uri = format!("{}/{}", self.domain, key)
            .parse()
            .map_err(|_| BAD_CONFIG)?;
        let signed = self
            .credential
            .sign_download_url(uri, Duration::from_secs(1200));
        let timeout = Duration::from_secs(if part == "entries" { 30 } else { 900 });
        let result =
            retry_read(
                || match self.client.get(signed.to_string()).timeout(timeout).send() {
                    Err(error) if error.is_connect() => self.origin_read(&key, timeout),
                    other => other,
                },
            )?;
        Ok(Box::new(success(result)?))
    }
    fn delete(&self, part: &str, id: &str) -> Result<()> {
        let url = format!("https://rs.qiniuapi.com/delete/{}", self.encoded(part, id)?);
        let result = self.manage(Method::POST, &url)?;
        if result.status().as_u16() != 612 {
            success(result)?;
        }
        Ok(())
    }
}
