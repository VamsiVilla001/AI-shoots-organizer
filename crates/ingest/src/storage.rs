//! What a copy is stored on, and whether two copies could be lost together.
//!
//! Two folders on one disk, or one share reached by two names, are one copy as far as a failed
//! drive goes. [`probe`] asks the operating system what is under a folder and [`judge`] compares two
//! answers. The release gate in [`crate::batch`] lets the card go only when the answer is
//! [`Independence::Proven`], or [`Independence::Unknown`] with the office operator's approval.
//!
//! What this cannot see: a RAID controller or a virtual machine that presents one set of disks as
//! several, and one share reached under two server names when its server reports no volume serial.

use std::path::Path;

/// What the operating system says a folder is stored on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backing {
    /// The physical disks under the folder, by the operating system's numbering. Empty when they
    /// cannot be named: a network share, a virtual, pooled or iSCSI disk, and on macOS and Linux.
    pub disks: Vec<u32>,
    /// Names for the volume or share the folder is on. Two folders with a name in common are on
    /// the same one.
    pub volumes: Vec<String>,
}

/// How a batch asks what a folder is stored on: [`probe`], except in tests.
pub type Probe = fn(&Path) -> Backing;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Independence {
    /// Both copies are on disks the operating system can name, and they have none in common.
    Proven,
    /// Both copies are on this disk, volume or share, so one failure would lose both.
    Shared(String),
    /// The operating system cannot say. Only the office operator can.
    Unknown,
}

pub fn judge(copy1: &Backing, copy2: &Backing) -> Independence {
    if let Some(disk) = copy1.disks.iter().find(|disk| copy2.disks.contains(disk)) {
        return Independence::Shared(format!("disk {disk}"));
    }
    if let Some(name) = copy1.volumes.iter().find(|name| copy2.volumes.contains(name)) {
        return Independence::Shared(name.clone());
    }
    if copy1.disks.is_empty() || copy2.disks.is_empty() {
        return Independence::Unknown;
    }
    Independence::Proven
}

/// Asks the operating system what `folder` is stored on. Anything it will not say is left out, which
/// can only make [`judge`] more cautious.
#[cfg(windows)]
pub fn probe(folder: &Path) -> Backing {
    win::probe(folder)
}

