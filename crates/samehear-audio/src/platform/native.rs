//! Streaming services are created, used and released on one MTA worker.
//! Device initialization can block, so an unopened client may cross the
//! thread boundary within the same COM MTA, before any GetService/Start.
mod opening;
use super::catalog::{self, Process};
use crate::{Frame, Mixer, RATE};
use anyhow::{ensure, Context, Result};
pub(super) use opening::Opening;
use std::{
    mem::{size_of, ManuallyDrop},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle as SystemHandle},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{implement, w, Interface, Ref, HRESULT, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE, S_OK},
        Media::Audio::*,
        System::{
            Com::{
                CoInitializeEx, CoUninitialize,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
                BLOB, CLSCTX_ALL, COINIT_MULTITHREADED,
            },
            Threading::{
                AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
                SetEvent, WaitForMultipleObjects, WaitForSingleObject,
            },
            Variant::VT_BLOB,
        },
    },
};

pub(super) struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);
impl Apartment {
    pub fn new() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

/// Give the streaming thread a multimedia scheduling reservation for the
/// lifetime of the stream only. Machines without MMCSS keep normal priority.
/// The AVRT token must be returned on the registering thread, not closed.
pub(super) struct AudioTask(HANDLE);
impl AudioTask {
    pub(super) fn enter() -> Option<Self> {
        let mut index = 0;
        unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut index) }
            .ok()
            .map(Self)
    }
}
impl Drop for AudioTask {
    fn drop(&mut self) {
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

pub(super) struct OwnedHandle(pub HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
impl OwnedHandle {
    pub(super) fn event() -> Result<Self> {
        unsafe { Ok(Self(CreateEventW(None, false, false, PCWSTR::null())?)) }
    }
    pub fn wait(&self, ms: u32) {
        unsafe {
            WaitForSingleObject(self.0, ms);
        }
    }
}

// An auto-reset event interrupts a device wait for mute, stop and gain
// changes. The channel, not the event, owns the ordered command queue.
pub(super) struct ControlWake(SystemHandle);

impl ControlWake {
    pub fn new() -> Result<Self> {
        unsafe {
            let raw = CreateEventW(None, false, false, PCWSTR::null())?;
            Ok(Self(SystemHandle::from_raw_handle(raw.0)))
        }
    }

    pub fn signal(&self) {
        // A missed notification still falls back to the bounded audio timeout.
        let _ = unsafe { SetEvent(HANDLE(self.0.as_raw_handle())) };
    }

    pub fn wait(&self, device: Option<&OwnedHandle>) {
        let control = HANDLE(self.0.as_raw_handle());
        unsafe {
            if let Some(device) = device {
                WaitForMultipleObjects(&[control, device.0], false, 10);
            } else {
                WaitForSingleObject(control, 5);
            }
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completed(Arc<AtomicBool>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Completed_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        self.0.store(true, Ordering::Release);
        Ok(())
    }
}

pub(super) struct Pending {
    op: IActivateAudioInterfaceAsyncOperation,
    done: Arc<AtomicBool>,
    since: Instant,
    _params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
    // windows-rs drops PROPVARIANT with PropVariantClear. The VT_BLOB
    // here is borrowed from _params, not a separate COM allocation.
    _variant: Box<ManuallyDrop<PROPVARIANT>>,
}

impl Pending {
    pub fn new(process: &Process) -> Result<Self> {
        ensure!(process.alive(), "目标应用已退出");
        let mut params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: process.pid,
                    // Never exclude the target or silently switch to desktop loopback.
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        });
        // This VT_BLOB borrows the parameters above. It must not be PropVariantClear'd.
        let variant = Box::new(ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    Anonymous: PROPVARIANT_0_0_0 {
                        blob: BLOB {
                            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                            pBlobData: (&mut *params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
                        },
                    },
                    ..Default::default()
                }),
            },
        }));
        let done = Arc::new(AtomicBool::new(false));
        let handler: IActivateAudioInterfaceCompletionHandler = Completed(done.clone()).into();
        let op = unsafe {
            ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&**variant),
                &handler,
            )?
        };
        Ok(Self {
            op,
            done,
            since: Instant::now(),
            _params: params,
            _variant: variant,
        })
    }

    pub fn poll(&self, valid: impl Fn() -> bool) -> Result<Option<Capture>> {
        if !self.done.load(Ordering::Acquire) {
            ensure!(
                self.since.elapsed() < Duration::from_secs(8),
                "等待 Windows 应用采集超时"
            );
            return Ok(None);
        }
        let mut result = HRESULT(0);
        let mut obj = None;
        unsafe {
            self.op.GetActivateResult(&mut result, &mut obj)?;
        }
        result.ok()?;
        let client: IAudioClient = obj.context("Windows 未返回音频接口")?.cast()?;
        Ok(Some(Capture::start_if(client, Input::Process, valid)?))
    }
}

