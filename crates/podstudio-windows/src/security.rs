//! Who may open what the app shares, and who's at the other end.

use std::ffi::c_void;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Permissions, from their text in Windows' own language for them (SDDL).
pub struct Permissions {
    attributes: SECURITY_ATTRIBUTES,
}

impl Permissions {
    pub fn new(sddl: &str) -> Option<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(sddl),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .ok()?;
        }
        Some(Self {
            attributes: SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            },
        })
    }

    pub fn as_ptr(&self) -> *const SECURITY_ATTRIBUTES {
        &self.attributes
    }
}

impl Drop for Permissions {
    fn drop(&mut self) {
        unsafe {
            let _ = LocalFree(HLOCAL(self.attributes.lpSecurityDescriptor));
        }
    }
}

/// The user that runs a program, as Windows identifies them. Takes the process' handle.
unsafe fn user_of(process: HANDLE) -> Option<String> {
    let mut token = HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
    // For the alignment of TOKEN_USER.
    let mut buf = [0u64; 32];
    let (size, mut len) = (std::mem::size_of_val(&buf) as u32, 0u32);
    let read =
        GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast::<c_void>()), size, &mut len);
    let _ = CloseHandle(token);
    read.ok()?;
    let user = &*buf.as_ptr().cast::<TOKEN_USER>();
    let mut text = PWSTR::null();
    ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
    let sid = text.to_string().ok();
    let _ = LocalFree(HLOCAL(text.0.cast()));
    sid
}

pub fn current_user() -> Option<String> {
    unsafe { user_of(GetCurrentProcess()) }
}

/// Whether it's this same user who runs that program.
pub fn is_ours(process: u32) -> bool {
    let other = unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
            return false;
        };
        let other = user_of(handle);
        let _ = CloseHandle(handle);
        other
    };
    other.is_some() && other == current_user()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_who_runs_what() {
        assert!(current_user().unwrap().starts_with("S-1-5-"));
        assert!(is_ours(std::process::id()));
        // `System`
        assert!(!is_ours(4));
        assert!(Permissions::new("D:P(A;;GA;;;SY)").is_some());
        assert!(Permissions::new("?").is_none());
    }
}
