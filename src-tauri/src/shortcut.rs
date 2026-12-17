//! One opt-in Windows shortcut. The native thread remains responsive when
//! WebView2 throttles a hidden window. No keyboard hook or synthetic input.
use samehear_audio::{inventory, Action, Application, CallPhase, CallSource, Controller, Status};
use serde::Deserialize;
use std::{
    sync::{mpsc, Arc, Mutex},
    thread::{self, JoinHandle},
};
use tauri::{AppHandle, Emitter, Manager};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::{SystemInformation::GetTickCount, Threading::GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
            MOD_NOREPEAT, MOD_SHIFT, VK_F1,
        },
        WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT},
    },
};

const KEY: i32 = 0x5348;
const DEFAULT_BINDING: &str = "Ctrl+Shift+F8";

fn parse_binding(binding: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (prefix, key) = binding.rsplit_once('+')?;
    let modifiers = match prefix {
        "Ctrl+Shift" => MOD_CONTROL | MOD_SHIFT,
        "Ctrl+Alt" => MOD_CONTROL | MOD_ALT,
        _ => return None,
    };
    let vk = match key.as_bytes() {
        [b'A'..=b'Z' | b'0'..=b'9'] => key.as_bytes()[0] as u32,
        [b'F', b'1'..=b'9'] | [b'F', b'1', b'0'..=b'1'] => {
            u32::from(VK_F1.0) + key[1..].parse::<u32>().ok()? - 1
        }
        _ => return None,
    };
    Some((modifiers | MOD_NOREPEAT, vk))
}
const CHANGED: &str = "状态已变化，未开始分享。请重新按快捷键。";
const NO_PLAYER: &str = "请播放音乐并选中一个独立播放器。浏览器和其他来源请用主按钮分享。";

#[derive(Deserialize, Clone)]
pub(crate) struct Target {
    cable: String,
    selected: String,
    last: String,
    suggest: bool,
    standby: bool,
    demo: bool,
}

impl Target {
    fn player(&self, apps: &[Application]) -> Result<String, String> {
        if self.selected.is_empty() && !self.suggest {
            return Err(NO_PLAYER.into());
        }
        let mut matches = apps.iter().filter(|a| {
            a.player
                && !a.browser
                && a.active
                && if self.selected.is_empty() {
                    self.last.is_empty() || a.name == self.last
                } else {
                    a.id == self.selected
                }
        });
        let player = matches.next().ok_or(NO_PLAYER)?;
        if matches.next().is_some() {
            return Err("有多个播放器正在播放，请先选中一个。".into());
        }
        Ok(player.id.clone())
    }

    fn start(
        &self,
        s: &Status,
        scan: impl FnOnce() -> Result<Vec<Application>, String>,
    ) -> Result<Action, String> {
        if s.test
            || s.checking
            || s.sharing()
            || s.call.is_some() != self.standby
            || s.simulated() != self.demo
            || (s.error.is_some() && self.selected.is_empty())
        {
            return Err(CHANGED.into());
        }
        if let Some(c) = &s.call {
            if c.phase != CallPhase::Ready || c.ticket == 0 {
                return Err("请先接通，确认通话输入后再分享。".into());
            }
            if c.simulated {
                return Ok(Action::CallShare {
                    ticket: c.ticket,
                    source: CallSource::Demo,
                });
            }
        }
        if self.cable.is_empty() {
            return Err("快捷键未发送声音。先在设置里选择「通话分享」。".into());
        }
        if s.active() && s.cable.as_ref() != Some(&self.cable) {
            return Err(CHANGED.into());
        }
        if matches!(self.selected.as_str(), "group" | "playback") {
            return Err(NO_PLAYER.into());
        }
        let id = self.player(&scan()?)?;
        Ok(match &s.call {
            Some(c) => Action::CallShare {
                ticket: c.ticket,
                source: CallSource::Player { id },
            },
            None => Action::Share {
                id,
                cable: Some(self.cable.clone()),
            },
        })
    }
}

type Selection = Arc<Mutex<Option<Arc<Target>>>>;

#[derive(Default)]
pub(crate) struct Shortcut {
    selection: Selection,
    registration: Mutex<Option<Registration>>,
}

#[tauri::command]
pub(crate) fn share_target(state: tauri::State<'_, Shortcut>, target: Option<Target>) {
    *state.selection.lock().unwrap_or_else(|e| e.into_inner()) = target.map(Arc::new);
}

// Invalidate an in-flight scan even when a tray stop leaves the UI idle.
pub(crate) fn cancel_pending(app: &AppHandle) {
    let shortcut = app.state::<Shortcut>();
    if let Some(target) = shortcut
        .selection
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        Arc::make_mut(target);
    };
}

