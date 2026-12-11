//! System inspection for NEREUS.
//!
//! [`Monitor`] wraps `sysinfo` and produces plain-data [`Snapshot`]s that
//! front ends render. It only reads system state; it never changes it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nereus_platform::system::{self, Battery};
use sysinfo::{
    Components, Disks, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind,
};

/// How long to wait between the two CPU samples needed for a usage figure.
pub const CPU_SAMPLE_INTERVAL: Duration = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL;

/// Battery information is cheap but spawns a process, so it is cached.
const BATTERY_REFRESH: Duration = Duration::from_secs(30);

/// CPU information.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuStats {
    /// Marketing name, for example "Apple M2".
    pub brand: String,
    /// Usage of all cores combined, 0 to 100.
    pub usage: f32,
    /// Usage of each logical core, 0 to 100.
    pub per_core: Vec<f32>,
    /// 1, 5 and 15 minute load averages.
    pub load_average: [f64; 3],
}

/// Memory information, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryStats {
    /// Installed memory.
    pub total: u64,
    /// Memory in use.
    pub used: u64,
    /// Swap size.
    pub swap_total: u64,
    /// Swap in use.
    pub swap_used: u64,
}

/// One mounted volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskStats {
    /// Volume name.
    pub name: String,
    /// Mount point.
    pub mount_point: PathBuf,
    /// File system, for example "apfs".
    pub file_system: String,
    /// Capacity in bytes.
    pub total: u64,
    /// Free space in bytes.
    pub available: u64,
    /// Whether the volume is removable.
    pub removable: bool,
}

impl DiskStats {
    /// Used space in bytes.
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

/// One process.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessStats {
    /// Process id.
    pub pid: u32,
    /// Process name.
    pub name: String,
    /// CPU usage in percent of one core (can exceed 100 on multi-core use).
    pub cpu: f32,
    /// Resident memory in bytes.
    pub memory: u64,
}

/// Temperatures in degrees Celsius.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Temperatures {
    /// Hottest CPU sensor, if the Mac reports one.
    pub cpu: Option<f32>,
    /// Battery temperature, if the Mac has a battery sensor.
    pub battery: Option<f32>,
    /// Every sensor with a reading, as (label, °C).
    pub sensors: Vec<(String, f32)>,
}

impl Temperatures {
    /// Builds a summary from raw (label, °C) readings.
    ///
    /// Intel Macs report SMC sensors such as "PECI CPU" and "CPU Proximity";
    /// Apple silicon reports IOHID sensors such as "PMU tdie1" and
    /// "pACC MTR Temp Sensor0". The CPU figure is the hottest of these.
    pub fn from_readings(readings: Vec<(String, f32)>) -> Self {
        let sensors: Vec<(String, f32)> = readings
            .into_iter()
            .filter(|(_, celsius)| celsius.is_finite() && *celsius > 0.0 && *celsius < 150.0)
            .collect();
        let hottest = |pred: &dyn Fn(&str) -> bool| {
            sensors
                .iter()
                .filter(|(label, _)| pred(&label.to_lowercase()))
                .map(|(_, c)| *c)
                .reduce(f32::max)
        };
        Self {
            cpu: hottest(&|l| {
                l.contains("cpu") || l.contains("tdie") || l.contains("pacc") || l.contains("eacc")
            }),
            battery: hottest(&|l| l.contains("battery")),
            sensors,
        }
    }
}

/// How to order the process list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessOrder {
    /// Highest CPU usage first.
    #[default]
    Cpu,
    /// Highest memory usage first.
    Memory,
}

/// A point-in-time view of the system.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Computer name.
    pub host: String,
    /// macOS version, for example "15.2".
    pub os_version: String,
    /// CPU architecture of this build ("aarch64" or "x86_64").
    pub arch: &'static str,
    /// Seconds since boot.
    pub uptime: u64,
    /// CPU information.
    pub cpu: CpuStats,
    /// Memory information.
    pub memory: MemoryStats,
    /// User-visible volumes.
    pub disks: Vec<DiskStats>,
    /// Number of running processes.
    pub process_count: usize,
    /// The busiest processes, in the requested order.
    pub processes: Vec<ProcessStats>,
    /// Battery, if the Mac has one.
    pub battery: Option<Battery>,
    /// Temperature sensors.
    pub temperatures: Temperatures,
}

