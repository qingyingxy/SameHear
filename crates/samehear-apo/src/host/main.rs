//! Isolated Windows x64 host for both SameHear DLL builds. It never activates
//! an audio device, reads a microphone or modifies COM registration.
#![cfg(windows)]

mod device_ids;
#[path = "../ids.rs"]
pub mod ids;
mod loader;
mod media;
mod provider;
mod replay;
mod stream;
mod tests;
#[path = "../transport.rs"]
pub mod transport;

use ids::{LAB_CLASS, PASS_CLASS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--fixture-writer") {
        replay::writer();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--check-device-ids") {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        let mut status = Ok(());
        loader::with_dll(LAB_CLASS, |factory| {
            status = device_ids::verify(factory);
        });
        unsafe {
            CoUninitialize();
        }
        if let Err(e) = status {
            eprintln!(
                "读取输入端点元数据失败，错误码 {:#X}。未创建录音流。",
                e.code().0
            );
            std::process::exit(2);
        }
        return;
    }
    let output = match std::env::args().nth(1).as_deref() {
        None => None,
        Some("--render") if std::env::args_os().len() == 3 => Some(std::path::PathBuf::from(
            std::env::args_os().nth(2).unwrap(),
        )),
        _ => {
            eprintln!("samehear-apo-check.exe [--render <新目录> | --check-device-ids]");
            std::process::exit(2);
        }
    };
    println!("SameHear · 原麦克风扩展离线自检");
    println!("仅使用合成音频，不开麦，不播放，不安装。");
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
    }
    for class in [PASS_CLASS, LAB_CLASS] {
        loader::with_dll(class, |factory| tests::contract(factory, class));
        loader::with_dll(class, |factory| {
            if class == LAB_CLASS {
                tests::mix(factory);
                tests::in_call(factory);
                tests::race(factory);
                replay::check(factory, output.as_deref());
            }
        });
    }
    unsafe {
        CoUninitialize();
    }
    println!("通过 · 两个 DLL 均已释放并重新加载。未验证系统音频引擎或真实通话。");
}
