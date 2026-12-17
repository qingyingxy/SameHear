//! The RT side never takes the control mutex, follows a COM pointer, opens
//! a mapping or retains a sample pointer. A rejected block revokes the share.
use crate::{
    effect::Effect_Impl,
    ids::{PROP, PROP2},
};
use std::{ptr, sync::atomic::Ordering::SeqCst};
use windows::Win32::Media::Audio::Apo::*;

fn signature(value: u32) -> bool {
    matches!(value, PROP | PROP2)
}

impl IAudioProcessingObjectRT_Impl for Effect_Impl {
    fn CalcInputFrames(&self, n: u32) -> u32 {
        n
    }
    fn CalcOutputFrames(&self, n: u32) -> u32 {
        n
    }

    fn APOProcess(
        &self,
        ni: u32,
        ins: *const *const APO_CONNECTION_PROPERTY,
        no: u32,
        outs: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        // SAFETY: APOProcess callers provide live property arrays and accessible
        // sample storage for the negotiated duration (possibly in place).
        if !unsafe { self.process_block(ni, ins, no, outs) } {
            #[cfg(feature = "offline-host")]
            if let Some(link) = self.settings.get().and_then(|s| s.link.as_ref()) {
                link.invalidate();
            }
        }
    }
}

impl super::effect::Effect {
    unsafe fn process_block(
        &self,
        ni: u32,
        ins: *const *const APO_CONNECTION_PROPERTY,
        no: u32,
        outs: *mut *mut APO_CONNECTION_PROPERTY,
    ) -> bool {
        if no != 1 || outs.is_null() || !outs.is_aligned() {
            return false;
        }
        let out = unsafe { outs.read() };
        if out.is_null() || !out.is_aligned() {
            return false;
        }
        // Snapshot input before touching output, including for shared properties.
        let input = if ni == 1 && !ins.is_null() && ins.is_aligned() {
            unsafe { ins.read() }
        } else {
            ptr::null()
        };
        let source = if input.is_null() || !input.is_aligned() {
            None
        } else {
            Some(unsafe { input.read() })
        };
        // SAFETY: The writable output property was supplied by the host.
        unsafe {
            (*out).u32ValidFrameCount = 0;
            (*out).u32BufferFlags = BUFFER_INVALID;
        }
        let Some(source) = source else {
            return false;
        };
        let shape = self.shape.load(SeqCst);
        let frames = source.u32ValidFrameCount;
        let channels = shape as u32;
        let dest = unsafe { (*out).pBuffer as *mut f32 };
        let out_sig = unsafe { (*out).u32Signature };
        if !signature(source.u32Signature)
            || !signature(out_sig)
            || frames == 0
            || frames > (shape >> 32) as u32
            || dest.is_null()
            || !dest.is_aligned()
        {
            return false;
        }
        let n = (frames * channels) as usize;
        let src = source.pBuffer as *const f32;
        // SAFETY: Frames were bounded by a negotiated maximum of 20 ms and
        // 2 channels. Silent inputs may have no data, so never read them.
        unsafe {
            match source.u32BufferFlags {
                BUFFER_VALID if !src.is_null() && src.is_aligned() => ptr::copy(src, dest, n),
                BUFFER_SILENT => ptr::write_bytes(dest, 0, n),
                _ => return false,
            }
            if out_sig == PROP2 && source.u32Signature == PROP2 {
                (*out.cast::<APO_CONNECTION_PROPERTY_V2>()).u64QPCTime =
                    (*input.cast::<APO_CONNECTION_PROPERTY_V2>()).u64QPCTime;
            }
            (*out).u32ValidFrameCount = frames;
            (*out).u32BufferFlags = source.u32BufferFlags;
        }
        #[cfg(feature = "offline-host")]
        if let Some(link) = self.settings.get().and_then(|s| s.link.as_ref()) {
            let pcm = unsafe { std::slice::from_raw_parts_mut(dest, n) };
            if link.mix(pcm, source.u32BufferFlags == BUFFER_SILENT) {
                unsafe {
                    (*out).u32BufferFlags = BUFFER_VALID;
                }
            }
        }
        true
    }
}
