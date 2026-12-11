//! Interactive terminal dashboard.
//!
//! The dashboard is read-only: it shows system state and a preview of what
//! `nereus clean` would remove, but it never removes anything itself.
//! Removal stays in the CLI, where the plan is printed in full and confirmed.

mod app;
mod view;

use std::io::IsTerminal;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::bail;
use nereus_monitor::{CPU_SAMPLE_INTERVAL, Monitor};
use ratatui::crossterm::event::{self, Event, KeyEventKind};

pub(crate) use app::Tab;
use app::{App, Cleanup};

use crate::context::Context;

/// How often system information is refreshed.
const REFRESH: Duration = Duration::from_secs(1);

/// Runs the dashboard until the user quits.
pub(crate) fn run(ctx: &Context, start: Tab) -> anyhow::Result<()> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        bail!("the dashboard needs an interactive terminal; try `nereus status`");
    }
    let mut monitor = Monitor::new()?;
    std::thread::sleep(CPU_SAMPLE_INTERVAL);
    monitor.refresh();

    let mut app = App::new(start, ctx.dirs.home().to_path_buf());
    app.cleanup = Cleanup::Scanning(spawn_scan(ctx));

    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &mut app, &mut monitor, ctx);
    ratatui::restore();
    result
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    monitor: &mut Monitor,
    ctx: &Context,
) -> anyhow::Result<()> {
    let mut last_refresh = Instant::now() - REFRESH;
    while !app.quit {
        if last_refresh.elapsed() >= REFRESH {
            monitor.refresh();
            app.snapshot = Some(monitor.snapshot(200, app.order));
            last_refresh = Instant::now();
        }
        app.poll_cleanup();
        terminal.draw(|frame| view::render(frame, app))?;

        let timeout = REFRESH.saturating_sub(last_refresh.elapsed());
        if event::poll(timeout)?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && app.handle_key(key)
        {
            app.cleanup = Cleanup::Scanning(spawn_scan(ctx));
        }
    }
    Ok(())
}

/// Scans caches on a background thread so the dashboard stays responsive.
fn spawn_scan(ctx: &Context) -> mpsc::Receiver<nereus_cleaner::Scan> {
    let (tx, rx) = mpsc::channel();
    let dirs = ctx.dirs.clone();
    let exclude = ctx.config.clean.exclude.clone();
    std::thread::spawn(move || {
        let _ = tx.send(nereus_cleaner::scan(&dirs, &exclude));
    });
    rx
}
