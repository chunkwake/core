//! Загрузка процесса и машины: ядра, RSS, потоки, память системы.
//!
//! `sysinfo` берёт числа из системных вызовов ОС (Windows: `GetSystemTimes`,
//! `GetProcessMemoryInfo`; Linux: `/proc`). Свой процесс на обеих платформах
//! читается напрямую: на Windows это дешевле, на Linux надёжнее в контейнере.
//!
//! В `sysinfo` 0.40 конструкторы возвращают `Result`, а загрузка CPU — это
//! разница между двумя опросами, поэтому первый снимок всегда нулевой.

use serde::{Deserialize, Serialize};
#[cfg(not(any(windows, target_os = "linux")))]
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
use sysinfo::{RefreshKind, System};

/// Загрузка одного ядра.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct CoreLoad {
    /// Загрузка 0..100 %.
    pub usage: f32,
}

/// Снимок процесса и системы.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProcStats {
    /// Загрузка по ядрам, %.
    pub cores: Vec<CoreLoad>,
    /// Средняя загрузка по всем ядрам, %.
    pub cpu_total: f32,
    /// Процесс занимает столько процентов одного ядра (может быть > 100).
    pub process_cpu: f32,
    /// Резидентная память процесса, байты.
    pub rss: u64,
    /// Виртуальная память процесса, байты.
    pub vsz: u64,
    pub threads: usize,
    /// Сколько живёт процесс, секунды.
    pub uptime: u64,
    /// Память системы: всего и занято, байты.
    pub total_memory: u64,
    pub used_memory: u64,
    /// Модель процессора.
    pub cpu_brand: String,
    /// Частота, МГц.
    pub cpu_mhz: u64,
}

/// Опрашивает систему и свой процесс.
pub struct ProcessSampler {
    /// `None` — ОС не поддерживается: тогда отдаём только нули и не падаем.
    system: Option<System>,
    #[cfg_attr(any(windows, target_os = "linux"), allow(dead_code))]
    pid: Option<sysinfo::Pid>,
    brand: String,
    #[cfg(windows)]
    own: own_win::OwnProcess,
    #[cfg(target_os = "linux")]
    own: own_linux::OwnProcess,
}

/// Свой процесс на Linux прямо из `/proc/self`.
///
/// `sysinfo` ради одного PID читает и `/proc/uptime`, и `/proc/stat`, и
/// каталог задач; в контейнере, где часть `/proc` закрыта, вместе с одним
/// числом пропадали все. Здесь каждое число добывается отдельно.
#[cfg(any(target_os = "linux", test))]
mod own_linux {
    use std::time::Instant;

    /// `USER_HZ`: единица времён в `/proc/<pid>/stat`, часть ABI ядра.
    const TICKS_PER_SECOND: f64 = 100.0;

    #[derive(Default)]
    pub struct OwnProcess {
        /// Прошлый опрос: время CPU процесса в тиках ядра и момент.
        last: Option<(u64, Instant)>,
        since: Option<Instant>,
    }

    /// Снимок процесса: CPU %, RSS, VSZ, потоки, аптайм в секундах.
    #[derive(Debug, Default, PartialEq)]
    pub struct Own {
        pub cpu: f32,
        pub rss: u64,
        pub vsz: u64,
        pub threads: usize,
        pub uptime: u64,
    }

    /// `utime + stime`. Имя процесса в скобках может содержать пробелы и
    /// скобки, поэтому поля считаются от последней закрывающей.
    pub fn cpu_ticks(stat: &str) -> Option<u64> {
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
        let mut next = || fields.next()?.parse::<u64>().ok();
        Some(next()? + next()?)
    }

    /// Число из строки `Имя:  123 kB` файла `/proc/<pid>/status`.
    pub fn field(status: &str, name: &str) -> Option<u64> {
        let line = status.lines().find_map(|l| l.strip_prefix(name))?;
        let value = line.strip_prefix(':')?;
        value.split_whitespace().next()?.parse().ok()
    }

    impl OwnProcess {
        #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
        pub fn sample(&mut self) -> Own {
            let read = |path| std::fs::read_to_string(path).unwrap_or_default();
            let (stat, status) = (read("/proc/self/stat"), read("/proc/self/status"));
            self.take(&stat, &status, Instant::now())
        }

        pub fn take(&mut self, stat: &str, status: &str, now: Instant) -> Own {
            let mut own = Own {
                rss: field(status, "VmRSS").unwrap_or(0) * 1024,
                vsz: field(status, "VmSize").unwrap_or(0) * 1024,
                threads: field(status, "Threads").unwrap_or(0) as usize,
                uptime: now.duration_since(*self.since.get_or_insert(now)).as_secs(),
                cpu: 0.0,
            };
            if let Some(ticks) = cpu_ticks(stat) {
                if let Some((was, at)) = self.last {
                    let wall = now.duration_since(at).as_secs_f64();
                    if wall > 0.0 {
                        let busy = ticks.saturating_sub(was) as f64 / TICKS_PER_SECOND;
                        own.cpu = (busy / wall * 100.0) as f32;
                    }
                }
                self.last = Some((ticks, now));
            }
            own
        }
    }
}

