//! HTTP(S) 下载与系统代理检测（WinHTTP）。
//!
//! 代理策略（按优先级）：
//! 1. 环境变量 `FRAMESHELF_PROXY`（手工覆盖，调试/特殊网络使用）；
//! 2. Windows 系统代理（“设置 → 网络和 Internet → 代理”/Internet 选项）：
//!    读取当前用户 Internet Settings 的 `ProxyEnable` / `ProxyServer` /
//!    `ProxyOverride`，显式代理开启时通过 `WINHTTP_OPTION_PROXY` 交给 WinHTTP；
//! 3. 未开启显式代理时使用 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`，
//!    由 WinHTTP 自动使用系统 PAC / WPAD 自动配置；
//! 4. 都没有时直连。
//!
//! 同时支持 `file://` URL 和本地路径（用于离线联调/测试）。

use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_MAX_HTTP_AUTOMATIC_REDIRECTS, WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};

const AGENT: &str = "FrameShelf";
const RECEIVE_TIMEOUT_MS: i32 = 60_000;
/// 单次响应头体积上限（字节）。
const MAX_RESPONSE_HEADER_BYTES: u32 = 64 * 1024;

/// Windows 当前用户系统代理配置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemProxy {
    pub enabled: bool,
    pub server: Option<String>,
    pub bypass: Option<String>,
    pub auto_config_url: Option<String>,
}

impl SystemProxy {
    /// 需要交给 WinHTTP 的显式代理字符串（已规范化，可能含 `http=...;https=...`）。
    pub fn explicit_proxy(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let server = self.server.as_deref()?.trim();
        if server.is_empty() {
            return None;
        }
        Some(normalize_proxy_server(server))
    }
}

/// 规范化系统代理字符串：`http://host:port/` → `host:port`，按协议列表保持原样。
pub fn normalize_proxy_server(raw: &str) -> String {
    let text = raw.trim();
    for prefix in [
        "http://",
        "https://",
        "socks5h://",
        "socks5://",
        "socks4://",
        "socks://",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            // A URL-style override applies to all HTTP(S) traffic.
            if rest.contains('=') {
                return rest.trim_end_matches('/').to_string();
            }
            let host_port = rest.split('/').next().unwrap_or(rest);
            return host_port.to_string();
        }
    }
    text.to_string()
}

/// 尝试读取环境变量中的手工代理覆盖。
pub fn proxy_env_override() -> Option<String> {
    for key in ["FRAMESHELF_PROXY", "HTTPS_PROXY", "https_proxy"] {
        if let Some(value) = std::env::var_os(key) {
            let value = value.to_string_lossy();
            let value = value.trim();
            if !value.is_empty() {
                return Some(normalize_proxy_server(value));
            }
        }
    }
    None
}

/// 读取当前用户的 Windows 系统代理设置（Internet Settings）。
pub fn detect_system_proxy() -> SystemProxy {
    let enabled = read_reg_dword("ProxyEnable").unwrap_or(0) != 0;
    let server = read_reg_string("ProxyServer").filter(|value| !value.trim().is_empty());
    let bypass = read_reg_string("ProxyOverride").filter(|value| !value.trim().is_empty());
    let auto_config_url = read_reg_string("AutoConfigURL").filter(|value| !value.trim().is_empty());
    SystemProxy {
        enabled,
        server,
        bypass,
        auto_config_url,
    }
}

fn read_reg_dword(value_name: &str) -> Option<u32> {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let name = wide(value_name);
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: ?? DWORD ????????????????????
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(data)
}

fn read_reg_string(value_name: &str) -> Option<String> {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let name = wide(value_name);
    let mut size: u32 = 0;
    // SAFETY: ????????????????????????
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: ?? DWORD ????????????????????
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: ????????????????????
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Url {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_http_url(url: &str) -> Result<Url, String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("无效的 URL：{url}"))?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        other => return Err(format!("不支持的 URL 协议：{other}")),
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(format!("URL 缺少主机名：{url}"));
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 literal: [::1]:443
        let end = stripped
            .find(']')
            .ok_or_else(|| format!("无效的 IPv6 主机名：{url}"))?;
        let host = &stripped[..end];
        let remainder = &stripped[end + 1..];
        let port = if let Some(port) = remainder.strip_prefix(':') {
            port.parse::<u16>()
                .map_err(|_| format!("无效的端口：{url}"))?
        } else if secure {
            443
        } else {
            80
        };
        (host.to_string(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        let port = port
            .parse::<u16>()
            .map_err(|_| format!("无效的端口：{url}"))?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), if secure { 443 } else { 80 })
    };
    Ok(Url {
        secure,
        host,
        port,
        path: path.to_string(),
    })
}

