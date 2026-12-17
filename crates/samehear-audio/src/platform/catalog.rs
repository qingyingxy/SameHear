use super::native::{Apartment, OwnedHandle};
use crate::{Application, Cable, CableSupport, Device, Inventory};
use anyhow::{bail, ensure, Context, Result};
use std::{collections::HashMap, path::Path};
use windows::{
    core::{Interface, PWSTR},
    Win32::{
        Devices::FunctionDiscovery::{
            PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName,
        },
        Foundation::{FILETIME, PROPERTYKEY, WAIT_TIMEOUT},
        Media::Audio::*,
        System::{
            Com::{
                CoCreateInstance, CoTaskMemFree, StructuredStorage::PropVariantToStringAlloc,
                CLSCTX_ALL, STGM_READ,
            },
            Threading::{
                GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
};

pub(super) struct Process {
    handle: OwnedHandle,
    pub pid: u32,
    pub id: String,
    pub file: String,
    image: std::path::PathBuf,
}

impl Process {
    #[cfg(test)]
    pub fn synthetic(id: &str) -> Self {
        // A private, unsignalled event acts like a live process handle.
        // No process query or Windows audio activation is involved.
        Self {
            handle: OwnedHandle::event().unwrap(),
            pid: 0,
            id: id.to_owned(),
            file: id.to_owned(),
            image: std::path::PathBuf::new(),
        }
    }

    #[cfg(test)]
    pub fn signal_exit(&self) {
        unsafe { windows::Win32::System::Threading::SetEvent(self.handle.0).unwrap() };
    }

    pub fn open(pid: u32) -> Result<Self> {
        ensure!(
            pid != 0 && pid != std::process::id(),
            "不能采集系统或 SameHear 自身"
        );
        unsafe {
            let handle = OwnedHandle(OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )?);
            let mut path = [0u16; 2048];
            let mut n = path.len() as u32;
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut n,
            )?;
            let path = String::from_utf16_lossy(&path[..n as usize]);
            let file = Path::new(&path)
                .file_stem()
                .context("找不到进程名称")?
                .to_string_lossy()
                .into_owned();
            let [mut born, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
            GetProcessTimes(handle.0, &mut born, &mut exit, &mut kernel, &mut user)?;
            let id = format!(
                "{pid}-{:08x}{:08x}",
                born.dwHighDateTime, born.dwLowDateTime
            );
            Ok(Self {
                handle,
                pid,
                id,
                file,
                image: path.into(),
            })
        }
    }

    pub fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle.0, 0) == WAIT_TIMEOUT }
    }

    pub fn application(&self, active: bool) -> Option<Application> {
        let lower = self.file.to_ascii_lowercase();
        if communication(&lower) {
            return None;
        }
        let known = player_name(&lower);
        let name = match lower.as_str() {
            "samehear" | "audiodg" | "svchost" | "system" | "explorer" | "shellexperiencehost" => {
                return None
            }
            "chrome" => "Google Chrome",
            "msedge" => "Microsoft Edge",
            "firefox" => "Firefox",
            _ => known.unwrap_or(&self.file),
        };
        let browser = matches!(
            lower.as_str(),
            "chrome" | "msedge" | "firefox" | "opera" | "brave" | "vivaldi" | "msedgewebview2"
        );
        Some(Application {
            id: self.id.clone(),
            pid: self.pid,
            name: name.to_string(),
            active,
            browser,
            player: known.is_some(),
        })
    }
}

