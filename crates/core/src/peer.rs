//! Whose pipe this is. On Windows any account can take a pipe's name before the daemon does, and
//! would then be sent everything that is typed. On Unix the private data folder rules that out.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, TokenOwner, TokenUser, OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Whether the owner of a pipe is this account. An account cannot make another one the owner.
pub fn is_ours(pipe: BorrowedHandle) -> io::Result<bool> {
    let mut token = null_mut();
    // SAFETY: the handle that is written to `token` is valid if the call succeeds, and ours to close.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(token.cast())
    };
    let (mut owner, mut descriptor): (PSID, _) = (null_mut(), null_mut());
    // SAFETY: `owner` points into `descriptor`, which stays until it is freed below. Both kinds of
    // token information start with a pointer to an id that lies in the same buffer, and 256 bytes
    // are more than the largest one takes.
    unsafe {
        let (handle, about) = (pipe.as_raw_handle().cast(), OWNER_SECURITY_INFORMATION);
        let failed = GetSecurityInfo(handle, SE_KERNEL_OBJECT, about, &mut owner, null_mut(), null_mut(), null_mut(), &mut descriptor);
        if failed != 0 {
            return Err(io::Error::from_raw_os_error(failed as i32));
        }
        // What a program run as administrator makes belongs to the administrators.
        let ours = [TokenUser, TokenOwner].into_iter().any(|kind| {
            let (mut buffer, mut length) = ([0u64; 32], 0);
            let read = GetTokenInformation(token.as_raw_handle().cast(), kind, buffer.as_mut_ptr().cast(), 256, &mut length);
            read != 0 && EqualSid(owner, buffer.as_ptr().cast::<PSID>().read()) != 0
        });
        LocalFree(descriptor);
        Ok(ours)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsHandle;

    #[test]
    fn a_pipe_of_another_account_is_not_ours() {
        // The Workstation service has an account of its own, and everyone may open its pipe.
        let theirs = std::fs::File::options().read(true).write(true).open(r"\\.\pipe\wkssvc").unwrap();
        assert!(!is_ours(theirs.as_handle()).unwrap());
    }
}