fn last_error(context: &str) -> String {
    // SAFETY: ??????????????????
    let code = unsafe { GetLastError() };
    let hint = match code {
        12002 => "请求超时",
        12007 => "无法解析主机名",
        12029 => "无法连接到服务器",
        12037 | 12045 | 12057 => "TLS 证书校验失败",
        12152 | 12156 => "服务器响应无效",
        _ => "网络错误",
    };
    format!("{context}：{hint}（WinHTTP 错误 {code}）")
}

/// 发起一次 HTTPS/HTTP GET 请求，把响应体通过 `sink` 交给调用方。
fn winhttp_get(
    url: &Url,
    cancel: &AtomicBool,
    progress_total: &mut dyn FnMut(Option<u64>),
    sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<u64, String> {
    winhttp_get_impl(url, cancel, None, progress_total, sink)
}

/// 发起带 `Range: bytes=start-end` 的 GET 请求，要求服务器返回 206。
fn winhttp_get_range(
    url: &Url,
    range: (u64, u64),
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<u64, String> {
    winhttp_get_impl(url, cancel, Some(range), &mut |_| {}, sink)
}

fn winhttp_get_impl(
    url: &Url,
    cancel: &AtomicBool,
    range: Option<(u64, u64)>,
    progress_total: &mut dyn FnMut(Option<u64>),
    sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<u64, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::cancelled_error());
    }
    let agent = wide(&format!(
        "{AGENT}/{}",
        frameshelf_core::version::current_version_text()
    ));
    let session = open_session(&agent)?;

    let session_handle = Handle(session);
    // SAFETY: session ?????????????
    unsafe {
        WinHttpSetTimeouts(session_handle.0, 10_000, 15_000, 30_000, RECEIVE_TIMEOUT_MS);
    }

    let host = wide(&url.host);
    // SAFETY: session ?????????????
    let connect = unsafe { WinHttpConnect(session_handle.0, host.as_ptr(), url.port, 0) };
    if connect.is_null() {
        return Err(last_error("无法连接更新服务器"));
    }
    let connect_handle = Handle(connect);

    let verb = wide("GET");
    let path = wide(&url.path);
    let flags = if url.secure { WINHTTP_FLAG_SECURE } else { 0 };
    // SAFETY: ??????????????????????????
    let request = unsafe {
        WinHttpOpenRequest(
            connect_handle.0,
            verb.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        )
    };
    if request.is_null() {
        return Err(last_error("无法创建更新请求"));
    }
    let request_handle = Handle(request);

    // SAFETY: ??????????????????????
    unsafe {
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        WinHttpSetOption(
            request_handle.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&policy as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let max_redirects: u32 = 10;
        WinHttpSetOption(
            request_handle.0,
            WINHTTP_OPTION_MAX_HTTP_AUTOMATIC_REDIRECTS,
            (&max_redirects as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        // 响应头上限固定为 64 KiB，避免异常服务器用超大响应头消耗内存。
        let max_headers: u32 = MAX_RESPONSE_HEADER_BYTES;
        WinHttpSetOption(
            request_handle.0,
            WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE,
            (&max_headers as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }

    let mut header_text = String::from("Accept: */*\r\nAccept-Encoding: identity\r\n");
    if let Some((start, end)) = range {
        header_text.push_str(&format!("Range: bytes={start}-{end}\r\n"));
    }
    let headers = wide(&header_text);
    let headers_len = (headers.len() - 1) as u32;
    // SAFETY: ???????headers ???????????
    let sent = unsafe {
        WinHttpSendRequest(
            request_handle.0,
            headers.as_ptr(),
            headers_len,
            std::ptr::null(),
            0,
            0,
            0,
        )
    };
    if sent == 0 {
        return Err(last_error("无法发送更新请求"));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(crate::cancelled_error());
    }
    // SAFETY: ?????????????????????
    let received = unsafe { WinHttpReceiveResponse(request_handle.0, std::ptr::null_mut()) };
    if received == 0 {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::cancelled_error());
        }
        return Err(last_error("更新服务器无响应"));
    }

    let status = query_status(request_handle.0)?;
    if range.is_some() {
        if status == 200 {
            return Err("更新服务器不支持分段下载".to_string());
        }
        if status != 206 {
            return Err(format!("更新服务器返回 HTTP {status}"));
        }
    } else if !(200..=299).contains(&status) {
        return Err(format!("更新服务器返回 HTTP {status}"));
    }
    progress_total(query_content_length(request_handle.0));

    let mut total = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::cancelled_error());
        }
        let mut available: u32 = 0;
        // SAFETY: ????????????????
        let ok = unsafe { WinHttpQueryDataAvailable(request_handle.0, &mut available) };
        if ok == 0 {
            return Err(last_error("读取更新数据失败"));
        }
        if available == 0 {
            break;
        }
        while available > 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::cancelled_error());
            }
            let want = available.min(buffer.len() as u32);
            let mut read: u32 = 0;
            // SAFETY: ???????????????????
            let ok = unsafe {
                WinHttpReadData(
                    request_handle.0,
                    buffer.as_mut_ptr().cast(),
                    want,
                    &mut read,
                )
            };
            if ok == 0 {
                return Err(last_error("读取更新数据失败"));
            }
            if read == 0 {
                break;
            }
            let chunk = &buffer[..read as usize];
            sink(chunk)?;
            total += u64::from(read);
            available = available.saturating_sub(read);
        }
    }
    Ok(total)
}

