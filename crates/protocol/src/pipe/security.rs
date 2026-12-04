use anyhow::{Result, ensure};
use std::{
    ffi::c_void,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    System::Threading::*,
};

pub(super) fn sid(process: HANDLE) -> Result<String> {
    unsafe {
        let mut token = null_mut();
        ensure!(
            OpenProcessToken(process, TOKEN_QUERY, &mut token) != 0,
            "Cannot read process token"
        );
        let token = OwnedHandle::from_raw_handle(token);
        let mut needed = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut needed);
        ensure!(needed > 0 && needed < 65536, "Invalid token length");
        let mut buf = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
        ensure!(
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buf.as_mut_ptr().cast(),
                needed,
                &mut needed
            ) != 0,
            "Cannot read token SID"
        );
        let mut value = null_mut();
        ensure!(
            ConvertSidToStringSidW((*(buf.as_ptr().cast::<TOKEN_USER>())).User.Sid, &mut value)
                != 0,
            "Cannot format SID"
        );
        let mut len = 0;
        while *value.add(len) != 0 {
            len += 1
        }
        let s = String::from_utf16(std::slice::from_raw_parts(value, len));
        LocalFree(value.cast());
        Ok(s?)
    }
}

pub(super) struct Descriptor(*mut c_void);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
impl Descriptor {
    pub(super) fn new(me: &str) -> Result<Self> {
        unsafe {
            let s: Vec<u16> = format!("D:P(A;;GA;;;{me})")
                .encode_utf16()
                .chain([0])
                .collect();
            let mut p = null_mut();
            ensure!(
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    s.as_ptr(),
                    1,
                    &mut p,
                    null_mut()
                ) != 0,
                "Cannot secure control pipe"
            );
            Ok(Self(p))
        }
    }
    pub(super) fn listen(&self, name: &str, first: bool) -> Result<NamedPipeServer> {
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        };
        unsafe {
            Ok(ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .in_buffer_size(16 * 1024)
                .out_buffer_size(16 * 1024)
                .create_with_security_attributes_raw(
                    name,
                    (&mut sa as *mut SECURITY_ATTRIBUTES).cast(),
                )?)
        }
    }
}