/// Свой процесс на Windows без `sysinfo`.
///
/// `System::refresh_processes_specifics` даже для одного PID обходит
/// `CreateToolhelp32Snapshot` всех процессов машины: на простаивающем
/// сервере это было ~15 % ядра в режиме ядра. Здесь — два вызова O(1).
/// Числа те же, что отдавал `sysinfo`: CPU — проценты одного ядра (разница
/// `GetProcessTimes` к стене), RSS — `WorkingSetSize`, VSZ — `PrivateUsage`.
#[cfg(windows)]
mod own_win {
    use std::time::Instant;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    #[derive(Default)]
    pub struct OwnProcess {
        /// Прошлый опрос: время CPU процесса (единицы 100 нс) и момент.
        last: Option<(u64, Instant)>,
    }

    /// Снимок процесса: CPU %, RSS, VSZ, аптайм в секундах.
    pub struct Own {
        pub cpu: f32,
        pub rss: u64,
        pub vsz: u64,
        pub uptime: u64,
    }

    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }

    /// Память машины: всего и занято (`ullTotalPhys - ullAvailPhys`) — те же
    /// числа, что у `sysinfo`, но без `K32GetPerformanceInfo`: тот обходит все
    /// процессы ради числа дескрипторов и стоил ~20 мс ядра на каждый опрос.
    pub fn system_memory() -> Option<(u64, u64)> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: структура нужного размера, `dwLength` выставлен.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&raw mut status) } == 0 {
            return None;
        }
        Some((
            status.ullTotalPhys,
            status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        ))
    }

    impl OwnProcess {
        pub fn sample(&mut self) -> Option<Own> {
            let zero = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            // SAFETY: псевдо-дескриптор своего процесса и указатели на локальные.
            let ok = unsafe {
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
            };
            if ok == 0 {
                return None;
            }
            let now = Instant::now();
            let cpu_time = ticks(kernel) + ticks(user);
            let cpu = match self.last {
                Some((was, at)) => {
                    let wall = now.duration_since(at).as_nanos() as f64 / 100.0;
                    if wall > 0.0 {
                        (cpu_time.saturating_sub(was) as f64 / wall * 100.0) as f32
                    } else {
                        0.0
                    }
                }
                None => 0.0,
            };
            self.last = Some((cpu_time, now));
            // SAFETY: структура нужного размера, `cb` выставлен.
            let mut mem: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
            mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            let ok = unsafe {
                K32GetProcessMemoryInfo(
                    GetCurrentProcess(),
                    (&raw mut mem).cast::<PROCESS_MEMORY_COUNTERS>(),
                    mem.cb,
                )
            };
            let (rss, vsz) = if ok != 0 {
                (mem.WorkingSetSize as u64, mem.PrivateUsage as u64)
            } else {
                (0, 0)
            };
            // FILETIME — 100 нс от 1601-01-01; до эпохи Unix 11 644 473 600 с.
            let started = ticks(created) / 10_000_000;
            let unix_now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let uptime = (unix_now + 11_644_473_600).saturating_sub(started);
            Some(Own {
                cpu,
                rss,
                vsz,
                uptime,
            })
        }
    }
}

