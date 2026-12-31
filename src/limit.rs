//! Keeps NightRust and the web view's processes together below the memory limit chosen in the setup.
//!
//! A job object only tells which processes are ours. Its own memory limit is not used: that one counts
//! promised memory and makes the web view crash. Instead every process gets a hard ceiling on the memory
//! it may hold, and Windows moves the rest to disk.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::core::PWSTR;

const MB: usize = 1 << 20;
/// The group of our processes, once there is one.
static JOB: AtomicUsize = AtomicUsize::new(0);
/// Left free for a process that starts between two looks.
const SPARE: usize = 20 * MB;
/// No process is pushed below this, or it could hardly run.
const LEAST: usize = 8 * MB;

/// The ceiling of each process, from what each holds now. Together they never exceed `limit`,
/// unless there are so many processes that `LEAST` alone does.
pub fn shares(held: &[usize], limit: usize) -> Vec<usize> {
    if held.is_empty() {
        return Vec::new();
    }
    let limit = limit.saturating_sub(SPARE);
    let total: usize = held.iter().sum();
    if total <= limit {
        let more = (limit - total) / held.len();
        return held.iter().map(|h| (h + more).max(LEAST)).collect();
    }
    // Too much: one common height is cut off, so that only the biggest give something up.
    let (mut low, mut high) = (0, limit);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if held.iter().map(|h| (*h).min(mid)).sum::<usize>() <= limit { low = mid } else { high = mid - 1 }
    }
    held.iter().map(|h| (*h).min(low).max(LEAST)).collect()
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn open(id: u32) -> Option<Self> {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, id).ok().map(Process) }
    }

    /// Links open in the user's own browser, which must be left alone.
    fn ours(&self, id: u32) -> bool {
        if id == std::process::id() {
            return true;
        }
        let mut name = [0u16; 1024];
        let mut len = name.len() as u32;
        let found = unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut len) };
        found.is_ok() && String::from_utf16_lossy(&name[..len as usize]).to_lowercase().ends_with("\\msedgewebview2.exe")
    }

    /// Bytes held in memory by this process alone, and all it holds with what it shares.
    fn held(&self) -> Option<(usize, usize)> {
        let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        if unsafe { GetProcessMemoryInfo(self.0, &mut c as *mut _ as *mut _, size) }.is_ok() {
            return Some((c.PrivateWorkingSetSize, c.WorkingSetSize));
        }
        // Older Windows 10 does not know the number we want.
        let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        unsafe { GetProcessMemoryInfo(self.0, &mut c as *mut _ as *mut _, size) }.ok()?;
        Some((c.PrivateUsage.min(c.WorkingSetSize), c.WorkingSetSize))
    }

    fn cap(&self, most: usize) {
        let flags = QUOTA_LIMITS_HARDWS_MAX_ENABLE | QUOTA_LIMITS_HARDWS_MIN_DISABLE;
        let _ = unsafe { SetProcessWorkingSetSizeEx(self.0, MB.min(most / 2), most, flags) };
    }
}

fn members(job: HANDLE) -> Vec<u32> {
    const MOST: usize = 256;
    // Two counts, then the ids.
    let mut list = [0usize; MOST + 1];
    let size = std::mem::size_of_val(&list) as u32;
    let ok = unsafe { QueryInformationJobObject(Some(job), JobObjectBasicProcessIdList, list.as_mut_ptr() as *mut c_void, size, None) };
    if ok.is_err() {
        return Vec::new();
    }
    let count = (list[0] >> 32).min(MOST);
    list[1..=count].iter().map(|id| *id as u32).collect()
}

/// One look at all processes. Returns the bytes they hold together.
fn look(job: HANDLE, limit: usize) -> usize {
    let all: Vec<_> = members(job)
        .into_iter()
        .filter_map(|id| Process::open(id).filter(|p| p.ours(id)))
        .filter_map(|p| p.held().map(|h| (p, h)))
        .collect();
    let own: Vec<usize> = all.iter().map(|(_, h)| h.0).collect();
    for ((p, (own, whole)), most) in all.iter().zip(shares(&own, limit)) {
        // The ceiling counts shared pages too, the limit does not.
        p.cap(most + whole.saturating_sub(*own));
    }
    own.iter().sum()
}

/// Starts watching. Every process started from now on belongs to the group by itself.
pub fn start(limit_mb: u32) {
    let limit = limit_mb as usize * MB;
    unsafe {
        let Ok(job) = CreateJobObjectW(None, None) else { return };
        if AssignProcessToJobObject(job, GetCurrentProcess()).is_err() {
            let _ = CloseHandle(job);
            return;
        }
        let job = job.0 as usize;
        JOB.store(job, Ordering::Relaxed);
        std::thread::spawn(move || {
            let job = HANDLE(job as *mut c_void);
            loop {
                // Far below the limit there is no hurry.
                let near = look(job, limit) > limit / 4;
                std::thread::sleep(Duration::from_millis(if near { 100 } else { 250 }));
            }
        });
    }
}

/// Whether a process may be started outside the group, if it asks for that.
pub fn let_go(on: bool) {
    let job = JOB.load(Ordering::Relaxed);
    if job == 0 {
        return;
    }
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    if on {
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    }
    let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
    let _ = unsafe { SetInformationJobObject(HANDLE(job as *mut c_void), JobObjectExtendedLimitInformation, &info as *const _ as *const c_void, size) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_stay_below_the_limit() {
        for held in [vec![30, 160, 58, 40, 10], vec![30, 900, 58, 40, 10], vec![300, 300, 300], vec![5]] {
            let held: Vec<usize> = held.iter().map(|h| h * MB).collect();
            let s = shares(&held, 400 * MB);
            assert!(s.iter().sum::<usize>() <= 400 * MB, "{s:?}");
        }
        // The small ones keep what they have.
        let s = shares(&[30 * MB, 900 * MB], 400 * MB);
        assert_eq!(s, [30 * MB, 350 * MB]);
        assert!(shares(&[], 400 * MB).is_empty());
    }

    #[test]
    fn a_hungry_process_is_held_back() {
        // This test process itself takes 200 MB and may keep 100.
        let me = Process::open(std::process::id()).unwrap();
        let mut data = vec![1u8; 200 * MB];
        me.cap(100 * MB);
        for i in (0..data.len()).step_by(4096) {
            data[i] = data[i].wrapping_add(1);
        }
        let held = me.held().unwrap().1;
        let _ = unsafe { SetProcessWorkingSetSizeEx(me.0, MB, 1000 * MB, QUOTA_LIMITS_HARDWS_MAX_DISABLE | QUOTA_LIMITS_HARDWS_MIN_DISABLE) };
        assert!(held <= 101 * MB, "{} MB", held / MB);
        assert!(data.iter().step_by(4096).all(|b| *b == 2));
    }
}
