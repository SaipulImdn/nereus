//! The NEREUS menu bar item.
//!
//! `nereus menubar` puts a trident icon with the current CPU usage in the
//! macOS menu bar. The menu shows CPU, memory, disk and battery, the busiest
//! processes, the largest items in the home folder and how much space caches
//! use. Everything happens natively; nothing opens Terminal.
//!
//! **Clean Safe Caches…** and **Clean Developer Caches…** keep the same
//! safety model as `nereus clean`: they scan, show a native confirmation
//! dialog listing what will be removed by category, and only then remove items
//! through the guarded `Remover` (to the Trash unless the configuration says
//! otherwise), finishing with a notification. Entries NEREUS cannot prove
//! are caches (for example Spotify's folder) are never removed.

mod icon;
mod launcher;
mod native;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use nereus_cleaner::Category;
use nereus_core::{Plan, RemovalMode, format_bytes};
use nereus_monitor::{Monitor, ProcessOrder, Snapshot};
use nereus_platform::{Remover, SafetyGuard, UserDirs};
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::commands::execute;
use crate::context::Context;
use crate::ui;

/// How often the figures in the menu are refreshed.
const REFRESH: Duration = Duration::from_secs(2);
/// How often reclaimable cache space is measured.
const CLEANUP_SCAN: Duration = Duration::from_secs(15 * 60);
/// How often the home folder is analyzed (a full walk, so less often).
const HOME_ANALYSIS: Duration = Duration::from_secs(60 * 60);
/// Rows in the "Top Processes" and "Largest in Home" submenus.
const ROWS: usize = 8;
/// Items listed by name in the clean confirmation dialog.
const DIALOG_ITEMS: usize = 8;

