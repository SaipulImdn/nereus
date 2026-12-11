//! Rendering of the dashboard.

use nereus_core::format_bytes;
use nereus_monitor::{ProcessOrder, Snapshot, format_uptime};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Gauge, Paragraph, Row, Table, Tabs};

use super::app::{App, Cleanup, Tab};
use crate::ui;

const ACCENT: Color = Color::Cyan;

pub(crate) fn render(frame: &mut Frame<'_>, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    render_tabs(frame, app, header);
    match (&app.snapshot, app.tab) {
        (_, Tab::Cleanup) => render_cleanup(frame, app, body),
        (None, _) => frame.render_widget(Paragraph::new("Collecting system information..."), body),
        (Some(s), Tab::Overview) => render_overview(frame, s, body),
        (Some(s), Tab::Processes) => render_processes(frame, s, app, body),
        (Some(s), Tab::Disks) => render_disks(frame, s, body),
    }
    render_footer(frame, app, footer);
}

fn render_tabs(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let titles = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, t)| format!(" {} {} ", i + 1, t.title()));
    let selected = Tab::ALL.iter().position(|t| *t == app.tab).unwrap_or(0);
    let tabs = Tabs::new(titles)
        .select(selected)
        .highlight_style(Style::new().fg(ACCENT).add_modifier(Modifier::BOLD))
        .block(
            Block::new()
                .borders(Borders::ALL)
                .title(Line::from(" NEREUS — Explore. Inspect. Optimize. ").bold()),
        );
    frame.render_widget(tabs, area);
}

fn render_footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let mut keys = vec!["q quit", "←/→ tabs", "1-4 jump"];
    match app.tab {
        Tab::Processes => keys.extend(["↑/↓ scroll", "s sort"]),
        Tab::Cleanup => keys.extend(["↑/↓ scroll", "r rescan"]),
        _ => {}
    }
    frame.render_widget(Paragraph::new(keys.join("  ·  ")).dark_gray(), area);
}

fn gauge(title: String, ratio: f64) -> Gauge<'static> {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let color = if ratio > 0.9 {
        Color::Red
    } else if ratio > 0.75 {
        Color::Yellow
    } else {
        ACCENT
    };
    Gauge::default()
        .block(Block::new().borders(Borders::ALL).title(title))
        .gauge_style(Style::new().fg(color))
        .ratio(ratio)
}

fn render_overview(frame: &mut Frame<'_>, s: &Snapshot, area: Rect) {
    let [info, cpu, mem, swap, rest] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(0),
    ])
    .areas(area);

    let battery = s.battery.as_ref().map_or_else(
        || "none".to_owned(),
        |b| {
            format!(
                "{}% {}{}",
                b.percent,
                b.state,
                b.remaining
                    .as_deref()
                    .map(|r| format!(", {r} left"))
                    .unwrap_or_default()
            )
        },
    );
    let lines = vec![
        Line::from(vec![
            Span::from(s.host.clone()).bold(),
            Span::from(format!(
                "  macOS {} ({})  up {}",
                s.os_version,
                s.arch,
                format_uptime(s.uptime)
            )),
        ]),
        Line::from(format!(
            "{} · {} cores · load {:.2} {:.2} {:.2} · {} processes · battery {battery} · temp {}",
            s.cpu.brand,
            s.cpu.per_core.len(),
            s.cpu.load_average[0],
            s.cpu.load_average[1],
            s.cpu.load_average[2],
            s.process_count,
            ui::temperatures(&s.temperatures)
        )),
    ];
    frame.render_widget(
        Paragraph::new(lines).block(Block::new().borders(Borders::ALL).title(" System ")),
        info,
    );

    frame.render_widget(
        gauge(
            format!(" CPU {:.1}% ", s.cpu.usage),
            f64::from(s.cpu.usage) / 100.0,
        ),
        cpu,
    );
    frame.render_widget(
        gauge(
            format!(
                " Memory {} / {} ",
                format_bytes(s.memory.used),
                format_bytes(s.memory.total)
            ),
            ui::fraction(s.memory.used, s.memory.total),
        ),
        mem,
    );
    frame.render_widget(
        gauge(
            format!(
                " Swap {} / {} ",
                format_bytes(s.memory.swap_used),
                format_bytes(s.memory.swap_total)
            ),
            ui::fraction(s.memory.swap_used, s.memory.swap_total),
        ),
        swap,
    );

    let disk_rows = Layout::vertical(s.disks.iter().map(|_| Constraint::Length(3))).split(rest);
    for (disk, area) in s.disks.iter().zip(disk_rows.iter()) {
        frame.render_widget(
            gauge(
                format!(
                    " Disk {} — {} free of {} ",
                    disk.mount_point.display(),
                    format_bytes(disk.available),
                    format_bytes(disk.total)
                ),
                ui::fraction(disk.used(), disk.total),
            ),
            *area,
        );
    }
}

