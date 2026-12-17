//! A second launch only reveals the current window. The desktop and the
//! tray share the same controller; no tray command can start recording.
use samehear_audio::{Action, CallPhase, Controller, LineUse, Status};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Emitter, Manager, WebviewWindow, WindowEvent,
};
use windows::{
    core::{w, Interface},
    Win32::{
        Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    },
};

pub fn primary() -> windows::core::Result<Option<OwnedHandle>> {
    unsafe {
        // An auto-reset event scoped to this interactive Windows session.
        let handle = CreateEventW(
            None,
            false,
            false,
            w!("Local\\SameHear.Desktop.Show.b471a829"),
        )?;
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let owner = OwnedHandle::from_raw_handle(handle.0);
        if existing {
            SetEvent(handle)?;
            Ok(None)
        } else {
            Ok(Some(owner))
        }
    }
}

#[derive(Default)]
struct Background(AtomicBool);

// Reduce Chromium's working set when the UI is tucked away. Keep script
// delivery available for native shortcuts and stop notifications. Old
// WebView2 runtimes without this hint retain their default behaviour.
fn presentation_changed(window: &WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    let background = !window.is_visible().unwrap_or(true) || window.is_minimized().unwrap_or(false);
    if window
        .state::<Background>()
        .0
        .swap(background, Ordering::Relaxed)
        != background
    {
        let _ = window.with_webview(move |view| unsafe {
            let Ok(webview) = view
                .controller()
                .CoreWebView2()
                .and_then(|core| core.cast::<ICoreWebView2_19>())
            else {
                return;
            };
            let _ = webview.SetMemoryUsageTargetLevel(if background {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            });
        });
    }
    let _ = window.emit("presentation-changed", ());
}

pub(crate) fn reveal(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        presentation_changed(&window);
    }
}

// Hiding a Tauri window does not reliably hide the WebView2 document.
// Query native state on changes. Out-of-order notifications are harmless.
#[tauri::command]
pub fn window_presented(window: WebviewWindow) -> bool {
    window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false)
}

pub fn can_listen(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
}

// Never rely on a hidden WebView timer to stop a microphone or discard a
// clip. Scope cancellation to this clip, never to a subsequent call.
fn discard_clip(app: &AppHandle) {
    let engine = app.state::<Arc<Controller>>().inner().clone();
    if let Some(a) = engine.status().audition {
        tauri::async_runtime::spawn_blocking(move || {
            let _ = engine.dispatch(Action::DiscardAudition { ticket: a.ticket });
        });
    }
}

#[tauri::command]
pub fn hide_to_tray(app: AppHandle) -> Result<(), String> {
    if app.tray_by_id("status").is_none() {
        return Err("系统托盘不可用，窗口已保留".into());
    }
    let window = app.get_webview_window("main").ok_or("找不到主窗口")?;
    window.hide().map_err(|_| "无法收起到托盘")?;
    discard_clip(&app);
    presentation_changed(&window);
    Ok(())
}

fn menu_action(id: &str) -> Option<Action> {
    match id {
        "unshare" => Some(Action::Unshare),
        "mute" => Some(Action::Mute),
        "stop" | "quit" => Some(Action::Stop),
        _ => None,
    }
}

fn menu_command(app: &AppHandle, id: &str) {
    if id == "show" {
        return reveal(app);
    }
    let Some(action) = menu_action(id) else {
        return;
    };
    crate::shortcut::cancel_pending(app);
    let quit = id == "quit";
    if quit {
        let setup = app.state::<Arc<crate::cable_setup::Driver>>();
        if setup.busy() {
            // Keep the verified files available to the system installer.
            // Before launch this cancels preparation. After launch users
            // must finish or cancel the vendor window themselves.
            setup.cancel();
            return reveal(app);
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = app.state::<Arc<Controller>>().dispatch(action);
        if quit {
            app.exit(0);
        } else if result.is_err() {
            reveal(&app);
        }
    });
}

#[derive(Debug, PartialEq, Eq)]
struct Indicator {
    label: String,
    badge: Option<[u8; 4]>,
    sharing: bool,
    music_action: &'static str,
    can_mute: bool,
    running: bool,
    simulated: bool,
}

