//! Starts a worker on Windows: a job object for every worker, and an
//! AppContainer around the ones that run a module.

use std::ffi::{OsStr, OsString, c_void};
use std::fs;
use std::io;
use std::mem::{size_of, size_of_val};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{
    ERROR_SUCCESS, GENERIC_ALL, GENERIC_EXECUTE, GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT,
    LocalFree, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, FreeSid, PSID, SECURITY_CAPABILITIES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP,
    JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAndIoAccountingInformation,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, PROCESS_SYNCHRONIZE,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::wide;
use crate::host::Fault;
use crate::process::{Pipes, Process, ProcessLink, Rules};

/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED` of the Windows SDK.
const NO_CHILD_PROCESS: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Isolation {
    /// The user's own rights, with or without child processes, all in a job
    /// object. Not a sandbox.
    Job { children: bool },
    /// A token of its own that has no rights beyond the session's folders,
    /// in the same job object, without child processes.
    AppContainer,
}

/// The private folders of one session, removed with it: `program` and
/// `module`, which the worker may read, and `work`, which it may change.
pub struct Folders {
    root: PathBuf,
    container: Option<Container>,
}

impl Folders {
    pub fn new(
        worker: &Path,
        module: Option<(&str, &[u8])>,
        isolation: Isolation,
    ) -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "arcforge-plugin-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(&name);
        fs::create_dir(&root)?;
        let container = match isolation {
            Isolation::AppContainer => Some(Container::new(&name)?),
            Isolation::Job { .. } => None,
        };
        let folders = Self { root, container };
        for name in ["program", "module", "work"] {
            let folder = folders.root.join(name);
            fs::create_dir(&folder)?;
            if let Some(container) = &folders.container {
                let access = if name == "work" {
                    GENERIC_ALL
                } else {
                    GENERIC_READ | GENERIC_EXECUTE
                };
                grant(&folder, container, access)?;
            }
        }
        fs::copy(worker, folders.program())?;
        if let Some((file, bytes)) = module {
            fs::write(folders.root.join("module").join(file), bytes)?;
        }
        Ok(folders)
    }

    pub fn program(&self) -> PathBuf {
        self.root.join("program").join("worker.exe")
    }

    pub fn module(&self, file: &str) -> PathBuf {
        self.root.join("module").join(file)
    }

    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        // An image stays in use for a moment after its process ended.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.root).is_ok() || !self.root.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// The identity of an AppContainer and its registered profile. The profile
/// has a folder and registry keys of its own, which go with it. Windows
/// starts no process for an identity that is only derived from a name: the
/// start fails with error 2.
struct Container {
    name: Vec<u16>,
    sid: PSID,
}

impl Container {
    fn new(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let mut sid: PSID = ptr::null_mut();
        // SAFETY: The strings end with a NUL, no capability is given, and
        // `sid` receives a pointer that `FreeSid` frees.
        let result = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                ptr::null(),
                0,
                &mut sid,
            )
        };
        if result < 0 || sid.is_null() {
            return Err(io::Error::other(format!(
                "no AppContainer profile ({result:#010x})"
            )));
        }
        Ok(Self { name, sid })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: The name ends with a NUL; the pointer came from the call
        // above and is freed once.
        unsafe {
            DeleteAppContainerProfile(self.name.as_ptr());
            FreeSid(self.sid);
        }
    }
}

/// Add `access` for `container` to the folder's own list, for all that will be in it.
fn grant(folder: &Path, container: &Container, access: u32) -> io::Result<()> {
    let name = wide(folder);
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: container.sid.cast(),
        },
    };
    let check = |code: u32| {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    };
    // SAFETY: The name and the identity live through the calls. The old list
    // belongs to `descriptor`, which is freed after its last use, as the new
    // list is.
    unsafe {
        let (mut old, mut descriptor) = (ptr::null_mut(), ptr::null_mut());
        check(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut old,
            ptr::null_mut(),
            &mut descriptor,
        ))?;
        let mut new = ptr::null_mut();
        let made = check(SetEntriesInAclW(1, &entry, old, &mut new));
        let set = made.and_then(|()| {
            check(SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                new,
                ptr::null(),
            ))
        });
        LocalFree(new.cast());
        LocalFree(descriptor);
        set
    }
}

/// Start the session's worker with `arguments`. The folders go when it ended.
///
/// The worker has no console. A hidden one needs a `conhost` process, which
/// the limit of one process forbids, and the worker would end at its start.
pub fn start(
    folders: Folders,
    arguments: &[&OsStr],
    isolation: Isolation,
    memory: Option<usize>,
    rules: Rules,
) -> Result<ProcessLink, Fault> {
    spawn(folders, arguments, isolation, memory)
        .map(|(process, pipes)| ProcessLink::new(Box::new(process), pipes, rules))
        .map_err(|error| Fault::NotStarted(error.to_string()))
}

struct Worker {
    process: OwnedHandle,
    job: OwnedHandle,
    _folders: Folders,
}

/// Whether the process `id` still runs.
pub fn runs(id: u32) -> bool {
    // SAFETY: The calls take numbers and the handle just opened.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        if handle.is_null() {
            return false;
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        WaitForSingleObject(handle.as_raw_handle(), 0) != WAIT_OBJECT_0
    }
}

fn spawn(
    folders: Folders,
    arguments: &[&OsStr],
    isolation: Isolation,
    memory: Option<usize>,
) -> io::Result<(Worker, Pipes)> {
    let job = job(isolation, memory)?;
    let (input, to_worker) = io::pipe()?;
    let (from_worker, output) = io::pipe()?;
    let (stderr, errors) = io::pipe()?;
    let mut handles: [HANDLE; 3] = [
        input.as_raw_handle(),
        output.as_raw_handle(),
        errors.as_raw_handle(),
    ];
    for handle in handles {
        // SAFETY: The handle is open. Only the worker gets it: the list
        // below names what this one process inherits.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let mut jobs: [HANDLE; 1] = [job.as_raw_handle()];
    let mut policy = NO_CHILD_PROCESS;
    let mut container = SECURITY_CAPABILITIES {
        AppContainerSid: folders
            .container
            .as_ref()
            .map_or(ptr::null_mut(), |container| container.sid),
        // No capability: no network, no library of the user.
        Capabilities: ptr::null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    };
    let mut attributes = Attributes::new(4)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &mut handles)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &mut jobs)?;
    if isolation != (Isolation::Job { children: true }) {
        attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &mut policy)?;
    }
    if isolation == Isolation::AppContainer {
        if container.AppContainerSid.is_null() {
            return Err(io::Error::other("the folders are not for an AppContainer"));
        }
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &mut container)?;
    }

    let program = folders.program();
    let mut line = quote(program.as_os_str());
    for argument in arguments {
        line.push(" ");
        line.push(quote(argument));
    }
    let (program, mut line) = (wide(program), wide(line));
    let folder = wide(folders.work());
    let environment = environment(&folders.work());
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = handles[0];
    startup.StartupInfo.hStdOutput = handles[1];
    startup.StartupInfo.hStdError = handles[2];
    startup.lpAttributeList = attributes.list();
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: Every string ends with a NUL, the environment with two, and
    // the attribute list and what it points to live through the call.
    let made = unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | DETACHED_PROCESS,
            environment.as_ptr().cast(),
            folder.as_ptr(),
            &startup.StartupInfo,
            &mut started,
        )
    };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Both handles are new and have one owner each.
    let (process, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(started.hProcess),
            OwnedHandle::from_raw_handle(started.hThread),
        )
    };
    Ok((
        Worker {
            process,
            job,
            _folders: folders,
        },
        Pipes {
            input: Box::new(to_worker),
            output: Box::new(from_worker),
            errors: Box::new(stderr),
        },
    ))
}

fn job(isolation: Isolation, memory: Option<usize>) -> io::Result<OwnedHandle> {
    // SAFETY: No name and no attributes; the handle is new and has one owner.
    let job = unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(job)
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    if isolation != (Isolation::Job { children: true }) {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
    }
    if let Some(memory) = memory {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
        limits.JobMemoryLimit = memory;
    }
    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_EXITWINDOWS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_HANDLES
            | JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    };
    // SAFETY: Each structure has the layout and size of its class.
    let set = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        ) != 0
            && SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicUIRestrictions,
                ptr::from_ref(&ui).cast(),
                size_of_val(&ui) as u32,
            ) != 0
    };
    if set {
        Ok(job)
    } else {
        Err(io::Error::last_os_error())
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: The first call only asks for the size; the second gets a
        // buffer of that size, aligned for pointers.
        unsafe {
            InitializeProcThreadAttributeList(ptr::null_mut(), count, 0, &mut size);
            let mut list = Self(vec![0; size.div_ceil(size_of::<usize>())]);
            if InitializeProcThreadAttributeList(list.list(), count, 0, &mut size) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(list)
        }
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }

    /// `value` must outlive the list's use, which the one caller sees to.
    fn set<T>(&mut self, attribute: u32, value: &mut T) -> io::Result<()> {
        // SAFETY: The list was initialized, and the value has the size given.
        let set = unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                attribute as usize,
                ptr::from_mut(value).cast::<c_void>(),
                size_of::<T>(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if set == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: The list was initialized and is not used again.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// What Windows needs to find itself, and the work folder as the temporary
/// one. Nothing of the user's environment, which can hold secrets.
fn environment(work: &Path) -> Vec<u16> {
    let mut block = Vec::new();
    let mut add = |name: &str, value: &OsStr| {
        block.extend(OsStr::new(name).encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    };
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    // Windows points it at the AppContainer's own folder, and starts no
    // process without it.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        add("LOCALAPPDATA", &local);
    }
    add("SystemRoot", &system);
    add("TEMP", work.as_os_str());
    add("TMP", work.as_os_str());
    add("windir", &system);
    block.push(0);
    block
}

/// Quote one argument as the C runtime takes it apart.
fn quote(argument: &OsStr) -> OsString {
    use std::os::windows::ffi::OsStringExt;
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    let mut quoted = vec![QUOTE];
    let mut slashes = 0;
    for unit in argument.encode_wide() {
        if unit == QUOTE {
            quoted.extend(std::iter::repeat_n(SLASH, slashes + 1));
        }
        slashes = if unit == SLASH { slashes + 1 } else { 0 };
        quoted.push(unit);
    }
    quoted.extend(std::iter::repeat_n(SLASH, slashes));
    quoted.push(QUOTE);
    OsString::from_wide(&quoted)
}

impl Process for Worker {
    fn exited(&mut self) -> io::Result<Option<u32>> {
        let process = self.process.as_raw_handle();
        // SAFETY: The handle is open and `code` receives a number.
        unsafe {
            if WaitForSingleObject(process, 0) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0;
            if GetExitCodeProcess(process, &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(code))
        }
    }

    fn end_all(&mut self) {
        // SAFETY: Both handles are open. The job holds every process the
        // worker started.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
            WaitForSingleObject(self.process.as_raw_handle(), 5_000);
        }
    }

    fn written(&mut self) -> Option<u64> {
        let mut info = JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION::default();
        // SAFETY: The job is open and the structure has its class's layout.
        let read = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAndIoAccountingInformation,
                ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
                ptr::null_mut(),
            )
        };
        (read != 0).then_some(info.IoInfo.WriteTransferCount)
    }
}
