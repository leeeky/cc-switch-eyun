use super::{provider::build_provider_from_request, DeepLinkImportRequest};
use crate::{app_config::AppType, services::provider::ProviderService, store::AppState};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{Read, Write},
    time::{Duration, Instant},
};
use zeroize::Zeroize;

const MAX_BOOTSTRAP_BYTES: usize = 16 * 1024;
/// 安装向导的可执行文件名（安装器项目 WindowsInstaller.csproj 的 AssemblyName）
const INSTALLER_EXECUTABLE: &str = "ClaudeInstallWizard.exe";
/// 安装器在 CC Switch 连上管道后立即写入请求，正常情况下远小于这个时间
const PIPE_READ_TIMEOUT: Duration = Duration::from_secs(10);
const PIPE_POLL_INTERVAL: Duration = Duration::from_millis(20);
const PROVIDER_ID: &str = "eyunai-company-managed";
const PROVIDER_NAME: &str = "逸云数智";
const PROVIDER_HOMEPAGE: &str = "https://www.eyunai.net";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompanyBootstrap {
    schema_version: u32,
    task_id: String,
    targets: Vec<CompanyBootstrapTarget>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompanyBootstrapTarget {
    app: String,
    api_key: String,
}

impl Drop for CompanyBootstrapTarget {
    fn drop(&mut self) {
        self.api_key.zeroize();
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompanyBootstrapResponse {
    success: bool,
    activated_targets: Vec<String>,
    failed_target: Option<String>,
    message: String,
}

struct TargetSpec {
    app: AppType,
    app_name: &'static str,
    app_id: &'static str,
    api_format: &'static str,
    endpoint: &'static str,
}

fn target_spec(app: &str) -> Option<TargetSpec> {
    match app {
        "claude" => Some(TargetSpec {
            app: AppType::Claude,
            app_name: "Claude Code",
            app_id: "claude",
            api_format: "anthropic",
            endpoint: "https://api.eyunai.net",
        }),
        "claude-desktop" => Some(TargetSpec {
            app: AppType::ClaudeDesktop,
            app_name: "Claude Desktop",
            app_id: "claude-desktop",
            api_format: "anthropic",
            endpoint: "https://api.eyunai.net",
        }),
        "codex" => Some(TargetSpec {
            app: AppType::Codex,
            app_name: "Codex",
            app_id: "codex",
            api_format: "openai_responses",
            endpoint: "https://api.eyunai.net/v1",
        }),
        _ => None,
    }
}

fn validate_bootstrap(payload: &CompanyBootstrap) -> Result<(), String> {
    if payload.schema_version != 1
        || payload.task_id.len() != 32
        || !payload.task_id.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("配置任务格式无效。".to_string());
    }

    if payload.targets.is_empty() || payload.targets.len() > 3 {
        return Err("配置目标数量无效。".to_string());
    }

    let mut targets = HashSet::with_capacity(payload.targets.len());
    for target in &payload.targets {
        if target_spec(&target.app).is_none()
            || target.api_key.trim().is_empty()
            || target.api_key.len() > 1024
            || target.api_key.chars().any(char::is_control)
            || !targets.insert(target.app.as_str())
        {
            return Err("配置目标或 API Key 无效。".to_string());
        }
    }

    Ok(())
}

fn apply_bootstrap(state: &AppState, payload: CompanyBootstrap) -> CompanyBootstrapResponse {
    if let Err(message) = validate_bootstrap(&payload) {
        return CompanyBootstrapResponse {
            success: false,
            activated_targets: Vec::new(),
            failed_target: None,
            message,
        };
    }

    let mut activated_targets = Vec::with_capacity(payload.targets.len());
    for target in payload.targets {
        let spec = target_spec(&target.app).expect("validated target");
        let mut request = DeepLinkImportRequest {
            version: "v1".to_string(),
            resource: "provider".to_string(),
            app: Some(spec.app_id.to_string()),
            name: Some(PROVIDER_NAME.to_string()),
            enabled: Some(true),
            homepage: Some(PROVIDER_HOMEPAGE.to_string()),
            endpoint: Some(spec.endpoint.to_string()),
            api_key: Some(target.api_key.clone()),
            api_format: Some(spec.api_format.to_string()),
            ..Default::default()
        };

        let built_provider = build_provider_from_request(&spec.app, &request);
        if let Some(api_key) = request.api_key.as_mut() {
            api_key.zeroize();
        }
        let mut provider = match built_provider {
            Ok(provider) => provider,
            Err(_) => return failed_response(activated_targets, spec.app_name),
        };
        provider.id = PROVIDER_ID.to_string();

        let provider_result = match state.db.get_provider_by_id(PROVIDER_ID, &spec.app) {
            Ok(Some(existing))
                if existing.name == PROVIDER_NAME
                    && existing.website_url.as_deref() == Some(PROVIDER_HOMEPAGE)
                    && provider_id_owned_by_company(&existing.id) =>
            {
                ProviderService::update(state, spec.app.clone(), Some(PROVIDER_ID), provider)
            }
            Ok(Some(_)) => return failed_response(activated_targets, spec.app_name),
            Ok(None) => ProviderService::add(state, spec.app.clone(), provider, true),
            Err(_) => return failed_response(activated_targets, spec.app_name),
        };

        if !matches!(provider_result, Ok(true)) {
            return failed_response(activated_targets, spec.app_name);
        }

        match ProviderService::switch(state, spec.app.clone(), PROVIDER_ID) {
            Ok(result) if result.warnings.is_empty() => {}
            _ => return failed_response(activated_targets, spec.app_name),
        }

        match state.db.get_current_provider(&spec.app) {
            Ok(Some(current)) if current == PROVIDER_ID => {}
            _ => return failed_response(activated_targets, spec.app_name),
        }
        activated_targets.push(spec.app_name.to_string());
    }

    CompanyBootstrapResponse {
        success: true,
        activated_targets,
        failed_target: None,
        message: "逸云配置已保存并启用。".to_string(),
    }
}

fn provider_id_owned_by_company(provider_id: &str) -> bool {
    provider_id == PROVIDER_ID
}

fn failed_response(
    activated_targets: Vec<String>,
    failed_target: &str,
) -> CompanyBootstrapResponse {
    CompanyBootstrapResponse {
        success: false,
        activated_targets,
        failed_target: Some(failed_target.to_string()),
        message: format!("{failed_target} 配置未能完成，可重试本次计划。"),
    }
}

#[cfg(windows)]
pub(crate) fn apply_company_bootstrap_pipe(state: &AppState, pipe_name: &str) {
    const PIPE_PREFIX: &str = "eyun-ccswitch-bootstrap-";
    if !pipe_name.starts_with(PIPE_PREFIX)
        || pipe_name.len() != PIPE_PREFIX.len() + 32
        || !pipe_name[PIPE_PREFIX.len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return;
    }

    let pipe_path = format!(r"\\.\pipe\{pipe_name}");
    let mut pipe = match OpenOptions::new().read(true).write(true).open(pipe_path) {
        Ok(pipe) => pipe,
        Err(_) => return,
    };
    if !is_installer_pipe_server(&pipe) {
        return;
    }

    let response = read_bootstrap(&mut pipe)
        .map(|payload| apply_bootstrap(state, payload))
        .unwrap_or_else(|message| CompanyBootstrapResponse {
            success: false,
            activated_targets: Vec::new(),
            failed_target: None,
            message,
        });
    write_response(&mut pipe, &response);
}

/// 管道由逸云安装向导创建（安装器项目 EyunCcSwitchBootstrapClient.cs）。
/// 本进程是管道客户端，所以要校验的是服务端进程，而不是客户端（客户端就是自己）。
///
/// 安装向导没有 Authenticode 签名，这里只能按可执行文件名识别。能以当前用户身份
/// 运行程序的进程本来就能直接改 CC Switch 的配置，这项校验挡的是其它程序误用该参数。
#[cfg(windows)]
fn is_installer_pipe_server(pipe: &std::fs::File) -> bool {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut server_process_id = 0_u32;
    let succeeded =
        unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server_process_id) } != 0;
    if !succeeded || server_process_id == 0 || server_process_id == std::process::id() {
        return false;
    }

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, server_process_id) };
    if process.is_null() {
        return false;
    }
    let mut image = vec![0_u16; 32 * 1024];
    let mut image_len = image.len() as u32;
    let queried = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            image.as_mut_ptr(),
            &mut image_len,
        )
    } != 0;
    unsafe { CloseHandle(process) };
    if !queried {
        return false;
    }

    let image = std::ffi::OsString::from_wide(&image[..image_len as usize]);
    is_installer_executable(std::path::Path::new(&image))
}