fn indicator(s: &Status) -> Indicator {
    let automatic = s.call.as_ref().is_some_and(|c| c.voice_enabled);
    let suspended = s.call.as_ref().is_some_and(|c| {
        matches!(
            c.phase,
            CallPhase::Conflict | CallPhase::Changed | CallPhase::Unsupported
        )
    });
    let paused = s.manual_pause.is_some();
    let mic = s.mic.is_some();
    let music = s.sharing() && !s.music_muted;
    let voice = mic && !s.voice_muted;
    let label = if paused {
        match &s.manual_line {
            Some(LineUse::Left { .. } | LineUse::Idle) => "接收方已离开 · 已暂停",
            Some(LineUse::Multiple) => "多个程序接入 · 已暂停",
            _ => "接入已变化 · 已暂停",
        }
    } else if s.simulated() {
        if s.test {
            "本机自测 · 未开麦"
        } else if suspended {
            "模拟通话 · 已暂停"
        } else if s.sharing() {
            "模拟分享 · 未开麦"
        } else {
            "模拟通话 · 未开麦"
        }
    } else if let Some(a) = &s.audition {
        use samehear_audio::AuditionPhase::*;
        match a.phase {
            Connecting => "本机试听 · 正在连接",
            Recording if a.with_mic => "本机试听 · 麦克风已开 · 不发送",
            Recording => "本机试听 · 仅采集来源",
            Ready => "本机试听 · 采集已停止",
            Opening | Playing => "本机试听 · 仅本机回放",
        }
    } else if s.output_pending {
        "正在连接虚拟线 · 未送声"
    } else if s.mic_pending {
        if s.sharing() && s.cable.is_some() {
            "正在分享 · 正在连接麦克风"
        } else {
            "正在连接麦克风"
        }
    } else if s.checking && s.voice_check.is_some() {
        "本机试麦 · 麦克风已开 · 不发送"
    } else if s.checking && s.connecting {
        "正在连接检测设备 · 未送声"
    } else if s.checking {
        "正在发送检测音"
    } else if s.cable.is_none() && s.active() {
        if s.mic.is_some() {
            "本机检测 · 麦克风已开"
        } else {
            "本机检测 · 未开麦"
        }
    } else if s.manual_session != 0
        && matches!(
            s.manual_line,
            None | Some(LineUse::Idle | LineUse::Unavailable)
        )
    {
        if mic {
            "等待接入 · 麦克风已开"
        } else {
            "等待接入 · 麦克风已关"
        }
    } else if s.connecting {
        if mic {
            "正在连接来源 · 麦克风已开"
        } else {
            "正在连接来源"
        }
    } else if mic || s.sharing() {
        match (music, voice) {
            (true, true) => "正在分享 · 麦克风已开",
            (false, true) => "仅发送人声 · 麦克风已开",
            (true, false) if s.device.is_some() && mic => "仅系统声音 · 麦克风仍在采集",
            (true, false) if s.device.is_some() => "仅系统声音 · 麦克风已关",
            (true, false) if mic => "仅分享音乐 · 麦克风仍在采集",
            (true, false) => "仅分享音乐 · 麦克风已关",
            (false, false) if mic => "当前静音 · 麦克风仍在采集",
            (false, false) => "当前静音 · 麦克风已关",
        }
    } else if suspended {
        "已暂停 · 请检查通话输入"
    } else if s.call.is_some() {
        if !automatic {
            "按需开麦已暂停"
        } else if s.call.as_ref().is_some_and(|c| c.phase == CallPhase::Ready) {
            "正在连接麦克风"
        } else {
            "按需待机 · 未开麦"
        }
    } else if s.error.is_some() {
        "音频已停止 · 请检查设备"
    } else {
        "未开麦 · 未分享"
    };
    let badge = if paused {
        Some([255, 185, 69, 255])
    } else if s.simulated() || s.audition.is_some() && s.mic.is_none() {
        Some([125, 191, 255, 255])
    } else if s.mic.is_some() || s.sharing() && s.cable.is_some() || s.checking {
        Some([255, 92, 72, 255])
    } else if s.error.is_some() || suspended {
        Some([255, 185, 69, 255])
    } else if s.call.is_some() {
        Some([180, 255, 123, 255])
    } else {
        None
    };
    let mut label = label.to_owned();
    if let Some(LineUse::Recognized { client } | LineUse::Left { client }) = s.manual_line {
        label.push_str(" · ");
        label.push_str(client);
    } else if s.manual_line == Some(LineUse::Unknown) {
        label.push_str(" · 未识别接入程序");
    }
    let source = if !s.members.is_empty() {
        Some(
            s.members
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(" + "),
        )
    } else {
        s.device
            .as_ref()
            .map(|d| d.name.clone())
            .or_else(|| s.app.as_ref().map(|a| a.name.clone()))
    };
    if let Some(source) = source {
        label.push_str(" · ");
        label.extend(source.chars().filter(|c| !c.is_control()).take(30));
        if source.chars().count() > 30 {
            label.push('…');
        }
    }
    Indicator {
        label,
        badge,
        sharing: s.sharing() && !paused,
        music_action: if (mic || automatic) && s.device.is_some() {
            "停止分享系统声音"
        } else if mic || automatic {
            "停止分享音乐"
        } else {
            "停止分享"
        },
        running: s.active(),
        can_mute: s.mic.is_some() || automatic,
        simulated: s.simulated(),
    }
}

