//! "Не беспокоить" (FEATURES_PLAN 6.3, 5.2): notifications and sounds are quiet while the
//! user's status is "Не беспокоить" or during the scheduled hours (local time). Calls
//! still show the in-app card; mentions are not an exception (the user asked for quiet).

/// Daily quiet hours, minutes after local midnight; `from == to` means never.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub enabled: bool,
    pub from_min: u32,
    pub to_min: u32,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            from_min: 23 * 60,
            to_min: 8 * 60,
        }
    }
}

impl Schedule {
    /// Whether `minute` (0..1440, local) falls in the quiet hours; the range may cross
    /// midnight (23:00–08:00).
    pub fn quiet_at(&self, minute: u32) -> bool {
        if !self.enabled || self.from_min == self.to_min {
            return false;
        }
        let m = minute % 1440;
        if self.from_min < self.to_min {
            (self.from_min..self.to_min).contains(&m)
        } else {
            m >= self.from_min || m < self.to_min
        }
    }
}

/// "23:00".
pub fn hhmm(minute: u32) -> String {
    let m = minute % 1440;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Parses "8:30" / "08:30" / "8" into minutes after midnight.
pub fn parse_hhmm(text: &str) -> Option<u32> {
    let text = text.trim();
    let (h, m) = match text.split_once(':') {
        Some((h, m)) => (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?),
        None => (text.parse::<u32>().ok()?, 0),
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// The local minute of the day now.
pub fn local_minute(utc_offset_s: i32) -> u32 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    ((now + i64::from(utc_offset_s)).rem_euclid(86_400) / 60) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_cross_midnight_and_can_be_off() {
        let night = Schedule {
            enabled: true,
            from_min: 23 * 60,
            to_min: 8 * 60,
        };
        assert!(night.quiet_at(23 * 60));
        assert!(night.quiet_at(2 * 60));
        assert!(!night.quiet_at(8 * 60));
        assert!(!night.quiet_at(12 * 60));
        let day = Schedule {
            enabled: true,
            from_min: 9 * 60,
            to_min: 18 * 60,
        };
        assert!(day.quiet_at(12 * 60) && !day.quiet_at(20 * 60));
        assert!(
            !Schedule {
                enabled: false,
                ..night
            }
            .quiet_at(2 * 60)
        );
        assert!(
            !Schedule {
                from_min: 60,
                to_min: 60,
                ..night
            }
            .quiet_at(60)
        );
    }

    #[test]
    fn times_are_read_and_written() {
        assert_eq!(parse_hhmm("8:30"), Some(510));
        assert_eq!(parse_hhmm("23"), Some(1380));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("x"), None);
        assert_eq!(hhmm(510), "08:30");
    }
}
