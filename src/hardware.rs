#[derive(Debug, Clone)]
pub struct HardwareSpec {
    pub cpu_name: String,
    pub physical_cores: usize,
    pub logical_threads: usize,
    pub p_core_count: usize,
    pub e_core_count: usize,
    pub e_core_threads: usize,
    pub is_hybrid: bool,
    pub total_ram_gb: f32,
    pub available_ram_gb: f32,
    /// Bitmask of E-cores (hybrid CPUs) or trailing least-used cores (homogeneous CPUs) in group 0.
    pub target_affinity_mask: usize,
    pub target_thread_count: usize,
    pub strategy_summary: String,
}

#[derive(Debug, Clone)]
pub struct HardwareRecommendation {
    pub preset_id: &'static str,
    pub preset_label: &'static str,
    pub recommended_ai_per_player: u32,
    pub recommended_max_ai_slots: u32,
    pub recommended_num_threads: u32,
    pub recommended_send_hz: u32,
    pub reason: String,
}

impl HardwareSpec {
    pub fn core_layout_label(&self) -> String {
        if self.is_hybrid {
            format!(
                "{}P + {}E ({} threads)",
                self.p_core_count, self.e_core_count, self.logical_threads
            )
        } else {
            format!(
                "{} cores / {} threads",
                self.physical_cores, self.logical_threads
            )
        }
    }

    pub fn recommend(&self) -> HardwareRecommendation {
        let ram = self.total_ram_gb;
        let cores = self.physical_cores;

        if ram >= 28.0 && (cores >= 10 || (self.is_hybrid && self.e_core_threads >= 4)) {
            HardwareRecommendation {
                preset_id: "ultra_3000_zerolag",
                preset_label: "Max 3000 / SRP Mix (Heavy)",
                recommended_ai_per_player: 85,
                recommended_max_ai_slots: 180,
                recommended_num_threads: 3,
                recommended_send_hz: 16,
                reason: format!(
                    "{:.0} GB RAM and {} handle dense Low-AI traffic comfortably while leaving main cores free for the game.",
                    ram,
                    self.core_layout_label()
                ),
            }
        } else if ram >= 15.0 && cores >= 6 {
            HardwareRecommendation {
                preset_id: "shashki_pro",
                preset_label: "No Hesi 1500 / SRP Mix",
                recommended_ai_per_player: 70,
                recommended_max_ai_slots: 160,
                recommended_num_threads: 2,
                recommended_send_hz: 16,
                reason: format!(
                    "{:.0} GB RAM and {} are ideal for 1500-car Smart Stream with zero FPS drop.",
                    ram,
                    self.core_layout_label()
                ),
            }
        } else if ram >= 11.0 && cores >= 4 {
            HardwareRecommendation {
                preset_id: "shutoko_highway",
                preset_label: "Highway 400 (Low-AI)",
                recommended_ai_per_player: 45,
                recommended_max_ai_slots: 90,
                recommended_num_threads: 2,
                recommended_send_hz: 16,
                reason: format!(
                    "{:.0} GB RAM and {} work best with balanced streaming traffic.",
                    ram,
                    self.core_layout_label()
                ),
            }
        } else {
            HardwareRecommendation {
                preset_id: "calm_city",
                preset_label: "Light 80 (Low-Spec PC)",
                recommended_ai_per_player: 24,
                recommended_max_ai_slots: 45,
                recommended_num_threads: 1,
                recommended_send_hz: 15,
                reason: format!(
                    "Compact memory/CPU budget ({:.0} GB RAM, {}). Light preset protects game FPS.",
                    ram,
                    self.core_layout_label()
                ),
            }
        }
    }
}

/// Detect real CPU topology (including hybrid P-core / E-core EfficiencyClass), brand name, and RAM.
pub fn detect_hardware() -> HardwareSpec {
    let cpu_name = detect_cpu_name();
    let (total_ram_gb, available_ram_gb) = detect_ram_gb();
    let topo = detect_cpu_topology();

    let (target_affinity_mask, target_thread_count, strategy_summary) =
        compute_affinity_strategy(&topo);

    HardwareSpec {
        cpu_name,
        physical_cores: topo.physical_cores.max(1),
        logical_threads: topo.logical_threads.max(1),
        p_core_count: topo.p_cores,
        e_core_count: topo.e_cores,
        e_core_threads: topo.e_core_threads,
        is_hybrid: topo.is_hybrid,
        total_ram_gb,
        available_ram_gb,
        target_affinity_mask,
        target_thread_count,
        strategy_summary,
    }
}