fn press(engine: &Controller, selection: &Selection, timestamp: u32) -> Result<(), String> {
    let first = engine.status();
    if first.manual_pause.is_some() {
        return Ok(());
    }
    // Stop always works, including when settings are open or the source
    // wasn't a player. Unshare does not affect voice or standby permission.
    if first.sharing() {
        return engine.dispatch(Action::Unshare).map(|_| ());
    }
    if first.test || first.checking {
        return Ok(());
    }
    let Some(target) = selection.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Ok(());
    };
    let action = target.start(&first, || {
        inventory()
            .map(|i| i.apps)
            .map_err(|_| "无法读取播放器，请刷新后重试。".into())
    })?;
    let current = engine.status();
    let unchanged = selection
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|next| Arc::ptr_eq(next, &target));
    if !unchanged
        || unsafe { GetTickCount() }.wrapping_sub(timestamp) > 1500
        || current.manual_pause.is_some()
        || current.mic != first.mic
        || current.revision != first.revision
        || current.cable != first.cable
        || current.call != first.call
        || current.test
        || current.checking
        || current.sharing()
        || current.error != first.error
    {
        return Err(CHANGED.into());
    }
    // The controller rechecks the PID + process creation time, cable and,
    // in standby, the call ticket and live receiver before opening a source.
    engine.dispatch(action).map(|_| ())
}

struct Registration {
    binding: String,
    thread_id: u32,
    worker: JoinHandle<()>,
}

impl Registration {
    fn register(
        binding: String,
        mut callback: impl FnMut(u32) + Send + 'static,
    ) -> Result<Self, String> {
        let (modifiers, vk) = parse_binding(&binding).ok_or("这个组合键不可用，请重新选择。")?;
        let (ready, rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("samehear-shortcut".into())
            .spawn(move || {
                if unsafe { RegisterHotKey(None, KEY, modifiers, vk) }.is_err() {
                    return;
                }
                if ready.send(unsafe { GetCurrentThreadId() }).is_ok() {
                    let mut msg = MSG::default();
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                        if msg.message == WM_HOTKEY && msg.wParam.0 == KEY as usize {
                            callback(msg.time);
                        }
                    }
                }
                let _ = unsafe { UnregisterHotKey(None, KEY) };
            })
            .map_err(|_| "无法启动快捷键线程。")?;
        let thread_id = rx.recv().map_err(|_| {
            format!(
                "{} 注册失败，可能已被占用。请换一个组合键。",
                binding.replace('+', " + ")
            )
        })?;
        Ok(Self {
            binding,
            thread_id,
            worker,
        })
    }

    fn unregister(self) {
        if unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
            let _ = self.worker.join();
        }
    }
}

