use std::{
    io,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use crate::job::ProcessJob;

const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

/// 由 Tenon 启动的进程树。释放时整棵树都会终止，包括 Tenon 自身崩溃的情况。
pub struct ManagedProcess {
    child: Child,
    #[cfg(windows)]
    job: ProcessJob,
}

impl ManagedProcess {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let job = ProcessJob::new()?;
            let child = job.spawn(command)?;
            Ok(Self { child, job })
        }
        #[cfg(not(windows))]
        Ok(Self {
            child: command.spawn()?,
        })
    }

    pub fn child_mut(&mut self) -> &mut Child {
        &mut self.child
    }

    #[cfg(windows)]
    pub fn process_ids(&self) -> io::Result<Vec<u32>> {
        self.job.process_ids()
    }

    /// 整棵树自行退出时返回 `true`；超时后由 `Drop` 强制终止。
    pub fn wait(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.has_exited() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn has_exited(&mut self) -> bool {
        let exited = matches!(self.child.try_wait(), Ok(Some(_)));
        #[cfg(windows)]
        let exited = exited && self.job.process_ids().is_ok_and(|ids| ids.is_empty());
        exited
    }
}

impl Drop for ManagedProcess {
    fn drop(&mut self) {
        // 失败时句柄随后关闭，内核仍会终止 Job 内的进程。
        #[cfg(windows)]
        let _ = self.job.terminate();
        #[cfg(not(windows))]
        let _ = self.child.kill();
        // 终止是异步的，等到整棵树真正退出。
        self.wait(EXIT_TIMEOUT);
    }
}