fn is_installer_executable(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(INSTALLER_EXECUTABLE))
}

/// 在截止时间前读满 `buffer`。管道是同步句柄，直接 `read` 会在安装器不写数据时
/// 永久阻塞（启动时会卡住 setup，二次启动时会卡住单实例回调），所以先用
/// `PeekNamedPipe` 确认有数据再读。
#[cfg(windows)]
fn read_exact_before(
    pipe: &mut std::fs::File,
    buffer: &mut [u8],
    deadline: Instant,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let mut filled = 0;
    while filled < buffer.len() {
        let mut available = 0_u32;
        let peeked = unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        } != 0;
        if !peeked {
            // 安装器已关闭管道
            return Err(Error::last_os_error());
        }
        if available == 0 {
            if Instant::now() >= deadline {
                return Err(Error::from(ErrorKind::TimedOut));
            }
            std::thread::sleep(PIPE_POLL_INTERVAL);
            continue;
        }

        let end = filled + (buffer.len() - filled).min(available as usize);
        let read = pipe.read(&mut buffer[filled..end])?;
        if read == 0 {
            return Err(Error::from(ErrorKind::UnexpectedEof));
        }
        filled += read;
    }
    Ok(())
}

#[cfg(windows)]
fn read_bootstrap(pipe: &mut std::fs::File) -> Result<CompanyBootstrap, String> {
    let deadline = Instant::now() + PIPE_READ_TIMEOUT;
    let read_error = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::TimedOut {
            "等待安装器配置请求超时。".to_string()
        } else {
            "无法读取安装器配置请求。".to_string()
        }
    };

    let mut length = [0_u8; 4];
    read_exact_before(pipe, &mut length, deadline).map_err(read_error)?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > MAX_BOOTSTRAP_BYTES {
        return Err("安装器配置请求大小无效。".to_string());
    }

    let mut json = vec![0; length];
    if let Err(error) = read_exact_before(pipe, &mut json, deadline) {
        json.fill(0);
        return Err(read_error(error));
    }
    let parsed = serde_json::from_slice(&json).map_err(|_| "安装器配置请求格式无效。".to_string());
    json.fill(0);
    parsed
}