/// Starts the menu bar item.
///
/// Without `foreground`, a detached copy is started and this call returns at
/// once, so closing the terminal does not remove the icon.
pub(crate) fn run(ctx: &Context, foreground: bool) -> anyhow::Result<()> {
    if !foreground {
        return spawn_detached();
    }
    let Some(_lock) = single_instance_lock(&ctx.dirs)? else {
        // Already running: a success, so launchd does not restart this copy.
        eprintln!("The NEREUS menu bar is already running.");
        return Ok(());
    };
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
/// Returns `None` when another copy already holds the lock.
fn single_instance_lock(dirs: &UserDirs) -> anyhow::Result<Option<File>> {
    let dir = launcher::support_dir(dirs);
    fs::create_dir_all(&dir)?;
    let file = File::create(dir.join("menubar.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Events delivered to the event loop from other threads.
enum UserEvent {
    Menu(MenuEvent),
    Reclaimable(CacheTotals),
    Largest(Vec<(PathBuf, u64)>),
    CleanFinished,
}

/// Sizes shown in the menu, by how safe they are to remove.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CacheTotals {
    safe: u64,
    developer: u64,
    kept: u64,
}

impl From<&nereus_cleaner::Scan> for CacheTotals {
    fn from(scan: &nereus_cleaner::Scan) -> Self {
        Self {
            safe: scan.size_of(&Category::DEFAULT),
            developer: scan.size_of(&[Category::Developer]),
            kept: scan.size_of(&[Category::Unrecognized]),
        }
    }
}

/// Menu items whose content changes.
struct Items {
    cpu: MenuItem,
    memory: MenuItem,
    disk: MenuItem,
    battery: MenuItem,
    temperature: MenuItem,
    processes: Submenu,
    process_rows: Vec<MenuItem>,
    largest: Submenu,
    largest_rows: Vec<(MenuId, PathBuf)>,
    reclaimable: MenuItem,
    clean: MenuItem,
    clean_developer: MenuItem,
    kept: MenuItem,
    login: CheckMenuItem,
    quit: MenuItem,
}

fn build_menu(dirs: &UserDirs) -> anyhow::Result<(Menu, Items)> {
    let info = |text: &str| MenuItem::new(text, false, None);
    let process_rows: Vec<MenuItem> = (0..ROWS).map(|_| info("…")).collect();
    let processes = Submenu::new("Top Processes", true);
    for row in &process_rows {
        processes.append(row)?;
    }
    let largest = Submenu::new("Largest in Home", true);
    largest.append(&info("Measuring…"))?;

    let items = Items {
        cpu: info("CPU …"),
        memory: info("Memory …"),
        disk: info("Disk …"),
        battery: info("Battery …"),
        temperature: info("Temperature …"),
        processes,
        process_rows,
        largest,
        largest_rows: Vec::new(),
        reclaimable: info("Safe to clean: measuring…"),
        clean: MenuItem::new(CLEAN_SAFE_LABEL, true, None),
        clean_developer: MenuItem::new(CLEAN_DEVELOPER_LABEL, true, None),
        kept: info("Unrecognized: never removed"),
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
        &items.temperature,
        &PredefinedMenuItem::separator(),
        &items.processes,
        &items.largest,
        &PredefinedMenuItem::separator(),
        &items.reclaimable,
        &items.clean,
        &items.clean_developer,
        &items.kept,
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
    let cleaner = Cleaner {
        dirs: ctx.dirs.clone(),
        exclude: ctx.config.clean.exclude.clone(),
        mode: ctx.config.safety.removal,
    };
    spawn_background_scans(&cleaner, event_loop.create_proxy());
    let proxy = event_loop.create_proxy();

    let dirs = ctx.dirs.clone();
    let (menu, mut items) = build_menu(&dirs)?;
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
            Event::UserEvent(UserEvent::Reclaimable(totals)) => {
                let lines = CacheLines::from(totals);
                items.reclaimable.set_text(&lines.safe);
                items.clean_developer.set_text(&lines.developer);
                items.kept.set_text(&lines.kept);
            }
            Event::UserEvent(UserEvent::Largest(entries)) => {
                set_largest(&mut items, &dirs, entries);
            }
            Event::UserEvent(UserEvent::CleanFinished) => {
                items.clean.set_text(CLEAN_SAFE_LABEL);
                items.clean.set_enabled(true);
                items.clean_developer.set_enabled(true);
            }
            Event::UserEvent(UserEvent::Menu(event))
                if handle_menu(&event, &items, &cleaner, &proxy) == Action::Quit =>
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

fn handle_menu(
    event: &MenuEvent,
    items: &Items,
    cleaner: &Cleaner,
    proxy: &EventLoopProxy<UserEvent>,
) -> Action {
    let id = &event.id;
    let selection = if id == items.clean.id() {
        Some(Selection::Safe)
    } else if id == items.clean_developer.id() {
        Some(Selection::Developer)
    } else {
        None
    };
    let result = if let Some(selection) = selection {
        // One cleanup at a time.
        items.clean.set_text("Cleaning…");
        items.clean.set_enabled(false);
        items.clean_developer.set_enabled(false);
        cleaner.spawn_clean(selection, proxy.clone());
        Ok(())
    } else if id == items.login.id() {
        let wanted = items.login.is_checked();
        let result = launcher::set_login_item(&cleaner.dirs, wanted);
        // Keep the check mark truthful if the change failed.
        items
            .login
            .set_checked(launcher::login_item_enabled(&cleaner.dirs));
        result
    } else if id == items.quit.id() {
        return Action::Quit;
    } else if let Some((_, path)) = items.largest_rows.iter().find(|(row, _)| row == id) {
        native::reveal_in_finder(path)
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
    let snapshot = monitor.snapshot(ROWS, ProcessOrder::Cpu);
    let lines = StatusLines::from(&snapshot);
    items.cpu.set_text(&lines.cpu);
    items.memory.set_text(&lines.memory);
    items.disk.set_text(&lines.disk);
    items.battery.set_text(&lines.battery);
    items.temperature.set_text(&lines.temperature);
    for (row, process) in items.process_rows.iter().zip(&snapshot.processes) {
        row.set_text(format!(
            "{:>5.1}%   {}   {}",
            process.cpu,
            format_bytes(process.memory),
            process.name
        ));
    }
    if let Some(tray) = tray {
        tray.set_title(Some(&lines.title));
    }
}

/// Replaces the "Largest in Home" rows. Clicking a row reveals it in Finder.
fn set_largest(items: &mut Items, dirs: &UserDirs, entries: Vec<(PathBuf, u64)>) {
    while items.largest.remove_at(0).is_some() {}
    items.largest_rows.clear();
    for (path, size) in entries {
        let row = MenuItem::new(
            format!("{}   {}", format_bytes(size), ui::tilde(&path, dirs.home())),
            true,
            None,
        );
        if items.largest.append(&row).is_ok() {
            items.largest_rows.push((row.id().clone(), path));
        }
    }
    if items.largest_rows.is_empty() {
        let _ = items
            .largest
            .append(&MenuItem::new("Nothing found", false, None));
    }
}

const CLEAN_SAFE_LABEL: &str = "Clean Safe Caches…";
const CLEAN_DEVELOPER_LABEL: &str = "Clean Developer Caches…";

/// What a menu cleanup removes. Unrecognized entries are never removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selection {
    /// Logs, updater leftovers, browser and app caches.
    Safe,
    /// Build, package-manager and toolchain caches.
    Developer,
}

impl Selection {
    fn categories(self) -> &'static [Category] {
        match self {
            Self::Safe => &Category::DEFAULT,
            Self::Developer => &[Category::Developer],
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Safe => "NEREUS — Clean Safe Caches",
            Self::Developer => "NEREUS — Clean Developer Caches",
        }
    }
}

/// Menu texts for the cache sizes.
struct CacheLines {
    safe: String,
    developer: String,
    kept: String,
}

impl From<CacheTotals> for CacheLines {
    fn from(t: CacheTotals) -> Self {
        Self {
            safe: format!("Safe to clean: {}", format_bytes(t.safe)),
            developer: format!("{CLEAN_DEVELOPER_LABEL} ({})", format_bytes(t.developer)),
            kept: format!("Unrecognized: {} (never removed)", format_bytes(t.kept)),
        }
    }
}

/// Everything the background clean needs, cheap to clone into a thread.
#[derive(Clone)]
struct Cleaner {
    dirs: UserDirs,
    exclude: Vec<String>,
    mode: RemovalMode,
}

impl Cleaner {
    /// Scan, confirm with a native dialog, remove, notify, all off the main thread.
    fn spawn_clean(&self, selection: Selection, proxy: EventLoopProxy<UserEvent>) {
        let this = self.clone();
        std::thread::spawn(move || {
            this.clean(selection);
            let remaining = CacheTotals::from(&nereus_cleaner::scan(&this.dirs, &this.exclude));
            let _ = proxy.send_event(UserEvent::Reclaimable(remaining));
            let _ = proxy.send_event(UserEvent::CleanFinished);
        });
    }

    fn clean(&self, selection: Selection) {
        let home = self.dirs.home();
        let plan = nereus_cleaner::scan(&self.dirs, &self.exclude).plan(selection.categories());
        if plan.is_empty() {
            let _ = native::notify("NEREUS", "Nothing to clean in this category.");
            return;
        }
        let button = match self.mode {
            RemovalMode::Trash => "Move to Trash",
            RemovalMode::Permanent => "Delete Permanently",
        };
        let message = clean_summary(&plan, home, self.mode, selection);
        match native::confirm(selection.title(), &message, button) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::error!(%error, "could not show the confirmation dialog");
                return;
            }
        }

        let guard = SafetyGuard::macos(home, nereus_cleaner::allowed_roots(&self.dirs));
        let remover = Remover::new(guard, self.mode, self.dirs.trash());
        let mut log = Vec::new();
        let summary = match execute::remove_all(&remover, &plan, home, &mut log) {
            Ok(summary) => summary,
            Err(error) => {
                tracing::error!(%error, "cleanup failed");
                return;
            }
        };
        let _ = native::notify("NEREUS", &result_message(&summary, self.mode));
    }
}

/// The text of the clean confirmation dialog: totals per category, then
/// the largest items, then what is kept.
fn clean_summary(plan: &Plan, home: &Path, mode: RemovalMode, selection: Selection) -> String {
    let mut text = format!(
        "{} item(s), {} in total, will be {}.\n\n",
        plan.len(),
        format_bytes(plan.total_size()),
        ui::removal_phrase(mode)
    );
    for category in selection.categories() {
        let (count, bytes) = plan
            .items
            .iter()
            .filter(|item| item.category == category.label())
            .fold((0, 0), |(n, b), item| (n + 1, b + item.size));
        if count > 0 {
            text.push_str(&format!(
                "{}: {} ({count}): {}.\n",
                category.label(),
                format_bytes(bytes),
                category.impact()
            ));
        }
    }
    let mut items: Vec<_> = plan.items.iter().collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.size));
    text.push_str("\nLargest:\n");
    for item in items.iter().take(DIALOG_ITEMS) {
        text.push_str(&format!(
            "• {}  ({})\n",
            ui::tilde(&item.path, home),
            format_bytes(item.size)
        ));
    }
    let rest = plan.len().saturating_sub(DIALOG_ITEMS);
    if rest > 0 {
        text.push_str(&format!("…and {rest} more.\n"));
    }
    text.push_str(match selection {
        Selection::Safe => "\nEvery item above was recognized from its contents (for example Cache.db, a browser disk cache, or only .log files). Developer caches and anything NEREUS cannot prove is a cache are kept.",
        Selection::Developer => "\nThe next build or package install downloads and rebuilds these, so it is slower once.",
    });
    text
}