#[derive(Debug, Default)]
struct CpuTopology {
    physical_cores: usize,
    logical_threads: usize,
    p_cores: usize,
    e_cores: usize,
    e_core_threads: usize,
    e_core_mask: usize,
    all_group0_mask: usize,
    is_hybrid: bool,
}

fn compute_affinity_strategy(topo: &CpuTopology) -> (usize, usize, String) {
    // 1. Hybrid CPU (Intel 12th+ Gen / Core Ultra / etc.): pin server strictly to E-cores!
    if topo.is_hybrid && topo.e_core_mask != 0 {
        let count = topo.e_core_mask.count_ones() as usize;
        return (
            topo.e_core_mask,
            count,
            format!(
                "Hybrid CPU detected: server pinned to {} E-core thread(s) (mask 0x{:X}), leaving all {} P-core(s) free for Assetto Corsa.",
                count, topo.e_core_mask, topo.p_cores
            ),
        );
    }

    // 2. Homogeneous CPU: leave front cores (core 0+) for the game and pin server to trailing cores.
    let usable_threads = topo.logical_threads.min(usize::BITS as usize);
    if usable_threads <= 2 {
        let mask = topo.all_group0_mask;
        return (
            mask,
            usable_threads.max(1),
            "2 or fewer threads detected: using Below Normal priority without core pinning."
                .to_string(),
        );
    }

    let reserve_for_server = if usable_threads >= 16 {
        4
    } else if usable_threads >= 8 {
        2
    } else {
        // 3..=7 threads: give last 1 thread (or 2 if >= 6) so game keeps the majority
        if usable_threads >= 6 { 2 } else { 1 }
    };

    let start_bit = usable_threads.saturating_sub(reserve_for_server);
    let mut mask: usize = 0;
    for bit in start_bit..usable_threads {
        mask |= 1usize << bit;
    }

    (
        mask,
        reserve_for_server,
        format!(
            "Standard CPU: server pinned to trailing {} thread(s) (#{}-#{}, mask 0x{:X}), leaving primary cores free for Assetto Corsa.",
            reserve_for_server,
            start_bit,
            usable_threads - 1,
            mask
        ),
    )
}

fn detect_cpu_name() -> String {
    #[cfg(windows)]
    {
        const HKEY_LOCAL_MACHINE: isize = (0x8000_0002u32 as i32) as isize;
        const KEY_READ: u32 = 0x20019;
        const REG_SZ: u32 = 1;
        const ERROR_SUCCESS: i32 = 0;

        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn RegOpenKeyExW(
                hKey: *mut core::ffi::c_void,
                lpSubKey: *const u16,
                ulOptions: u32,
                samDesired: u32,
                phkResult: *mut *mut core::ffi::c_void,
            ) -> i32;
            fn RegQueryValueExW(
                hKey: *mut core::ffi::c_void,
                lpValueName: *const u16,
                lpReserved: *mut u32,
                lpType: *mut u32,
                lpData: *mut u8,
                lpcbData: *mut u32,
            ) -> i32;
            fn RegCloseKey(hKey: *mut core::ffi::c_void) -> i32;
        }

        let subkey: Vec<u16> = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let value_name: Vec<u16> = "ProcessorNameString"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let mut hkey: *mut core::ffi::c_void = std::ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE as *mut core::ffi::c_void,
                subkey.as_ptr(),
                0,
                KEY_READ,
                &mut hkey,
            )
        };
        if status == ERROR_SUCCESS && !hkey.is_null() {
            let mut val_type: u32 = 0;
            let mut buf_bytes: [u16; 256] = [0u16; 256];
            let mut data_len: u32 = (buf_bytes.len() * std::mem::size_of::<u16>()) as u32;
            let q = unsafe {
                RegQueryValueExW(
                    hkey,
                    value_name.as_ptr(),
                    std::ptr::null_mut(),
                    &mut val_type,
                    buf_bytes.as_mut_ptr() as *mut u8,
                    &mut data_len,
                )
            };
            unsafe {
                RegCloseKey(hkey);
            }
            if q == ERROR_SUCCESS && val_type == REG_SZ && data_len >= 2 {
                let u16_len = (data_len as usize / 2).min(buf_bytes.len());
                let slice = &buf_bytes[..u16_len];
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let name = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                if !name.is_empty() {
                    return name;
                }
            }
        }
    }
    "Unknown CPU".to_string()
}