fn render_processes(frame: &mut Frame<'_>, s: &Snapshot, app: &App, area: Rect) {
    let sort = match app.order {
        ProcessOrder::Cpu => "CPU",
        ProcessOrder::Memory => "memory",
    };
    let rows = s.processes.iter().skip(app.scroll).map(|p| {
        Row::new([
            Cell::from(p.pid.to_string()),
            Cell::from(format!("{:.1}", p.cpu)),
            Cell::from(format_bytes(p.memory)),
            Cell::from(p.name.clone()),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Length(10),
            Constraint::Min(10),
        ],
    )
    .header(
        Row::new(["PID", "CPU%", "MEMORY", "NAME"])
            .bold()
            .fg(ACCENT),
    )
    .block(
        Block::new()
            .borders(Borders::ALL)
            .title(format!(" {} processes, sorted by {sort} ", s.process_count)),
    );
    frame.render_widget(table, area);
}

fn render_disks(frame: &mut Frame<'_>, s: &Snapshot, area: Rect) {
    let rows = s.disks.iter().map(|d| {
        let used = ui::fraction(d.used(), d.total);
        Row::new([
            Cell::from(d.mount_point.display().to_string()),
            Cell::from(d.name.clone()),
            Cell::from(d.file_system.clone()),
            Cell::from(format_bytes(d.total)),
            Cell::from(format_bytes(d.available)),
            Cell::from(format!("{} {:>3.0}%", ui::bar(used, 12), used * 100.0)),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Min(14),
            Constraint::Min(14),
            Constraint::Length(8),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(18),
        ],
    )
    .header(
        Row::new(["MOUNT", "NAME", "FS", "SIZE", "FREE", "USED"])
            .bold()
            .fg(ACCENT),
    )
    .block(Block::new().borders(Borders::ALL).title(" Volumes "));
    frame.render_widget(table, area);
}

fn render_cleanup(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let block = Block::new()
        .borders(Borders::ALL)
        .title(" Cleanup preview (read-only) ");
    let scan = match &app.cleanup {
        Cleanup::Scanning(_) => {
            frame.render_widget(
                Paragraph::new("Scanning caches and logs...").block(block),
                area,
            );
            return;
        }
        Cleanup::Failed => {
            frame.render_widget(
                Paragraph::new("Scan unavailable. Press r to retry.").block(block),
                area,
            );
            return;
        }
        Cleanup::Ready(scan) => scan,
    };

    let [summary, list] = Layout::vertical([Constraint::Length(4), Constraint::Min(0)]).areas(area);
    let safe = scan.size_of(&nereus_cleaner::Category::DEFAULT);
    let kept = scan
        .size_of(&nereus_cleaner::Category::ALL)
        .saturating_sub(safe);
    let text = vec![
        Line::from(format!(
            "{} safe to clean. Run `nereus clean` to review and remove it.",
            format_bytes(safe)
        )),
        Line::from(format!(
            "{} kept (developer caches; unrecognized entries are never removed).",
            format_bytes(kept)
        ))
        .dark_gray(),
    ];
    frame.render_widget(
        Paragraph::new(text).block(Block::new().borders(Borders::ALL)),
        summary,
    );

    let rows = scan.found.iter().skip(app.scroll).map(|found| {
        let (mark, style) = match found.category {
            nereus_cleaner::Category::Unrecognized => ("keep", Style::new().dark_gray()),
            nereus_cleaner::Category::Developer => ("opt-in", Style::new().dark_gray()),
            _ => ("clean", Style::new()),
        };
        Row::new([
            Cell::from(mark),
            Cell::from(format_bytes(found.item.size)),
            Cell::from(found.category.label()),
            Cell::from(ui::tilde(&found.item.path, &app.home)),
        ])
        .style(style)
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Length(10),
            Constraint::Length(24),
            Constraint::Min(10),
        ],
    )
    .header(Row::new(["", "SIZE", "CATEGORY", "PATH"]).bold().fg(ACCENT))
    .block(block);
    frame.render_widget(table, list);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nereus_monitor::{CpuStats, DiskStats, MemoryStats, ProcessStats};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::path::PathBuf;

    fn snapshot() -> Snapshot {
        Snapshot {
            host: "test-mac".into(),
            os_version: "15.2".into(),
            arch: "aarch64",
            uptime: 3600,
            cpu: CpuStats {
                brand: "Test CPU".into(),
                usage: 42.0,
                per_core: vec![40.0, 44.0],
                load_average: [1.0, 2.0, 3.0],
            },
            memory: MemoryStats {
                total: 16_000_000_000,
                used: 8_000_000_000,
                swap_total: 0,
                swap_used: 0,
            },
            disks: vec![DiskStats {
                name: "Macintosh HD".into(),
                mount_point: PathBuf::from("/"),
                file_system: "apfs".into(),
                total: 500_000_000_000,
                available: 200_000_000_000,
                removable: false,
            }],
            process_count: 1,
            processes: vec![ProcessStats {
                pid: 42,
                name: "testd".into(),
                cpu: 12.5,
                memory: 1_000_000,
            }],
            battery: None,
            temperatures: nereus_monitor::Temperatures::default(),
        }
    }

    fn draw(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| render(f, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect()
    }

    #[test]
    fn renders_every_tab() {
        let mut app = App::new(Tab::Overview, PathBuf::from("/Users/me"));
        app.snapshot = Some(snapshot());
        let found = |name: &str, category: nereus_cleaner::Category| nereus_cleaner::Found {
            category,
            evidence: "test",
            item: nereus_core::PlanItem {
                path: format!("/Users/me/Library/Caches/{name}").into(),
                size: 5_000_000,
                category: category.label().into(),
            },
        };
        app.cleanup = Cleanup::Ready(nereus_cleaner::Scan {
            found: vec![
                found("com.example", nereus_cleaner::Category::Apps),
                found("copilot", nereus_cleaner::Category::Unrecognized),
            ],
        });

        let expectations = [
            (Tab::Overview, "test-mac"),
            (Tab::Processes, "testd"),
            (Tab::Disks, "Macintosh HD"),
            (Tab::Cleanup, "~/Library/Caches/com.example"),
            (Tab::Cleanup, "keep"),
        ];
        for (tab, expected) in expectations {
            app.tab = tab;
            let screen = draw(&app);
            assert!(screen.contains(expected), "{tab:?} should show {expected}");
        }
    }

    #[test]
    fn renders_before_first_snapshot() {
        let app = App::new(Tab::Overview, PathBuf::new());
        assert!(draw(&app).contains("Collecting system information"));
    }

    #[test]
    fn renders_in_a_tiny_terminal() {
        let mut app = App::new(Tab::Overview, PathBuf::new());
        app.snapshot = Some(snapshot());
        let mut terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
    }
}
