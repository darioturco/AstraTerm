//! Own only the processes attached to this terminal. Detached daemons on Unix
//! are intentionally outside the lifetime of a terminal window.
#[cfg(windows)]
pub struct ProcessTree(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl ProcessTree {
    pub fn attach(child: &dyn portable_pty::Child) -> anyhow::Result<Self> {
        use anyhow::Context;
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: the new job is owned locally; handles remain valid for all
        // calls and the information buffer has the required C layout/size.
        unsafe {
            let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if raw.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let job = std::os::windows::io::OwnedHandle::from_raw_handle(raw);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                return Err(std::io::Error::last_os_error())
                    .context("Configure terminal process job");
            }
            let process = child
                .as_raw_handle()
                .context("Missing child process handle")?;
            if AssignProcessToJobObject(job.as_raw_handle(), process) == 0 {
                return Err(std::io::Error::last_os_error())
                    .context("Attach shell to terminal process job");
            }
            Ok(Self(job))
        }
    }
    pub fn terminate(self) {
        drop(self.0);
    }
}

#[cfg(unix)]
pub struct ProcessTree;
#[cfg(unix)]
impl ProcessTree {
    pub fn attach(_: &dyn portable_pty::Child) -> anyhow::Result<Self> {
        Ok(Self)
    }
    pub fn terminate(self, master: &dyn portable_pty::MasterPty) {
        if let Some(group) = master.process_group_leader() {
            // SAFETY: query comes from this owned PTY; signal its foreground
            // process group, never our own group or a wildcard process id.
            unsafe {
                if group > 0 && group != libc::getpgrp() {
                    libc::kill(-group, libc::SIGHUP);
                }
            }
        }
    }
}