// Draw the state dot at native icon size. The tooltip and menu also spell
// out the state, so nothing relies solely on distinguishing colors.
fn icon(base: &Image<'_>, dot: Option<[u8; 4]>) -> Image<'static> {
    let (w, h) = (base.width(), base.height());
    let mut rgba = base.rgba().to_vec();
    if let Some(color) = dot {
        let r = (w.min(h) as f32 * 0.20).round().max(2.);
        for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = w as f32 - (i as u32 % w) as f32 - r - 1.;
            let y = h as f32 - (i as u32 / w) as f32 - r - 1.;
            let distance = x * x + y * y;
            if distance <= r * r {
                pixel.copy_from_slice(&color);
            } else if distance <= (r + 1.) * (r + 1.) {
                pixel.copy_from_slice(&[255; 4]);
            }
        }
    }
    Image::new_owned(rgba, w, h)
}

pub fn install(app: &mut App, signal: OwnedHandle) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(Background::default());
    if let Some(window) = app.get_webview_window("main") {
        let handle = app.handle().clone();
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Resized(_)) {
                if let Some(window) = handle.get_webview_window("main") {
                    if !can_listen(&window) {
                        discard_clip(&handle);
                    }
                    presentation_changed(&window);
                }
            }
        });
    }
    let item = |id, label, enabled| MenuItem::with_id(app, id, label, enabled, None::<&str>);
    let status = item("info", "未开麦 · 未分享", false)?;
    let open = item("show", "打开 SameHear", true)?;
    let music = item("unshare", "停止分享", false)?;
    let mic = item("mute", "关闭麦克风", false)?;
    let stop = item("stop", "全部停止", false)?;
    let quit = item("quit", "全部停止并退出", true)?;
    let line = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&status, &open, &line, &music, &mic, &stop, &quit])?;
    let base = icon(
        app.default_window_icon().ok_or("找不到 SameHear 图标")?,
        None,
    );
    let tray = TrayIconBuilder::with_id("status")
        .icon(base.clone())
        .tooltip("SameHear")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| menu_command(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                reveal(tray.app_handle());
            }
        })
        .build(app)?;
    let app = app.handle().clone();
    let engine = Arc::downgrade(app.state::<Arc<Controller>>().inner());
    thread::Builder::new()
        .name("samehear-tray".into())
        .spawn(move || {
            let mut previous = None;
            loop {
                let Some(engine) = engine.upgrade() else {
                    break;
                };
                let snapshot = engine.status();
                let current = indicator(&snapshot);
                if previous.as_ref() != Some(&current) {
                    let _ = tray.set_tooltip(Some(format!("SameHear · {}", current.label)));
                    let _ = tray.set_icon(Some(icon(&base, current.badge)));
                    let _ = status.set_text(current.label.replace('&', "&&"));
                    let _ = mic.set_text(if current.simulated {
                        "关闭模拟人声"
                    } else {
                        "关闭麦克风"
                    });
                    let _ = music.set_text(current.music_action);
                    let _ = music.set_enabled(current.sharing);
                    let _ = mic.set_enabled(current.can_mute);
                    let _ = stop.set_enabled(current.running);
                    previous = Some(current);
                }
                drop(engine);
                let delay = Duration::from_millis(220);
                if unsafe {
                    WaitForSingleObject(HANDLE(signal.as_raw_handle()), delay.as_millis() as u32)
                } == WAIT_OBJECT_0
                {
                    reveal(&app);
                }
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_change_is_visible_in_tray_without_revealing_the_window() {
        let mut s = Status {
            manual_pause: Some(samehear_audio::ManualPause {
                ticket: None,
                with_mic: true,
            }),
            manual_line: Some(LineUse::Multiple),
            ..Default::default()
        };
        let paused = indicator(&s);
        assert!(paused.running && !paused.can_mute && !paused.sharing);
        assert!(paused.label.contains("已暂停"));
        s.manual_line = Some(LineUse::Left { client: "微信" });
        assert!(indicator(&s).label.contains("已离开"));
        s.manual_pause = None;
        s.mic = Some("mic".into());
        assert_eq!(indicator(&s).music_action, "停止分享音乐");
    }

    #[test]
    fn tray_uses_effective_channels_without_losing_the_mic_stop_action() {
        let mut s = Status {
            manual_session: 1,
            manual_line: Some(LineUse::Idle),
            cable: Some("line".into()),
            mic: Some("mic".into()),
            device: Some(samehear_audio::Device {
                id: "pc".into(),
                name: "pc".into(),
                recommended: false,
            }),
            ..Default::default()
        };
        assert!(indicator(&s).label.contains("等待接入"));
        s.manual_line = Some(LineUse::Recognized { client: "微信" });
        assert!(indicator(&s).label.contains("正在分享"));
        assert_eq!(indicator(&s).music_action, "停止分享系统声音");
        s.voice_muted = true;
        assert!(indicator(&s).label.contains("仅系统声音"));
        s.music_muted = true;
        let quiet = indicator(&s);
        assert!(quiet.label.contains("当前静音 · 麦克风仍在采集 · 微信"));
        assert!(quiet.can_mute && quiet.sharing && quiet.running);
        s.voice_muted = false;
        assert!(indicator(&s).label.contains("仅发送人声"));
    }

    #[test]
    fn tray_distinguishes_local_preview_from_transmission() {
        let mut s = Status::default();
        assert!(indicator(&s).badge.is_none());
        s.mic = Some("mock".into());
        assert!(indicator(&s).label.contains("本机检测"));
        assert!(indicator(&s).can_mute);
        s.cable = Some("pair".into());
        assert!(indicator(&s).label.contains("麦克风已开"));
        assert!(!indicator(&s).sharing);
        s.error = Some("app stopped".into());
        assert!(indicator(&s).label.contains("麦克风已开"));
    }

    #[test]
    fn tray_commands_only_stop_and_never_resume_a_source() {
        use samehear_audio::{CallSource, DemoEvent};
        use std::time::Instant;
        for id in ["", "show", "info", "voice", "mic", "share", "standby"] {
            assert!(menu_action(id).is_none());
        }
        let engine = Controller::new().unwrap();
        let start = engine.dispatch(Action::Rehearse).unwrap();
        let preview = indicator(&start);
        assert!(preview.simulated && preview.running && preview.can_mute && !preview.sharing);
        engine
            .dispatch(Action::DemoCall {
                event: DemoEvent::Connect,
            })
            .unwrap();
        let limit = Instant::now() + Duration::from_secs(3);
        let ticket = loop {
            let call = engine.status().call.unwrap();
            if call.phase == CallPhase::Ready {
                break call.ticket;
            }
            assert!(Instant::now() < limit);
            thread::sleep(Duration::from_millis(20));
        };
        let both = engine
            .dispatch(Action::CallShare {
                ticket,
                source: CallSource::Demo,
            })
            .unwrap();
        assert!(indicator(&both).sharing);
        let stop = |id| engine.dispatch(menu_action(id).unwrap()).unwrap();
        let voice = stop("unshare");
        assert!(!indicator(&voice).sharing && indicator(&voice).can_mute);
        let muted = stop("mute");
        assert!(!indicator(&muted).can_mute && indicator(&muted).running);
        assert!(!indicator(&stop("stop")).running);
        engine.dispatch(Action::Rehearse).unwrap();
        assert!(!indicator(&stop("quit")).running);
    }
}
