use std::path::Path;

/// 读取可执行文件的 Windows 版本资源（major.minor.patch）。
pub(super) fn read_executable_version(path: &Path) -> Result<frameshelf_version::Version, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut handle = 0u32;
    // SAFETY: `wide` 是以 NUL 结尾的路径；`handle` 是有效的可选输出指针。
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
    if size == 0 {
        return Err(format!(
            "无法读取 {} 的版本资源：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` 容量为 `size` 字节；路径与缓冲区在调用期间有效。
    let loaded = unsafe {
        GetFileVersionInfoW(
            wide.as_ptr(),
            0,
            size,
            data.as_mut_ptr().cast::<std::ffi::c_void>(),
        )
    };
    if loaded == 0 {
        return Err(format!(
            "读取 {} 的版本资源失败：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let query: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
    let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut value_len = 0u32;
    // SAFETY: `data` 是有效的版本资源块；`query` 以 NUL 结尾；输出指针有效。
    let found = unsafe {
        VerQueryValueW(
            data.as_ptr().cast::<std::ffi::c_void>(),
            query.as_ptr(),
            &mut value,
            &mut value_len,
        )
    };
    if found == 0 || value.is_null() || value_len < 16 {
        return Err(format!("{} 的版本资源缺少固定文件信息", path.display()));
    }
    // VS_FIXEDFILEINFO：dwFileVersionMS 位于第 3 个 u32，dwFileVersionLS 位于第 4 个 u32。
    // SAFETY: 上面确认缓冲区至少包含 16 字节，指针对齐由系统版本 API 返回。
    let words = unsafe { std::slice::from_raw_parts(value.cast::<u32>(), 4) };
    let ms = words[2];
    let ls = words[3];
    Ok(frameshelf_version::Version::new(
        u64::from(ms >> 16),
        u64::from(ms & 0xFFFF),
        u64::from(ls >> 16),
    ))
}
