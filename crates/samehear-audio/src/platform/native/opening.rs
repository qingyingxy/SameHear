//! A slow driver must not monopolize the mixer. Only the owner of the
//! one-shot receiver can start a prepared stream. Cancellation drops that
//! receiver, so even an Initialize call which returns late cannot start it.
use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const TIMEOUT: Duration = Duration::from_secs(12);
static OPENING: AtomicUsize = AtomicUsize::new(0);

// A cancelled Windows Initialize may take much longer than our application
// timeout to return. Bound outstanding workers, including cancelled attempts.
struct Slot(&'static AtomicUsize);
impl Slot {
    fn reserve(counter: &'static AtomicUsize) -> Result<Self> {
        counter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 8).then_some(n + 1)
            })
            .map_err(|_| anyhow::anyhow!("音频驱动仍在响应之前的请求，请稍后重试"))?;
        Ok(Self(counter))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Prepared {
    client: IAudioClient,
    pair: Option<IMMDevice>,
}

// SAFETY: Prepared is private to this module. Both ends of its channel
// explicitly join this process's single COM MTA. Ownership moves once, no
// concurrent calls, and neither GetService nor Start has run on the sender.
// IMMDevice has no proxy on some systems, so marshaling it across apartments
// with an agile reference is not supported. The non-Send guard in Opening
// pins the receiving end (including release on cancellation) to its MTA.
unsafe impl Send for Prepared {}

pub(crate) struct Opening {
    rx: Receiver<Result<Prepared>>,
    since: Instant,
    input: Option<Input>,
    local_output: bool,
    _owner: Arc<()>,
    // Must outlive the receiver and any unconsumed Prepared.
    _apt: Apartment,
}

impl Opening {
    fn spawn(id: String, input: Option<Input>, expected: Option<String>) -> Result<Self> {
        Self::prepare(id, input, expected, false)
    }

