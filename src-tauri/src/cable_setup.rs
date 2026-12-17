//! Optional first-run setup for the standard VB-CABLE. An already usable
//! pair never needs a download. There is no uninstall or driver-update path.
mod download;
mod pack;

use anyhow::{bail, ensure, Context, Result};
use samehear_audio::{inventory, CableSupport, Controller};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0},
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            Threading::{WaitForSingleObject, INFINITE},
        },
        UI::{
            Shell::{
                ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

const IDLE: u8 = 0;
const PREPARING: u8 = 1;
const CANCELLED: u8 = 2;
const INSTALLING: u8 = 3;
const CANCEL: &str = "已取消安装，仍可在本机使用。";

#[derive(Default)]
pub(crate) struct Driver {
    phase: AtomicU8,
}

impl Driver {
    pub fn busy(&self) -> bool {
        self.phase.load(Ordering::Acquire) != IDLE
    }

    fn begin(self: &Arc<Self>, confirmed: bool) -> Result<Request> {
        ensure!(confirmed, "请先确认安装 VB-CABLE。");
        self.phase
            .compare_exchange(IDLE, PREPARING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| anyhow::anyhow!("通话组件正在准备中，请勿重复安装。"))?;
        Ok(Request(self.clone()))
    }

    pub(crate) fn cancel(&self) -> bool {
        self.phase
            .compare_exchange(PREPARING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

struct Request(Arc<Driver>);
impl Drop for Request {
    fn drop(&mut self) {
        self.0.phase.store(IDLE, Ordering::Release);
    }
}

impl Request {
    fn current(&self) -> bool {
        self.0.phase.load(Ordering::Acquire) == PREPARING
    }
    fn approve_launch(&self, support: CableSupport, active: bool) -> Result<()> {
        require_absent(support, active)?;
        self.0
            .phase
            .compare_exchange(PREPARING, INSTALLING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| anyhow::anyhow!(CANCEL))?;
        Ok(())
    }
}

fn require_absent(support: CableSupport, active: bool) -> Result<()> {
    ensure!(!active, "请先全部停止，再安装通话组件。");
    match support {
        CableSupport::Missing => Ok(()),
        CableSupport::Available => bail!("已有可用通话组件，无需安装。"),
        CableSupport::Incomplete => bail!("已发现虚拟线，请检查设备或重启后再检测。"),
        CableSupport::Unknown => bail!("无法确认驱动状态，请重新检查设备。"),
    }
}

fn probe() -> Result<CableSupport> {
    Ok(inventory()
        .context("无法检查本机设备，已停止安装。")?
        .cable_support)
}

struct ShellThread;
impl ShellThread {
    fn enter() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for ShellThread {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// No executable path, URL, arguments or elevation choices come from the UI.
// The verified, vendor-signed setup is the only process which can ask for
// elevation. Its own Install Driver / Cancel dialog remains visible.
fn run_vendor(package: &pack::Package) -> Result<()> {
    let _com = ShellThread::enter()?;
    let file = HSTRING::from(package.exe().as_os_str());
    let directory = HSTRING::from(package.directory().as_os_str());
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: PCWSTR(directory.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut launch) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                bail!(CANCEL)
            }
            bail!("无法打开 VB-CABLE 安装窗口，请确认有管理员权限。");
        }
        ensure!(
            !launch.hProcess.is_invalid(),
            "无法确认安装状态，请稍后重新检查设备。"
        );
        let _process = OwnedHandle::from_raw_handle(launch.hProcess.0);
        ensure!(
            WaitForSingleObject(launch.hProcess, INFINITE) == WAIT_OBJECT_0,
            "请检查安装程序状态。"
        );
    }
    Ok(())
}

fn prepare(app: &AppHandle, request: &Request) -> Result<CableSupport> {
    let _ = app.emit("cable-progress", "check");
    ensure!(request.current(), CANCEL);
    let engine = app.state::<Arc<Controller>>();
    require_absent(probe()?, engine.status().active())?;
    ensure!(request.current(), CANCEL);
    let _ = app.emit("cable-progress", "download");
    let result = download::official(|| request.current());
    ensure!(request.current(), CANCEL);
    let bytes = result.context("未能下载 VB-CABLE，请检查网络或前往官网。")?;
    let _ = app.emit("cable-progress", "verify");
    let root = app
        .path()
        .local_data_dir()
        .context("无法访问本地文件夹。")?;
    let package = pack::Package::stage(&root, &bytes)?;
    // Devices, permissions and visible UI may all have changed during a
    // download. Never enter the vendor's removal workflow on stale evidence.
    let support = probe()?;
    let visible = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true));
    ensure!(visible, CANCEL);
    package.check_directory()?;
    request.approve_launch(support, engine.status().active())?;
    let _ = app.emit("cable-progress", "installer");
    run_vendor(&package)?;
    drop(package);
    let _ = app.emit("cable-progress", "refresh");
    // A successful process exit cannot establish whether installation
    // succeeded. Only claim success once the expected pair is enumerated.
    for _ in 0..8 {
        if probe().ok() == Some(CableSupport::Available) {
            return Ok(CableSupport::Available);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    probe()
}

#[tauri::command]
pub(crate) async fn install_cable(app: AppHandle, confirmed: bool) -> Result<CableSupport, String> {
    let request = app
        .state::<Arc<Driver>>()
        .begin(confirmed)
        .map_err(|e| e.to_string())?;
    // Dedicated thread for the interactive STA shell. No COM objects cross
    // the thread boundary, and the meter / audio command thread stays free.
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::Builder::new()
            .name("samehear-cable-setup".into())
            .spawn(move || prepare(&app, &request).map_err(|e| e.to_string()))
            .map_err(|_| "无法准备通话组件。")?
            .join()
            .map_err(|_| "通话组件安装已中断。")?
    })
    .await
    .map_err(|_| "无法准备通话组件。")?
}

#[tauri::command]
pub(crate) fn cancel_cable(driver: tauri::State<'_, Arc<Driver>>) -> bool {
    driver.cancel()
}

#[tauri::command]
pub(crate) fn open_sound_settings() -> Result<(), String> {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        lpVerb: w!("open"),
        lpFile: w!("ms-settings:sound"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|_| "请在 Windows 设置中打开「系统 → 声音」。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_launch_after_cancel_duplicate_or_state_change() {
        let state = Arc::new(Driver::default());
        assert!(state.begin(false).is_err());
        assert!(!state.busy());
        let first = state.begin(true).unwrap();
        assert!(state.begin(true).is_err());
        assert!(state.cancel());
        assert!(!first.current());
        assert!(first.approve_launch(CableSupport::Missing, false).is_err());
        assert!(state.begin(true).is_err());
        drop(first);
        for support in [
            CableSupport::Available,
            CableSupport::Incomplete,
            CableSupport::Unknown,
        ] {
            let r = state.begin(true).unwrap();
            assert!(r.approve_launch(support, false).is_err());
            assert!(require_absent(support, false).is_err());
        }
        let r = state.begin(true).unwrap();
        assert!(r.approve_launch(CableSupport::Missing, true).is_err());
        assert!(r.approve_launch(CableSupport::Missing, false).is_ok());
        assert!(!state.cancel());
        assert!(r.approve_launch(CableSupport::Missing, false).is_err());
        drop(r);
        assert!(!state.busy());
    }

    #[test]
    #[ignore = "read-only installed cable detection, no audio streams"]
    fn existing_route_blocks_vendor_setup() -> Result<()> {
        let current = probe()?;
        println!("Cable support = {current:?}");
        assert_eq!(current, CableSupport::Available);
        ensure!(require_absent(current, false).is_err());
        Ok(())
    }
}
