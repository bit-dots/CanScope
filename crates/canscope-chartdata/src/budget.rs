use crate::key::SeriesKey;

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;
const MIN_BUDGET: u64 = 256 * MB;
const TOTAL_CAP: u64 = 2 * GB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinToken(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryBudget {
    pub raw_limit_bytes: u64,
    pub total_limit_bytes: u64,
}

impl MemoryBudget {
    pub fn default_budget() -> Self {
        let available = available_system_memory_bytes()
            .ok()
            .flatten()
            .unwrap_or(MIN_BUDGET);
        let total = (available / 4).clamp(MIN_BUDGET, TOTAL_CAP);
        Self {
            raw_limit_bytes: total,
            total_limit_bytes: total,
        }
    }

    pub fn with_limit(total_limit_bytes: u64) -> Self {
        Self {
            raw_limit_bytes: total_limit_bytes,
            total_limit_bytes: total_limit_bytes,
        }
    }
}

pub fn available_system_memory_bytes() -> Result<Option<u64>, String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            dwMemoryLoad: 0,
            ullTotalPhys: 0,
            ullAvailPhys: 0,
            ullTotalPageFile: 0,
            ullAvailPageFile: 0,
            ullTotalVirtual: 0,
            ullAvailVirtual: 0,
            ullAvailExtendedVirtual: 0,
        };
        let succeeded = unsafe { GlobalMemoryStatusEx(&mut status) };
        if succeeded == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        return Ok((status.ullAvailPhys > 0).then_some(status.ullAvailPhys));
    }

    #[cfg(target_os = "macos")]
    {
        #[link(name = "System")]
        unsafe extern "C" {
            fn mach_port_deallocate(
                task: libc::mach_port_t,
                name: libc::mach_port_t,
            ) -> libc::kern_return_t;
        }

        #[allow(deprecated)]
        let host = unsafe { libc::mach_host_self() };
        let mut stats = unsafe { std::mem::zeroed::<libc::vm_statistics64_data_t>() };
        let mut count = libc::HOST_VM_INFO64_COUNT;
        #[allow(deprecated)]
        let result = unsafe {
            libc::host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                &mut stats as *mut _ as *mut libc::integer_t,
                &mut count,
            )
        };
        #[allow(deprecated)]
        let deallocate_result = unsafe { mach_port_deallocate(libc::mach_task_self(), host) };

        if result != libc::KERN_SUCCESS {
            return Err(format!("host_statistics64 failed with code {result}"));
        }
        if deallocate_result != libc::KERN_SUCCESS {
            return Err(format!(
                "mach_port_deallocate failed with code {deallocate_result}"
            ));
        }

        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page_size <= 0 {
            return Err("Failed to determine the system page size".into());
        }

        let available_pages = u64::from(stats.free_count)
            .saturating_add(u64::from(stats.inactive_count))
            .saturating_add(u64::from(stats.speculative_count));
        let available_bytes = available_pages.saturating_mul(page_size as u64);
        return Ok((available_bytes > 0).then_some(available_bytes));
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        let available = system.available_memory();
        Ok((available > 0).then_some(available))
    }
}

impl Default for MemoryBudget {
    fn default() -> Self {
        Self::default_budget()
    }
}

#[cfg(target_os = "macos")]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_available_system_memory() {
        assert!(available_system_memory_bytes().unwrap().unwrap() > 0);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinRecord {
    pub token: PinToken,
    pub series: Vec<SeriesKey>,
    pub t0: f64,
    pub t1: f64,
}
