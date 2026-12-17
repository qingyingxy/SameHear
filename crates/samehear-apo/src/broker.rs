//! Private broker for the streams that this synthetic host created. Opaque
//! endpoint IDs select a device, never a client, session or interlocutor.
use crate::{
    effect::Format,
    offline::Link,
    transport::{IOfflineController_Impl, Mapping, StreamView, CURRENT_STREAM},
    Factory_Impl,
};
use samehear_apo_lab::{Key, Mode, Reader};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    sync::{Arc, Mutex, MutexGuard},
};
use windows::{
    core::{Result, GUID, HRESULT},
    Win32::{
        Foundation::{
            DuplicateHandle, DUPLICATE_SAME_ACCESS, E_ACCESSDENIED, E_POINTER, E_UNEXPECTED, HANDLE,
        },
        System::{
            Com::CoCreateGuid, SystemInformation::GetTickCount64, Threading::GetCurrentProcess,
        },
    },
};

struct Entry {
    link: Arc<Link>,
    format: Format,
    offered: Option<(GUID, u64)>,
    bound: Option<Binding>,
}

struct Binding {
    id: GUID,
    map: Arc<Mapping>,
    started: u64,
}

fn timely(now: u64, issued: u64) -> bool {
    matches!(now.checked_sub(issued), Some(age) if age < MAX_OFFER_AGE_MS)
}

impl Binding {
    fn abandoned(&self) -> bool {
        let bus = &self.map.channel().bus;
        if !timely(unsafe { GetTickCount64() }, self.started) {
            bus.cancel_if_unconfirmed();
        }
        bus.revoked()
    }
}

impl Entry {
    fn stop(&mut self) {
        self.offered = None;
        if let Some(binding) = self.bound.take() {
            binding.map.channel().bus.invalidate();
            self.link.unbind();
        }
    }
}

static ENDPOINT: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
const MAX_OFFER_AGE_MS: u64 = 5_000;

fn streams() -> Result<MutexGuard<'static, Vec<Entry>>> {
    ENDPOINT.lock().map_err(|_| E_UNEXPECTED.into())
}

fn sole<'a>(list: &'a mut [Entry], endpoint: &[u16]) -> Result<&'a mut Entry> {
    let mut candidates = list.iter_mut().filter(|e| e.link.endpoint == endpoint);
    let entry = candidates.next().ok_or(E_ACCESSDENIED)?;
    if candidates.next().is_some() || !entry.link.active() {
        return Err(E_ACCESSDENIED.into());
    }
    if entry.bound.as_ref().is_some_and(Binding::abandoned) {
        entry.stop();
    }
    if entry.bound.is_some() {
        return Err(E_ACCESSDENIED.into());
    }
    Ok(entry)
}

impl Link {
    pub fn prepare(self: &Arc<Self>, format: Format) -> Result<()> {
        let mut list = streams()?;
        // Never let an offer or buffered audio survive a second stream, even
        // if this happens between two desktop session enumerations.
        for entry in list.iter_mut().filter(|e| e.link.endpoint == self.endpoint) {
            entry.stop();
        }
        list.push(Entry {
            link: self.clone(),
            format,
            offered: None,
            bound: None,
        });
        Ok(())
    }

    pub fn cancel(self: &Arc<Self>) -> Result<()> {
        let mut list = streams()?;
        if let Some(entry) = list.iter_mut().find(|x| Arc::ptr_eq(&x.link, self)) {
            entry.stop();
        }
        Ok(())
    }

    pub fn release(self: &Arc<Self>) {
        let mut list = ENDPOINT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = list.iter().position(|x| Arc::ptr_eq(&x.link, self)) {
            list.swap_remove(i).stop();
            if list.is_empty() {
                *list = Vec::new();
            }
        }
    }
}

fn offer(endpoint: &[u16]) -> Result<GUID> {
    let id = unsafe { CoCreateGuid()? };
    let mut list = streams()?;
    sole(&mut list, endpoint)?.offered = Some((id, unsafe { GetTickCount64() }));
    Ok(id)
}

fn bind(id: GUID, scope: GUID, section: HANDLE, key: Key) -> Result<()> {
    if scope != CURRENT_STREAM || section.is_invalid() {
        return Err(E_ACCESSDENIED.into());
    }
    // The private controller borrows a live section from a trusted test host.
    // Duplicating and pinning the view never occurs in an RT callback.
    let map = unsafe {
        let mut copy = HANDLE::default();
        let process = GetCurrentProcess();
        DuplicateHandle(
            process,
            section,
            process,
            &mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )?;
        Arc::new(Mapping::receive(
            OwnedHandle::from_raw_handle(copy.0),
            key,
            true,
        )?)
    };
    let mut list = streams()?;
    // Each new link in the same endpoint cancels all previous offers.
    let entry = list
        .iter_mut()
        .find(|e| e.offered.is_some_and(|(token, _)| token == id))
        .ok_or(E_ACCESSDENIED)?;
    if !entry.link.active() || entry.bound.is_some() {
        return Err(E_ACCESSDENIED.into());
    }
    let (expected, issued) = entry.offered.take().ok_or(E_ACCESSDENIED)?;
    let started = unsafe { GetTickCount64() };
    if id != expected || !timely(started, issued) {
        return Err(E_ACCESSDENIED.into());
    }
    let f = entry.format;
    let reader = Reader::new(
        StreamView(map.clone()),
        key,
        Mode::Communications,
        f.rate as usize,
        f.channels as usize,
    )
    .ok_or(E_ACCESSDENIED)?;
    reader.opt_in_current_stream().map_err(|_| E_ACCESSDENIED)?;
    entry.link.bind(map.clone(), reader)?;
    entry.bound = Some(Binding { id, map, started });
    Ok(())
}

fn stop(id: GUID) -> Result<()> {
    let mut list = streams()?;
    let entry = list
        .iter_mut()
        .find(|x| x.bound.as_ref().is_some_and(|b| b.id == id))
        .ok_or(E_ACCESSDENIED)?;
    entry.stop();
    Ok(())
}

impl IOfflineController_Impl for Factory_Impl {
    unsafe fn offer(&self, device: *const u16, units: u32, token: *mut GUID) -> HRESULT {
        if token.is_null() || !token.is_aligned() {
            return E_POINTER;
        }
        unsafe {
            token.write(GUID::zeroed());
        }
        let target = if units == 0 {
            &[][..]
        } else {
            if device.is_null() || !device.is_aligned() || units > 32768 {
                return E_POINTER;
            }
            unsafe { std::slice::from_raw_parts(device, units as usize) }
        };
        offer(target)
            .map(|id| unsafe {
                token.write(id);
            })
            .into()
    }
    unsafe fn start(
        &self,
        token: *const GUID,
        scope: *const GUID,
        section: HANDLE,
        key: *const Key,
    ) -> HRESULT {
        if token.is_null()
            || scope.is_null()
            || key.is_null()
            || !token.is_aligned()
            || !scope.is_aligned()
            || !key.is_aligned()
        {
            return E_POINTER;
        }
        unsafe { bind(token.read(), scope.read(), section, key.read()).into() }
    }
    unsafe fn stop(&self, token: *const GUID) -> HRESULT {
        if token.is_null() || !token.is_aligned() {
            return E_POINTER;
        }
        stop(unsafe { token.read() }).into()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_offer_expires_at_five_seconds_or_on_clock_rollback() {
        assert!(super::timely(5_999, 1_000));
        assert!(!super::timely(6_000, 1_000));
        assert!(!super::timely(999, 1_000));
    }
}
