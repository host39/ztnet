//! Acting as one of the people signed in to Windows.

use std::io;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{ImpersonateLoggedOnUser, RevertToSelf};
use windows::Win32::System::RemoteDesktop::{
    WTS_SESSION_INFOW, WTSEnumerateSessionsW, WTSFreeMemory, WTSQueryUserToken,
};

/// Ends acting as someone else, also when the work panics.
pub struct Revert;

impl Drop for Revert {
    fn drop(&mut self) {
        // SAFETY: the call takes no arguments.
        if unsafe { RevertToSelf() }.is_err() {
            // This thread would go on as someone else.
            std::process::abort();
        }
    }
}

/// Someone signed in to Windows, at the screen or not.
pub struct User(HANDLE);

impl User {
    /// Does `work` as this user.
    pub fn act<T>(&self, work: impl FnOnce() -> T) -> io::Result<T> {
        // SAFETY: the token is open.
        unsafe { ImpersonateLoggedOnUser(self.0) }?;
        let _revert = Revert;
        Ok(work())
    }
}

impl Drop for User {
    fn drop(&mut self) {
        // SAFETY: the token is open and nothing uses it after this. Closing it cannot fail.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Everyone signed in. Only a service of the system may ask.
pub fn signed_in() -> io::Result<Vec<User>> {
    let mut sessions: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: the out pointers are valid for the call.
    unsafe { WTSEnumerateSessionsW(None, 0, 1, &mut sessions, &mut count) }?;
    // SAFETY: Windows returned `count` sessions, which are ours to free after reading them.
    let numbers: Vec<u32> = unsafe {
        let numbers = std::slice::from_raw_parts(sessions, count as usize)
            .iter()
            .map(|session| session.SessionId)
            .collect();
        WTSFreeMemory(sessions.cast());
        numbers
    };
    Ok(numbers
        .into_iter()
        .filter_map(|session| {
            let mut token = HANDLE::default();
            // SAFETY: the out pointer is valid. A session nobody signed in to has no token.
            unsafe { WTSQueryUserToken(session, &mut token) }.ok()?;
            Some(User(token))
        })
        .collect())
}
