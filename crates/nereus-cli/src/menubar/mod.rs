//! The NEREUS menu bar item.
//!
//! `nereus menubar` puts an icon with the current CPU usage in the macOS menu
//! bar. Its menu shows CPU, memory, disk and battery, how much space caches
//! use, and shortcuts that open the dashboard or `nereus clean` in Terminal.
//!
//! Like the dashboard it is read-only: it never removes anything itself.

mod icon;
mod launcher;

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use nereus_core::format_bytes;
use nereus_monitor::{Monitor, ProcessOrder, Snapshot};
use nereus_platform::UserDirs;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::context::Context;

/// How often the figures in the menu are refreshed.
const REFRESH: Duration = Duration::from_secs(2);
/// How often reclaimable cache space is measured.
const CLEANUP_SCAN: Duration = Duration::from_secs(15 * 60);

/// Starts the menu bar item.
///
/// Without `foreground`, a detached copy is started and this call returns at
/// once, so closing the terminal does not remove the icon.
pub(crate) fn run(ctx: &Context, foreground: bool) -> anyhow::Result<()> {
    if !foreground {
        return spawn_detached();
    }
    let _lock = single_instance_lock(&ctx.dirs)?;
    event_loop(ctx)
}

/// Starts `nereus menubar --foreground` in the background, immune to the
/// terminal's hang-up signal.
fn spawn_detached() -> anyhow::Result<()> {
    let program = launcher::nereus_executable()?;
    Command::new("/usr/bin/nohup")
        .arg(&program)
        .args(["menubar", "--foreground"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("could not start the menu bar")?;
    Ok(())
}

/// Keeps a second copy from adding a second icon.
fn single_instance_lock(dirs: &UserDirs) -> anyhow::Result<File> {
    let dir = launcher::support_dir(dirs);
    fs::create_dir_all(&dir)?;
    let file = File::create(dir.join("menubar.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => bail!("the NEREUS menu bar is already running"),
        Err(fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Events delivered to the event loop from other threads.
enum UserEvent {
    Menu(MenuEvent),
    Reclaimable(u64),
}

/// Menu items whose text changes.
struct Items {
    cpu: MenuItem,
    memory: MenuItem,
    disk: MenuItem,
    battery: MenuItem,
    reclaimable: MenuItem,
    clean: MenuItem,
    dashboard: MenuItem,
    analyze: MenuItem,
    login: CheckMenuItem,
    quit: MenuItem,
}

fn build_menu(dirs: &UserDirs) -> anyhow::Result<(Menu, Items)> {
    let info = |text: &str| MenuItem::new(text, false, None);
    let items = Items {
        cpu: info("CPU …"),
        memory: info("Memory …"),
        disk: info("Disk …"),
        battery: info("Battery …"),
        reclaimable: info("Caches: measuring…"),
        clean: MenuItem::new("Clean Caches…", true, None),
        dashboard: MenuItem::new("Open Dashboard", true, None),
        analyze: MenuItem::new("Analyze Home Folder", true, None),
        login: CheckMenuItem::new(
            "Launch at Login",
            true,
            launcher::login_item_enabled(dirs),
            None,
        ),
        quit: MenuItem::new("Quit NEREUS", true, None),
    };
    let header = info(&format!("NEREUS {}", env!("CARGO_PKG_VERSION")));
    let menu = Menu::new();
    menu.append_items(&[
        &header,
        &PredefinedMenuItem::separator(),
        &items.cpu,
        &items.memory,
        &items.disk,
        &items.battery,
        &PredefinedMenuItem::separator(),
        &items.reclaimable,
        &items.clean,
        &items.dashboard,
        &items.analyze,
        &PredefinedMenuItem::separator(),
        &items.login,
        &items.quit,
    ])?;
    Ok((menu, items))
}

fn event_loop(ctx: &Context) -> anyhow::Result<()> {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    // A menu bar item only: no Dock icon, no app menu.
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let proxy = Mutex::new(event_loop.create_proxy());
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if let Ok(proxy) = proxy.lock() {
            let _ = proxy.send_event(UserEvent::Menu(event));
        }
    })));
    spawn_cleanup_scans(ctx, event_loop.create_proxy());

    let dirs = ctx.dirs.clone();
    let (menu, items) = build_menu(&dirs)?;
    let icon = Icon::from_rgba_with_scale(icon::trident_rgba(), icon::SIZE, icon::SIZE, 2.0)?;
    let mut monitor = Monitor::new()?;
    let mut tray: Option<TrayIcon> = None;
    let mut menu = Some(menu);

    event_loop.run(move |event, _, control_flow| {
        match event {
            Event::NewEvents(StartCause::Init) => {
                // On macOS the status item must be created once the loop runs.
                let built = TrayIconBuilder::new()
                    .with_menu(Box::new(menu.take().unwrap_or_default()))
                    .with_icon_templated(icon.clone())
                    .with_tooltip("NEREUS")
                    .build();
                match built {
                    Ok(icon) => tray = Some(icon),
                    Err(error) => {
                        tracing::error!(%error, "could not create the menu bar item");
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
                refresh(&mut monitor, &items, tray.as_ref());
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                refresh(&mut monitor, &items, tray.as_ref());
            }
            Event::UserEvent(UserEvent::Reclaimable(bytes)) => {
                items
                    .reclaimable
                    .set_text(format!("Caches: {} reclaimable", format_bytes(bytes)));
            }
            Event::UserEvent(UserEvent::Menu(event))
                if handle_menu(&event, &items, &dirs) == Action::Quit =>
            {
                tray = None;
                *control_flow = ControlFlow::Exit;
                return;
            }
            _ => {}
        }
        if *control_flow != ControlFlow::Exit {
            *control_flow = ControlFlow::WaitUntil(Instant::now() + REFRESH);
        }
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Continue,
    Quit,
}

fn handle_menu(event: &MenuEvent, items: &Items, dirs: &UserDirs) -> Action {
    let id = &event.id;
    let result = if id == items.clean.id() {
        launcher::open_in_terminal(dirs, "clean", &["clean"])
    } else if id == items.dashboard.id() {
        launcher::open_in_terminal(dirs, "dashboard", &[])
    } else if id == items.analyze.id() {
        launcher::open_in_terminal(dirs, "analyze", &["analyze"])
    } else if id == items.login.id() {
        let wanted = items.login.is_checked();
        let result = launcher::set_login_item(dirs, wanted);
        // Keep the check mark truthful if the change failed.
        items.login.set_checked(launcher::login_item_enabled(dirs));
        result
    } else if id == items.quit.id() {
        return Action::Quit;
    } else {
        Ok(())
    };
    if let Err(error) = result {
        tracing::error!(%error, "menu action failed");
    }
    Action::Continue
}

fn refresh(monitor: &mut Monitor, items: &Items, tray: Option<&TrayIcon>) {
    monitor.refresh();
    let lines = StatusLines::from(&monitor.snapshot(0, ProcessOrder::Cpu));
    items.cpu.set_text(&lines.cpu);
    items.memory.set_text(&lines.memory);
    items.disk.set_text(&lines.disk);
    items.battery.set_text(&lines.battery);
    if let Some(tray) = tray {
        tray.set_title(Some(&lines.title));
    }
}

/// Measures reclaimable cache space now and then on a background thread.
fn spawn_cleanup_scans(ctx: &Context, proxy: EventLoopProxy<UserEvent>) {
    let dirs = ctx.dirs.clone();
    let exclude = ctx.config.clean.exclude.clone();
    std::thread::spawn(move || {
        loop {
            let bytes = nereus_cleaner::scan(&dirs, &exclude).total_size();
            if proxy.send_event(UserEvent::Reclaimable(bytes)).is_err() {
                return;
            }
            std::thread::sleep(CLEANUP_SCAN);
        }
    });
}

/// The text shown in the menu bar and in the menu.
#[derive(Debug, PartialEq, Eq)]
struct StatusLines {
    title: String,
    cpu: String,
    memory: String,
    disk: String,
    battery: String,
}

impl From<&Snapshot> for StatusLines {
    fn from(s: &Snapshot) -> Self {
        let memory_share = crate::ui::fraction(s.memory.used, s.memory.total) * 100.0;
        let disk = s
            .disks
            .iter()
            .find(|d| d.mount_point == Path::new("/"))
            .map_or_else(
                || "Disk: unknown".to_owned(),
                |d| {
                    format!(
                        "Disk: {} free of {}",
                        format_bytes(d.available),
                        format_bytes(d.total)
                    )
                },
            );
        let battery = s.battery.as_ref().map_or_else(
            || "Battery: none".to_owned(),
            |b| {
                let remaining = b
                    .remaining
                    .as_deref()
                    .map(|r| format!(", {r} left"))
                    .unwrap_or_default();
                format!("Battery: {}% {}{remaining}", b.percent, b.state)
            },
        );
        Self {
            title: format!("{:.0}%", s.cpu.usage),
            cpu: format!(
                "CPU: {:.0}% · load {:.2}",
                s.cpu.usage, s.cpu.load_average[0]
            ),
            memory: format!(
                "Memory: {} of {} ({memory_share:.0}%)",
                format_bytes(s.memory.used),
                format_bytes(s.memory.total)
            ),
            disk,
            battery,
        }
    }
}

/// Removes the menu bar's login item, for `nereus menubar --disable-login`.
pub(crate) fn disable_login(dirs: &UserDirs) -> io::Result<()> {
    launcher::set_login_item(dirs, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nereus_monitor::{CpuStats, DiskStats, MemoryStats};
    use nereus_platform::system::Battery;
    use std::path::PathBuf;

    fn snapshot() -> Snapshot {
        Snapshot {
            host: "mac".into(),
            os_version: "15.2".into(),
            arch: "aarch64",
            uptime: 0,
            cpu: CpuStats {
                brand: "cpu".into(),
                usage: 23.4,
                per_core: vec![23.4],
                load_average: [1.5, 1.0, 1.0],
            },
            memory: MemoryStats {
                total: 16_000_000_000,
                used: 4_000_000_000,
                swap_total: 0,
                swap_used: 0,
            },
            disks: vec![DiskStats {
                name: "HD".into(),
                mount_point: PathBuf::from("/"),
                file_system: "apfs".into(),
                total: 500_000_000_000,
                available: 100_000_000_000,
                removable: false,
            }],
            process_count: 1,
            processes: vec![],
            battery: Some(Battery {
                percent: 80,
                state: "charging".into(),
                remaining: Some("1:10".into()),
                source: None,
            }),
        }
    }

    #[test]
    fn formats_status_lines() {
        let lines = StatusLines::from(&snapshot());
        assert_eq!(lines.title, "23%");
        assert_eq!(lines.cpu, "CPU: 23% · load 1.50");
        assert_eq!(lines.memory, "Memory: 4.0 GB of 16.0 GB (25%)");
        assert_eq!(lines.disk, "Disk: 100.0 GB free of 500.0 GB");
        assert_eq!(lines.battery, "Battery: 80% charging, 1:10 left");
    }

    #[test]
    fn handles_missing_battery_and_disk() {
        let mut s = snapshot();
        s.battery = None;
        s.disks.clear();
        let lines = StatusLines::from(&s);
        assert_eq!(lines.battery, "Battery: none");
        assert_eq!(lines.disk, "Disk: unknown");
    }

    #[test]
    fn only_one_instance_holds_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = UserDirs::new(tmp.path().to_path_buf()).unwrap();
        let first = single_instance_lock(&dirs).unwrap();
        assert!(single_instance_lock(&dirs).is_err());
        drop(first);
        assert!(single_instance_lock(&dirs).is_ok());
    }
}
