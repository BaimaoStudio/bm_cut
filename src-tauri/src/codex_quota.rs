use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    process::{ChildStdin, ChildStdout, Command},
    time::timeout,
};

// Only these fields cross the IPC boundary. Codex owns authentication and credit details.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f64,
    window_duration_mins: Option<u32>,
    resets_at: Option<i64>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Bucket {
    limit_id: Option<String>,
    limit_name: Option<String>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetCredits {
    available_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimits {
    rate_limits: Bucket,
    rate_limits_by_limit_id: Option<BTreeMap<String, Bucket>>,
    rate_limit_reset_credits: Option<ResetCredits>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaSnapshot {
    buckets: BTreeMap<String, Bucket>,
    available_resets: Option<u64>,
    checked_at: i64,
}

fn snapshot(result: Value) -> Result<QuotaSnapshot, String> {
    let limits: RateLimits = serde_json::from_value(result)
        .map_err(|_| "无法识别 Codex 返回的额度格式，请检查 Codex 版本。")?;
    let mut buckets = limits.rate_limits_by_limit_id.unwrap_or_default();
    if buckets.is_empty() {
        let bucket = limits.rate_limits;
        let id = bucket.limit_id.clone().unwrap_or_else(|| "codex".into());
        buckets.insert(id, bucket);
    }
    Ok(QuotaSnapshot {
        buckets,
        available_resets: limits
            .rate_limit_reset_credits
            .map(|credits| credits.available_count),
        checked_at: crate::store::now(),
    })
}

#[cfg(windows)]
fn desktop_cli() -> Option<PathBuf> {
    use windows::{core::HSTRING, ApplicationModel::AppInfo};
    // Explorer-launched applications do not inherit the desktop app's bundled CLI on PATH.
    let app =
        AppInfo::GetFromAppUserModelId(&HSTRING::from("OpenAI.Codex_2p2nqsd0c76g0!App")).ok()?;
    let install = app.Package().ok()?.InstalledPath().ok()?;
    let exe = PathBuf::from(install.to_os_string()).join("app/resources/codex.exe");
    exe.is_file().then_some(exe)
}

fn codex_cli() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    for path in [
        "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
        "/Applications/Codex.app/Contents/Resources/codex",
        "/opt/homebrew/bin/codex",
        "/usr/local/bin/codex",
    ] {
        let exe = PathBuf::from(path);
        if exe.is_file() {
            return Ok(exe);
        }
    }
    #[cfg(windows)]
    if let Some(exe) = desktop_cli() {
        return Ok(exe);
    }
    let binary = if cfg!(windows) { "codex.exe" } else { "codex" };
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(binary))
        .find(|exe| exe.is_file())
        .ok_or_else(|| {
            "未找到本机 Codex。请安装 Codex 桌面版，或将 Codex 可执行文件加入 PATH 后重启随手台。"
                .into()
        })
}

fn rpc_error(error: &Value) -> &'static str {
    let message = error["message"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if message.contains("authentication required")
        || message.contains("unauthorized")
        || message.contains("not logged in")
        || message.contains("sign in")
        || message.contains("401")
    {
        "请在本机 Codex 中登录 ChatGPT 账户，再刷新额度。"
    } else if matches!(error["code"].as_i64(), Some(-32601 | -32602)) {
        "本机 Codex 不支持此额度查询，请更新 Codex 后刷新。"
    } else {
        "Codex 暂时无法读取额度，请检查 Codex 登录状态和网络后刷新。"
    }
}

async fn response<R: AsyncBufRead + Unpin>(lines: &mut Lines<R>, id: u64) -> Result<Value, String> {
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|_| "无法读取本机 Codex 响应。")?
    {
        let mut message: Value =
            serde_json::from_str(&line).map_err(|_| "Codex 返回了无效的协议消息。")?;
        if message.get("method").is_some() || message["id"].as_u64() != Some(id) {
            continue;
        }
        if let Some(error) = message.get("error") {
            return Err(rpc_error(error).into());
        }
        return message
            .get_mut("result")
            .map(Value::take)
            .ok_or_else(|| "Codex 查询结果缺失。".into());
    }
    Err("本机 Codex 连接已结束，请刷新重试。".into())
}