// Exact executable stems only. The UI and shortcut share this one list.
fn player_name(file: &str) -> Option<&'static str> {
    Some(match file {
        "cloudmusic" => "网易云音乐",
        "qqmusic" => "QQ 音乐",
        "spotify" => "Spotify",
        "vlc" => "VLC 播放器",
        "potplayermini64" | "potplayermini" => "PotPlayer",
        "kugou" => "酷狗音乐",
        "kuwomusic" | "kwmusic" => "酷我音乐",
        "foobar2000" => "foobar2000",
        "music.ui" | "microsoft.media.player" => "媒体播放器",
        "wmplayer" => "Windows Media Player",
        "mpc-hc64" | "mpc-hc" => "MPC-HC",
        "applemusic" => "Apple Music",
        "musicbee" => "MusicBee",
        "mpv" => "mpv",
        "aimp" => "AIMP",
        "lx-music-desktop" => "洛雪音乐",
        "yesplaymusic" => "YesPlayMusic",
        _ => return None,
    })
}

pub(super) fn communication(name: &str) -> bool {
    matches!(
        name,
        "wechat"
            | "weixin"
            | "weixinapp"
            | "wechatapp"
            | "wechatappex"
            | "qq"
            | "qqnt"
            | "tim"
            | "discord"
            | "discordcanary"
            | "discordptb"
            | "oopz"
            | "oopzhelper"
            | "kook"
            | "telegram"
            | "skype"
            | "dingtalk"
            | "wxwork"
            | "wemeetapp"
            | "wecom"
            | "lark"
            | "feishu"
            | "zoom"
            | "ms-teams"
            | "teams"
            | "voicemeeter"
            | "voicemeeterpro"
            | "voicemeeter8"
    )
}

pub(super) fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { Ok(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?) }
}

pub(super) fn free_string(text: PWSTR) -> Result<String> {
    ensure!(!text.is_null(), "设备或会话标识为空");
    unsafe {
        let result = text.to_string();
        CoTaskMemFree(Some(text.as_ptr().cast()));
        Ok(result?)
    }
}

pub(super) fn device_id(device: &IMMDevice) -> Result<String> {
    unsafe { free_string(device.GetId()?) }
}

fn property(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let v = store.GetValue(key).ok()?;
        let text = PropVariantToStringAlloc(&v);
        free_string(text.ok()?).ok().filter(|v| !v.is_empty())
    }
}

pub(super) struct Endpoint {
    pub id: String,
    pub name: String,
    pub interface: String,
    description: String,
}

impl Endpoint {
    pub fn read(device: &IMMDevice) -> Result<Self> {
        let store = unsafe { device.OpenPropertyStore(STGM_READ)? };
        let id = device_id(device)?;
        let name = property(&store, &PKEY_Device_FriendlyName).context("设备没有名称")?;
        let interface = property(&store, &PKEY_DeviceInterface_FriendlyName).unwrap_or_default();
        let description = property(&store, &PKEY_Device_DeviceDesc).unwrap_or_default();
        Ok(Self {
            id,
            name,
            interface,
            description,
        })
    }

    fn vb_interface(&self) -> bool {
        matches!(
            self.interface.to_ascii_lowercase().as_str(),
            "vb-audio virtual cable"
                | "vb-audio cable a"
                | "vb-audio cable b"
                | "vb-audio cable c"
                | "vb-audio cable d"
        )
    }

    // Require BOTH the virtual driver's identity and the expected port.
    // An ordinary speaker renamed "CABLE Input" must never receive the mix.
    pub fn cable_port(&self, is_playback: bool) -> bool {
        if !self.vb_interface() {
            return false;
        }
        let interface = self.interface.to_ascii_lowercase();
        let desc = self.description.to_ascii_lowercase();
        let suffix = if is_playback { " input" } else { " output" };
        // The user-editable friendly name is for display only. In particular,
        // do not confuse the additional 16-channel playback endpoint with stereo.
        let port = interface
            .strip_prefix("vb-audio cable ")
            .map(|tag| format!("cable-{tag}"))
            .unwrap_or_else(|| "cable".into());
        desc == format!("{port}{suffix}") || desc == format!("{}{suffix}", port.replace('-', " "))
    }