fn open_session(agent: &[u16]) -> Result<*mut c_void, String> {
    if let Some(proxy) = proxy_env_override() {
        return open_named_proxy_session(agent, &proxy, None);
    }
    let system = detect_system_proxy();
    if let Some(proxy) = system.explicit_proxy() {
        return open_named_proxy_session(agent, &proxy, system.bypass.as_deref());
    }
    // No explicit proxy: let WinHTTP use system automatic proxy (PAC / WPAD) configuration.
    // SAFETY: ??? agent ?????????????????????
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if !session.is_null() {
        return Ok(session);
    }
    // SAFETY: ??? agent ?????????????????????
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if session.is_null() {
        Err(last_error("无法初始化网络会话"))
    } else {
        Ok(session)
    }
}

fn open_named_proxy_session(
    agent: &[u16],
    proxy: &str,
    bypass: Option<&str>,
) -> Result<*mut c_void, String> {
    let proxy_w = wide(proxy);
    let bypass_w = bypass.map(wide);
    let bypass_ptr = bypass_w
        .as_ref()
        .map(|value| value.as_ptr())
        .unwrap_or(std::ptr::null());
    // SAFETY: ??? agent ?????????????????????
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_NAMED_PROXY,
            proxy_w.as_ptr(),
            bypass_ptr,
            0,
        )
    };
    if session.is_null() {
        return Err(last_error("无法使用系统代理初始化网络会话"));
    }
    Ok(session)
}

fn query_status(request: *mut c_void) -> Result<u32, String> {
    let mut status: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: ???????????????? API ?????
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error("无法读取 HTTP 状态码"));
    }
    Ok(status)
}

fn query_content_length(request: *mut c_void) -> Option<u64> {
    let mut length: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: ???????????????? API ?????
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut length as *mut u32).cast(),
            &mut size,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(u64::from(length))
}

