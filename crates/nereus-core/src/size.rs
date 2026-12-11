//! Human-readable byte sizes.

/// Formats a byte count with decimal (SI) units, as Finder does.
///
/// ```
/// assert_eq!(nereus_core::format_bytes(1_500_000), "1.5 MB");
/// ```
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    // Precision loss above 2^53 bytes is irrelevant for display.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_small_values_in_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
    }

    #[test]
    fn formats_larger_values_with_one_decimal() {
        assert_eq!(format_bytes(1000), "1.0 KB");
        assert_eq!(format_bytes(1_234_567), "1.2 MB");
        assert_eq!(format_bytes(5_000_000_000), "5.0 GB");
    }

    #[test]
    fn rounds_up_into_next_unit() {
        assert_eq!(format_bytes(999_999), "1.0 MB");
    }

    #[test]
    fn handles_maximum() {
        assert_eq!(format_bytes(u64::MAX), "18.4 EB");
    }
}