    pub fn microphone(&self) -> bool {
        let label =
            format!("{} {} {}", self.interface, self.name, self.description).to_ascii_lowercase();
        ![
            "virtual cable",
            "virtual audio",
            "vb-audio",
            "voicemeeter",
            "cable output",
            "stereo mix",
            "立体声混音",
            "what u hear",
            "loopback",
            "wave out mix",
            "您听到的声音",
            "监听此设备",
        ]
        .iter()
        .any(|word| label.contains(word))
    }

    // A playback endpoint can be renamed. Check all three labels, and reject
    // unknown driver identities instead of offering a possible feedback path.
    pub fn playback(&self) -> bool {
        let label =
            format!("{} {} {}", self.interface, self.description, self.name).to_ascii_lowercase();
        !self.interface.trim().is_empty()
            && !self.description.trim().is_empty()
            && self.microphone()
            && ![
                "virtual",
                "虚拟",
                "cable",
                "samehear",
                "sonar",
                "wave link",
                "waveout mix",
                "elgato sound capture",
                "steam streaming",
                "nvidia broadcast",
                "voicemod",
                "blackhole",
                "vb audio",
                "mix line",
                "audio repeater",
                "steelseries gg",
            ]
            .iter()
            .any(|pattern| label.contains(pattern))
    }
}

fn devices(mm: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<IMMDevice>> {
    unsafe {
        let list = mm.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        Ok((0..list.GetCount()?)
            .filter_map(|i| list.Item(i).ok())
            .collect())
    }
}

fn sessions(device: &IMMDevice, apps: &mut HashMap<u32, Application>) -> Result<()> {
    unsafe {
        let mgr: IAudioSessionManager2 = device
            .Activate(CLSCTX_ALL, None)
            .context("IAudioSessionManager2")?;
        let list = mgr.GetSessionEnumerator().context("GetSessionEnumerator")?;
        let count = list.GetCount()?;
        for i in 0..count {
            let Ok(session) = list.GetSession(i) else {
                continue;
            };
            let Ok(session) = session.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(state) = session.GetState() else {
                continue;
            };
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(pid) = session.GetProcessId() else {
                continue;
            };
            let active = state == AudioSessionStateActive;
            if let Some(app) = apps.get_mut(&pid) {
                app.active |= active;
            } else if let Some(app) = Process::open(pid).ok().and_then(|p| p.application(active)) {
                apps.insert(pid, app);
            }
        }
    }
    Ok(())
}

pub(super) fn lookup_app(id: &str) -> Result<(Process, Application)> {
    let pid = id.split_once('-').context("无效的应用标识")?.0.parse()?;
    let p = Process::open(pid).context("应用已关闭，请重新选择")?;
    ensure!(p.id == id && p.alive(), "应用已重新启动，请重新选择");
    let app = p
        .application(true)
        .context("不能选择通话软件或 SameHear 自身")?;
    Ok((p, app))
}

/// Resolve an existing, eligible source by PID and creation time. The path
/// stays in the native process and is never exposed to the webview.
pub fn application_image(id: &str) -> Option<std::path::PathBuf> {
    Some(lookup_app(id).ok()?.0.image)
}

pub(super) fn find_device(
    mm: &IMMDeviceEnumerator,
    id: &str,
    flow: EDataFlow,
) -> Result<(IMMDevice, Endpoint)> {
    for dev in devices(mm, flow)? {
        if device_id(&dev).as_deref().ok() == Some(id) {
            let ep = Endpoint::read(&dev)?;
            return Ok((dev, ep));
        }
    }
    bail!("所选设备已断开，请重新选择")
}

pub(super) fn playback_device(id: &str) -> Result<(IMMDevice, Device)> {
    let (dev, ep) = find_device(&enumerator()?, id, eRender)?;
    ensure!(ep.playback(), "请选择耳机或扬声器，避免虚拟设备回声");
    Ok((
        dev,
        Device {
            id: ep.id,
            name: ep.name,
            recommended: false,
        },
    ))
}

fn unique_port<'a>(
    port: &Endpoint,
    candidates: &'a [Endpoint],
    playback: bool,
) -> Option<&'a Endpoint> {
    let mut matches = candidates
        .iter()
        .filter(|ep| ep.cable_port(playback) && ep.interface.eq_ignore_ascii_case(&port.interface));
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn matching_return<'a>(output: &Endpoint, candidates: &'a [Endpoint]) -> Option<&'a Endpoint> {
    if !output.cable_port(true) {
        return None;
    }
    unique_port(output, candidates, false)
}