pub(crate) fn local_path_from_source(source: &str) -> Option<PathBuf> {
    if let Some(rest) = source.strip_prefix("file://") {
        let trimmed = rest.trim_start_matches('/');
        let decoded = percent_decode(trimmed);
        return Some(PathBuf::from(decoded.replace('/', "\\")));
    }
    if !source.contains("://") {
        return Some(PathBuf::from(source));
    }
    None
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Fetch an exact byte range from a local path or HTTP(S) URL.
pub fn fetch_range(
    source: &str,
    start: u64,
    len: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if len == 0 {
        return Ok(Vec::new());
    }
    if let Some(path) = local_path_from_source(source) {
        use std::io::{Seek, SeekFrom};
        let mut file =
            File::open(&path).map_err(|error| format!("无法打开 {}：{error}", path.display()))?;
        file.seek(SeekFrom::Start(start))
            .map_err(|error| format!("无法定位 {}：{error}", path.display()))?;
        let mut bytes = vec![0u8; len];
        file.read_exact(&mut bytes)
            .map_err(|error| format!("读取 {} 分段失败：{error}", path.display()))?;
        return Ok(bytes);
    }
    let url = parse_http_url(source)?;
    let end = start
        .checked_add(len as u64 - 1)
        .ok_or_else(|| "分段范围溢出".to_string())?;
    let mut bytes = Vec::with_capacity(len);
    winhttp_get_range(&url, (start, end), cancel, &mut |chunk| {
        if bytes.len() + chunk.len() > len {
            return Err("更新服务器返回了超出请求范围的数据".to_string());
        }
        bytes.extend_from_slice(chunk);
        Ok(())
    })?;
    if bytes.len() != len {
        return Err(format!(
            "分段响应长度不匹配（期望 {len}，实际 {}）",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// Fetch a small resource (e.g. manifest/signature) fully into memory.
pub fn fetch_bytes(source: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Some(path) = local_path_from_source(source) {
        let metadata = std::fs::metadata(&path)
            .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;
        if metadata.len() > max_bytes as u64 {
            return Err("文件过大".to_string());
        }
        return std::fs::read(&path)
            .map_err(|error| format!("无法读取 {}：{error}", path.display()));
    }
    let url = parse_http_url(source)?;
    let cancel = AtomicBool::new(false);
    let mut bytes = Vec::new();
    winhttp_get(&url, &cancel, &mut |_| {}, &mut |chunk| {
        if bytes.len() + chunk.len() > max_bytes {
            return Err("更新服务器响应过大".to_string());
        }
        bytes.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(bytes)
}

/// Download `source` to `destination` (overwriting). `progress(downloaded, total)` is
/// called from the downloading thread.
///
/// `expected_size`（清单中经签名的大小，0 表示未知）是硬上限：写入前一旦累计字节数
/// 超过它就立即中止，不会等到下载完成才校验。
pub fn download_to_file(
    source: &str,
    destination: &Path,
    expected_size: u64,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<u64, String> {
    if let Some(path) = local_path_from_source(source) {
        let mut input =
            File::open(&path).map_err(|error| format!("无法打开 {}：{error}", path.display()))?;
        let total = std::fs::metadata(&path)
            .map(|meta| meta.len())
            .unwrap_or(expected_size);
        if expected_size > 0 && total > expected_size {
            return Err(format!(
                "下载数据超出清单声明的大小（期望 {expected_size}，实际 {total}）"
            ));
        }
        let mut output = File::create(destination)
            .map_err(|error| format!("无法创建 {}：{error}", destination.display()))?;
        let mut buffer = [0u8; 64 * 1024];
        let mut downloaded = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::cancelled_error());
            }
            let read = input
                .read(&mut buffer)
                .map_err(|error| format!("读取下载文件失败：{error}"))?;
            if read == 0 {
                break;
            }
            let next = downloaded + read as u64;
            if expected_size > 0 && next > expected_size {
                return Err(format!(
                    "下载数据超出清单声明的大小（期望 {expected_size}，实际至少 {next}）"
                ));
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("写入下载文件失败：{error}"))?;
            downloaded = next;
            progress(downloaded, total);
        }
        output
            .flush()
            .map_err(|error| format!("保存下载文件失败：{error}"))?;
        output
            .sync_all()
            .map_err(|error| format!("保存下载文件失败：{error}"))?;
        return Ok(downloaded);
    }

    let url = parse_http_url(source)?;
    let mut output = File::create(destination)
        .map_err(|error| format!("无法创建 {}：{error}", destination.display()))?;
    let downloaded = std::cell::Cell::new(0u64);
    let total = std::cell::Cell::new(expected_size);
    let result = winhttp_get(
        &url,
        cancel,
        &mut |content_length| {
            if total.get() == 0
                && let Some(length) = content_length
            {
                total.set(length);
            }
        },
        &mut |chunk| {
            let next = downloaded.get() + chunk.len() as u64;
            if expected_size > 0 && next > expected_size {
                return Err(format!(
                    "下载数据超出清单声明的大小（期望 {expected_size}，实际至少 {next}）"
                ));
            }
            output
                .write_all(chunk)
                .map_err(|error| format!("写入下载文件失败：{error}"))?;
            downloaded.set(next);
            progress(next, total.get());
            Ok(())
        },
    );
    let total_downloaded = result?;
    output
        .flush()
        .map_err(|error| format!("保存下载文件失败：{error}"))?;
    output
        .sync_all()
        .map_err(|error| format!("保存下载文件失败：{error}"))?;
    Ok(total_downloaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_urls() {
        let url = parse_http_url("https://github.com/a/b/releases/download/v1.0/x.zip?token=abc")
            .unwrap();
        assert!(url.secure);
        assert_eq!(url.host, "github.com");
        assert_eq!(url.port, 443);
        assert_eq!(url.path, "/a/b/releases/download/v1.0/x.zip?token=abc");

        let url = parse_http_url("http://127.0.0.1:8080/file").unwrap();
        assert!(!url.secure);
        assert_eq!(url.host, "127.0.0.1");
        assert_eq!(url.port, 8080);
        assert_eq!(url.path, "/file");

        let url = parse_http_url("http://[::1]:9000/").unwrap();
        assert_eq!(url.host, "::1");
        assert_eq!(url.port, 9000);
        assert!(parse_http_url("ftp://example.com/x").is_err());
    }

    #[test]
    fn normalizes_proxy_server_formats() {
        assert_eq!(normalize_proxy_server("127.0.0.1:7890"), "127.0.0.1:7890");
        assert_eq!(
            normalize_proxy_server("http://127.0.0.1:7890/"),
            "127.0.0.1:7890"
        );
        assert_eq!(
            normalize_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7891"),
            "http=127.0.0.1:7890;https=127.0.0.1:7891"
        );
        let proxy = SystemProxy {
            enabled: true,
            server: Some("127.0.0.1:7890".into()),
            ..Default::default()
        };
        assert_eq!(proxy.explicit_proxy().as_deref(), Some("127.0.0.1:7890"));
        let disabled = SystemProxy {
            enabled: false,
            server: Some("127.0.0.1:7890".into()),
            ..Default::default()
        };
        assert_eq!(disabled.explicit_proxy(), None);
    }

    #[test]
    fn fetch_range_reads_local_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.bin");
        std::fs::write(&path, b"0123456789").unwrap();
        let cancel = AtomicBool::new(false);
        let bytes = fetch_range(&path.to_string_lossy(), 3, 4, &cancel).unwrap();
        assert_eq!(bytes, b"3456");
        let url = format!("file:///{}", path.to_string_lossy().replace('\\', "/"));
        assert_eq!(fetch_range(&url, 0, 10, &cancel).unwrap(), b"0123456789");
        assert!(fetch_range(&path.to_string_lossy(), 8, 4, &cancel).is_err());
    }

    #[test]
    fn fetch_bytes_reads_local_file_and_file_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manifest.json");
        std::fs::write(&path, b"{\"schema\":1}").unwrap();
        assert_eq!(
            fetch_bytes(&path.to_string_lossy(), 1024).unwrap(),
            b"{\"schema\":1}"
        );
        let url = format!("file:///{}", path.to_string_lossy().replace('\\', "/"));
        assert_eq!(fetch_bytes(&url, 1024).unwrap(), b"{\"schema\":1}");
    }

    #[test]
    fn download_to_file_rejects_data_larger_than_declared_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.bin");
        std::fs::write(&path, b"0123456789").unwrap();
        let cancel = AtomicBool::new(false);
        let destination = dir.path().join("out.bin");

        let error = download_to_file(
            &path.to_string_lossy(),
            &destination,
            4,
            &|_, _| {},
            &cancel,
        )
        .unwrap_err();
        assert!(error.contains("超出"), "{error}");
        assert!(!destination.exists());

        let written = download_to_file(
            &path.to_string_lossy(),
            &destination,
            10,
            &|_, _| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(written, 10);
    }
}