#[cfg(windows)]
fn detect_ram_gb() -> (f32, f32) {
    #[repr(C)]
    #[allow(non_snake_case)]
    struct MemoryStatusEx {
        dwLength: u32,
        dwMemoryLoad: u32,
        ullTotalPhys: u64,
        ullAvailPhys: u64,
        ullTotalPageFile: u64,
        ullAvailPageFile: u64,
        ullTotalVirtual: u64,
        ullAvailVirtual: u64,
        ullAvailExtendedVirtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
    }

    let mut ms = MemoryStatusEx {
        dwLength: std::mem::size_of::<MemoryStatusEx>() as u32,
        dwMemoryLoad: 0,
        ullTotalPhys: 0,
        ullAvailPhys: 0,
        ullTotalPageFile: 0,
        ullAvailPageFile: 0,
        ullTotalVirtual: 0,
        ullAvailVirtual: 0,
        ullAvailExtendedVirtual: 0,
    };

    let ok = unsafe { GlobalMemoryStatusEx(&mut ms) };
    if ok != 0 {
        let total = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let avail = ms.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        (total as f32, avail as f32)
    } else {
        (0.0, 0.0)
    }
}

#[cfg(not(windows))]
fn detect_ram_gb() -> (f32, f32) {
    (16.0, 8.0)
}

