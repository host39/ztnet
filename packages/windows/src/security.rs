use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};
use windows::core::{HSTRING, PCWSTR};

/// Only the system and administrators, for the directory and everything in it.
const PRIVATE: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

pub fn check(result: WIN32_ERROR) -> io::Result<()> {
    if result.is_ok() {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result.0.cast_signed()))
    }
}

/// A security descriptor made from its text form.
pub struct Descriptor {
    pointer: PSECURITY_DESCRIPTOR,
    pub length: u32,
}

// SAFETY: the descriptor is a block of memory that nothing changes after it was made.
unsafe impl Send for Descriptor {}

impl Descriptor {
    pub fn parse(text: &str) -> io::Result<Self> {
        let mut pointer = PSECURITY_DESCRIPTOR::default();
        let mut length = 0;
        // SAFETY: both out pointers are valid for the call.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(text),
                SDDL_REVISION_1,
                &mut pointer,
                Some(&mut length),
            )?;
        }
        Ok(Self { pointer, length })
    }

    pub fn as_ptr(&self) -> *mut u8 {
        self.pointer.0.cast()
    }

    /// Attributes for a new object; valid while the descriptor lives.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.pointer.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Windows allocated the descriptor with LocalAlloc and nothing else frees it.
        unsafe { LocalFree(Some(HLOCAL(self.pointer.0))) };
    }
}

/// Creates a directory only the system and administrators can open. One that exists already must
/// be theirs: everyone may create directories where programs keep shared data.
pub fn private_directory(path: &Path) -> io::Result<()> {
    let descriptor = Descriptor::parse(PRIVATE)?;
    let name = wide(path);
    // SAFETY: the name ends with a zero and the descriptor outlives the call.
    let created =
        unsafe { CreateDirectoryW(PCWSTR(name.as_ptr()), Some(&descriptor.attributes())) };
    match created {
        Ok(()) => return Ok(()),
        Err(error) if error.code() == ERROR_ALREADY_EXISTS.to_hresult() => {}
        Err(error) => return Err(error.into()),
    }
    let metadata = std::fs::symlink_metadata(path)?;
    let link = metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
    if metadata.is_dir() && !link && owned_by_the_system(&name)? {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "{} belongs to someone else; an administrator must remove it first",
        path.display()
    )))
}

fn owned_by_the_system(name: &[u16]) -> io::Result<bool> {
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the name ends with a zero and the out pointers are valid for the call.
    let result = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(name.as_ptr()),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            &mut descriptor,
        )
    };
    check(result)?;
    let _free = Descriptor {
        pointer: descriptor,
        length: 0,
    };
    // SAFETY: the owner points into the descriptor, which lives to the end of the function.
    Ok(unsafe {
        IsWellKnownSid(owner, WinLocalSystemSid).as_bool()
            || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool()
    })
}
