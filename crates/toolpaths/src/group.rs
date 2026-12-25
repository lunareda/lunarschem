// SPDX-License-Identifier: GPL-3.0-or-later
//! A program with all programs it starts, so that stopping it leaves none of them running.
//!
//! A build starts `make` and compilers. On macOS and Linux they share a process
//! group. Windows has no such thing, and an MSYS2 program leaves its parent, so that ending the tree of
//! a process misses it. A job holds every program started inside it.

#[cfg(unix)]
use std::process::Stdio;
use std::process::{Child, Command};

pub struct Group {
    /// Closing it ends every program in it. `None` when Windows refused one.
    #[cfg(windows)]
    job: Option<win32job::Job>,
}

impl Group {
    /// Call it before the program is started.
    #[cfg(unix)]
    pub fn prepare(cmd: &mut Command) {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }

    #[cfg(not(unix))]
    pub fn prepare(_cmd: &mut Command) {}

    /// Call it right after the program is started: what it has started before is not in the group.
    #[cfg(windows)]
    pub fn of(child: &Child) -> Self {
        use std::os::windows::io::AsRawHandle as _;
        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let job = win32job::Job::create_with_limit_info(&limits)
            .ok()
            .filter(|job| job.assign_process(child.as_raw_handle() as isize).is_ok());
        Self { job }
    }

    #[cfg(not(windows))]
    pub fn of(_child: &Child) -> Self {
        Self {}
    }

    /// End the tool and all it started.
    pub fn stop(self, child: &mut Child) {
        #[cfg(unix)]
        {
            // The child leads its group, so its id is the group's; `-id` addresses the whole group.
            let mut system = ["/bin/kill", "/usr/bin/kill"].into_iter();
            let kill = system
                .find(|kill| std::path::Path::new(kill).is_file())
                .unwrap_or("kill");
            let _ = Command::new(kill)
                .args(["-KILL", "--", &format!("-{}", child.id())])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(windows)]
        drop(self.job);
        let _ = child.kill();
        let _ = child.wait();
    }
}
