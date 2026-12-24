//! 用 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）托管外部 Agent 进程树。

use std::{
    ffi::c_void,
    io, mem,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command},
    ptr,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, OpenThread, PROCESS_SYNCHRONIZE,
            ResumeThread, THREAD_SUSPEND_RESUME, WaitForSingleObject,
        },
    },
};

const MAX_LISTED_PROCESSES: usize = 256;

/// 句柄关闭时（包括本进程崩溃）由内核终止其中所有进程。
pub struct ProcessJob(OwnedHandle);

impl ProcessJob {
    pub fn new() -> io::Result<Self> {
        // SAFETY: 空的安全属性与名称是文档允许的；返回的句柄由 OwnedHandle 独占。
        let job = unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Self(OwnedHandle::from_raw_handle(handle))
        };

        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: 指针与长度描述同一个有效的结构体。
        check(unsafe {
            SetInformationJobObject(
                job.raw(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                mem::size_of_val(&limits) as u32,
            )
        })?;
        Ok(job)
    }

    /// 以挂起状态创建进程，入 Job 后再恢复，子进程没有机会在入 Job 之前派生孙进程。
    pub fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        let mut child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .spawn()?;
        // SAFETY: 两个句柄在调用期间都有效。
        let started =
            check(unsafe { AssignProcessToJobObject(self.raw(), child.as_raw_handle() as HANDLE) })
                .and_then(|()| resume_process(child.id()));
        if let Err(error) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(child)
    }

    pub fn process_ids(&self) -> io::Result<Vec<u32>> {
        let header = mem::size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
        let bytes = header + (MAX_LISTED_PROCESSES - 1) * mem::size_of::<usize>();
        let mut buffer = vec![0usize; bytes.div_ceil(mem::size_of::<usize>())];
        // SAFETY: 缓冲区按 usize 对齐且长度足够；内核保证写入的条目数不超过缓冲区。
        unsafe {
            check(QueryInformationJobObject(
                self.raw(),
                JobObjectBasicProcessIdList,
                buffer.as_mut_ptr().cast::<c_void>(),
                bytes as u32,
                ptr::null_mut(),
            ))?;
            let list = buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
            let count = (*list).NumberOfProcessIdsInList as usize;
            let ids = (&raw const (*list).ProcessIdList).cast::<usize>();
            Ok((0..count).map(|index| *ids.add(index) as u32).collect())
        }
    }

    pub fn terminate(&self) -> io::Result<()> {
        // SAFETY: 句柄有效。
        check(unsafe { TerminateJobObject(self.raw(), 1) })
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle() as HANDLE
    }
}

pub fn is_process_running(pid: u32) -> bool {
    // SAFETY: 句柄只在本函数内使用并关闭。
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let running = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        CloseHandle(handle);
        running
    }
}

fn resume_process(pid: u32) -> io::Result<()> {
    // SAFETY: 快照与线程句柄在各自作用域内关闭，THREADENTRY32 已按要求设置 dwSize。
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        let mut entry = THREADENTRY32 {
            dwSize: mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut found = Thread32First(snapshot.as_raw_handle() as HANDLE, &mut entry) != 0;
        while found {
            if entry.th32OwnerProcessID == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let previous = ResumeThread(thread);
                let error = io::Error::last_os_error();
                CloseHandle(thread);
                return if previous == u32::MAX {
                    Err(error)
                } else {
                    Ok(())
                };
            }
            found = Thread32Next(snapshot.as_raw_handle() as HANDLE, &mut entry) != 0;
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "suspended process has no thread",
    ))
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