    fn prepare(
        id: String,
        input: Option<Input>,
        expected: Option<String>,
        local_output: bool,
    ) -> Result<Self> {
        let receiver_apt = Apartment::new()?;
        let slot = Slot::reserve(&OPENING)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let since = Instant::now();
        let owner = Arc::new(());
        let permit = Arc::downgrade(&owner);
        std::thread::Builder::new()
            .name("samehear-device".into())
            .spawn(move || {
                let _slot = slot;
                let valid = || permit.strong_count() > 0 && since.elapsed() < TIMEOUT;
                let apartment = match Apartment::new() {
                    Ok(apt) => apt,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                let result = (|| -> Result<Prepared> {
                    ensure!(valid(), "设备连接已取消");
                    let (device, pair) = match input {
                        Some(Input::Microphone) => {
                            let (dev, ep) =
                                catalog::find_device(&catalog::enumerator()?, &id, eCapture)?;
                            ensure!(ep.microphone(), "请使用真实麦克风，避免回声");
                            (dev, None)
                        }
                        Some(Input::Playback) => (catalog::playback_device(&id)?.0, None),
                        // The test accepts a render ID only. The return must be
                        // derived from the same, unambiguous VB-CABLE pair.
                        #[cfg(test)]
                        Some(Input::CableReturn) => (catalog::route_devices(&id)?.1, None),
                        None if local_output => (catalog::playback_device(&id)?.0, None),
                        None => {
                            let (dev, paired) = catalog::route_devices(&id)?;
                            if let Some(expected) = expected {
                                ensure!(
                                    catalog::device_id(&paired)? == expected,
                                    "虚拟麦克风已更换"
                                );
                            }
                            (dev, Some(paired))
                        }
                        _ => anyhow::bail!("设备类型无效"),
                    };
                    ensure!(valid(), "设备连接已取消");
                    let client = if let Some(input) = input {
                        let client = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None)? };
                        ensure!(valid(), "设备连接已取消");
                        Capture::initialize(&client, input)?;
                        client
                    } else {
                        Render::initialize(&device)?
                    };
                    Ok(Prepared { client, pair })
                })();
                if valid() {
                    let _ = tx.send(result);
                } else {
                    drop(result);
                }
                drop(tx);
                drop(apartment);
            })?;
        Ok(Self {
            rx,
            since,
            input,
            local_output,
            _owner: owner,
            _apt: receiver_apt,
        })
    }

    pub fn microphone(id: &str) -> Result<Self> {
        ensure!(!id.is_empty(), "请先选择真实麦克风");
        Self::spawn(id.to_owned(), Some(Input::Microphone), None)
    }

    pub fn playback(id: &str) -> Result<Self> {
        Self::spawn(id.to_owned(), Some(Input::Playback), None)
    }

    pub fn cable(id: &str, expected: Option<String>) -> Result<Self> {
        ensure!(!id.is_empty(), "请先选择虚拟线");
        Self::spawn(id.to_owned(), None, expected)
    }

    /// Local audition never resolves a default or a virtual endpoint.
    pub fn speaker(id: &str) -> Result<Self> {
        ensure!(!id.is_empty(), "请选择试听耳机或扬声器");
        Self::prepare(id.to_owned(), None, None, true)
    }

    pub fn listen(&self) -> Result<Option<Render>> {
        ensure!(self.local_output, "试听输出无效");
        let Some(ready) = self.poll()? else {
            return Ok(None);
        };
        ensure!(ready.pair.is_none(), "试听不能使用虚拟线");
        Render::connect(ready.client).map(Some)
    }

    fn poll(&self) -> Result<Option<Prepared>> {
        ensure!(
            self.since.elapsed() < TIMEOUT,
            "设备连接超时，请刷新后重新连接"
        );
        match self.rx.try_recv() {
            Ok(result) => result.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => anyhow::bail!("设备连接中断，请重新连接"),
        }
    }

    pub fn capture(&self, valid: impl Fn() -> bool) -> Result<Option<Capture>> {
        let Some(ready) = self.poll()? else {
            return Ok(None);
        };
        let input = self.input.context("无效的采集请求")?;
        Capture::connect(ready.client, input, || {
            valid() && self.since.elapsed() < TIMEOUT
        })
        .map(Some)
    }

    pub fn render(&self) -> Result<Option<Render>> {
        ensure!(!self.local_output, "通话输出无效");
        let Some(ready) = self.poll()? else {
            return Ok(None);
        };
        let pair = ready.pair.context("缺少虚拟输入")?;
        ensure!(
            unsafe { pair.GetState()? } == DEVICE_STATE_ACTIVE,
            "虚拟麦克风已断开"
        );
        let mut output = Render::connect(ready.client)?;
        output.paired = Some(pair);
        Ok(Some(output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_stuck_driver_cannot_create_unbounded_workers() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let busy: Vec<_> = (0..8).map(|_| Slot::reserve(&COUNT).unwrap()).collect();
        assert!(Slot::reserve(&COUNT).is_err());
        drop(busy);
        assert!(Slot::reserve(&COUNT).is_ok());
    }

    #[test]
    #[ignore = "synthetic 440 Hz burst through one verified idle VB-CABLE, no physical devices"]
    fn windows_async_virtual_pair() -> Result<()> {
        let _apt = Apartment::new()?;
        let inventory = catalog::inventory()?;
        ensure!(inventory.cables.len() == 1, "需要唯一的虚拟线");
        let route = &inventory.cables[0];
        let (out, input) = catalog::route_devices(&route.id)?;
        let usage = ProbeUsage::new(&out, &input)?;
        usage.check(false)?;
        // Optional cold-driver measurement. Never starts a capture. The
        // actual asynchronous path below retains the production timeout.
        if std::env::var_os("SAMEHEAR_MEASURE_COLD_LINE").is_some() {
            let start = Instant::now();
            let client = unsafe { input.Activate::<IAudioClient>(CLSCTX_ALL, None)? };
            Capture::initialize(&client, Input::CableReturn)?;
            println!(
                "cold virtual input Initialize {} ms (no Start)",
                start.elapsed().as_millis()
            );
            drop(client);
            usage.check(false)?;
        }
        // A prepared but cancelled client never gets a GetService or Start.
        drop(Opening::cable(&route.id, Some(route.recording_id.clone()))?);
        let start = Instant::now();
        let render = Opening::cable(&route.id, Some(route.recording_id.clone()))?;
        let mut render = loop {
            if let Some(r) = render.render().context("async render")? {
                break r;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        println!("async render {} ms", start.elapsed().as_millis());
        usage.check(false)?;
        let input = Opening::spawn(route.id.clone(), Some(Input::CableReturn), None)?;
        let mut input = loop {
            if let Some(c) = input
                .capture(|| usage.check(false).is_ok())
                .context("async return")?
            {
                break c;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        usage.check(true)?;
        println!("async setup {} ms", start.elapsed().as_millis());
        let mut sent = 0;
        let mut heard = 0;
        let mut peak = 0_f32;
        let time = Instant::now();
        while time.elapsed() < Duration::from_millis(2200) {
            usage.check(true)?;
            input.read(|f| {
                peak = peak.max(f[0].abs());
                heard += usize::from(f[0].abs() > 0.01);
            })?;
            render.fill(|buf| {
                for frame in buf {
                    let t = sent as f32 / RATE as f32;
                    *frame = [if t < 1. {
                        0.08 * (std::f32::consts::TAU * 440. * t).sin()
                    } else {
                        0.
                    }; 2];
                    sent += 1;
                }
            })?;
            render.event.wait(8);
        }
        usage.check(true)?;
        println!(
            "virtual return: audible={heard}, peak={peak:.4}, gaps={}",
            render.gaps + input.gaps
        );
        ensure!(heard > RATE as usize / 2 && peak < 0.5, "未收到预期合成音");
        Ok(())
    }
    #[test]
    fn timeout_and_discard_do_not_wait_for_the_driver() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut pending = Opening {
            rx,
            since: Instant::now(),
            input: None,
            local_output: false,
            _owner: Arc::new(()),
            _apt: Apartment::new().unwrap(),
        };
        assert!(pending.render().unwrap().is_none());
        pending.since -= TIMEOUT;
        assert!(pending.render().is_err());
        drop(pending);
        assert!(tx
            .try_send(Err(anyhow::anyhow!("late completion")))
            .is_err());
    }
}