/// Asks the operating system what `folder` is stored on. Here that is only its device, which shows
/// two folders on one file system. It cannot show that two devices are separate disks.
#[cfg(unix)]
pub fn probe(folder: &Path) -> Backing {
    use std::os::unix::fs::MetadataExt;
    let volumes = std::fs::metadata(folder)
        .map(|meta| vec![format!("device {}", meta.dev())])
        .unwrap_or_default();
    Backing {
        disks: Vec::new(),
        volumes,
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path, Prefix};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        BusTypeFileBackedVirtual, BusTypeSpaces, BusTypeUnknown, BusTypeVirtual, BusTypeiScsi, CreateFileW,
        GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
        VOLUME_NAME_GUID,
    };
    use windows_sys::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, DISK_EXTENT, IOCTL_STORAGE_QUERY_PROPERTY,
        STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    use super::Backing;

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateFileW and is closed once, here.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Opens a folder or a volume, asking for no access to what is in it. `path` ends in a NUL.
    fn open(path: &[u16]) -> Option<Handle> {
        // SAFETY: `path` is NUL-terminated and outlives the call; the other arguments are plain values.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                null_mut(),
            )
        };
        (handle != INVALID_HANDLE_VALUE).then_some(Handle(handle))
    }

    pub(super) fn probe(folder: &Path) -> Backing {
        let mut backing = Backing::default();

        // A mapped drive letter becomes its share here, so two names for one share compare equal.
        if let Ok(canonical) = std::fs::canonicalize(folder) {
            if let Some(Component::Prefix(prefix)) = canonical.components().next() {
                if let Prefix::VerbatimUNC(server, share) | Prefix::UNC(server, share) = prefix.kind() {
                    let name = format!(r"\\{}\{}", server.to_string_lossy(), share.to_string_lossy());
                    backing.volumes.push(name.to_lowercase());
                }
            }
        }

        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let Some(handle) = open(&wide) else {
            return backing;
        };
        // SAFETY: the handle is open and `info` is a plain struct the call fills in.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
        if unsafe { GetFileInformationByHandle(handle.0, &mut info) } != 0 && info.dwVolumeSerialNumber != 0 {
            // A share's serial is its server's, so it is the same under every name for that server.
            backing
                .volumes
                .push(format!("volume {:08X}", info.dwVolumeSerialNumber));
        }
        backing.disks = disks_under(&handle).unwrap_or_default();
        backing
    }

    /// The disks under the volume that holds an open folder. `None` for a network share, for a disk
    /// that is virtual, pooled or reached over iSCSI, and whenever Windows will not say.
    fn disks_under(folder: &Handle) -> Option<Vec<u32>> {
        // `\\?\Volume{guid}\rest\of\path`. A network share has no volume here, so this fails for one.
        let mut path = vec![0u16; 512];
        let length = loop {
            // SAFETY: the buffer is `path.len()` units long, as the call is told.
            let length =
                unsafe { GetFinalPathNameByHandleW(folder.0, path.as_mut_ptr(), path.len() as u32, VOLUME_NAME_GUID) }
                    as usize;
            if length == 0 {
                return None;
            }
            if length < path.len() {
                break length;
            }
            path.resize(length + 1, 0);
        };
        // Up to the closing brace, with no backslash after it, names the volume itself.
        let end = path[..length].iter().position(|&unit| unit == u16::from(b'}'))?;
        let mut volume = path[..=end].to_vec();
        volume.push(0);
        let volume = open(&volume)?;

        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        // SAFETY: a plain struct the call fills in.
        let mut device: STORAGE_DEVICE_DESCRIPTOR = unsafe { zeroed() };
        let mut returned = 0u32;
        // SAFETY: both buffers are live for the call and their true sizes are passed.
        let answered = unsafe {
            DeviceIoControl(
                volume.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&raw const query).cast::<c_void>(),
                size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                (&raw mut device).cast::<c_void>(),
                size_of::<STORAGE_DEVICE_DESCRIPTOR>() as u32,
                &mut returned,
                null_mut(),
            )
        };
        // These buses hide where the bytes really are: a file on another disk, a pool, a NAS.
        let hidden = [
            BusTypeUnknown,
            BusTypeiScsi,
            BusTypeVirtual,
            BusTypeFileBackedVirtual,
            BusTypeSpaces,
        ];
        if answered == 0 || hidden.contains(&device.BusType) {
            return None;
        }

        /// `VOLUME_DISK_EXTENTS` with room for a volume that spans 16 stretches of disk.
        #[repr(C)]
        struct Extents {
            count: u32,
            extents: [DISK_EXTENT; 16],
        }
        // SAFETY: a plain struct the call fills in.
        let mut extents: Extents = unsafe { zeroed() };
        // SAFETY: the output buffer is live for the call and its true size is passed.
        let answered = unsafe {
            DeviceIoControl(
                volume.0,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                null(),
                0,
                (&raw mut extents).cast::<c_void>(),
                size_of::<Extents>() as u32,
                &mut returned,
                null_mut(),
            )
        };
        if answered == 0 {
            return None; // including a volume with more stretches than there is room for
        }
        let mut disks: Vec<u32> = extents
            .extents
            .iter()
            .take(extents.count as usize)
            .map(|extent| extent.DiskNumber)
            .collect();
        disks.sort_unstable();
        disks.dedup();
        Some(disks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(disks: &[u32], volumes: &[&str]) -> Backing {
        Backing {
            disks: disks.to_vec(),
            volumes: volumes.iter().map(|name| (*name).to_string()).collect(),
        }
    }

    #[test]
    fn only_disks_that_can_be_named_and_differ_are_proven_separate() {
        assert_eq!(
            judge(&on(&[0], &["volume AAAA0001"]), &on(&[1], &["volume BBBB0002"])),
            Independence::Proven
        );

        // Two partitions of one disk, and a volume that spans onto the other copy's disk.
        assert_eq!(
            judge(&on(&[1], &["volume AAAA0001"]), &on(&[1], &["volume BBBB0002"])),
            Independence::Shared("disk 1".into())
        );
        assert_eq!(
            judge(&on(&[0, 2], &[]), &on(&[2], &[])),
            Independence::Shared("disk 2".into())
        );

        // One share under a drive letter and under its address; one volume reached two ways.
        assert_eq!(
            judge(&on(&[], &[r"\\nas\footage"]), &on(&[], &[r"\\nas\footage"])),
            Independence::Shared(r"\\nas\footage".into())
        );
        assert_eq!(
            judge(
                &on(&[1], &["volume AAAA0001"]),
                &on(&[], &[r"\\localhost\d$", "volume AAAA0001"])
            ),
            Independence::Shared("volume AAAA0001".into())
        );

        // A share and a disk, two shares, or nothing known at all: nobody can tell from here.
        assert_eq!(
            judge(&on(&[], &[r"\\nas\footage"]), &on(&[1], &["volume AAAA0001"])),
            Independence::Unknown
        );
        assert_eq!(
            judge(&on(&[], &[r"\\nas\footage"]), &on(&[], &[r"\\backup\footage"])),
            Independence::Unknown
        );
        assert_eq!(judge(&Backing::default(), &Backing::default()), Independence::Unknown);
    }

    #[test]
    fn the_operating_system_shows_two_folders_on_one_disk_as_one() {
        let root = tempfile::tempdir().unwrap();
        let (first, second) = (root.path().join("copy-1"), root.path().join("copy-2"));
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        let verdict = judge(&probe(&first), &probe(&second));
        assert!(matches!(verdict, Independence::Shared(_)), "{verdict:?}");
    }
}
