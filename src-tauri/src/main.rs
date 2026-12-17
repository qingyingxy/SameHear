#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cable_setup;
mod icon;
mod shortcut;
mod tray;

use samehear_audio::{inventory, Action, Controller, Inventory, Status};
use std::sync::Arc;

#[tauri::command]
async fn scan() -> Result<Inventory, String> {
    tauri::async_runtime::spawn_blocking(|| {
        inventory().map_err(|e| format!("无法查询音频设备。{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn status(engine: tauri::State<'_, Arc<Controller>>) -> Status {
    engine.status()
}

#[tauri::command]
async fn inspect_line(cable: String, recording_id: String) -> samehear_audio::LineUse {
    tauri::async_runtime::spawn_blocking(move || {
        samehear_audio::inspect_line(&cable, &recording_id)
    })
    .await
    .unwrap_or(samehear_audio::LineUse::Unavailable)
}

#[tauri::command]
async fn check_playback(id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        samehear_audio::check_playback(&id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "无法确认播放来源，请改用多选应用。")?
}

#[tauri::command]
async fn control(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<Controller>>,
    driver: tauri::State<'_, Arc<cable_setup::Driver>>,
    action: Action,
) -> Result<Status, String> {
    if driver.busy()
        && !matches!(
            action,
            Action::Stop | Action::Unshare | Action::Mute | Action::DiscardAudition { .. }
        )
    {
        return Err("请等待通话组件安装结束。".into());
    }
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let audition = matches!(
            action,
            Action::Audition { .. } | Action::PlayAudition { .. }
        );
        if audition && !tray::can_listen(&window) {
            return Err("请回到窗口后再开始试听".into());
        }
        if matches!(action, Action::ResumeManual { .. }) && !tray::can_listen(&window) {
            return Err("请回到主窗口确认接入后再恢复".into());
        }
        let result = engine.dispatch(action)?;
        if audition && !tray::can_listen(&window) {
            if let Some(a) = result.audition {
                return engine.dispatch(Action::DiscardAudition { ticket: a.ticket });
            }
        }
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_cable_guide() -> Result<(), String> {
    // Fixed vendor URL only. The webview cannot execute arbitrary shell commands.
    let windows = std::env::var_os("SystemRoot").ok_or("找不到浏览器")?;
    let exe = std::path::PathBuf::from(windows).join("explorer.exe");
    std::process::Command::new(exe)
        .arg("https://vb-audio.com/Cable/")
        .spawn()
        .map(|_| ())
        .map_err(|_| "请打开 vb-audio.com/Cable/".into())
}

fn main() {
    let Some(signal) = tray::primary().expect("无法检查 SameHear 的运行状态") else {
        return;
    };
    let engine = Arc::new(Controller::new().expect("无法初始化音频线程"));
    tauri::Builder::default()
        .manage(engine)
        .manage(Arc::new(cable_setup::Driver::default()))
        .manage(shortcut::Shortcut::default())
        .setup(move |app| tray::install(app, signal))
        .invoke_handler(tauri::generate_handler![
            scan,
            status,
            inspect_line,
            icon::app_icon,
            check_playback,
            cable_setup::install_cable,
            cable_setup::cancel_cable,
            cable_setup::open_sound_settings,
            control,
            shortcut::set_share_shortcut,
            shortcut::share_target,
            tray::hide_to_tray,
            tray::window_presented,
            open_cable_guide
        ])
        .run(tauri::generate_context!())
        .expect("SameHear failed to launch");
}
