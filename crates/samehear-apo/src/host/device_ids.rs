//! Optional read-only probe. Select real device metadata with two independent
//! catalog queries, but provide only a synthetic collection and PCM to the DLL.
//! Never call IMMDevice::Activate or create a WASAPI capture stream.
use crate::{
    ids::LAB_CLASS,
    provider::{channel, scan, Controller},
    stream::{initialize_with_collection, Stream},
    transport::CURRENT_STREAM,
};
use samehear_apo_lab::BLOCK;
use windows::{
    core::{implement, Result},
    Win32::{
        Foundation::{E_INVALIDARG, E_UNEXPECTED},
        Media::{
            Audio::{
                eCapture, eCommunications, Apo::IAudioProcessingObject, IMMDevice,
                IMMDeviceCollection, IMMDeviceCollection_Impl, IMMDeviceEnumerator,
                MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
            },
            KernelStreaming::AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS as COMM,
        },
        System::Com::{CoCreateInstance, CoTaskMemFree, IClassFactory, CLSCTX_INPROC_SERVER},
    },
};

#[implement(IMMDeviceCollection)]
struct Collection {
    items: Vec<IMMDevice>,
}
impl IMMDeviceCollection_Impl for Collection_Impl {
    fn GetCount(&self) -> Result<u32> {
        Ok(self.items.len() as u32)
    }
    fn Item(&self, index: u32) -> Result<IMMDevice> {
        self.items
            .get(index as usize)
            .cloned()
            .ok_or(E_INVALIDARG.into())
    }
}

fn id(device: &IMMDevice) -> Result<Vec<u16>> {
    unsafe {
        let p = device.GetId()?;
        if p.is_null() {
            return Err(E_UNEXPECTED.into());
        }
        let result = p.as_wide().to_vec();
        CoTaskMemFree(Some(p.0.cast()));
        if result.is_empty() {
            return Err(E_UNEXPECTED.into());
        }
        Ok(result)
    }
}

pub fn verify(factory: &IClassFactory) -> Result<()> {
    let ctrl = Controller::new(factory);
    let catalog = || -> Result<IMMDeviceEnumerator> {
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
    };
    let default_id =
        id(&unsafe { catalog()?.GetDefaultAudioEndpoint(eCapture, eCommunications)? })?;
    let inputs = unsafe { catalog()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)? };
    let count = unsafe { inputs.GetCount()? };
    let mut chosen = None;
    let mut other = None;
    for i in 0..count {
        let item = unsafe { inputs.Item(i)? };
        if id(&item)? == default_id {
            chosen = Some(item);
        } else {
            other = Some(item);
        }
    }
    let target = chosen.ok_or(E_UNEXPECTED)?;
    let create = |items: Vec<IMMDevice>| -> Result<Stream> {
        let apo: IAudioProcessingObject = unsafe { factory.CreateInstance(None)? };
        initialize_with_collection(
            &apo,
            LAB_CLASS,
            COMM,
            false,
            Some(Collection { items }.into()),
        )?;
        Ok(Stream::lock(apo, 48_000, 1))
    };
    let inactive = create(vec![])?;
    assert!(ctrl.for_input(&default_id).is_err() && ctrl.offer().is_err());
    inactive.expect(0.125);
    // If a second endpoint exists, put it *first* to catch indexing mistakes.
    let mut items: Vec<_> = other.iter().cloned().collect();
    items.push(target.clone());
    let call = create(items)?;
    assert!(ctrl.offer().is_err()); // The synthetic device is not a wildcard.
    assert!(ctrl.for_input(&[b'?' as u16]).is_err());
    let mut second = None;
    if let Some(device) = other {
        let different = id(&device)?;
        assert!(ctrl.for_input(&different).is_err());
        second = Some(create(vec![device])?);
        assert!(ctrl.for_input(&different).is_ok());
    }
    let token = ctrl.for_input(&default_id)?;
    let map = channel(false);
    ctrl.submit(token, CURRENT_STREAM, &map, map.channel().key)?;
    let bus = &map.channel().bus;
    let _watch = bus.authorize_opted_in_stream(0, scan(&map, 0)).unwrap();
    let mut tx = bus.start().unwrap();
    assert!(tx.push(0, &[[0.25; 2]; 3 * BLOCK]));
    call.expect(0.375);
    if let Some(other) = &second {
        other.expect(0.125);
    }
    let duplicate = create(vec![target])?;
    call.expect(0.125);
    duplicate.expect(0.125);
    assert!(bus.revoked() && ctrl.for_input(&default_id).is_err());
    if id(&unsafe { catalog()?.GetDefaultAudioEndpoint(eCapture, eCommunications)? })? != default_id
    {
        return Err(E_UNEXPECTED.into());
    }
    println!("通过 · 只读枚举 {count} 个活动输入，默认通信端点标识两次查询匹配。未打开麦克风。");
    if second.is_some() {
        println!("通过 · 另一个端点对应的模拟流未收到音乐。同端点加入第二条模拟流后音乐停止。");
    } else {
        println!("只有一个输入，跳过不同端点对照。");
    }
    Ok(())
}