/// The text of the notification after cleaning.
fn result_message(summary: &execute::Summary, mode: RemovalMode) -> String {
    let verb = match mode {
        RemovalMode::Trash => "Moved to the Trash",
        RemovalMode::Permanent => "Deleted",
    };
    let mut text = format!(
        "{verb}: {} item(s), {}.",
        summary.removed,
        format_bytes(summary.bytes)
    );
    if summary.failed > 0 {
        text.push_str(&format!(
            " {} item(s) could not be removed.",
            summary.failed
        ));
    }
    if mode == RemovalMode::Trash && summary.removed > 0 {
        text.push_str(" Empty the Trash to free the space.");
    }
    text
}

/// Measures reclaimable cache space and the largest home items periodically.
fn spawn_background_scans(cleaner: &Cleaner, proxy: EventLoopProxy<UserEvent>) {
    let caches = cleaner.clone();
    let caches_proxy = proxy.clone();
    std::thread::spawn(move || {
        loop {
            let bytes = CacheTotals::from(&nereus_cleaner::scan(&caches.dirs, &caches.exclude));
            if caches_proxy
                .send_event(UserEvent::Reclaimable(bytes))
                .is_err()
            {
                return;
            }
            std::thread::sleep(CLEANUP_SCAN);
        }
    });
    let home = cleaner.dirs.home().to_path_buf();
    std::thread::spawn(move || {
        loop {
            let entries = nereus_analyzer::analyze(&home, ROWS)
                .map(|report| {
                    report
                        .entries
                        .into_iter()
                        .take(ROWS)
                        .map(|e| (e.path, e.size))
                        .collect()
                })
                .unwrap_or_default();
            if proxy.send_event(UserEvent::Largest(entries)).is_err() {
                return;
            }
            std::thread::sleep(HOME_ANALYSIS);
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
    temperature: String,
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
            temperature: format!("Temperature: {}", crate::ui::temperatures(&s.temperatures)),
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
            temperatures: nereus_monitor::Temperatures::default(),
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
        assert_eq!(lines.temperature, "Temperature: not available");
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

    fn plan() -> Plan {
        let mut plan = Plan::new();
        for i in 0..10u64 {
            let category = if i % 2 == 0 {
                Category::Apps
            } else {
                Category::Browsers
            };
            plan.push(
                PathBuf::from(format!("/Users/me/Library/Caches/app{i}")),
                (i + 1) * 1_000_000,
                category.label(),
            );
        }
        plan
    }

    #[test]
    fn dialog_groups_by_category_and_names_what_is_kept() {
        let text = clean_summary(
            &plan(),
            Path::new("/Users/me"),
            RemovalMode::Trash,
            Selection::Safe,
        );
        assert!(
            text.starts_with("10 item(s), 55.0 MB in total, will be moved to the Trash."),
            "{text}"
        );
        assert!(
            text.contains("Web caches: 30.0 MB (5): web pages and images"),
            "{text}"
        );
        assert!(
            text.contains("App caches: 25.0 MB (5): the app downloads"),
            "{text}"
        );
        assert!(
            text.contains("• ~/Library/Caches/app9  (10.0 MB)"),
            "{text}"
        );
        assert!(text.contains("…and 2 more."), "{text}");
        assert!(text.contains("recognized from its contents"), "{text}");

        let permanent = clean_summary(
            &plan(),
            Path::new("/Users/me"),
            RemovalMode::Permanent,
            Selection::Safe,
        );
        assert!(permanent.contains("deleted permanently (this cannot be undone)"));
    }

    #[test]
    fn menu_never_selects_unrecognized() {
        for selection in [Selection::Safe, Selection::Developer] {
            assert!(!selection.categories().contains(&Category::Unrecognized));
        }
        assert!(!Selection::Safe.categories().contains(&Category::Developer));
    }

    #[test]
    fn cache_lines() {
        let lines = CacheLines::from(CacheTotals {
            safe: 1_100_000_000,
            developer: 2_900_000_000,
            kept: 2_400_000_000,
        });
        assert_eq!(lines.safe, "Safe to clean: 1.1 GB");
        assert_eq!(lines.developer, "Clean Developer Caches… (2.9 GB)");
        assert_eq!(lines.kept, "Unrecognized: 2.4 GB (never removed)");
    }

    #[test]
    fn notification_reports_outcome() {
        let summary = execute::Summary {
            removed: 3,
            bytes: 3_000_000,
            failed: 1,
        };
        let text = result_message(&summary, RemovalMode::Trash);
        assert_eq!(
            text,
            "Moved to the Trash: 3 item(s), 3.0 MB. 1 item(s) could not be removed. Empty the Trash to free the space."
        );
    }

    #[test]
    fn only_one_instance_holds_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let dirs = UserDirs::new(tmp.path().to_path_buf()).unwrap();
        let first = single_instance_lock(&dirs).unwrap();
        assert!(first.is_some());
        assert!(single_instance_lock(&dirs).unwrap().is_none());
        drop(first);
        assert!(single_instance_lock(&dirs).unwrap().is_some());
    }
}