#[tauri::command]
pub(crate) async fn set_share_shortcut(
    app: AppHandle,
    enabled: bool,
    binding: Option<String>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let shortcut = app.state::<Shortcut>();
        let mut registration = shortcut
            .registration
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !enabled {
            *shortcut.selection.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if let Some(old) = registration.take() {
                old.unregister();
            }
        } else {
            let binding = binding.unwrap_or_else(|| DEFAULT_BINDING.into());
            if registration
                .as_ref()
                .is_some_and(|old| old.binding == binding)
            {
                return Ok(());
            }
            let selection = shortcut.selection.clone();
            let desktop = app.clone();
            // Reserve the replacement first. A collision leaves the previous hotkey working.
            let next = Registration::register(binding, move |time| {
                if desktop.state::<Arc<crate::cable_setup::Driver>>().busy() {
                    return;
                }
                let engine = desktop.state::<Arc<Controller>>();
                let result = press(&engine, &selection, time);
                let _ = desktop.emit("share-shortcut", result.as_ref().err());
                if result.is_err() {
                    crate::tray::reveal(&desktop);
                }
            })?;
            if let Some(old) = registration.replace(next) {
                old.unregister();
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| "无法更改快捷键。")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use samehear_audio::{CallStatus, DemoEvent};
    use std::time::{Duration, Instant};

    #[test]
    fn shortcut_requires_two_modifiers_and_one_non_reserved_key() {
        assert_eq!(parse_binding(DEFAULT_BINDING).unwrap().1, 0x77);
        assert_eq!(parse_binding("Ctrl+Alt+F11").unwrap().1, 0x7a);
        assert_eq!(parse_binding("Ctrl+Alt+M").unwrap().1, 0x4d);
        assert_eq!(parse_binding("Ctrl+Shift+0").unwrap().1, 0x30);
        for binding in [
            "",
            "A",
            "Ctrl+A",
            "Ctrl+Alt+F12",
            "Ctrl+Alt+F01",
            "Ctrl+Shift+F0",
            "Ctrl+Alt+a",
            "Alt+Shift+W",
            "Ctrl+Shift+A+B",
        ] {
            assert!(parse_binding(binding).is_none());
        }
    }

    fn target() -> Target {
        Target {
            cable: "line".into(),
            selected: String::new(),
            last: String::new(),
            suggest: true,
            standby: false,
            demo: false,
        }
    }

    fn player(id: &str) -> Application {
        Application {
            id: id.into(),
            name: "Music".into(),
            pid: 11,
            active: true,
            player: true,
            browser: false,
        }
    }

    #[test]
    fn only_an_unambiguous_active_player_is_an_automatic_source() {
        let mut t = target();
        let a = player("11-born");
        let b = player("12-born");
        let browser = Application {
            browser: true,
            ..player("13-born")
        };
        let unknown = Application {
            player: false,
            ..player("14-born")
        };
        let quiet = Application {
            active: false,
            ..player("15-born")
        };
        let mut apps = vec![browser, unknown, quiet];
        assert!(t.player(&apps).is_err());
        apps.push(a.clone());
        assert_eq!(t.player(&apps).unwrap(), a.id);
        t.suggest = false;
        assert!(t.player(&apps).is_err());
        t.suggest = true;
        apps.push(b.clone());
        assert!(t.player(&apps).is_err());
        t.last = a.name.clone();
        assert!(t.player(&apps).is_err());
        t.last = "another".into();
        assert!(t.player(&apps).is_err());
        for id in [
            "11-old", "13-born", "14-born", "15-born", "group", "playback",
        ] {
            t.selected = id.into();
            assert!(t.player(&apps).is_err());
        }
        t.selected = b.id.clone();
        let action = t.start(&Status::default(), || Ok(apps)).unwrap();
        assert!(
            matches!(action, Action::Share { id, cable: Some(cable) } if id == b.id && cable == "line")
        );
    }

    #[test]
    fn shortcut_cannot_upgrade_preview_or_change_routes() {
        let mut t = target();
        for s in [
            Status {
                mic: Some("voice".into()),
                ..Status::default()
            },
            Status {
                mic: Some("voice".into()),
                cable: Some("other".into()),
                ..Status::default()
            },
            Status {
                test: true,
                ..Status::default()
            },
            Status {
                checking: true,
                ..Status::default()
            },
            Status {
                app: Some(player("11")),
                ..Status::default()
            },
        ] {
            assert!(t.start(&s, || panic!("unexpected inventory")).is_err());
        }
        t.cable.clear();
        assert!(t.start(&Status::default(), || panic!("preview")).is_err());
        t.standby = true;
        assert!(t.start(&Status::default(), || panic!("no call")).is_err());
    }

    #[test]
    fn waiting_conflict_and_stale_manual_target_never_start_a_call() {
        let mut t = target();
        let mut s = Status {
            cable: Some("line".into()),
            call: Some(CallStatus {
                simulated: false,
                phase: CallPhase::Ready,
                client: Some("微信"),
                ticket: 9,
                voice_enabled: false,
                demo_music: false,
            }),
            ..Status::default()
        };
        assert!(t.start(&s, || panic!("stale manual")).is_err());
        t.standby = true;
        let next = t.start(&s, || Ok(vec![player("11")])).unwrap();
        assert!(
            matches!(next, Action::CallShare {ticket: 9, source: CallSource::Player { id } } if id == "11")
        );
        for phase in [
            CallPhase::Checking,
            CallPhase::Connecting,
            CallPhase::Waiting,
            CallPhase::Changed,
            CallPhase::Conflict,
            CallPhase::Unsupported,
        ] {
            s.call.as_mut().unwrap().phase = phase;
            assert!(t.start(&s, || panic!("not ready")).is_err());
        }
    }

    #[test]
    fn shortcut_in_rehearsal_preserves_voice_and_ignores_stale_starts() {
        let engine = Controller::new().unwrap();
        let selection = Arc::new(Mutex::new(Some(Arc::new(Target {
            standby: true,
            demo: true,
            ..target()
        }))));
        let now = || unsafe { GetTickCount() };
        engine.dispatch(Action::Rehearse).unwrap();
        assert!(press(&engine, &selection, now()).is_err());
        engine
            .dispatch(Action::DemoCall {
                event: DemoEvent::Connect,
            })
            .unwrap();
        let start = Instant::now();
        while engine.status().call.unwrap().phase != CallPhase::Ready {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(20));
        }
        assert!(press(&engine, &selection, now().wrapping_sub(2000)).is_err());
        assert!(!engine.status().sharing());
        for enabled in [true, false] {
            if !enabled {
                engine.dispatch(Action::Mute).unwrap();
            }
            press(&engine, &selection, now()).unwrap();
            let s = engine.status();
            assert!(s.sharing() && s.simulated() && s.mic.is_none() && s.cable.is_none());
            assert_eq!(s.call.unwrap().voice_enabled, enabled);
            // Even with a modal open, another press must stop the music.
            press(&engine, &Selection::default(), now()).unwrap();
            let s = engine.status();
            assert!(!s.sharing());
            assert_eq!(s.call.unwrap().voice_enabled, enabled);
        }
        engine.dispatch(Action::Stop).unwrap();
        assert!(press(&engine, &selection, now()).is_err());
        assert!(!engine.status().active());
    }
}