fn format(channels: u16) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: channels,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4 * channels as u32,
        nBlockAlign: 4 * channels,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

const CONVERT: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
const EVENTS: u32 = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_NOPERSIST;

#[derive(Clone, Copy)]
enum Input {
    Process,
    Playback,
    Microphone,
    CableReturn,
    #[cfg(test)]
    StereoReturn,
}

impl Input {
    fn stereo(self) -> bool {
        match self {
            Self::Process | Self::Playback => true,
            Self::Microphone | Self::CableReturn => false,
            #[cfg(test)]
            Self::StereoReturn => true,
        }
    }

    fn flags(self) -> u32 {
        match self {
            // The virtual process client does not implement GetMixFormat.
            Self::Process => AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            Self::Playback => EVENTS | CONVERT | AUDCLNT_STREAMFLAGS_LOOPBACK,
            Self::Microphone | Self::CableReturn => EVENTS | CONVERT,
            #[cfg(test)]
            Self::StereoReturn => EVENTS | CONVERT,
        }
    }
}

pub(super) struct Capture {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    pub event: OwnedHandle,
    input: Input,
    pub gaps: u64,
    pub packets: u64,
}

impl Capture {
    /// A third observation point for the opt-in synthetic line test only.
    /// Route validation excludes physical playback and capture devices.
    #[cfg(test)]
    pub(super) fn cable_taps(id: &str, usage: &ProbeUsage) -> Result<(Self, Self)> {
        let (output, capture) = catalog::route_devices(id)?;
        usage.check(true)?;
        let client = unsafe { output.Activate::<IAudioClient>(CLSCTX_ALL, None)? };
        let tap = Self::start(client, Input::Playback)?;
        let stereo = Self::start(
            unsafe { capture.Activate(CLSCTX_ALL, None)? },
            Input::StereoReturn,
        )?;
        usage.check(true)?;
        Ok((tap, stereo))
    }

    #[cfg(test)]
    fn start(client: IAudioClient, input: Input) -> Result<Self> {
        Self::start_if(client, input, || true)
    }

    fn start_if(client: IAudioClient, input: Input, valid: impl Fn() -> bool) -> Result<Self> {
        ensure!(valid(), "采集请求已取消");
        Self::initialize(&client, input)?;
        Self::connect(client, input, valid)
    }

