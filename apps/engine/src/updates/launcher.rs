use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Foundation::*, System::Threading::*};

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}

fn checked(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub struct Signals {
    pub ready: OwnedHandle,
    pub commit: OwnedHandle,
}
impl Signals {
    fn new() -> Result<Self> {
        fn event() -> Result<OwnedHandle> {
            let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
            if raw.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
        }
        Ok(Self {
            ready: event()?,
            commit: event()?,
        })
    }

    pub fn inherited(ids: &str) -> Result<Self> {
        let (ready, commit) = ids.split_once('.').context("Missing coordinator events")?;
        let ready = ready.parse::<usize>()?;
        let commit = commit.parse::<usize>()?;
        ensure!(
            ready != commit
                && ready > 0
                && commit > 0
                && ready < isize::MAX as usize
                && commit < isize::MAX as usize,
            "Invalid coordinator events"
        );
        for raw in [ready, commit] {
            let mut flags = 0;
            checked(unsafe { GetHandleInformation(raw as HANDLE, &mut flags) })?;
            ensure!(
                flags & HANDLE_FLAG_INHERIT != 0,
                "Coordinator events were not inherited"
            );
        }
        Ok(unsafe {
            Self {
                ready: OwnedHandle::from_raw_handle(ready as HANDLE),
                commit: OwnedHandle::from_raw_handle(commit as HANDLE),
            }
        })
    }
}

pub fn signal(handle: &OwnedHandle) -> Result<()> {
    checked(unsafe { SetEvent(handle.as_raw_handle()) })?;
    Ok(())
}
pub fn wait_signal(signal: &OwnedHandle, peer: &OwnedHandle, timeout: u32) -> Result<()> {
    let handles = [peer.as_raw_handle(), signal.as_raw_handle()];
    match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout) } {
        n if n == WAIT_OBJECT_0 + 1 => Ok(()),
        WAIT_OBJECT_0 => anyhow::bail!("Update process exited before acknowledgement"),
        WAIT_TIMEOUT => anyhow::bail!("Timed out waiting for update acknowledgement"),
        _ => Err(io::Error::last_os_error().into()),
    }
}
pub fn reset(handle: &OwnedHandle) -> Result<()> {
    checked(unsafe { ResetEvent(handle.as_raw_handle()) })?;
    Ok(())
}

pub fn signalled(handle: &OwnedHandle) -> Result<bool> {
    match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        _ => Err(io::Error::last_os_error().into()),
    }
}

// The coordinator loads in a writable staging folder. Enforce the system DLL
// policy at process creation, before its first instruction or imported DLL runs.
pub fn coordinator(exe: &Path, args: &str) -> Result<(OwnedHandle, Signals)> {
    let exe = launch_path(exe)?;
    let signals = Signals::new()?;
    // Rust and Win32 may inspect standard handles during startup, even in a GUI binary.
    let standard = std::fs::File::options()
        .read(true)
        .write(true)
        .open(r"\\.\NUL")?;
    let handles = [
        signals.ready.as_raw_handle(),
        signals.commit.as_raw_handle(),
        standard.as_raw_handle(),
    ];
    let exe_wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let staging: Vec<u16> = exe
        .parent()
        .context("Missing coordinator directory")?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let mut command = OsString::from("\"");
    command.push(&exe);
    command.push("\" ");
    command.push(args);
    command.push(format!(" {}.{}", handles[0] as usize, handles[1] as usize));
    let mut command: Vec<u16> = command.encode_wide().chain([0]).collect();
    // WinBase.h: prefer System32 and require Microsoft signatures for DLLs.
    let policy: u64 = (1 << 60) | (1 << 44);
    let mut size = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
        ensure!(size > 0, "Cannot size helper process attributes");
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        checked(InitializeProcThreadAttributeList(list, 2, 0, &mut size))?;
        let _attributes = Attributes(storage);
        for handle in handles {
            checked(SetHandleInformation(
                handle,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
        }
        checked(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            size_of_val(&handles),
            null_mut(),
            null(),
        ))?;
        checked(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY as usize,
            (&policy as *const u64).cast(),
            size_of_val(&policy),
            null_mut(),
            null(),
        ))?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: handles[2],
                hStdOutput: handles[2],
                hStdError: handles[2],
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let mut info = PROCESS_INFORMATION::default();
        checked(CreateProcessW(
            exe_wide.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
            null(),
            staging.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        ))
        .context("Start protected update coordinator")?;
        drop(OwnedHandle::from_raw_handle(info.hThread));
        let process = OwnedHandle::from_raw_handle(info.hProcess);
        for handle in handles {
            checked(SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0))?;
        }
        Ok((process, signals))
    }
}

pub fn launch_path(path: &Path) -> Result<PathBuf> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        anyhow::bail!("Expected a local updater image");
    };
    let dos = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => {
            PathBuf::from(format!("{}:", char::from(letter))).join(parts.as_path())
        }
        Prefix::Disk(_) if path.is_absolute() => path.to_owned(),
        _ => anyhow::bail!("Expected a local updater image"),
    };
    // CreateProcessW uses the DOS spelling. It must still identify the pinned canonical entry.
    ensure!(
        dos.canonicalize()? == path.canonicalize()?,
        "Ambiguous updater path"
    );
    Ok(dos)
}