/// The system information source could not be initialized.
#[derive(Debug, thiserror::Error)]
#[error("cannot read system information")]
pub struct MonitorError(#[source] sysinfo::Error);

/// Collects system information.
pub struct Monitor {
    system: System,
    disks: Disks,
    components: Components,
    os_version: String,
    battery: Option<Battery>,
    battery_read_at: Option<Instant>,
}

impl Monitor {
    /// Creates a monitor and takes the first sample.
    pub fn new() -> Result<Self, MonitorError> {
        let system = System::new_with_specifics(RefreshKind::nothing()).map_err(MonitorError)?;
        let disks = Disks::new().map_err(MonitorError)?;
        let components = Components::new_with_refreshed_list().map_err(MonitorError)?;
        let mut monitor = Self {
            system,
            disks,
            components,
            os_version: system::macos_version()
                .or_else(|| System::os_version().ok())
                .unwrap_or_else(|| "unknown".into()),
            battery: None,
            battery_read_at: None,
        };
        monitor.refresh();
        Ok(monitor)
    }

    /// Takes a new sample. CPU usage is measured between consecutive calls,
    /// which should be at least [`CPU_SAMPLE_INTERVAL`] apart.
    pub fn refresh(&mut self) {
        self.system.refresh_cpu_all();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_exe(UpdateKind::OnlyIfNotSet),
        );
        self.disks.refresh(true);
        self.components.refresh(false);
        if self
            .battery_read_at
            .is_none_or(|at| at.elapsed() >= BATTERY_REFRESH)
        {
            self.battery = system::battery();
            self.battery_read_at = Some(Instant::now());
        }
    }

    /// Builds a snapshot with the `top` busiest processes.
    pub fn snapshot(&self, top: usize, order: ProcessOrder) -> Snapshot {
        let cpus = self.system.cpus();
        let load = System::load_average().map_or([0.0; 3], |l| [l.one, l.five, l.fifteen]);
        let mut processes: Vec<ProcessStats> = self
            .system
            .processes()
            .values()
            .map(|p| ProcessStats {
                pid: p.pid().as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                cpu: p.cpu_usage(),
                memory: p.memory(),
            })
            .collect();
        sort_processes(&mut processes, order);
        let process_count = processes.len();
        processes.truncate(top);

        Snapshot {
            host: System::host_name().unwrap_or_else(|_| "unknown".into()),
            os_version: self.os_version.clone(),
            arch: std::env::consts::ARCH,
            uptime: System::uptime().unwrap_or(0),
            cpu: CpuStats {
                brand: cpus
                    .first()
                    .map(|c| c.brand().trim().to_owned())
                    .unwrap_or_default(),
                usage: self.system.global_cpu_usage(),
                per_core: cpus.iter().map(sysinfo::Cpu::usage).collect(),
                load_average: load,
            },
            memory: MemoryStats {
                total: self.system.total_memory(),
                used: self.system.used_memory(),
                swap_total: self.system.total_swap(),
                swap_used: self.system.used_swap(),
            },
            disks: self.user_disks(),
            process_count,
            processes,
            battery: self.battery.clone(),
            temperatures: Temperatures::from_readings(
                self.components
                    .iter()
                    .filter_map(|c| Some((c.label().to_owned(), c.temperature()?)))
                    .collect(),
            ),
        }
    }

    /// Processes whose executable lives inside `dir`, for example an `.app`
    /// bundle. Used to refuse uninstalling an application that is running.
    pub fn processes_in(&self, dir: &Path) -> Vec<ProcessStats> {
        self.system
            .processes()
            .values()
            .filter(|p| p.exe().is_some_and(|exe| exe.starts_with(dir)))
            .map(|p| ProcessStats {
                pid: p.pid().as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                cpu: p.cpu_usage(),
                memory: p.memory(),
            })
            .collect()
    }

    fn user_disks(&self) -> Vec<DiskStats> {
        let mut disks: Vec<DiskStats> = self
            .disks
            .iter()
            .map(|d| DiskStats {
                name: d.name().to_string_lossy().into_owned(),
                mount_point: d.mount_point().to_path_buf(),
                file_system: d.file_system().to_string_lossy().into_owned(),
                total: d.total_space(),
                available: d.available_space(),
                removable: d.is_removable(),
            })
            .filter(|d| is_user_visible(&d.mount_point))
            .collect();
        disks.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
        disks.dedup_by(|a, b| a.mount_point == b.mount_point);
        disks
    }
}