    fn initialize(client: &IAudioClient, input: Input) -> Result<()> {
        let fmt = format(if input.stereo() { 2 } else { 1 });
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                input.flags(),
                if matches!(input, Input::Process) {
                    0
                } else {
                    400_000
                },
                0,
                &fmt,
                None,
            )?;
        }
        Ok(())
    }

    fn connect(client: IAudioClient, input: Input, valid: impl Fn() -> bool) -> Result<Self> {
        let event = OwnedHandle::event()?;
        unsafe {
            client.SetEventHandle(event.0)?;
            let capture = client.GetService::<IAudioCaptureClient>()?;
            ensure!(valid(), "采集请求已取消");
            client.Start()?;
            Ok(Self {
                capture,
                client,
                event,
                input,
                gaps: 0,
                packets: 0,
            })
        }
    }

    pub fn drain(&mut self, mixer: &mut Mixer) -> Result<()> {
        let app = self.input.stereo();
        self.read(|frame| {
            if app {
                mixer.push_app(frame)
            } else {
                mixer.push_mic(frame)
            }
        })
    }

    pub fn read(&mut self, mut emit: impl FnMut(Frame)) -> Result<()> {
        // Cap work after a stall. Never pass a pointer outside the packet lifetime.
        for _ in 0..32 {
            unsafe {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut buf = std::ptr::null_mut();
                let (mut n, mut flags) = (0, 0);
                self.capture
                    .GetBuffer(&mut buf, &mut n, &mut flags, None, None)?;
                if n == 0 {
                    break;
                }
                if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 && self.packets != 0
                {
                    self.gaps += 1;
                }
                self.packets += 1;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || buf.is_null();
                let samples = buf.cast::<f32>();
                for i in 0..n as usize {
                    let frame = if silent {
                        [0.; 2]
                    } else if self.input.stereo() {
                        [
                            samples.add(i * 2).read_unaligned(),
                            samples.add(i * 2 + 1).read_unaligned(),
                        ]
                    } else {
                        [samples.add(i).read_unaligned(); 2]
                    };
                    emit(frame);
                }
                self.capture.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

pub(super) struct Render {
    render: IAudioRenderClient,
    client: IAudioClient,
    pub event: OwnedHandle,
    size: u32,
    paired: Option<IMMDevice>,
    checked: Instant,
    last_write: Option<Instant>,
    pub gaps: u64,
    _task: Option<AudioTask>,
}

/// Inspect only session metadata on a validated virtual pair. Never activate
/// the default input or fall back to a different device when inspection fails.
pub(super) struct ProbeUsage([IAudioSessionManager2; 2]);

impl ProbeUsage {
    fn new(output: &IMMDevice, capture: &IMMDevice) -> Result<Self> {
        Ok(Self(unsafe {
            [
                output.Activate(CLSCTX_ALL, None)?,
                capture.Activate(CLSCTX_ALL, None)?,
            ]
        }))
    }

    pub fn check(&self, started: bool) -> Result<()> {
        use windows::Win32::Media::Audio::{
            AudioSessionStateActive as ACTIVE, AudioSessionStateExpired as EXPIRED,
            AudioSessionStateInactive as INACTIVE,
        };
        const BUSY: &str = "虚拟线正在使用，请先结束通话、录制和其他音频转发";
        for manager in &self.0 {
            unsafe {
                let list = manager.GetSessionEnumerator()?;
                let count = list.GetCount()?;
                ensure!((0..=128).contains(&count), "无法核对虚拟线会话");
                for index in 0..count {
                    let session = list.GetSession(index)?;
                    match session.GetState()? {
                        INACTIVE | EXPIRED => continue,
                        ACTIVE => (),
                        _ => anyhow::bail!("无法判断虚拟线是否空闲"),
                    }
                    ensure!(started, BUSY);
                    let control: IAudioSessionControl2 = session.cast()?;
                    let mut pid = 0;
                    // Multi-process success is ambiguous. Only allow our own PID.
                    let hr = (control.vtable().GetProcessId)(control.as_raw(), &mut pid);
                    ensure!(hr == S_OK && pid == std::process::id(), BUSY);
                }
            }
        }
        Ok(())
    }
}

fn output_starved(size: u32, available: u32, since_write: Option<Duration>) -> bool {
    // An empty render queue alone may be a normal wake-up at the buffer
    // boundary. Also require a late write and ignore startup/pre-fill.
    size > 0
        && available == size
        && since_write.is_some_and(|elapsed| {
            elapsed > Duration::from_secs_f64(size as f64 / RATE as f64) + Duration::from_millis(2)
        })
}

impl Render {
    /// The return is derived from the validated virtual playback endpoint.
    /// No arbitrary capture endpoint (including the default mic) is accepted.
    pub fn diagnostic_pair(
        id: &str,
        valid: impl Fn() -> bool,
    ) -> Result<(Self, Capture, ProbeUsage)> {
        let (device, paired) = catalog::route_devices(id)?;
        let usage = ProbeUsage::new(&device, &paired).context("无法读取虚拟线占用状态")?;
        usage.check(false)?;
        ensure!(valid(), "虚拟线检测已取消或连接超时");
        let mut render = Self::prepare(&device).context("无法连接虚拟线播放端")?;
        ensure!(valid(), "虚拟线检测已取消或连接超时");
        let client: IAudioClient = unsafe { paired.Activate(CLSCTX_ALL, None)? };
        let capture = Capture::start_if(client, Input::CableReturn, valid)
            .context("无法连接虚拟麦克风，请检查设备及录音权限")?;
        // No signal has been sent yet. Another client could have joined
        // while WASAPI was opening either end of the selected line.
        usage.check(true)?;
        render.paired = Some(paired);
        Ok((render, capture, usage))
    }

    // Only the explicit CLI probe can look up the default render endpoint.
    // In-app audition always requires a specific physical endpoint.
    pub(super) fn probe_output() -> Result<Self> {
        let device =
            unsafe { catalog::enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia)? };
        let ep = catalog::Endpoint::read(&device)?;
        ensure!(ep.playback(), "请先将测试声音的播放设备选为耳机");
        Self::prepare(&device)
    }

    fn prepare(device: &IMMDevice) -> Result<Self> {
        Self::connect(Self::initialize(device)?)
    }

    fn initialize(device: &IMMDevice) -> Result<IAudioClient> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                EVENTS | CONVERT,
                300_000,
                0,
                &format(2),
                None,
            )?;
            Ok(client)
        }
    }

    fn connect(client: IAudioClient) -> Result<Self> {
        let event = OwnedHandle::event()?;
        unsafe {
            client.SetEventHandle(event.0)?;
            let size = client.GetBufferSize()?;
            let render = client.GetService::<IAudioRenderClient>()?;
            let task = AudioTask::enter();
            Ok(Self {
                render,
                client,
                event,
                size,
                paired: None,
                checked: Instant::now(),
                last_write: None,
                gaps: 0,
                _task: task,
            })
        }
    }

    #[cfg(test)]
    pub(super) fn scheduled(&self) -> bool {
        self._task.is_some()
    }

    pub fn capacity(&self) -> usize {
        self.size as usize
    }

    pub fn fill(&mut self, mut mix: impl FnMut(&mut [Frame])) -> Result<()> {
        unsafe {
            if self.checked.elapsed() >= Duration::from_millis(250) {
                if let Some(paired) = &self.paired {
                    ensure!(
                        paired.GetState()? == DEVICE_STATE_ACTIVE,
                        "虚拟麦克风已断开"
                    );
                }
                self.checked = Instant::now();
            }
            // Connecting the other end of the cable or opening a source can
            // take much longer than our 30 ms buffer. Start the render clock
            // only once the pump is ready to service the very next event.
            if self.last_write.is_none() {
                self.render.GetBuffer(self.size)?;
                self.render
                    .ReleaseBuffer(self.size, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
                self.client.Start()?;
                self.last_write = Some(Instant::now());
                return Ok(());
            }
            let n = self.size.saturating_sub(self.client.GetCurrentPadding()?);
            if n == 0 {
                return Ok(());
            }
            if output_starved(self.size, n, self.last_write.map(|t| t.elapsed())) {
                self.gaps += 1;
            }
            let buf = self.render.GetBuffer(n)?;
            if buf.is_null() || buf.align_offset(std::mem::align_of::<Frame>()) != 0 {
                self.render
                    .ReleaseBuffer(n, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
                anyhow::bail!("输出设备缓冲区无效")
            }
            // WASAPI owns a contiguous buffer of exactly n stereo samples.
            // Initialize before constructing a Rust slice over the memory.
            buf.write_bytes(0, n as usize * size_of::<Frame>());
            mix(std::slice::from_raw_parts_mut(
                buf.cast::<Frame>(),
                n as usize,
            ));
            self.render.ReleaseBuffer(n, 0)?;
            self.last_write = Some(Instant::now());
            Ok(())
        }
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = self.client.Reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_output_requires_a_drained_queue_and_a_previous_write() {
        let late = Some(Duration::from_millis(50));
        assert!(!output_starved(1440, 1440, None));
        assert!(!output_starved(1440, 480, late));
        assert!(!output_starved(1440, 1440, Some(Duration::from_millis(30))));
        assert!(output_starved(1440, 1440, late));
        assert!(!output_starved(4800, 4800, late));
    }
}