pub(super) fn route_devices(id: &str) -> Result<(IMMDevice, IMMDevice)> {
    let mm = enumerator()?;
    let (dev, ep) = find_device(&mm, id, eRender)?;
    ensure!(ep.cable_port(true), "输出只能选择已识别的虚拟声卡");
    let outputs: Vec<_> = devices(&mm, eRender)?
        .into_iter()
        .filter_map(|d| Endpoint::read(&d).ok())
        .collect();
    ensure!(
        unique_port(&ep, &outputs, true).is_some_and(|p| p.id == id),
        "虚拟声卡播放端不唯一，请重新检测"
    );
    let inputs: Vec<_> = devices(&mm, eCapture)?
        .into_iter()
        .filter_map(|d| Endpoint::read(&d).ok())
        .collect();
    let back = matching_return(&ep, &inputs).context("没有找到唯一对应的虚拟麦克风")?;
    let (recording, confirmed) = find_device(&mm, &back.id, eCapture)?;
    ensure!(
        matching_return(&ep, &[confirmed]).is_some(),
        "虚拟声卡已变更，请重新检测"
    );
    Ok((dev, recording))
}

fn cable_default_warning(output: bool, input: bool) -> Option<String> {
    let hint = match (output, input) {
        (true, true) => "Windows 默认播放和录音都指向虚拟线，其他应用可能收到电脑声音。建议改回耳机和真实麦克风。",
        (true, false) => "Windows 默认输出是虚拟线。建议改回耳机或扬声器，避免转发其他声音。",
        (false, true) => "Windows 默认输入是虚拟线。若只想在通话中使用，请把系统默认输入改回真实麦克风。",
        (false, false) => return None,
    };
    Some(hint.into())
}

// A disabled or not-yet-started driver can have no active endpoints. The
// vendor setup offers to REMOVE an existing installation, so a missing
// pair alone must never trigger an installation prompt.
fn base_cable_registered() -> Option<bool> {
    use windows::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_64KEY,
        },
    };
    let mut key = HKEY::default();
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            windows::core::w!("SYSTEM\\CurrentControlSet\\Services\\VBAudioVACMME"),
            None,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    match result {
        ERROR_SUCCESS => {
            let _ = unsafe { RegCloseKey(key) };
            Some(true)
        }
        ERROR_FILE_NOT_FOUND => Some(false),
        _ => None,
    }
}

fn cable_support(
    paired: bool,
    port: bool,
    registered: impl FnOnce() -> Option<bool>,
) -> CableSupport {
    if paired {
        return CableSupport::Available;
    }
    if port {
        return CableSupport::Incomplete;
    }
    match registered() {
        Some(true) => CableSupport::Incomplete,
        Some(false) => CableSupport::Missing,
        None => CableSupport::Unknown,
    }
}

