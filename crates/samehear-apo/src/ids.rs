use windows::core::GUID;

pub const PASS_CLASS: GUID = GUID::from_u128(0x45ee22a2_3e79_490f_b093_977150ebc670);
#[cfg(feature = "offline-host")]
pub const LAB_CLASS: GUID = GUID::from_u128(0x49f5d053_8226_474d_b9fb_c3b8735e5965);
#[cfg(feature = "offline-host")]
pub const EFFECT: GUID = GUID::from_u128(0x7af8b385_4167_47b9_b238_83381feda411);

pub const DESC: u32 = u32::from_be_bytes(*b"ACDS");
pub const PROP: u32 = u32::from_be_bytes(*b"ACPS");
pub const PROP2: u32 = u32::from_be_bytes(*b"ACP2");
