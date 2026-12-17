//! Private IAudioMediaType objects, never opened as devices.
use crate::ids::DESC;
use std::{mem::ManuallyDrop, ptr};
use windows::{
    core::{implement, Ref, Result, BOOL},
    Win32::{
        Foundation::E_POINTER,
        Media::{
            Audio::{Apo::*, WAVEFORMATEX},
            Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        },
    },
};

#[implement(IAudioMediaType)]
struct Media {
    wave: WAVEFORMATEX,
    format: UNCOMPRESSEDAUDIOFORMAT,
}

impl IAudioMediaType_Impl for Media_Impl {
    fn IsCompressedFormat(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn IsEqual(&self, other: Ref<IAudioMediaType>) -> Result<u32> {
        let mut f = UNCOMPRESSEDAUDIOFORMAT::default();
        unsafe {
            other.ok()?.GetUncompressedAudioFormat(&mut f)?;
        }
        Ok(if f == self.format {
            AUDIOMEDIATYPE_EQUAL_FORMAT_TYPES
                | AUDIOMEDIATYPE_EQUAL_FORMAT_DATA
                | AUDIOMEDIATYPE_EQUAL_FORMAT_USER_DATA
        } else {
            0
        })
    }
    fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
        ptr::from_ref(&self.wave).cast_mut()
    }
    fn GetUncompressedAudioFormat(&self, out: *mut UNCOMPRESSEDAUDIOFORMAT) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            out.write(self.format);
        }
        Ok(())
    }
}

pub struct Descriptor(pub APO_CONNECTION_DESCRIPTOR);
impl Descriptor {
    pub fn new(rate: u32, channels: u32, max: u32) -> Self {
        let media: IAudioMediaType = Media {
            wave: WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: channels as u16,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * channels * 4,
                nBlockAlign: (4 * channels) as u16,
                wBitsPerSample: 32,
                cbSize: 0,
            },
            format: UNCOMPRESSEDAUDIOFORMAT {
                guidFormatType: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
                dwSamplesPerFrame: channels,
                dwBytesPerSampleContainer: 4,
                dwValidBitsPerSample: 32,
                fFramesPerSecond: rate as f32,
                dwChannelMask: if channels == 1 { 4 } else { 3 },
            },
        }
        .into();
        Self(APO_CONNECTION_DESCRIPTOR {
            Type: APO_CONNECTION_BUFFER_TYPE_ALLOCATED,
            u32MaxFrameCount: max,
            pFormat: ManuallyDrop::new(Some(media)),
            u32Signature: DESC,
            ..Default::default()
        })
    }
    pub fn media(&self) -> &IAudioMediaType {
        self.0.pFormat.as_ref().unwrap()
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.0.pFormat);
        }
    }
}
