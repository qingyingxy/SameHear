use crate::{
    ids::{DESC, EFFECT, PROP, PROP2},
    media::Descriptor,
};
use std::{
    mem::{size_of, ManuallyDrop},
    ptr,
};
use windows::{
    core::{Interface, Result, GUID},
    Win32::{
        Foundation::HANDLE,
        Media::Audio::{Apo::*, IMMDeviceCollection},
        System::Com::{CoTaskMemFree, IClassFactory},
    },
};

pub fn initialize(
    apo: &IAudioProcessingObject,
    class: GUID,
    mode: GUID,
    discovery: bool,
) -> Result<()> {
    initialize_with_collection(apo, class, mode, discovery, None)
}
pub fn initialize_with_collection(
    apo: &IAudioProcessingObject,
    class: GUID,
    mode: GUID,
    discovery: bool,
    devices: Option<IMMDeviceCollection>,
) -> Result<()> {
    let mut data = APOInitSystemEffects3 {
        APOInit: APOInitBaseStruct {
            cbSize: size_of::<APOInitSystemEffects3>() as u32,
            clsid: class,
        },
        pDeviceCollection: ManuallyDrop::new(devices),
        AudioProcessingMode: mode,
        InitializeForDiscoveryOnly: discovery.into(),
        ..Default::default()
    };
    unsafe {
        let hr = (apo.vtable().Initialize)(
            apo.as_raw(),
            data.APOInit.cbSize,
            ptr::from_ref(&data).cast(),
        );
        ManuallyDrop::drop(&mut data.pDeviceCollection);
        hr.ok()
    }
}

pub struct Stream {
    pub apo: IAudioProcessingObject,
    pub cfg: IAudioProcessingObjectConfiguration,
    pub rt: IAudioProcessingObjectRT,
    pub channels: usize,
    pub frames: usize,
}

impl Stream {
    pub fn new(
        factory: &IClassFactory,
        class: GUID,
        mode: GUID,
        discovery: bool,
        rate: u32,
        channels: u32,
    ) -> Self {
        let apo: IAudioProcessingObject = unsafe { factory.CreateInstance(None).unwrap() };
        initialize(&apo, class, mode, discovery).unwrap();
        Self::lock(apo, rate, channels)
    }
    pub fn lock(apo: IAudioProcessingObject, rate: u32, channels: u32) -> Self {
        let cfg: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
        let rt: IAudioProcessingObjectRT = apo.cast().unwrap();
        let d = Descriptor::new(rate, channels, rate / 50);
        assert_eq!(d.0.u32Signature, DESC);
        unsafe {
            apo.IsInputFormatSupported(None, d.media()).unwrap();
            apo.IsOutputFormatSupported(d.media(), d.media()).unwrap();
            cfg.LockForProcess(&[&d.0], &[&d.0]).unwrap();
            assert_eq!(apo.GetInputChannelCount().unwrap(), channels);
        }
        Self {
            apo,
            cfg,
            rt,
            channels: channels as usize,
            frames: rate as usize / 100,
        }
    }
    pub fn state(&self, event: Option<HANDLE>) -> Option<AUDIO_SYSTEMEFFECT_STATE> {
        let fx: IAudioSystemEffects3 = self.apo.cast().unwrap();
        let mut list = ptr::null_mut();
        let mut count = u32::MAX;
        unsafe {
            fx.GetControllableSystemEffectsList(&mut list, &mut count, event)
                .unwrap();
            if count == 0 {
                assert!(list.is_null());
                return None;
            }
            assert_eq!(count, 1);
            let item = list.read();
            CoTaskMemFree(Some(list.cast()));
            assert_eq!(item.id, EFFECT);
            assert!(item.canSetState.as_bool());
            Some(item.state)
        }
    }
    pub fn switch(&self, state: AUDIO_SYSTEMEFFECT_STATE) -> Result<()> {
        let fx: IAudioSystemEffects3 = self.apo.cast()?;
        unsafe { fx.SetAudioSystemEffectState(EFFECT, state) }
    }
    pub fn block(
        &self,
        data: &mut [f32],
        flag: APO_BUFFER_FLAGS,
        in_place: bool,
    ) -> APO_BUFFER_FLAGS {
        assert!(data.len().is_multiple_of(self.channels));
        let frames = data.len() / self.channels;
        let mut separate = if in_place {
            vec![]
        } else {
            vec![f32::NAN; data.len()]
        };
        let sig = if in_place { PROP } else { PROP2 };
        let input = APO_CONNECTION_PROPERTY_V2 {
            property: APO_CONNECTION_PROPERTY {
                pBuffer: if flag == BUFFER_SILENT {
                    0
                } else {
                    data.as_mut_ptr() as usize
                },
                u32ValidFrameCount: frames as u32,
                u32BufferFlags: flag,
                u32Signature: sig,
            },
            u64QPCTime: 0x1234567812345678,
        };
        let mut out = APO_CONNECTION_PROPERTY_V2 {
            property: APO_CONNECTION_PROPERTY {
                pBuffer: if in_place {
                    data.as_mut_ptr() as usize
                } else {
                    separate.as_mut_ptr() as usize
                },
                u32Signature: sig,
                ..Default::default()
            },
            u64QPCTime: 0,
        };
        unsafe {
            self.rt.APOProcess(
                1,
                &ptr::from_ref(&input.property),
                1,
                &mut ptr::from_mut(&mut out.property),
            );
        }
        if out.property.u32BufferFlags == BUFFER_INVALID {
            assert_eq!(out.property.u32ValidFrameCount, 0);
            return BUFFER_INVALID;
        }
        assert_eq!(out.property.u32ValidFrameCount as usize, frames);
        if !in_place {
            assert_eq!(out.u64QPCTime, input.u64QPCTime);
            data.copy_from_slice(&separate);
        }
        out.property.u32BufferFlags
    }

    pub fn expect(&self, level: f32) {
        let mut pcm = vec![0.125; self.channels * self.frames];
        assert_eq!(self.block(&mut pcm, BUFFER_VALID, true), BUFFER_VALID);
        assert!(
            pcm.iter().all(|x| (*x - level).abs() < 2e-6),
            "expected {level} got {}",
            pcm[0]
        );
    }
}