/// Hides APFS helper volumes (`/System/Volumes/*`, Preboot, VM and so on)
/// that share the startup disk's container and would be listed twice.
fn is_user_visible(mount_point: &Path) -> bool {
    mount_point == Path::new("/")
        || (mount_point.starts_with("/Volumes") && mount_point != Path::new("/Volumes"))
}

fn sort_processes(processes: &mut [ProcessStats], order: ProcessOrder) {
    match order {
        ProcessOrder::Cpu => {
            processes.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)))
        }
        ProcessOrder::Memory => processes.sort_by_key(|p| std::cmp::Reverse(p.memory)),
    }
}

/// Formats seconds as "3d 4h 5m".
pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = seconds % 86_400 / 3600;
    let minutes = seconds % 3600 / 60;
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h {minutes}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(name: &str, cpu: f32, memory: u64) -> ProcessStats {
        ProcessStats {
            pid: 1,
            name: name.into(),
            cpu,
            memory,
        }
    }

    #[test]
    fn sorts_processes() {
        let mut list = vec![
            process("a", 1.0, 300),
            process("b", 50.0, 100),
            process("c", 5.0, 200),
        ];
        sort_processes(&mut list, ProcessOrder::Cpu);
        assert_eq!(list[0].name, "b");
        sort_processes(&mut list, ProcessOrder::Memory);
        assert_eq!(list[0].name, "a");
    }

    #[test]
    fn hides_apfs_helper_volumes() {
        assert!(is_user_visible(Path::new("/")));
        assert!(is_user_visible(Path::new("/Volumes/External")));
        assert!(!is_user_visible(Path::new("/System/Volumes/Data")));
        assert!(!is_user_visible(Path::new("/System/Volumes/VM")));
    }

    #[test]
    fn summarizes_intel_and_apple_silicon_sensors() {
        let intel = Temperatures::from_readings(vec![
            ("PECI CPU".into(), 81.8),
            ("CPU Proximity".into(), 57.0),
            ("Battery".into(), 39.3),
        ]);
        assert_eq!(intel.cpu, Some(81.8));
        assert_eq!(intel.battery, Some(39.3));

        let apple = Temperatures::from_readings(vec![
            ("PMU tdie1".into(), 48.0),
            ("pACC MTR Temp Sensor2".into(), 52.5),
            ("NAND CH0 temp".into(), 35.0),
        ]);
        assert_eq!(apple.cpu, Some(52.5));
        assert_eq!(apple.battery, None);
        assert_eq!(apple.sensors.len(), 3);
    }

    #[test]
    fn ignores_implausible_readings() {
        let t = Temperatures::from_readings(vec![
            ("CPU".into(), f32::NAN),
            ("CPU 2".into(), -1.0),
            ("CPU 3".into(), 400.0),
        ]);
        assert_eq!(t.cpu, None);
        assert!(t.sensors.is_empty());
    }

    #[test]
    fn formats_uptime() {
        assert_eq!(format_uptime(59), "0m");
        assert_eq!(format_uptime(3 * 3600 + 120), "3h 2m");
        assert_eq!(format_uptime(2 * 86_400 + 3600 + 60), "2d 1h 1m");
    }

    #[test]
    fn snapshot_of_this_machine_is_plausible() {
        let mut monitor = Monitor::new().unwrap();
        std::thread::sleep(CPU_SAMPLE_INTERVAL);
        monitor.refresh();
        let snapshot = monitor.snapshot(5, ProcessOrder::Cpu);
        assert!(snapshot.memory.total > 0);
        assert!(snapshot.memory.used <= snapshot.memory.total);
        assert!(!snapshot.cpu.per_core.is_empty());
        assert!(snapshot.process_count > 0);
        assert!(snapshot.processes.len() <= 5);
        assert!(
            snapshot
                .disks
                .iter()
                .any(|d| d.mount_point == Path::new("/"))
        );
    }
}
