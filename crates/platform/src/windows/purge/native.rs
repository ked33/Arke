//! Local NTFS files only. The parent-relative batching idea comes from FastDelete 1.0.4
//! (ws1993/FastDelete, MIT). Use the Windows bindings and preserve Arke's sharing semantics.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
use std::path::Path;
use std::sync::atomic::Ordering;

use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_DISPOSITION_DELETE, FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_INFORMATION_EX, FILE_NON_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT,
    FILE_SYNCHRONOUS_IO_NONALERT, FileDispositionInformationEx, NtOpenFile, NtSetInformationFile,
};
use windows::Win32::Foundation::{
    HANDLE, NTSTATUS, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetFinalPathNameByHandleW, GetVolumeInformationByHandleW,
    SYNCHRONIZE, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::core::PWSTR;

use crate::types::OpProgress;
use crate::windows::fast_recycle::{CLOUD_ATTRIBUTES, drive_root, local_ntfs};

pub(super) struct Parent(File);

pub(super) fn plain(attrs: u32) -> bool {
    attrs & (FILE_ATTRIBUTE_REPARSE_POINT.0 | CLOUD_ATTRIBUTES) == 0
}

pub(super) fn changed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Deletion target changed")
}

fn win_error(status: NTSTATUS) -> io::Error {
    // SAFETY: conversion of a value only.
    io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32)
}

fn unsupported(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(1 | 50 | 87 | 120))
}

fn single(name: &OsStr) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .as_encoded_bytes()
            .iter()
            .any(|b| matches!(*b, 0 | b'/' | 92 | b':'))
}

impl Parent {
    /// No delete sharing while the directory is in use. Validate the volume by handle, too,
    /// since a drive letter alone says nothing about a mount point below it.
    pub(super) fn open(dir: &Path) -> Option<Self> {
        let root = drive_root(dir)?;
        if !local_ntfs(&root) || crate::windows::cloud::in_sync_root(dir) {
            return None;
        }
        let file = fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(dir)
            .ok()?;
        let attrs = file.metadata().ok()?.file_attributes();
        if !plain(attrs) || attrs & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
            return None;
        }
        let h = HANDLE(file.as_raw_handle());
        let mut name = [0u16; 32];
        // SAFETY: h is borrowed from file and the writable array is alive for the call.
        unsafe { GetVolumeInformationByHandleW(h, None, None, None, None, Some(&mut name)) }
            .ok()?;
        if !name.starts_with(&[78, 84, 70, 83, 0]) {
            return None;
        }
        let mut actual = vec![0u16; dir.as_os_str().len() + 16];
        // SAFETY: h is still open and actual has the advertised capacity.
        let n = unsafe { GetFinalPathNameByHandleW(h, &mut actual, VOLUME_NAME_DOS) } as usize;
        if n == 0
            || n >= actual.len()
            || OsString::from_wide(&actual[..n]) != arke_core::path::verbatim(dir).as_os_str()
        {
            return None;
        }
        Some(Self(file))
    }

    /// Open exactly one name relative to this directory. Never retry a sharing or access error
    /// by name. The caller may use the compatible implementation on an unsupported filesystem.
    pub(super) fn remove(
        &self,
        name: &OsStr,
        scratch: &mut Vec<u16>,
        progress: &OpProgress,
        fallback: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        if !single(name) {
            return Err(changed());
        }
        scratch.clear();
        scratch.extend(name.encode_wide());
        let length = u16::try_from(scratch.len() * 2).map_err(|_| changed())?;
        let text = UNICODE_STRING {
            Length: length,
            MaximumLength: length,
            Buffer: PWSTR(scratch.as_mut_ptr()),
        };
        let object = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: HANDLE(self.0.as_raw_handle()),
            ObjectName: &raw const text,
            Attributes: OBJ_CASE_INSENSITIVE,
            ..Default::default()
        };
        let mut block = IO_STATUS_BLOCK::default();
        let mut raw = HANDLE::default();
        // SAFETY: the synchronous open borrows the parent, object, name buffer and output slots.
        let status = unsafe {
            NtOpenFile(
                &raw mut raw,
                DELETE.0 | SYNCHRONIZE.0 | FILE_READ_ATTRIBUTES.0,
                &raw const object,
                &raw mut block,
                FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0,
                FILE_NON_DIRECTORY_FILE.0
                    | FILE_OPEN_REPARSE_POINT.0
                    | FILE_SYNCHRONOUS_IO_NONALERT.0,
            )
        };
        if status.0 != 0 {
            let e = win_error(status);
            if unsupported(&e) {
                progress.compatible_removals.fetch_add(1, Ordering::Relaxed);
                return fallback();
            }
            return Err(e);
        }
        // SAFETY: a successful NtOpenFile returns a new, owned kernel handle.
        let file = unsafe { File::from_raw_handle(raw.0) };
        let meta = file.metadata()?;
        if !plain(meta.file_attributes()) || !meta.is_file() {
            return Err(changed());
        }
        let mut flags = FILE_DISPOSITION_DELETE;
        if meta.permissions().readonly() {
            flags.0 |= FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE.0;
        }
        let info = FILE_DISPOSITION_INFORMATION_EX { Flags: flags };
        // SAFETY: synchronous handle, correct class, layout and byte count. No POSIX unlink.
        let status = unsafe {
            NtSetInformationFile(
                raw,
                &raw mut block,
                (&raw const info).cast(),
                size_of::<FILE_DISPOSITION_INFORMATION_EX>() as u32,
                FileDispositionInformationEx,
            )
        };
        if status.0 != 0 {
            let error = win_error(status);
            if !unsupported(&error) {
                return Err(error);
            }
            // Use the older disposition class on this exact handle. A second open by path
            // could unlink a replacement if the original was renamed in the meantime.
            use windows::Win32::Storage::FileSystem::{
                FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
            };
            progress.compatible_removals.fetch_add(1, Ordering::Relaxed);
            let legacy = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: raw still belongs to file and the buffer matches FileDispositionInfo.
            return unsafe {
                SetFileInformationByHandle(
                    raw,
                    FileDispositionInfo,
                    (&raw const legacy).cast(),
                    size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            }
            .map_err(io::Error::from);
        }
        progress.native_removals.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStringExt as _;

    #[test]
    fn relative_opens_accept_only_one_literal_name() {
        for bad in ["", ".", "..", "../sibling", "file:stream", "a/b", r"a\b"] {
            assert!(!single(OsStr::new(bad)));
        }
        assert!(single(&OsString::from_wide(&[0xd800, 46])));
        assert!(single(OsStr::new("abc. ")));
    }
}
