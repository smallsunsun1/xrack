//! Windows endpoints are byte-mode named pipes restricted to the current user.
use super::Metadata;
use std::{
    ffi::c_void,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_BUSY, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL},
    System::{
        Pipes::GetNamedPipeServerProcessId,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

struct Alloc(*mut c_void);
impl Drop for Alloc {
    fn drop(&mut self) {
        // SAFETY: both Windows conversion APIs allocate results using LocalAlloc.
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn current_user() -> io::Result<String> {
    let mut raw: HANDLE = ptr::null_mut();
    // SAFETY: the token handle is transferred to OwnedHandle exactly once on success.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    let mut len = 0;
    // SAFETY: the zero-size query only sets the required buffer length.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            ptr::null_mut(),
            0,
            &mut len,
        )
    };
    if len < size_of::<TOKEN_USER>() as u32 {
        return Err(io::Error::last_os_error());
    }
    let mut aligned = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    let mut text = ptr::null_mut();
    // SAFETY: the pointer-aligned backing buffer lives through conversion. The
    // converted SID is a Windows-owned, zero-terminated UTF-16 string.
    unsafe {
        let buf = aligned.as_mut_ptr().cast();
        if GetTokenInformation(token.as_raw_handle(), TokenUser, buf, len, &mut len) == 0
            || ConvertSidToStringSidW((*buf.cast::<TOKEN_USER>()).User.Sid, &mut text) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let _owner = Alloc(text.cast());
        let mut count = 0;
        while *text.add(count) != 0 {
            count += 1;
        }
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            text, count,
        )))
    }
}

fn private<T>(create: impl FnOnce(*mut SECURITY_ATTRIBUTES) -> io::Result<T>) -> io::Result<T> {
    let sddl: Vec<_> = format!("D:P(A;;GA;;;{})\0", current_user()?)
        .encode_utf16()
        .collect();
    let mut ptr = ptr::null_mut();
    // SAFETY: sddl is terminated, and the conversion returns a self-contained
    // descriptor that stays valid through the synchronous create call.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut ptr,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let owner = Alloc(ptr);
    create(&mut SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: owner.0,
        bInheritHandle: 0,
    })
}

pub(super) fn create_file(path: &Path) -> io::Result<std::fs::File> {
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    private(|attrs| {
        // SAFETY: the path is terminated and the unique new handle is owned by File.
        unsafe {
            let handle = CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                attrs,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(std::fs::File::from_raw_handle(handle))
        }
    })
}

fn name(id: &str) -> String {
    format!(r"\\.\pipe\xrack-dev-{id}")
}

pub(super) struct Listener {
    name: String,
    pipe: NamedPipeServer,
}

fn create(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    private(|attrs| {
        // SAFETY: the security attributes and descriptor live until CreateNamedPipe returns.
        unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(name, attrs.cast())
        }
    })
}

impl Listener {
    pub(super) fn bind(id: &str) -> io::Result<Self> {
        let name = name(id);
        let pipe = create(&name, true)?;
        Ok(Self { name, pipe })
    }
    pub(super) async fn accept(&mut self) -> io::Result<NamedPipeServer> {
        if let Err(err) = self.pipe.connect().await {
            self.pipe = create(&self.name, false)?;
            return Err(err);
        }
        // Keep an instance alive across requests so nobody can claim the name.
        let next = create(&self.name, false)?;
        Ok(std::mem::replace(&mut self.pipe, next))
    }
}

pub(super) async fn connect(meta: &Metadata) -> io::Result<NamedPipeClient> {
    // Retry only before sending any bytes. The caller bounds the entire exchange.
    let pipe = loop {
        match ClientOptions::new().open(name(&meta.id)) {
            Ok(client) => break client,
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            Err(err) => return Err(err),
        }
    };
    let mut pid = 0;
    // SAFETY: the client owns a connected named pipe and pid is writable.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0
        || pid != meta.pid
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Unexpected pipe server",
        ));
    }
    Ok(pipe)
}

pub(super) fn regular(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 == 0
}
