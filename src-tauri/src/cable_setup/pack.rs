//! Stage the reviewed Pack46 archive only. The archive and all files are
//! checked before anything is passed to the signed vendor setup program.
use super::download::SIZE;
use anyhow::{ensure, Context, Result};
use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::{
        Foundation::HWND,
        Security::WinTrust::*,
        Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE},
        System::Com::CoCreateGuid,
    },
};

const ARCHIVE_SHA256: &str = "bc44e8974191a5a2427d6c979e2dab08dbb09925f3f435dfa2f0ba3e45b6eb90";
const SETUP_SHA256: &str = "734c35dfa6d98f48782a451633ceb471166ec70d60482fd89a1123d0ee3c4f41";
const SETUP: &str = "VBCABLE_Setup_x64.exe";

fn hash(input: &[u8]) -> String {
    use std::fmt::Write;
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(input) {
        write!(digest, "{byte:02x}").expect("writing into a string");
    }
    digest
}

fn verify_signature(path: &Path) -> Result<()> {
    let path = HSTRING::from(path.as_os_str());
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    // No trust UI or additional downloads. A nonzero result is a failure,
    // including an unknown signing chain or a locally untrusted publisher.
    let code = unsafe { WinVerifyTrust(HWND::default(), &mut policy, (&raw mut trust).cast()) };
    ensure!(
        code == 0,
        "Windows 未能验证 VB-Audio 的数字签名，已停止安装。"
    );
    Ok(())
}

fn safe_name(name: &str) -> bool {
    !name.starts_with('.')
        && !name.ends_with('.')
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && matches!(
            name.rsplit_once('.'),
            Some((_, "inf" | "ico" | "txt" | "cat" | "sys" | "exe"))
        )
}

pub(super) struct Package {
    folder: PathBuf,
    files: Vec<PathBuf>,
    locked: Vec<File>,
}

impl Drop for Package {
    fn drop(&mut self) {
        self.locked.clear();
        // Remove only files created by this instance. No recursive deletes.
        for file in &self.files {
            let _ = fs::remove_file(file);
        }
        let _ = fs::remove_dir(&self.folder);
    }
}

impl Package {
    pub fn stage(parent: &Path, bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() == SIZE && hash(bytes) == ARCHIVE_SHA256,
            "官网安装包与已核验的版本不一致，已停止安装。请检查新版 SameHear。"
        );
        ensure!(parent.is_absolute(), "无法确定本机临时目录。");
        let id = unsafe { CoCreateGuid()? };
        let folder = parent.join(format!("SameHear-Cable-{id:?}"));
        fs::create_dir(&folder).context("无法创建通话组件临时目录。")?;
        let mut package = Self {
            folder,
            files: vec![],
            locked: vec![],
        };
        // Keep the staging directory itself open without delete sharing.
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .open(&package.folder)
            .context("无法保护通话组件临时目录。")?;
        package.locked.push(directory);
        package
            .unpack(bytes)
            .context("官方安装包解压或校验失败。")?;
        verify_signature(&package.exe())?;
        Ok(package)
    }

    // Pack46 consists of 31 flat deflated entries, with lengths in their
    // local headers. Only reached after verifying the complete fixed SHA-256.
    fn unpack(&mut self, mut bytes: &[u8]) -> Result<()> {
        let mut total = 0;
        let mut executable = false;
        while bytes.starts_with(b"PK\x03\x04") {
            let header = bytes.get(..30).context("文件头无效")?;
            let short = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]) as usize;
            let long = |i: usize| short(i) | (short(i + 2) << 16);
            ensure!(
                short(6) == 0 && short(8) == 8 && self.files.len() < 31,
                "安装包格式不符"
            );
            let (compressed, size) = (long(18), long(22));
            total += size;
            ensure!(total <= 8 * 1024 * 1024 && compressed <= SIZE, "文件过大");
            let name = std::str::from_utf8(bytes.get(30..30 + short(26)).context("文件名无效")?)?;
            ensure!(safe_name(name), "文件名无效");
            let start = 30 + short(26) + short(28);
            let data = bytes
                .get(start..start + compressed)
                .context("压缩数据不完整")?;
            let mut plain = Vec::with_capacity(size);
            DeflateDecoder::new(data)
                .take(size as u64 + 1)
                .read_to_end(&mut plain)?;
            ensure!(plain.len() == size, "文件长度不符");
            if name == SETUP {
                ensure!(hash(&plain) == SETUP_SHA256, "程序校验失败");
                executable = true;
            }
            let file = self.folder.join(name);
            let mut writer = OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .open(&file)?;
            self.files.push(file.clone());
            writer.write_all(&plain)?;
            drop(writer);
            // No write or delete sharing while verifying and running the
            // installer. Re-read the actual bytes from the locked handle.
            let mut held = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ.0)
                .open(&file)?;
            let mut check = Vec::with_capacity(size);
            (&mut held).take(size as u64 + 1).read_to_end(&mut check)?;
            ensure!(plain == check, "临时文件内容变化");
            self.locked.push(held);
            bytes = &bytes[start + compressed..];
        }
        ensure!(
            self.files.len() == 31 && executable && bytes.starts_with(b"PK\x01\x02"),
            "安装包不完整"
        );
        Ok(())
    }

    pub fn exe(&self) -> PathBuf {
        self.folder.join(SETUP)
    }

    pub fn directory(&self) -> &Path {
        &self.folder
    }

    pub fn check_directory(&self) -> Result<()> {
        let mut count = 0;
        for entry in fs::read_dir(&self.folder).context("无法检查通话组件临时目录。")?
        {
            let entry = entry?;
            ensure!(
                entry.file_type()?.is_file() && self.files.contains(&entry.path()),
                "临时目录中出现其他文件，已停止安装。"
            );
            count += 1;
        }
        ensure!(count == self.files.len(), "临时文件不完整，已停止安装。");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_reviewed_flat_driver_files_are_candidates() {
        for name in [
            "",
            "..",
            "../setup.exe",
            "sub\\setup.exe",
            "X:setup.exe",
            "evil.dll",
            ".hidden.sys",
            "app.exe ",
        ] {
            assert!(!safe_name(name));
        }
        assert!(safe_name(SETUP));
        let invalid = vec![0; SIZE];
        assert!(Package::stage(&std::env::temp_dir(), &invalid).is_err());
    }

    #[test]
    #[ignore = "read-only verification of the vendor download, never launches setup"]
    fn check_vendor_package_without_installing() -> Result<()> {
        let bytes = match std::env::var_os("SAMEHEAR_TEST_CABLE_ZIP") {
            Some(file) => fs::read(file)?,
            None => super::super::download::official(|| true)?,
        };
        let pack = Package::stage(&std::env::temp_dir(), &bytes)?;
        let path = pack.directory().to_path_buf();
        assert!(pack.exe().is_file());
        assert_eq!(fs::read_dir(&path)?.count(), 31);
        assert!(OpenOptions::new().write(true).open(pack.exe()).is_err());
        pack.check_directory()?;
        let extra = path.join("unexpected.txt");
        File::create_new(&extra)?;
        assert!(pack.check_directory().is_err());
        fs::remove_file(extra)?;
        pack.check_directory()?;
        drop(pack);
        assert!(!path.exists());
        let mut changed = bytes;
        changed[100] ^= 1;
        assert!(Package::stage(&std::env::temp_dir(), &changed).is_err());
        println!("Verified vendor SHA-256, 31 files, x64 signature, read locks, cleanup and tamper refusal. No installer launch.");
        Ok(())
    }
}
