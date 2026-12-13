//! Dev diagnostic (run as admin): can this machine read volumes raw?
//! `cargo run -p wsm-core --example rawread -- C D`

#[cfg(windows)]
fn main() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};

    for letter in std::env::args().skip(1) {
        let path: Vec<u16> = std::ffi::OsStr::new(&format!(r"\\.\{letter}:")).encode_wide().chain([0]).collect();
        // SAFETY: plain Win32 calls on buffers that live for the whole block.
        unsafe {
            let h = CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                println!("{letter}: open failed {}", std::io::Error::last_os_error());
                continue;
            }
            let mut data: NTFS_VOLUME_DATA_BUFFER = std::mem::zeroed();
            let mut got = 0u32;
            let ok = DeviceIoControl(
                h,
                FSCTL_GET_NTFS_VOLUME_DATA,
                std::ptr::null(),
                0,
                &mut data as *mut _ as _,
                std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
                &mut got,
                std::ptr::null_mut(),
            );
            if ok == 0 {
                println!("{letter}: volume data failed {}", std::io::Error::last_os_error());
            } else {
                println!(
                    "{letter}: sector {} cluster {} record {} mft lcn {} mft bytes {}",
                    data.BytesPerSector, data.BytesPerCluster, data.BytesPerFileRecordSegment, data.MftStartLcn, data.MftValidDataLength
                );
            }
            for size in [512u32, 4096] {
                let mut buf = vec![0u8; size as usize];
                let mut read = 0u32;
                let ok = ReadFile(h, buf.as_mut_ptr(), size, &mut read, std::ptr::null_mut());
                let err = if ok == 0 { std::io::Error::last_os_error().to_string() } else { "ok".into() };
                println!("{letter}: read {size} -> {err}, got {read}, oem {:?}", String::from_utf8_lossy(&buf[3..11]));
                SetFilePointerEx(h, 0, std::ptr::null_mut(), FILE_BEGIN);
            }
            CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn main() {}
