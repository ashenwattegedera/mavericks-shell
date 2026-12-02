use std::cell::Cell;
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;

use crate::DesktopWidget;

/// Desktop system monitor widget displaying live Linux CPU, RAM, and uptime from `/proc`.
pub struct SystemMonitorWidget {
    container: gtk4::Box,
}

impl SystemMonitorWidget {
    pub fn new() -> Self {
        let container = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

        let title = gtk4::Label::new(Some("SYSTEM MONITOR"));
        title.set_halign(gtk4::Align::Start);
        title.add_css_class("widget-title");

        let cpu_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let cpu_lbl = gtk4::Label::new(Some("CPU"));
        cpu_lbl.set_halign(gtk4::Align::Start);
        cpu_lbl.set_hexpand(true);
        cpu_lbl.add_css_class("widget-metric-label");
        let cpu_val = gtk4::Label::new(Some("--%"));
        cpu_val.set_halign(gtk4::Align::End);
        cpu_val.add_css_class("widget-metric-value");
        cpu_row.append(&cpu_lbl);
        cpu_row.append(&cpu_val);

        let cpu_bar = gtk4::ProgressBar::new();

        let mem_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let mem_lbl = gtk4::Label::new(Some("Memory"));
        mem_lbl.set_halign(gtk4::Align::Start);
        mem_lbl.set_hexpand(true);
        mem_lbl.add_css_class("widget-metric-label");
        let mem_val = gtk4::Label::new(Some("-- / -- GiB"));
        mem_val.set_halign(gtk4::Align::End);
        mem_val.add_css_class("widget-metric-value");
        mem_row.append(&mem_lbl);
        mem_row.append(&mem_val);

        let mem_bar = gtk4::ProgressBar::new();

        let uptime_lbl = gtk4::Label::new(Some("Uptime: --"));
        uptime_lbl.set_halign(gtk4::Align::Start);
        uptime_lbl.add_css_class("widget-metric-label");

        container.append(&title);
        container.append(&cpu_row);
        container.append(&cpu_bar);
        container.append(&mem_row);
        container.append(&mem_bar);
        container.append(&uptime_lbl);

        let prev_cpu: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(read_proc_stat_totals()));
        refresh_metrics(
            &prev_cpu,
            &cpu_val,
            &cpu_bar,
            &mem_val,
            &mem_bar,
            &uptime_lbl,
        );

        let cpu_val_w = cpu_val.downgrade();
        let cpu_bar_w = cpu_bar.downgrade();
        let mem_val_w = mem_val.downgrade();
        let mem_bar_w = mem_bar.downgrade();
        let uptime_w = uptime_lbl.downgrade();
        glib::timeout_add_seconds_local(2, move || {
            let (Some(cv), Some(cb), Some(mv), Some(mb), Some(ul)) = (
                cpu_val_w.upgrade(),
                cpu_bar_w.upgrade(),
                mem_val_w.upgrade(),
                mem_bar_w.upgrade(),
                uptime_w.upgrade(),
            ) else {
                return glib::ControlFlow::Break;
            };
            refresh_metrics(&prev_cpu, &cv, &cb, &mv, &mb, &ul);
            glib::ControlFlow::Continue
        });

        Self { container }
    }
}

impl Default for SystemMonitorWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopWidget for SystemMonitorWidget {
    fn id(&self) -> &'static str {
        "system-monitor"
    }

    fn title(&self) -> &'static str {
        "System Monitor"
    }

    fn widget(&self) -> gtk4::Widget {
        self.container.clone().upcast()
    }
}

