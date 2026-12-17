use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use win32job::Job;
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::{
    GetConsoleWindow, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
};
use windows::Win32::System::Environment::GetCommandLineW;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::PROCESS_CREATION_DESKTOP_APP_BREAKAWAY_ENABLE_PROCESS_TREE;
use windows::core::{PCWSTR, PWSTR};

use super::HOST_PID_VARIABLE;

pub(super) fn run(job: &Job) -> io::Result<u32> {
    let mut command_line = command_line();
    let executable: Vec<u16> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let environment = environment();
    let stdio = [
        duplicate_std_handle(STD_INPUT_HANDLE)?,
        duplicate_std_handle(STD_OUTPUT_HANDLE)?,
        duplicate_std_handle(STD_ERROR_HANDLE)?,
    ];
    let [stdin, stdout, stderr] = stdio.each_ref().map(|handle| {
        handle
            .as_ref()
            .map_or(HANDLE::default(), |handle| HANDLE(handle.as_raw_handle()))
    });
    let attributes = Attributes::new(
        job,
        [stdin, stdout, stderr]
            .into_iter()
            .filter(|handle| !handle.is_invalid())
            .collect(),
    )?;
    let startup = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: u32::try_from(size_of::<STARTUPINFOEXW>()).map_err(io::Error::other)?,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: stdin,
            hStdOutput: stdout,
            hStdError: stderr,
            ..Default::default()
        },
        lpAttributeList: attributes.list,
    };
    let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    // SAFETY: This query takes no arguments and returns a borrowed window handle.
    if unsafe { GetConsoleWindow() }.0.is_null() {
        flags |= CREATE_NO_WINDOW;
    }
    let mut child = PROCESS_INFORMATION::default();
    // SAFETY: The executable and environment are terminated, the command line is writable,
    // startup includes the live attribute list and inherited handles, and child is writable.
    let result = unsafe {
        CreateProcessW(
            PCWSTR(executable.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            !attributes.stdio.is_empty(),
            flags,
            Some(environment.as_ptr().cast()),
            PCWSTR::null(),
            (&raw const startup).cast::<STARTUPINFOW>(),
            &raw mut child,
        )
    };
    result.map_err(|_| io::Error::last_os_error())?;
    // SAFETY: No callback is installed. Only this process now ignores Ctrl+C.
    let _ = unsafe { SetConsoleCtrlHandler(None, true) };
    // SAFETY: On success CreateProcessW transfers ownership of the process handle.
    let process = unsafe { OwnedHandle::from_raw_handle(child.hProcess.0) };
    // SAFETY: On success CreateProcessW transfers ownership of the thread handle.
    drop(unsafe { OwnedHandle::from_raw_handle(child.hThread.0) });
    drop(attributes);
    drop(stdio);

    // SAFETY: The owned process handle stays open for the wait.
    if unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), INFINITE) } != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    let mut code = 0;
    // SAFETY: The process handle is still open and code is writable.
    let result = unsafe { GetExitCodeProcess(HANDLE(process.as_raw_handle()), &raw mut code) };
    result.map_err(|_| io::Error::last_os_error())?;
    Ok(code)
}

fn command_line() -> Vec<u16> {
    // SAFETY: This query takes no arguments and returns a system-owned pointer.
    let command_line = unsafe { GetCommandLineW() };
    // SAFETY: The system-owned command line is readable through its terminating NUL.
    let mut command_line = unsafe { command_line.as_wide() }.to_vec();
    command_line.push(0);
    command_line
}

fn environment() -> Vec<u16> {
    let mut entries: Vec<_> = std::env::vars_os()
        .filter(|(name, _)| !name.eq_ignore_ascii_case(HOST_PID_VARIABLE))
        .collect();
    entries.push((
        OsString::from(HOST_PID_VARIABLE),
        std::process::id().to_string().into(),
    ));
    entries.sort_by_cached_key(|(name, _)| name.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (name, value) in entries {
        block.extend(name.encode_wide());
        block.extend(OsStr::new("=").encode_wide());
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

fn duplicate_std_handle(which: STD_HANDLE) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: The selector is one of the three standard handle constants.
    let Ok(handle) = (unsafe { GetStdHandle(which) }) else {
        return Ok(None);
    };
    // SAFETY: This returns the pseudo-handle of the calling process.
    let current = unsafe { GetCurrentProcess() };
    let mut duplicate = HANDLE::default();
    // SAFETY: Both process arguments use the current-process pseudo-handle, the
    // source value comes from GetStdHandle, and the out-pointer is writable.
    // An invalid source value makes the call fail without undefined behaviour.
    let result = unsafe {
        DuplicateHandle(
            current,
            handle,
            current,
            &raw mut duplicate,
            0,
            true,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if result.is_err() {
        return Ok(None);
    }
    // SAFETY: Successful duplication returns a new handle owned by this process.
    Ok(Some(unsafe { OwnedHandle::from_raw_handle(duplicate.0) }))
}

struct Attributes {
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _buffer: Vec<u64>,
    policy: Box<u32>,
    job: Box<[HANDLE; 1]>,
    stdio: Box<[HANDLE]>,
}

impl Attributes {
    fn new(job: &Job, stdio: Box<[HANDLE]>) -> io::Result<Self> {
        let count = if stdio.is_empty() { 2 } else { 3 };
        let mut bytes = 0;
        // SAFETY: With no list the API writes only the required size to bytes.
        let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &raw mut bytes) };
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buffer = vec![0_u64; bytes.div_ceil(size_of::<u64>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
        // SAFETY: The aligned buffer has at least the queried number of bytes.
        let result =
            unsafe { InitializeProcThreadAttributeList(Some(list), count, None, &raw mut bytes) };
        result.map_err(|_| io::Error::last_os_error())?;
        let attributes = Self {
            list,
            _buffer: buffer,
            policy: Box::new(PROCESS_CREATION_DESKTOP_APP_BREAKAWAY_ENABLE_PROCESS_TREE),
            job: Box::new([HANDLE(job.handle() as *mut c_void)]),
            stdio,
        };
        // SAFETY: The boxed u32 has the desktop policy's layout and stays in place until list deletion.
        unsafe {
            attributes.set(
                PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY,
                std::slice::from_ref(&*attributes.policy),
            )
        }?;
        // SAFETY: The boxed job handle array has the job list's layout and stays in place until list deletion.
        unsafe { attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &*attributes.job) }?;
        if !attributes.stdio.is_empty() {
            // SAFETY: The boxed handle slice has the handle list's layout and stays in place until list deletion.
            unsafe { attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &attributes.stdio) }?;
        }
        Ok(attributes)
    }

    /// # Safety
    /// `value` must stay alive and unmoved until the list is deleted, and must
    /// have the layout the attribute expects.
    unsafe fn set<T>(&self, attribute: u32, value: &[T]) -> io::Result<()> {
        // SAFETY: The list is initialized and the caller guarantees the value's layout and lifetime.
        let result = unsafe {
            UpdateProcThreadAttribute(
                self.list,
                0,
                attribute as usize,
                Some(value.as_ptr().cast()),
                size_of_val(value),
                None,
                None,
            )
        };
        result.map_err(|_| io::Error::last_os_error())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: The list was initialized successfully and its storage and values are live.
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}
