//! Оценка памяти всего дерева процессов WebView2 (не только Rust-процесса).
//!
//! Способ: снимок Toolhelp32 всех процессов → по `th32ParentProcessID`
//! строится дерево потомков текущего PID → для каждого потомка
//! `GetProcessMemoryInfo` даёт Working Set. Сумма — приближённая память
//! всего дерева (браузерный, рендер-, GPU- и utility-процессы WebView2).

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
};

#[derive(Debug, Clone, Default)]
pub struct TreeMemory {
    /// Суммарный Working Set всех потомков текущего процесса (включая его самого).
    pub total_bytes: u64,
    /// Сколько процессов вошло в сумму.
    pub process_count: usize,
    /// Сумма только для процессов msedgewebview2.exe.
    pub webview_bytes: u64,
    pub webview_count: usize,
}

fn working_set(pid: u32) -> Option<u64> {
    unsafe {
        let access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
        let handle: HANDLE = OpenProcess(access, false, pid).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let result = GetProcessMemoryInfo(
            handle,
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        result.then_some(counters.WorkingSetSize as u64)
    }
}

fn process_name(entry: &PROCESSENTRY32W) -> String {
    let len = entry
        .szExeFile
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(entry.szExeFile.len());
    String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase()
}

/// Собирает pid всех потомков `root` (включая `root`) по карте parent→children.
fn collect_descendants(parent_of: &std::collections::HashMap<u32, Vec<u32>>, root: u32) -> Vec<u32> {
    let mut out = vec![root];
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        if let Some(children) = parent_of.get(&pid) {
            for &child in children {
                if !out.contains(&child) {
                    out.push(child);
                    stack.push(child);
                }
            }
        }
    }
    out
}

/// Измеряет память дерева процессов текущего приложения.
/// Загрузка физической памяти системой в процентах (0..=100).
///
/// Используется сторожем памяти: при нехватке фоновые вкладки
/// отправляются в suspend, чтобы не перегружать компьютер.
pub fn memory_load_percent() -> Option<u32> {
    unsafe {
        let mut status = windows::Win32::System::SystemInformation::MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<
                windows::Win32::System::SystemInformation::MEMORYSTATUSEX,
            >() as u32,
            ..Default::default()
        };
        windows::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut status).ok()?;
        Some(status.dwMemoryLoad)
    }
}

pub fn measure_tree() -> TreeMemory {
    let my_pid = std::process::id();
    let mut result = TreeMemory::default();
    unsafe {
        let snapshot = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return result,
        };
        let mut parent_of: std::collections::HashMap<u32, Vec<u32>> =
            std::collections::HashMap::new();
        let mut names: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                parent_of
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
                names.insert(entry.th32ProcessID, process_name(&entry));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);

        for pid in collect_descendants(&parent_of, my_pid) {
            if let Some(ws) = working_set(pid) {
                result.total_bytes += ws;
                result.process_count += 1;
                if names.get(&pid).map(|n| n.contains("msedgewebview2")).unwrap_or(false) {
                    result.webview_bytes += ws;
                    result.webview_count += 1;
                }
            }
        }
    }
    result
}

pub fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.2} ГБ", mb / 1024.0)
    } else if mb >= 1.0 {
        format!("{:.1} МБ", mb)
    } else {
        format!("{:.0} КБ", bytes as f64 / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn descendants_include_grandchildren() {
        let mut m: HashMap<u32, Vec<u32>> = HashMap::new();
        m.insert(1, vec![2, 3]);
        m.insert(2, vec![4]);
        m.insert(5, vec![6]); // чужое поддерево
        let d = collect_descendants(&m, 1);
        assert!(d.contains(&1) && d.contains(&2) && d.contains(&3) && d.contains(&4));
        assert!(!d.contains(&5) && !d.contains(&6));
    }

    #[test]
    fn measure_own_tree_is_nonzero() {
        let m = measure_tree();
        // Собственный процесс обязан иметь Working Set > 0.
        assert!(m.process_count >= 1);
        assert!(m.total_bytes > 0);
    }

    #[test]
    fn format_bytes_scales() {
        assert_eq!(format_bytes(2048), "2 КБ");
        assert!(format_bytes(5 * 1024 * 1024).contains("МБ"));
        assert!(format_bytes(3 * 1024 * 1024 * 1024).contains("ГБ"));
    }
}