fn refresh_metrics(
    prev_cpu: &Cell<Option<(u64, u64)>>,
    cpu_val: &gtk4::Label,
    cpu_bar: &gtk4::ProgressBar,
    mem_val: &gtk4::Label,
    mem_bar: &gtk4::ProgressBar,
    uptime_lbl: &gtk4::Label,
) {
    if let Some(curr) = read_proc_stat_totals() {
        let ratio = match prev_cpu.get() {
            Some(prev) => cpu_usage_ratio(prev, curr),
            None => 0.0,
        };
        prev_cpu.set(Some(curr));
        cpu_val.set_text(&format!("{:.0}%", ratio * 100.0));
        cpu_bar.set_fraction(ratio.clamp(0.0, 1.0));
    }

    if let Ok(raw) = std::fs::read_to_string("/proc/meminfo")
        && let Some((used_kib, total_kib)) = parse_meminfo_kib(&raw)
    {
        let used_gib = used_kib as f64 / (1024.0 * 1024.0);
        let total_gib = total_kib as f64 / (1024.0 * 1024.0);
        let frac = if total_kib > 0 {
            used_kib as f64 / total_kib as f64
        } else {
            0.0
        };
        mem_val.set_text(&format!("{used_gib:.1} / {total_gib:.1} GiB"));
        mem_bar.set_fraction(frac.clamp(0.0, 1.0));
    }

    if let Ok(raw) = std::fs::read_to_string("/proc/uptime")
        && let Some(secs_str) = raw.split_whitespace().next()
        && let Ok(secs) = secs_str.parse::<f64>()
    {
        uptime_lbl.set_text(&format!("Uptime: {}", format_uptime(secs as u64)));
    }
}

fn read_proc_stat_totals() -> Option<(u64, u64)> {
    let raw = std::fs::read_to_string("/proc/stat").ok()?;
    parse_cpu_totals(&raw)
}

/// Parses the aggregate `cpu ` line from `/proc/stat` into `(idle_jiffies, total_jiffies)`.
pub fn parse_cpu_totals(proc_stat: &str) -> Option<(u64, u64)> {
    let line = proc_stat.lines().find(|l| l.starts_with("cpu "))?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if fields.len() < 4 {
        return None;
    }
    let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
    let total: u64 = fields.iter().sum();
    Some((idle, total))
}

/// Computes CPU utilization fraction in `[0.0, 1.0]` between two `(idle, total)` samples.
pub fn cpu_usage_ratio(prev: (u64, u64), curr: (u64, u64)) -> f64 {
    let total_delta = curr.1.saturating_sub(prev.1);
    let idle_delta = curr.0.saturating_sub(prev.0);
    if total_delta == 0 {
        return 0.0;
    }
    let busy = total_delta.saturating_sub(idle_delta);
    (busy as f64 / total_delta as f64).clamp(0.0, 1.0)
}

/// Parses `/proc/meminfo` into `(used_kib, total_kib)` using `MemTotal` and `MemAvailable`.
pub fn parse_meminfo_kib(meminfo: &str) -> Option<(u64, u64)> {
    let mut total = None;
    let mut available = None;

    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok());
        }
    }

    let total_kib = total?;
    let avail_kib = available.unwrap_or(0);
    Some((total_kib.saturating_sub(avail_kib), total_kib))
}

/// Formats uptime seconds into a compact human-readable string.
pub fn format_uptime(total_secs: u64) -> String {
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

#[cfg(test)]
mod tests {
    use super::{cpu_usage_ratio, format_uptime, parse_cpu_totals, parse_meminfo_kib};

    #[test]
    fn parses_proc_stat_and_computes_ratio() {
        let s1 = "cpu  100 0 50 850 0 0 0 0 0 0\n";
        let s2 = "cpu  150 0 100 950 0 0 0 0 0 0\n";
        let p1 = parse_cpu_totals(s1).expect("p1");
        let p2 = parse_cpu_totals(s2).expect("p2");
        assert_eq!(p1, (850, 1000));
        assert_eq!(p2, (950, 1200));
        let ratio = cpu_usage_ratio(p1, p2);
        assert!((ratio - 0.5).abs() < 1e-6);
    }

    #[test]
    fn parses_meminfo_and_formats_uptime() {
        let mem = "MemTotal:       16384000 kB\nMemFree:         2048000 kB\nMemAvailable:    8192000 kB\n";
        assert_eq!(parse_meminfo_kib(mem), Some((8_192_000, 16_384_000)));
        assert_eq!(format_uptime(320), "5m");
        assert_eq!(format_uptime(7_500), "2h 5m");
        assert_eq!(format_uptime(90_060), "1d 1h 1m");
    }
}
