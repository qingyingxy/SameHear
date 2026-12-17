use crate::ids::{LAB_CLASS, PASS_CLASS};
use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
use windows::{
    core::{s, IUnknown, Interface, GUID, HRESULT, PCWSTR},
    Win32::{
        Foundation::{
            FreeLibrary, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_NOINTERFACE,
            E_POINTER, E_UNEXPECTED, S_FALSE, S_OK,
        },
        Media::Audio::Apo::*,
        System::{
            Com::IClassFactory,
            LibraryLoader::{
                GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
            },
        },
    },
};

type GetClass = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type CanUnload = unsafe extern "system" fn() -> HRESULT;

// Load only our named siblings. Resolve imported dependencies in System32.
// The harness exits on any check failure, never unloading with live objects.
pub fn with_dll(class: GUID, check: impl FnOnce(&IClassFactory)) {
    let name = match class {
        PASS_CLASS => "samehear_apo.dll",
        LAB_CLASS => "samehear_offline.dll",
        _ => unreachable!(),
    };
    let path = std::env::current_exe().unwrap().with_file_name(name);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let path_ptr = PCWSTR(wide.as_ptr());
    unsafe {
        assert!(GetModuleHandleW(path_ptr).is_err());
        let module = LoadLibraryExW(path_ptr, None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .unwrap_or_else(|e| panic!("{} {e}", path.display()));
        let get: GetClass =
            std::mem::transmute(GetProcAddress(module, s!("DllGetClassObject")).unwrap());
        let can: CanUnload =
            std::mem::transmute(GetProcAddress(module, s!("DllCanUnloadNow")).unwrap());
        assert!(GetProcAddress(module, s!("DllRegisterServer")).is_none());
        assert_eq!(can(), S_OK);
        let mut out = ptr::dangling_mut::<c_void>();
        let other = if class == PASS_CLASS {
            LAB_CLASS
        } else {
            PASS_CLASS
        };
        assert_eq!(
            get(&other, &IClassFactory::IID, &mut out),
            CLASS_E_CLASSNOTAVAILABLE
        );
        assert!(out.is_null());
        assert_eq!(get(&class, &GUID::zeroed(), &mut out), E_NOINTERFACE);
        assert_eq!(get(&class, &IClassFactory::IID, ptr::null_mut()), E_POINTER);
        assert_eq!(get(&class, ptr::null(), &mut out), E_POINTER);
        assert_eq!(get(ptr::null(), &IClassFactory::IID, &mut out), E_POINTER);
        assert_eq!(get(&class, &IClassFactory::IID, &mut out), S_OK);
        let factory = IClassFactory::from_raw(out);
        assert_eq!(can(), S_FALSE);
        let outer: IUnknown = factory.cast().unwrap();
        assert_eq!(
            factory
                .CreateInstance::<_, IAudioProcessingObject>(&outer)
                .unwrap_err()
                .code(),
            CLASS_E_NOAGGREGATION
        );
        drop(outer);
        assert_eq!(
            factory
                .CreateInstance::<_, IClassFactory>(None)
                .unwrap_err()
                .code(),
            E_NOINTERFACE
        );
        assert_eq!(factory.LockServer(false).unwrap_err().code(), E_UNEXPECTED);
        factory.LockServer(true).unwrap();
        drop(factory);
        assert_eq!(can(), S_FALSE);
        assert_eq!(get(&class, &IClassFactory::IID, &mut out), S_OK);
        let factory = IClassFactory::from_raw(out);
        factory.LockServer(false).unwrap();
        let apo: IAudioProcessingObject = factory.CreateInstance(None).unwrap();
        let rt: IAudioProcessingObjectRT = apo.cast().unwrap();
        assert_eq!(
            rt.cast::<IUnknown>().unwrap(),
            apo.cast::<IUnknown>().unwrap()
        );
        assert!(rt.cast::<IAudioSystemEffects>().is_ok());
        assert!(rt.cast::<IAudioSystemEffects2>().is_ok());
        assert_eq!(
            rt.cast::<IAudioSystemEffects3>().is_ok(),
            class == LAB_CLASS
        );
        let props = apo.GetRegistrationProperties().unwrap();
        let registration = props.read();
        windows::Win32::System::Com::CoTaskMemFree(Some(props.cast()));
        assert_eq!(registration.clsid, class);
        assert_eq!(registration.u32MaxInputConnections, 1);
        assert_eq!(registration.u32MaxOutputConnections, 1);
        assert_eq!(apo.GetLatency().unwrap(), 0);
        drop(apo);
        check(&factory);
        drop(factory);
        assert_eq!(can(), S_FALSE);
        drop(rt);
        assert_eq!(can(), S_OK);
        FreeLibrary(module).unwrap();
        assert!(GetModuleHandleW(path_ptr).is_err());
    }
}
