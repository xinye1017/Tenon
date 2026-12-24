use std::time::Duration;

/// 从操作系统创建本进程到现在的时间，包含加载 exe 与 DLL 的开销。
#[cfg(windows)]
pub fn since_process_start() -> std::io::Result<Duration> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            SystemInformation::GetSystemTimePreciseAsFileTime,
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };

    let mut created = FILETIME::default();
    let mut unused = [FILETIME::default(); 3];
    let mut now = FILETIME::default();
    let [exit, kernel, user] = &mut unused;
    // SAFETY: 所有指针都指向本栈帧内有效的 FILETIME；伪句柄无需关闭。
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut created, exit, kernel, user) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        GetSystemTimePreciseAsFileTime(&mut now);
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Ok(Duration::from_nanos(
        ticks(now).saturating_sub(ticks(created)) * 100,
    ))
}

#[cfg(not(windows))]
pub fn since_process_start() -> std::io::Result<Duration> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// 最近秩百分位；`samples` 为空时返回 0。
pub fn percentile(samples: &mut [f64], percent: usize) -> f64 {
    samples.sort_by(f64::total_cmp);
    let rank = (samples.len() * percent).div_ceil(100);
    samples.get(rank.saturating_sub(1)).copied().unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_uses_the_nearest_rank() {
        let mut samples: Vec<f64> = (1..=20).rev().map(f64::from).collect();
        assert_eq!(percentile(&mut samples, 50), 10.);
        assert_eq!(percentile(&mut samples, 95), 19.);
        assert_eq!(percentile(&mut [], 95), 0.);
    }
}
