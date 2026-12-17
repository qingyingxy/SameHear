//! A one-shot, read-only inventory of the default communications input.
//! This executable never creates an IAudioClient, audio stream, or music bus.
//! --wechat adds a filename hint only for a stable, single-process owner.
//! No paths, endpoint IDs, session IDs or PIDs leave the probe.
#[cfg(not(windows))]
fn main() {
    eprintln!("仅支持 Windows。");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    if let Err(error) = probe::inspect() {
        eprintln!(
            "无法完成只读检查。接收范围未知，禁止发送音乐。HRESULT {:#010x}",
            error.code().0
        );
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod probe {
    use samehear_apo_lab::receiver::{Identity, Owner};
    use std::{
        os::windows::io::{FromRawHandle, OwnedHandle},
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
    };
    use windows::{
        core::{implement, Interface, Ref, Result, PWSTR},
        Win32::{
            Foundation::{FILETIME, S_OK, WAIT_TIMEOUT},
            Media::Audio::{
                eCapture, eCommunications, AudioSessionStateActive, AudioSessionStateExpired,
                AudioSessionStateInactive, Endpoints::IAudioEndpointVolume, IAudioSessionControl,
                IAudioSessionControl2, IAudioSessionManager2, IAudioSessionNotification,
                IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
                PKEY_AudioEndpoint_Disable_SysFx, DEVICE_STATE_ACTIVE, ENDPOINT_SYSFX_DISABLED,
                ENDPOINT_SYSFX_ENABLED,
            },
            System::{
                Com::{
                    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                    StructuredStorage::PropVariantToUInt32, CLSCTX_ALL, COINIT_MULTITHREADED,
                    STGM_READ,
                },
                Threading::{
                    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
                    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                },
                Variant::VT_UI4,
            },
        },
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }

    #[implement(IAudioSessionNotification)]
    struct Created(Arc<AtomicBool>);
    impl IAudioSessionNotification_Impl for Created_Impl {
        fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
            self.0.store(true, Ordering::Release);
            Ok(())
        }
    }

    // SAFETY: Only for strings allocated by the two COM getters used below.
    unsafe fn take_string(s: PWSTR) -> Option<Vec<u16>> {
        if s.is_null() {
            return None;
        }
        let data = unsafe { s.as_wide().to_vec() };
        unsafe { CoTaskMemFree(Some(s.0.cast())) };
        (!data.is_empty()).then_some(data)
    }

    fn is_wechat_filename(path: &str) -> bool {
        let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
        ["WeChat.exe", "Weixin.exe"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
    }

    // A filename is a hint, never an authenticated identity or SFX binding.
    fn wechat_hint(
        active: &[Owner],
        stable: bool,
        lookup: impl FnOnce(u32) -> Option<(u64, Option<bool>)>,
    ) -> Option<bool> {
        let [Owner::Single(id)] = active else {
            return None;
        };
        if !stable || id.pid == 0 || id.process_start == 0 || id.session_instance == 0 {
            return None;
        }
        let (start, matched) = lookup(id.pid)?;
        if start != id.process_start {
            return None;
        }
        matched
    }

    fn process(pid: u32, check_name: bool) -> Result<(u64, Option<bool>)> {
        unsafe {
            let h = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )?;
            let _owner = OwnedHandle::from_raw_handle(h.0);
            let [mut born, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
            GetProcessTimes(h, &mut born, &mut end, &mut kernel, &mut user)?;
            let matches = if check_name {
                let mut buffer = vec![0u16; 32768];
                let mut len = buffer.len() as u32;
                QueryFullProcessImageNameW(
                    h,
                    PROCESS_NAME_WIN32,
                    PWSTR(buffer.as_mut_ptr()),
                    &mut len,
                )?;
                let path = String::from_utf16_lossy(&buffer[..len as usize]);
                Some(is_wechat_filename(&path))
            } else {
                None
            };
            if WaitForSingleObject(h, 0) != WAIT_TIMEOUT {
                return Ok((0, None));
            }
            Ok((
                (u64::from(born.dwHighDateTime) << 32) | u64::from(born.dwLowDateTime),
                matches,
            ))
        }
    }

    fn owner(session: &IAudioSessionControl2, known: &mut Vec<Vec<u16>>) -> Owner {
        let mut pid = 0;
        // GetProcessId's projected Result<u32> discards a second success code
        // for sessions shared by multiple processes. Require S_OK exactly.
        let result = unsafe { (session.vtable().GetProcessId)(session.as_raw(), &mut pid) };
        if result.is_err() {
            return Owner::Unknown;
        }
        if result != S_OK {
            return Owner::MultipleProcesses;
        }
        if pid == 0 {
            return Owner::Unknown;
        }
        let Ok((process_start, _)) = process(pid, false) else {
            return Owner::Unknown;
        };
        if process_start == 0 {
            return Owner::Unknown;
        }
        let id = unsafe {
            session
                .GetSessionInstanceIdentifier()
                .ok()
                .and_then(|id| take_string(id))
        };
        let Some(id) = id else {
            return Owner::Unknown;
        };
        let index = known.iter().position(|s| *s == id).unwrap_or_else(|| {
            known.push(id);
            known.len() - 1
        });
        Owner::Single(Identity {
            pid,
            process_start,
            session_instance: index as u64 + 1,
        })
    }

    fn scan(manager: &IAudioSessionManager2, known: &mut Vec<Vec<u16>>) -> Result<Vec<Owner>> {
        let mut active = Vec::new();
        unsafe {
            let list = manager.GetSessionEnumerator()?;
            let count = list.GetCount()?;
            if count < 0 {
                return Ok(vec![Owner::Unknown]);
            }
            for index in 0..count {
                let session = list.GetSession(index)?.cast::<IAudioSessionControl2>()?;
                let state = session.GetState()?;
                if state == AudioSessionStateActive {
                    active.push(owner(&session, known));
                } else if state != AudioSessionStateExpired && state != AudioSessionStateInactive {
                    active.push(Owner::Unknown);
                }
            }
        }
        Ok(active)
    }

    fn effects(device: &IMMDevice) -> Option<bool> {
        unsafe {
            let props = device.OpenPropertyStore(STGM_READ).ok()?;
            let flag = props.GetValue(&PKEY_AudioEndpoint_Disable_SysFx).ok()?;
            if flag.Anonymous.Anonymous.vt != VT_UI4 {
                return None;
            }
            match PropVariantToUInt32(&flag).ok()? {
                ENDPOINT_SYSFX_ENABLED => Some(true),
                ENDPOINT_SYSFX_DISABLED => Some(false),
                _ => None,
            }
        }
    }

    pub fn inspect() -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let _apartment = Apartment;
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eCapture, eCommunications)?;
            let before = take_string(device.GetId()?);
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let dirty = Arc::new(AtomicBool::new(false));
            let notify: IAudioSessionNotification = Created(dirty.clone()).into();
            manager.RegisterSessionNotification(&notify)?;
            let mut ids = Vec::new();
            let first = scan(&manager, &mut ids);
            let volume: Result<IAudioEndpointVolume> = device.Activate(CLSCTX_ALL, None);
            let muted = volume.and_then(|v| v.GetMute()).ok().map(|v| v.as_bool());
            let fx = effects(&device);
            let second = scan(&manager, &mut ids);
            manager.UnregisterSessionNotification(&notify)?;
            let after = take_string(
                devices
                    .GetDefaultAudioEndpoint(eCapture, eCommunications)?
                    .GetId()?,
            );
            let active = second?;
            let stable = first? == active
                && before.is_some()
                && before == after
                && device.GetState()? == DEVICE_STATE_ACTIVE
                && !dirty.load(Ordering::Acquire);
            let ambiguous = active
                .iter()
                .filter(|o| !matches!(o, Owner::Single(_)))
                .count();
            let label = |v| match v {
                Some(true) => "是",
                Some(false) => "否",
                None => "未知",
            };
            println!(
                "默认通话输入，两次观察一致={}，可见活动会话={}，多进程或无法识别={}",
                label(Some(stable)),
                active.len(),
                ambiguous
            );
            println!("设备静音={}，系统音效开关启用={}", label(muted), label(fx));
            if std::env::args_os().any(|arg| arg == "--wechat") {
                if stable && active.is_empty() {
                    println!("没有可见活动会话，已跳过微信文件名检查。");
                } else {
                    let matched = wechat_hint(&active, stable, |pid| process(pid, true).ok());
                    println!(
                        "唯一活动会话的程序文件名匹配微信={}，仅供观察",
                        label(matched)
                    );
                }
            }
            println!("无接收流对应关系。仅检查元数据，未授权发送。");
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const ONE: Owner = Owner::Single(Identity {
            pid: 3,
            process_start: 4,
            session_instance: 5,
        });

        #[test]
        fn filename_hint_requires_an_exact_basename() {
            for name in [r"C:\Apps\WeChat.exe", "apps/WEIXIN.EXE"] {
                assert!(is_wechat_filename(name));
            }
            for name in [
                "",
                r"C:\WeChat.exe\other.exe",
                "Weixin.exe.bak",
                "WeChatAppEx.exe",
                "MyWeChat.exe",
            ] {
                assert!(!is_wechat_filename(name));
            }
        }

        #[test]
        fn idle_ambiguous_or_unstable_input_skips_filename_lookup() {
            for list in [
                &[][..],
                &[ONE, ONE],
                &[Owner::Unknown],
                &[Owner::MultipleProcesses],
            ] {
                assert_eq!(
                    wechat_hint(list, true, |_| panic!("unexpected lookup")),
                    None
                );
            }
            assert_eq!(
                wechat_hint(&[ONE], false, |_| panic!("unexpected lookup")),
                None
            );
        }

        #[test]
        fn stale_pid_and_query_failure_are_never_a_positive_match() {
            for name_match in [true, false] {
                assert_eq!(
                    wechat_hint(&[ONE], true, |pid| {
                        assert_eq!(pid, 3);
                        Some((4, Some(name_match)))
                    }),
                    Some(name_match)
                );
            }
            for result in [None, Some((4, None)), Some((6, Some(true)))] {
                assert_eq!(wechat_hint(&[ONE], true, |_| result), None);
            }
        }
    }
}