async fn send(stdin: &mut ChildStdin, message: Value) -> Result<(), String> {
    stdin
        .write_all(format!("{message}\n").as_bytes())
        .await
        .map_err(|_| "无法向本机 Codex 发送查询。".into())
}

async fn read_limits(mut stdin: ChildStdin, stdout: ChildStdout) -> Result<QuotaSnapshot, String> {
    let mut lines = BufReader::new(stdout.take(4 * 1024 * 1024)).lines();
    send(&mut stdin, json!({"id":1, "method":"initialize", "params":{
        "clientInfo":{"name":"bm_cut","title":"随手台","version":env!("CARGO_PKG_VERSION")}, "capabilities":{}
    }})).await?;
    response(&mut lines, 1).await?;
    send(&mut stdin, json!({"method":"initialized"})).await?;
    send(&mut stdin, json!({"id":2, "method":"account/rateLimits/read", "params":{"excludeResetCreditDetails":true}})).await?;
    snapshot(response(&mut lines, 2).await?)
}

#[tauri::command]
pub async fn get_codex_quota(window: tauri::WebviewWindow) -> Result<QuotaSnapshot, String> {
    if window.label() != "main" {
        return Err("请从随手台主面板查看额度。".into());
    }
    let mut command = Command::new(codex_cli()?);
    #[cfg(windows)]
    command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
    let mut child = command
        .args(["app-server", "--listen", "stdio://"])
        .current_dir(env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "无法启动本机 Codex，请检查安装后刷新。")?;
    let stdin = child.stdin.take().ok_or("无法连接本机 Codex。")?;
    let stdout = child.stdout.take().ok_or("无法读取本机 Codex。")?;
    let result = timeout(Duration::from_secs(15), read_limits(stdin, stdout)).await;
    // Closing stdio normally stops this dedicated server. Reap it even after a failed or timed-out query.
    if timeout(Duration::from_millis(600), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result.map_err(|_| "本机 Codex 查询超时，请检查网络后刷新。")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_interleaved_protocol_messages_and_a_signed_out_account() {
        tauri::async_runtime::block_on(async {
            let input = concat!(
                "{\"method\":\"account/updated\",\"params\":{}}\n",
                "{\"id\":2,\"method\":\"some/serverRequest\"}\n",
                "{\"id\":1,\"result\":{}}\n",
                "{\"id\":2,\"error\":{\"code\":-32600,\"message\":\"codex account authentication required to read rate limits\"}}\n"
            );
            let mut lines = BufReader::new(input.as_bytes()).lines();
            assert_eq!(response(&mut lines, 1).await.unwrap(), json!({}));
            assert!(response(&mut lines, 2)
                .await
                .unwrap_err()
                .contains("登录 ChatGPT"));
        });
    }

    #[test]
    fn preserves_all_named_windows_and_the_authoritative_credit_count() {
        let week = json!({"usedPercent":36,"windowDurationMins":10080,"resetsAt":1800000000});
        let bucket = json!({"primary":week,"secondary":null});
        let data = snapshot(json!({
            "rateLimits":bucket, "rateLimitsByLimitId":{"codex":bucket,"other":{"primary":null,"secondary":week}},
            "rateLimitResetCredits":{"availableCount":2,"credits":[]}, "accountId":"private"
        })).unwrap();
        assert_eq!(data.buckets.len(), 2);
        assert!(data.buckets["codex"].secondary.is_none());
        assert_eq!(
            data.buckets["other"].secondary.as_ref().unwrap().resets_at,
            Some(1800000000)
        );
        assert_eq!(data.available_resets, Some(2));
        let public = serde_json::to_value(data).unwrap();
        assert!(public.get("accountId").is_none() && public.get("rateLimitResetCredits").is_none());
    }

    #[test]
    fn handles_legacy_buckets_missing_windows_and_known_zero_credits() {
        let single = json!({"rateLimits":{"primary":null,"secondary":{"usedPercent":100}}});
        let data = snapshot(single.clone()).unwrap();
        assert_eq!(data.available_resets, None);
        assert_eq!(
            data.buckets["codex"]
                .secondary
                .as_ref()
                .unwrap()
                .window_duration_mins,
            None
        );
        let mut zero = single;
        zero["rateLimitResetCredits"] = json!({"availableCount":0});
        assert_eq!(snapshot(zero).unwrap().available_resets, Some(0));
        assert!(snapshot(json!({"unexpected":0})).is_err());
    }
}
