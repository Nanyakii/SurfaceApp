use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessMemory {
    pub working_set_kb: u64,
    pub private_kb: u64,
}

pub fn current_process_memory() -> ProcessMemory {
    unsafe { query_handle(GetCurrentProcess()) }
}

pub fn process_memory_by_pid(pid: u32) -> Option<ProcessMemory> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let pm = query_handle(h);
        CloseHandle(h);
        if pm.working_set_kb == 0 && pm.private_kb == 0 {
            None
        } else {
            Some(pm)
        }
    }
}

unsafe fn query_handle(h: windows_sys::Win32::Foundation::HANDLE) -> ProcessMemory {
    let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
    pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let ok = K32GetProcessMemoryInfo(
        h,
        &mut pmc as *mut _ as *mut _,
        pmc.cb,
    );
    if ok != 0 {
        ProcessMemory {
            working_set_kb: (pmc.WorkingSetSize as u64) / 1024,
            private_kb: (pmc.PrivateUsage as u64) / 1024,
        }
    } else {
        ProcessMemory::default()
    }
}

/// Hint Windows to compact the process heap and trim unused pages from this process's working set.
pub fn trim_working_set() {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetProcessHeap() -> HANDLE;
        fn HeapCompact(h_heap: HANDLE, dw_flags: u32) -> usize;
    }
    unsafe {
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}