impl ProcessSampler {
    pub fn new() -> Self {
        // Первый опрос нужен, чтобы система знала ядра и запомнила счётчики:
        // загрузку `sysinfo` считает как разницу с этим опросом.
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(sysinfo::CpuRefreshKind::everything())
                .with_memory(sysinfo::MemoryRefreshKind::everything()),
        )
        .or_else(|error| {
            tracing_free_log(&format!("metrics: cannot read system info: {error}"));
            System::new()
        })
        .map(|mut system| {
            system.refresh_cpu_usage();
            system
        })
        .ok();
        let brand = system
            .as_ref()
            .and_then(|system| system.cpus().first())
            .map(|cpu| cpu.brand().trim().to_owned())
            .unwrap_or_default();
        #[cfg_attr(not(any(windows, target_os = "linux")), allow(unused_mut))]
        let mut sampler = Self {
            system,
            pid: sysinfo::get_current_pid().ok(),
            brand,
            #[cfg(windows)]
            own: own_win::OwnProcess::default(),
            #[cfg(target_os = "linux")]
            own: own_linux::OwnProcess::default(),
        };
        // Первая точка отсчёта CPU процесса — как первый опрос `sysinfo`.
        #[cfg(any(windows, target_os = "linux"))]
        let _ = sampler.own.sample();
        sampler
    }

    /// Опрос раз в секунду: возвращает снимок с уже посчитанной загрузкой.
    pub fn sample(&mut self) -> ProcStats {
        #[cfg(target_os = "linux")]
        let own = self.own.sample();
        let Some(system) = self.system.as_mut() else {
            // Сведений о машине нет, но свой процесс виден и без них.
            #[cfg(target_os = "linux")]
            return ProcStats {
                process_cpu: own.cpu,
                rss: own.rss,
                vsz: own.vsz,
                threads: own.threads,
                uptime: own.uptime,
                ..ProcStats::default()
            };
            #[cfg(not(target_os = "linux"))]
            return ProcStats::default();
        };
        system.refresh_cpu_usage();
        #[cfg(not(windows))]
        system.refresh_memory();
        #[cfg(windows)]
        let own = self.own.sample();
        #[cfg(windows)]
        let (total_memory, used_memory) = own_win::system_memory().unwrap_or((0, 0));
        #[cfg(not(windows))]
        let (total_memory, used_memory) = (system.total_memory(), system.used_memory());
        #[cfg(not(any(windows, target_os = "linux")))]
        if let Some(pid) = self.pid {
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing()
                    .with_cpu()
                    .with_memory()
                    .with_tasks(),
            );
        }
        let cores: Vec<CoreLoad> = system
            .cpus()
            .iter()
            .map(|cpu| CoreLoad { usage: cpu.usage() })
            .collect();
        let cpu_total = if cores.is_empty() {
            0.0
        } else {
            cores.iter().map(|c| c.usage).sum::<f32>() / cores.len() as f32
        };
        let cpu_mhz = system.cpus().first().map_or(0, |c| c.frequency());
        #[cfg(windows)]
        let (process_cpu, rss, vsz, threads, uptime) = match own {
            // Числа потоков на Windows не было и у `sysinfo`: 0 — «неизвестно».
            Some(o) => (o.cpu, o.rss, o.vsz, 0, o.uptime),
            None => (0.0, 0, 0, 0, 0),
        };
        #[cfg(target_os = "linux")]
        let (process_cpu, rss, vsz, threads, uptime) =
            (own.cpu, own.rss, own.vsz, own.threads, own.uptime);
        #[cfg(not(any(windows, target_os = "linux")))]
        let process = self.pid.and_then(|pid| system.process(pid));
        #[cfg(not(any(windows, target_os = "linux")))]
        let (process_cpu, rss, vsz, threads, uptime) = match process {
            Some(p) => (
                p.cpu_usage(),
                p.memory(),
                p.virtual_memory(),
                // `tasks()` отдаёт дочерние задачи только на Linux; на Windows
                // числа потоков нет — 0 значит «неизвестно», а не «один».
                p.tasks().map_or(0, |set| set.len()),
                p.run_time(),
            ),
            None => (0.0, 0, 0, 0, 0),
        };
        ProcStats {
            cores,
            cpu_total,
            process_cpu,
            rss,
            vsz,
            threads,
            uptime,
            total_memory,
            used_memory,
            cpu_brand: self.brand.clone(),
            cpu_mhz,
        }
    }
}

impl Default for ProcessSampler {
    fn default() -> Self {
        Self::new()
    }
}

/// Сообщение об ошибке без зависимости от `tracing`.
fn tracing_free_log(message: &str) {
    eprintln!("{message}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_process_numbers_come_from_proc_self() {
        use std::time::{Duration, Instant};
        let stat = |user: u32, kernel: u32| {
            format!("7 (cw) 1 (x) S 1 7 7 0 -1 4194560 9 0 0 0 {user} {kernel} 0 0 20 0 12 0 5 1 2")
        };
        let status = "Name:\tcw\nVmSize:\t  2048 kB\nVmRSS:\t   512 kB\nThreads:\t12\n";
        let start = Instant::now();
        let mut own = own_linux::OwnProcess::default();
        assert_eq!(own.take(&stat(100, 50), status, start).cpu, 0.0);
        // За две секунды 300 + 100 тиков по 1/100 с: заняты два ядра.
        let now = own.take(&stat(400, 150), status, start + Duration::from_secs(2));
        assert_eq!(now.cpu, 200.0);
        assert_eq!((now.rss, now.vsz), (512 * 1024, 2048 * 1024));
        assert_eq!((now.threads, now.uptime), (12, 2));
        // `stat` закрыт — остальные числа на месте.
        let partial = own.take("", status, start + Duration::from_secs(3));
        assert_eq!((partial.cpu, partial.rss), (0.0, 512 * 1024));
    }

    #[test]
    fn reports_cores_and_memory() {
        let mut sampler = ProcessSampler::new();
        let stats = sampler.sample();
        assert!(!stats.cores.is_empty(), "хотя бы одно ядро");
        assert!(stats.total_memory > 0);
        assert!(stats.rss > 0, "процесс занимает память");
        assert!(stats.cpu_total <= 100.0);
    }
}
