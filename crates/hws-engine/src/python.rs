//! python3 子进程桥（AKShare 数据源的底座）。
//!
//! 与原 `data-agents.ts:108-150` 行为一致：
//! - `python3 -c <script>`，脚本输出单行 JSON envelope `{success, data|error}`
//! - PYTHONPATH 注入用户 site-packages（pip --user 安装场景）
//! - 超时强杀子进程，不连带主进程

use std::process::Stdio;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::OnceCell;

#[derive(Debug, Deserialize)]
struct Envelope<T> {
    success: bool,
    data: Option<T>,
    error: Option<String>,
}

/// python 用户 site-packages（进程内缓存一次）。
async fn python_user_site() -> Option<String> {
    static CACHE: OnceCell<Option<String>> = OnceCell::const_new();
    CACHE
        .get_or_init(|| async {
            let out = Command::new("python3")
                .args(["-c", "import site; print(site.getusersitepackages())"])
                .output()
                .await
                .ok()?;
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (!s.is_empty()).then_some(s)
        })
        .await
        .clone()
}

/// 运行 python 脚本并解析 JSON envelope。
///
/// 脚本约定：成功 `print(json.dumps({'success': True, 'data': ...}))`，
/// 失败 `print(json.dumps({'success': False, 'error': str(exc)}))`。
pub async fn run_python_json<T: DeserializeOwned>(
    script: &str,
    timeout: Duration,
) -> anyhow::Result<T> {
    let mut cmd = Command::new("python3");
    cmd.args(["-c", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true); // 超时/取消时强杀，不留僵尸

    // AKShare 的数据源全部是国内站点（中证/新浪/东财），走本地代理（Clash 等）
    // 反而慢且不稳定（实测 14s~超时不等）。默认剥离代理变量；
    // 如确需代理，设 HWS_KEEP_PROXY=1 保留。
    if std::env::var("HWS_KEEP_PROXY").is_err() {
        for var in [
            "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY",
            "http_proxy", "https_proxy", "all_proxy",
        ] {
            cmd.env_remove(var);
        }
    }

    if let Some(site) = python_user_site().await {
        let pythonpath = match std::env::var("PYTHONPATH") {
            Ok(existing) if !existing.is_empty() => format!("{site}:{existing}"),
            _ => site,
        };
        cmd.env("PYTHONPATH", pythonpath);
    }

    let mut child = cmd.spawn().map_err(|e| anyhow::anyhow!("启动 python3 失败: {e}"))?;
    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");

    let result = tokio::time::timeout(timeout, async {
        let mut out = String::new();
        let mut err = String::new();
        let (read_out, read_err, status) = tokio::join!(
            stdout.read_to_string(&mut out),
            stderr.read_to_string(&mut err),
            child.wait(),
        );
        read_out?;
        read_err?;
        let status = status?;
        anyhow::Ok((out, err, status))
    })
    .await;

    let (out, err, status) = match result {
        Ok(inner) => inner?,
        Err(_) => {
            anyhow::bail!("python 脚本超时（>{}s），已强杀", timeout.as_secs());
        }
    };

    if !status.success() && out.trim().is_empty() {
        anyhow::bail!(
            "python 退出码 {}: {}",
            status.code().unwrap_or(-1),
            err.trim().lines().last().unwrap_or("无输出")
        );
    }

    let envelope: Envelope<T> = serde_json::from_str(out.trim())
        .map_err(|e| anyhow::anyhow!("python 输出不是有效 JSON envelope: {e}；stderr: {}", err.trim()))?;
    if !envelope.success {
        anyhow::bail!("akshare 调用失败: {}", envelope.error.unwrap_or_default());
    }
    envelope
        .data
        .ok_or_else(|| anyhow::anyhow!("akshare 返回 success 但无 data"))
}

/// 探测 akshare 是否可用，返回版本号。
pub async fn probe_akshare() -> anyhow::Result<String> {
    run_python_json::<String>(
        r#"
import json
try:
    import akshare as ak
    print(json.dumps({'success': True, 'data': ak.__version__}))
except Exception as exc:
    print(json.dumps({'success': False, 'error': str(exc)}))
"#,
        Duration::from_secs(30),
    )
    .await
}