#[cfg(windows)]
fn detect_cpu_topology() -> CpuTopology {
    // RelationProcessorCore = 0
    const RELATION_PROCESSOR_CORE: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(non_snake_case)]
    struct GroupAffinity {
        Mask: usize,
        Group: u16,
        Reserved: [u16; 3],
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessorRelationship {
        Flags: u8,
        EfficiencyClass: u8,
        Reserved: [u8; 20],
        GroupCount: u16,
        GroupMask: [GroupAffinity; 1],
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SystemLogicalProcessorInformationExHeader {
        Relationship: u32,
        Size: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLogicalProcessorInformationEx(
            RelationshipType: u32,
            Buffer: *mut u8,
            ReturnedLength: *mut u32,
        ) -> i32;
    }

    let mut needed: u32 = 0;
    unsafe {
        GetLogicalProcessorInformationEx(RELATION_PROCESSOR_CORE, std::ptr::null_mut(), &mut needed);
    }
    if needed == 0 {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let mask = if threads >= usize::BITS as usize {
            usize::MAX
        } else {
            (1usize << threads) - 1
        };
        return CpuTopology {
            physical_cores: (threads / 2).max(1),
            logical_threads: threads,
            all_group0_mask: mask,
            ..Default::default()
        };
    }

    let mut buf = vec![0u8; needed as usize];
    let ok = unsafe {
        GetLogicalProcessorInformationEx(RELATION_PROCESSOR_CORE, buf.as_mut_ptr(), &mut needed)
    };
    if ok == 0 {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let mask = if threads >= usize::BITS as usize {
            usize::MAX
        } else {
            (1usize << threads) - 1
        };
        return CpuTopology {
            physical_cores: (threads / 2).max(1),
            logical_threads: threads,
            all_group0_mask: mask,
            ..Default::default()
        };
    }

    let mut cores: Vec<(u8, usize, u16)> = Vec::new(); // (efficiency_class, mask, group)
    let mut offset: usize = 0;
    let total_len = needed as usize;

    while offset + std::mem::size_of::<SystemLogicalProcessorInformationExHeader>() <= total_len {
        let header = unsafe {
            &*(buf.as_ptr().add(offset) as *const SystemLogicalProcessorInformationExHeader)
        };
        let entry_size = header.Size as usize;
        if entry_size == 0 || offset + entry_size > total_len {
            break;
        }
        if header.Relationship == RELATION_PROCESSOR_CORE {
            let rel_ptr = unsafe {
                buf.as_ptr().add(
                    offset + std::mem::size_of::<SystemLogicalProcessorInformationExHeader>(),
                ) as *const ProcessorRelationship
            };
            let rel = unsafe { &*rel_ptr };
            let eff = rel.EfficiencyClass;
            let gcount = rel.GroupCount as usize;
            let gm_base = std::ptr::addr_of!(rel.GroupMask) as *const GroupAffinity;
            for g in 0..gcount {
                let ga = unsafe { *gm_base.add(g) };
                cores.push((eff, ga.Mask, ga.Group));
            }
        }
        offset += entry_size;
    }

    if cores.is_empty() {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        return CpuTopology {
            physical_cores: (threads / 2).max(1),
            logical_threads: threads,
            ..Default::default()
        };
    }

    let min_eff = cores.iter().map(|c| c.0).min().unwrap_or(0);
    let max_eff = cores.iter().map(|c| c.0).max().unwrap_or(0);
    let is_hybrid = max_eff > min_eff;

    let mut topo = CpuTopology {
        is_hybrid,
        ..Default::default()
    };

    for (eff, mask, group) in &cores {
        let t_cnt = mask.count_ones() as usize;
        topo.physical_cores += 1;
        topo.logical_threads += t_cnt;
        if *group == 0 {
            topo.all_group0_mask |= *mask;
        }
        if is_hybrid {
            if *eff == min_eff {
                topo.e_cores += 1;
                topo.e_core_threads += t_cnt;
                if *group == 0 {
                    topo.e_core_mask |= *mask;
                }
            } else {
                topo.p_cores += 1;
            }
        }
    }

    topo
}

#[cfg(not(windows))]
fn detect_cpu_topology() -> CpuTopology {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    CpuTopology {
        physical_cores: (threads / 2).max(1),
        logical_threads: threads,
        all_group0_mask: (1usize << threads.min(63)) - 1,
        ..Default::default()
    }
}

/// Apply real Windows CPU affinity mask and BELOW_NORMAL priority to the spawned server process.
pub fn apply_process_optimization(
    pid: u32,
    affinity_mask: Option<usize>,
    below_normal_priority: bool,
) -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        const PROCESS_SET_INFORMATION: u32 = 0x0200;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> *mut core::ffi::c_void;
            fn SetProcessAffinityMask(hProcess: *mut core::ffi::c_void, dwProcessAffinityMask: usize) -> i32;
            fn SetPriorityClass(hProcess: *mut core::ffi::c_void, dwPriorityClass: u32) -> i32;
            fn CloseHandle(hObject: *mut core::ffi::c_void) -> i32;
        }

        let handle = unsafe {
            OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return Err("Could not open server process handle for CPU optimization.".to_string());
        }

        let mut notes = Vec::new();
        if let Some(mask) = affinity_mask {
            if mask != 0 {
                let ok = unsafe { SetProcessAffinityMask(handle, mask) };
                if ok != 0 {
                    notes.push(format!(
                        "pinned to {} thread(s) (mask 0x{:X})",
                        mask.count_ones(),
                        mask
                    ));
                }
            }
        }
        if below_normal_priority {
            let ok = unsafe { SetPriorityClass(handle, BELOW_NORMAL_PRIORITY_CLASS) };
            if ok != 0 {
                notes.push("priority Below Normal (game FPS protected)".to_string());
            }
        }

        unsafe {
            CloseHandle(handle);
        }
        Ok(notes)
    }

    #[cfg(not(windows))]
    {
        let _ = (pid, affinity_mask, below_normal_priority);
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_cpu_picks_only_e_cores() {
        let topo = CpuTopology {
            physical_cores: 16,
            logical_threads: 24,
            p_cores: 8,
            e_cores: 8,
            e_core_threads: 8,
            e_core_mask: 0x00FF_0000,
            all_group0_mask: 0x00FF_FFFF,
            is_hybrid: true,
        };
        let (mask, cnt, msg) = compute_affinity_strategy(&topo);
        assert_eq!(mask, 0x00FF_0000);
        assert_eq!(cnt, 8);
        assert!(msg.contains("E-core"));
    }

    #[test]
    fn standard_cpu_picks_trailing_cores() {
        let topo = CpuTopology {
            physical_cores: 6,
            logical_threads: 12,
            p_cores: 0,
            e_cores: 0,
            e_core_threads: 0,
            e_core_mask: 0,
            all_group0_mask: 0x0FFF,
            is_hybrid: false,
        };
        let (mask, cnt, _) = compute_affinity_strategy(&topo);
        assert_eq!(cnt, 2);
        assert_eq!(mask, (1 << 10) | (1 << 11));
    }

    #[test]
    fn detects_real_host_hardware() {
        let hw = detect_hardware();
        assert!(hw.logical_threads >= 1);
        assert!(hw.total_ram_gb > 0.5);
        assert!(hw.target_affinity_mask != 0);
        #[cfg(windows)]
        assert_ne!(hw.cpu_name, "Unknown CPU");
        let rec = hw.recommend();
        assert!(!rec.preset_id.is_empty());
        println!(
            "HOST_HW: {} | {} | {:.1}/{:.1} GB RAM | {}",
            hw.cpu_name,
            hw.core_layout_label(),
            hw.available_ram_gb,
            hw.total_ram_gb,
            hw.strategy_summary
        );
    }
}
