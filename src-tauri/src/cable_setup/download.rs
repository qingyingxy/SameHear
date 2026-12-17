//! One fixed vendor URL. No browsing, credentials, cookies, redirects or uploads.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::Networking::WinHttp::*,
};

pub(super) const SIZE: usize = 1_324_680;
struct Http(*mut c_void);

impl Http {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            return Err(windows::core::Error::from_thread().into());
        }
        Ok(Self(handle))
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

pub(super) fn official(keep: impl Fn() -> bool) -> Result<Vec<u8>> {
    let start = Instant::now();
    let valid = || keep() && start.elapsed() < Duration::from_secs(55);
    ensure!(valid(), "已取消下载");
    // Synchronous WinHTTP is confined to a blocking worker. All pointers refer
    // to static strings or to buffers which outlive the API call.
    unsafe {
        let session = Http::new(WinHttpOpen(
            w!("SameHear/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 6000, 9000, 9000, 12000)?;
        let host = Http::new(WinHttpConnect(
            session.0,
            w!("download.vb-audio.com"),
            443,
            0,
        ))?;
        let request = Http::new(WinHttpOpenRequest(
            host.0,
            w!("GET"),
            w!("/Download_CABLE/VBCABLE_Driver_Pack46.zip"),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disabled.to_ne_bytes()),
        )?;
        ensure!(valid(), "已取消下载");
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, null_mut())?;
        let mut status = 0u32;
        let mut len = 4;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut len,
            null_mut(),
        )?;
        ensure!(status == 200, "未取得官方安装包");
        let mut bytes = Vec::with_capacity(SIZE);
        let mut block = [0u8; 32 * 1024];
        loop {
            ensure!(valid(), "下载已取消或超时");
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                block.as_mut_ptr().cast(),
                block.len() as u32,
                &mut read,
            )?;
            if read == 0 {
                break;
            }
            let chunk = block.get(..read as usize).context("数据长度错误")?;
            ensure!(bytes.len() + chunk.len() <= SIZE, "安装包版本已变化");
            bytes.extend_from_slice(chunk);
        }
        ensure!(valid() && bytes.len() == SIZE, "未能完整下载官方安装包");
        Ok(bytes)
    }
}
