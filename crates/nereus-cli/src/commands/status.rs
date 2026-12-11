//! `nereus status`

use std::io::Write;
use std::process::ExitCode;

use nereus_core::format_bytes;
use nereus_monitor::{CPU_SAMPLE_INTERVAL, Monitor, ProcessOrder, Snapshot, format_uptime};

use crate::ui;

pub(crate) fn run(top: usize, out: &mut dyn Write) -> anyhow::Result<ExitCode> {
    let mut monitor = Monitor::new()?;
    // CPU usage is measured between two samples.
    std::thread::sleep(CPU_SAMPLE_INTERVAL);
    monitor.refresh();
    print(&monitor.snapshot(top, ProcessOrder::Cpu), out)?;
    Ok(ExitCode::SUCCESS)
}

/// Renders a snapshot as text.
pub(crate) fn print(s: &Snapshot, out: &mut dyn Write) -> std::io::Result<()> {
    writeln!(
        out,
        "{} — macOS {} ({}), up {}",
        s.host,
        s.os_version,
        s.arch,
        format_uptime(s.uptime)
    )?;
    writeln!(
        out,
        "CPU      {} · {} cores · {:.1}% · load {:.2} {:.2} {:.2}",
        s.cpu.brand,
        s.cpu.per_core.len(),
        s.cpu.usage,
        s.cpu.load_average[0],
        s.cpu.load_average[1],
        s.cpu.load_average[2]
    )?;
    let mem = ui::fraction(s.memory.used, s.memory.total);
    writeln!(
        out,
        "Memory   {} {} / {} ({:.0}%) · swap {} / {}",
        ui::bar(mem, 20),
        format_bytes(s.memory.used),
        format_bytes(s.memory.total),
        mem * 100.0,
        format_bytes(s.memory.swap_used),
        format_bytes(s.memory.swap_total)
    )?;
    writeln!(out, "Temp     {}", ui::temperatures(&s.temperatures))?;
    match &s.battery {
        Some(b) => {
            let remaining = b
                .remaining
                .as_deref()
                .map(|r| format!(", {r} remaining"))
                .unwrap_or_default();
            let source = b
                .source
                .as_deref()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            writeln!(
                out,
                "Battery  {}% {}{remaining}{source}",
                b.percent, b.state
            )?;
        }
        None => writeln!(out, "Battery  none")?,
    }

    writeln!(out, "\nDisks")?;
    for d in &s.disks {
        let used = ui::fraction(d.used(), d.total);
        writeln!(
            out,
            "  {:<24} {} {} free of {} ({}){}",
            d.mount_point.display(),
            ui::bar(used, 20),
            format_bytes(d.available),
            format_bytes(d.total),
            d.file_system,
            if d.removable { ", removable" } else { "" }
        )?;
    }

    if !s.processes.is_empty() {
        writeln!(out, "\nTop processes by CPU ({} running)", s.process_count)?;
        writeln!(out, "  {:>7}  {:>6}  {:>9}  NAME", "PID", "CPU%", "MEMORY")?;
        for p in &s.processes {
            writeln!(
                out,
                "  {:>7}  {:>6.1}  {:>9}  {}",
                p.pid,
                p.cpu,
                format_bytes(p.memory),
                p.name
            )?;
        }
    }
    Ok(())
}