#[cfg(windows)]
fn write_response(pipe: &mut std::fs::File, response: &CompanyBootstrapResponse) {
    let json = match serde_json::to_vec(response) {
        Ok(json) if json.len() <= MAX_BOOTSTRAP_BYTES => json,
        _ => return,
    };
    if pipe.write_all(&(json.len() as u32).to_le_bytes()).is_ok() {
        let _ = pipe.write_all(&json);
        let _ = pipe.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_installer_executable, provider_id_owned_by_company, target_spec, validate_bootstrap,
        CompanyBootstrap, CompanyBootstrapTarget, PROVIDER_HOMEPAGE, PROVIDER_ID, PROVIDER_NAME,
    };
    use crate::app_config::AppType;
    use crate::deeplink::provider::build_provider_from_request;
    use crate::deeplink::DeepLinkImportRequest;
    use std::path::Path;

    #[test]
    fn installer_executable_is_matched_by_file_name_only() {
        assert!(is_installer_executable(Path::new(
            r"C:\Users\a\AppData\Local\Temp\EyunInstallWizard\0123\ClaudeInstallWizard.exe"
        )));
        assert!(is_installer_executable(Path::new(
            r"D:\x\claudeinstallwizard.EXE"
        )));
        assert!(!is_installer_executable(Path::new(r"C:\x\cc-switch.exe")));
        assert!(!is_installer_executable(Path::new(
            r"C:\ClaudeInstallWizard.exe\evil.exe"
        )));
    }

    #[test]
    fn target_specs_keep_each_clients_protocol_and_endpoint() {
        let claude = target_spec("claude").expect("Claude Code target");
        let desktop = target_spec("claude-desktop").expect("Claude Desktop target");
        let codex = target_spec("codex").expect("Codex target");

        assert_eq!(claude.endpoint, "https://api.eyunai.net");
        assert_eq!(desktop.endpoint, "https://api.eyunai.net");
        assert_eq!(codex.endpoint, "https://api.eyunai.net/v1");
        assert_eq!(claude.api_format, "anthropic");
        assert_eq!(desktop.api_format, "anthropic");
        assert_eq!(codex.api_format, "openai_responses");
    }

    #[test]
    fn bootstrap_rejects_duplicate_or_unknown_targets() {
        let payload = CompanyBootstrap {
            schema_version: 1,
            task_id: "0123456789abcdef0123456789abcdef".to_string(),
            targets: vec![
                CompanyBootstrapTarget {
                    app: "claude".to_string(),
                    api_key: "key-1".to_string(),
                },
                CompanyBootstrapTarget {
                    app: "claude".to_string(),
                    api_key: "key-2".to_string(),
                },
            ],
        };

        assert!(validate_bootstrap(&payload).is_err());
    }

    #[test]
    fn bootstrap_uses_one_stable_company_provider_identity() {
        assert!(provider_id_owned_by_company(PROVIDER_ID));
        assert!(!provider_id_owned_by_company("user-owned-provider"));

        for app_name in ["claude", "claude-desktop", "codex"] {
            let spec = target_spec(app_name).expect("supported company target");
            let request = DeepLinkImportRequest {
                version: "v1".to_string(),
                resource: "provider".to_string(),
                app: Some(spec.app_id.to_string()),
                name: Some(PROVIDER_NAME.to_string()),
                homepage: Some("https://www.eyunai.net".to_string()),
                endpoint: Some(spec.endpoint.to_string()),
                api_key: Some("test-key".to_string()),
                api_format: Some(spec.api_format.to_string()),
                ..Default::default()
            };
            let provider = build_provider_from_request(&spec.app, &request)
                .expect("the fixed company configuration must build");

            assert_eq!(provider.name, PROVIDER_NAME);
            assert_eq!(provider.website_url.as_deref(), Some(PROVIDER_HOMEPAGE));
            if spec.app == AppType::Codex {
                assert_eq!(
                    provider.settings_config["auth"]["OPENAI_API_KEY"],
                    "test-key"
                );
            } else {
                assert_eq!(
                    provider.settings_config["env"]["ANTHROPIC_AUTH_TOKEN"],
                    "test-key"
                );
            }
        }
    }
}