pub fn inventory() -> Result<Inventory> {
    let _com = Apartment::new()?;
    let mm = enumerator()?;
    let preferred = unsafe { mm.GetDefaultAudioEndpoint(eCapture, eCommunications) }
        .ok()
        .and_then(|d| device_id(&d).ok());
    let default_playback = unsafe { mm.GetDefaultAudioEndpoint(eRender, eMultimedia) }
        .ok()
        .and_then(|d| device_id(&d).ok());
    let default_capture = unsafe { mm.GetDefaultAudioEndpoint(eCapture, eMultimedia) }
        .ok()
        .and_then(|d| device_id(&d).ok());
    let (mut cable_output, mut cable_input) = (false, false);
    let mut info = Inventory::default();
    let mut apps = HashMap::new();
    let mut returns = vec![];
    let mut outputs = vec![];
    let mut cable_port_present = false;
    for d in devices(&mm, eCapture)? {
        let Ok(ep) = Endpoint::read(&d) else { continue };
        cable_port_present |= ep.vb_interface();
        cable_input |= default_capture.as_deref() == Some(&ep.id) && ep.vb_interface();
        if ep.cable_port(false) {
            returns.push(ep);
        } else if ep.microphone() {
            info.microphones.push(Device {
                recommended: preferred.as_deref() == Some(&ep.id),
                id: ep.id,
                name: ep.name,
            });
        }
    }
    let mut queried = 0;
    let mut failed = 0;
    for d in devices(&mm, eRender)? {
        if let Ok(ep) = Endpoint::read(&d) {
            cable_port_present |= ep.vb_interface();
            // The extra 16-channel port can also become the system default.
            cable_output |= default_playback.as_deref() == Some(&ep.id) && ep.vb_interface();
            if ep.cable_port(true) {
                outputs.push(ep);
                continue;
            }
            if ep.playback() {
                info.playback.push(Device {
                    recommended: default_playback.as_deref() == Some(&ep.id),
                    id: ep.id,
                    name: ep.name,
                });
            }
        }
        match sessions(&d, &mut apps) {
            Ok(()) => queried += 1,
            Err(_) => failed += 1,
        }
    }
    for ep in &outputs {
        if unique_port(ep, &outputs, true).is_none() {
            continue;
        }
        if let Some(other) = matching_return(ep, &returns) {
            info.cables.push(Cable {
                id: ep.id.clone(),
                name: ep.name.clone(),
                microphone: other.name.clone(),
                recording_id: other.id.clone(),
            });
        }
    }
    info.cable_support = cable_support(
        !info.cables.is_empty(),
        cable_port_present,
        base_cable_registered,
    );
    info.warning = cable_default_warning(cable_output, cable_input);
    if queried == 0 && info.warning.is_none() {
        info.warning = Some(
            if failed > 0 {
                "Windows 无法读取应用声音列表。请在普通桌面环境运行，再点击刷新。"
            } else {
                "没有找到可用的播放设备。请连接耳机后点击刷新。"
            }
            .to_owned(),
        );
    }
    info.apps = apps.into_values().collect();
    info.apps.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.player.cmp(&a.player))
            .then_with(|| a.name.cmp(&b.name))
            .then(a.pid.cmp(&b.pid))
    });
    info.microphones.sort_by_key(|m| !m.recommended);
    info.playback.sort_by_key(|d| !d.recommended);
    info.cables.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_offer_another_driver_for_disabled_unpaired_or_unknown_devices() {
        assert_eq!(
            cable_support(true, true, || panic!()),
            CableSupport::Available
        );
        assert_eq!(
            cable_support(false, true, || panic!()),
            CableSupport::Incomplete
        );
        assert_eq!(
            cable_support(false, false, || Some(true)),
            CableSupport::Incomplete
        );
        assert_eq!(cable_support(false, false, || None), CableSupport::Unknown);
        assert_eq!(
            cable_support(false, false, || Some(false)),
            CableSupport::Missing
        );
    }

    #[test]
    fn only_exact_known_player_names_qualify_for_quick_sharing() {
        for name in [
            "cloudmusic",
            "qqmusic",
            "kugou",
            "spotify",
            "wmplayer",
            "lx-music-desktop",
            "yesplaymusic",
            "vlc",
            "mpv",
        ] {
            assert!(player_name(name).is_some() && !communication(name));
        }
        for name in [
            "",
            "qq",
            "zoom",
            "wechat",
            "msedge",
            "cloudmusic-helper",
            "myspotify",
            "unknown",
        ] {
            assert!(player_name(name).is_none());
        }
    }

    #[test]
    fn warns_about_changed_defaults_without_offering_the_extra_render_port() {
        let mut ep = Endpoint {
            id: "vb".into(),
            name: "扬声器 (VB-Audio Virtual Cable)".into(),
            interface: "VB-Audio Virtual Cable".into(),
            description: "CABLE Input".into(),
        };
        assert!(ep.cable_port(true));
        ep.description = "CABLE In 16 Ch".into();
        assert!(ep.vb_interface() && !ep.cable_port(true) && !ep.playback());
        assert!(cable_default_warning(false, false).is_none());
        assert!(cable_default_warning(true, false).unwrap().contains("输出"));
        assert!(cable_default_warning(false, true).unwrap().contains("输入"));
        assert!(cable_default_warning(true, true)
            .unwrap()
            .contains("电脑声音"));
    }

    #[test]
    fn rejects_renamed_speaker_and_feedback_inputs() {
        let mut e = Endpoint {
            id: String::new(),
            name: "CABLE Input (VB-Audio Virtual Cable)".into(),
            interface: "Realtek(R) Audio".into(),
            description: "Speakers".into(),
        };
        assert!(!e.cable_port(true));
        e.interface = "VB-Audio Virtual Cable".into();
        e.description = "CABLE Input".into();
        assert!(e.cable_port(true));
        assert!(!e.cable_port(false));
        assert!(!e.microphone());
        e.interface = "Realtek".into();
        e.name = "立体声混音".into();
        assert!(!e.microphone());
    }

    #[test]
    fn playback_rejects_virtual_renamed_and_unknown_endpoints() {
        let mut e = Endpoint {
            id: "a".into(),
            name: "耳机".into(),
            description: "Headphones".into(),
            interface: "Realtek(R) Audio".into(),
        };
        assert!(e.playback());
        for driver in [
            "",
            "VB-Audio Virtual Cable",
            "VB-Audio Cable A",
            "Voicemeeter",
            "Virtual Audio Device",
            "SameHear",
            "SteelSeries Sonar",
            "虚拟声卡",
        ] {
            e.interface = driver.into();
            assert!(!e.playback(), "{driver}");
        }
        e.interface = "Realtek".into();
        e.description = "CABLE Input".into();
        assert!(!e.playback());
        e.description = "Speakers".into();
        e.name = "Loopback".into();
        assert!(!e.playback());
    }

    #[test]
    fn accepts_only_the_matching_virtual_return() {
        let endpoint = |tag: &str, port: &str| Endpoint {
            id: format!("{tag}.{port}"),
            name: "CABLE Output".into(),
            interface: format!("VB-Audio Cable {tag}"),
            description: format!("CABLE-{tag} {port}"),
        };
        let a = endpoint("A", "Input");
        assert!(unique_port(&a, &[endpoint("A", "Input"), endpoint("A", "Input")], true).is_none());
        assert!(unique_port(
            &a,
            &[endpoint("A", "Input"), endpoint("A", "In 16ch")],
            true
        )
        .is_some());
        assert!(matching_return(&a, &[endpoint("B", "Output")]).is_none());
        assert!(matching_return(&a, &[endpoint("A", "Output")]).is_some());
        assert!(matching_return(&a, &[endpoint("A", "Output"), endpoint("A", "Output")]).is_none());
        assert!(!endpoint("A", "In 16ch").cable_port(true));
        let mut mic = endpoint("A", "Output");
        mic.description = "Microphone".into();
        assert!(matching_return(&a, &[mic]).is_none());
    }

    #[test]
    fn stale_or_self_id_is_rejected() {
        assert!(lookup_app("0-invalid").is_err());
        assert!(lookup_app(&format!("{}-anything", std::process::id())).is_err());
    }
}
