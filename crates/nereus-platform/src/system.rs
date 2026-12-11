//! macOS version and battery information.

use std::path::Path;

use crate::tool;

/// The macOS product version, for example `"15.2"`.
pub fn macos_version() -> Option<String> {
    tool::stdout(Path::new("/usr/bin/sw_vers"), &["-productVersion"])
}

/// Battery state as reported by `pmset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    /// Charge in percent.
    pub percent: u8,
    /// State such as `charging`, `discharging` or `charged`.
    pub state: String,
    /// Time remaining, for example `"4:30"`, when macOS has an estimate.
    pub remaining: Option<String>,
    /// Power source, for example `"AC Power"` or `"Battery Power"`.
    pub source: Option<String>,
}

/// Reads the internal battery. Returns `None` on Macs without a battery.
pub fn battery() -> Option<Battery> {
    let text = tool::stdout(Path::new("/usr/bin/pmset"), &["-g", "batt"])?;
    parse_pmset(&text)
}

/// Parses `pmset -g batt` output.
pub fn parse_pmset(text: &str) -> Option<Battery> {
    let source = text
        .lines()
        .next()
        .and_then(|line| line.split('\'').nth(1))
        .map(str::to_owned);
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let details = line.split_once('\t').map_or(line, |(_, rest)| rest);
    let mut parts = details.split(';').map(str::trim);

    let percent = parts.next()?.strip_suffix('%')?.parse().ok()?;
    let state = parts.next().unwrap_or("unknown").to_owned();
    let remaining = parts
        .next()
        .and_then(|rest| rest.split_whitespace().next())
        .filter(|time| time.contains(':') && *time != "0:00")
        .map(str::to_owned);
    Some(Battery {
        percent,
        state,
        remaining,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discharging_battery() {
        let text = "Now drawing from 'Battery Power'\n \
                    -InternalBattery-0 (id=12345)\t85%; discharging; 4:30 remaining present: true\n";
        let battery = parse_pmset(text).unwrap();
        assert_eq!(battery.percent, 85);
        assert_eq!(battery.state, "discharging");
        assert_eq!(battery.remaining.as_deref(), Some("4:30"));
        assert_eq!(battery.source.as_deref(), Some("Battery Power"));
    }

    #[test]
    fn parses_charged_battery_without_estimate() {
        let text = "Now drawing from 'AC Power'\n \
                    -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n";
        let battery = parse_pmset(text).unwrap();
        assert_eq!(battery.percent, 100);
        assert_eq!(battery.state, "charged");
        assert_eq!(battery.remaining, None);
    }

    #[test]
    fn no_battery_on_desktops() {
        assert_eq!(parse_pmset("Now drawing from 'AC Power'\n"), None);
    }
}
