//! Pure play-time conversion and validation used by the desktop editor.

pub const MAX_REASONABLE_PLAY_TIME_SECONDS: u64 = 9_999 * 3_600;

pub fn split_play_time(total_seconds: u64) -> (u64, u32, u32) {
    (
        total_seconds / 3_600,
        ((total_seconds % 3_600) / 60) as u32,
        (total_seconds % 60) as u32,
    )
}

pub fn total_play_time_seconds(hours: u32, minutes: u32, seconds: u32) -> u64 {
    u64::from(hours) * 3_600 + u64::from(minutes) * 60 + u64::from(seconds)
}

pub fn is_play_time_valid(total_seconds: u64) -> bool {
    total_seconds <= MAX_REASONABLE_PLAY_TIME_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_uses_total_hours_and_minute_second_remainders() {
        assert_eq!(split_play_time(0), (0, 0, 0));
        assert_eq!(split_play_time(3_599), (0, 59, 59));
        assert_eq!(split_play_time(3_600), (1, 0, 0));
        assert_eq!(split_play_time(3_661), (1, 1, 1));
        assert_eq!(
            split_play_time(u64::MAX).1,
            ((u64::MAX % 3_600) / 60) as u32
        );
        assert_eq!(split_play_time(u64::MAX).2, (u64::MAX % 60) as u32);
    }

    #[test]
    fn ui_components_round_trip_without_normalizing_widget_values() {
        for (hours, minutes, seconds) in [(0, 0, 0), (1, 1, 1), (9_999, 0, 0), (9_999, 59, 59)] {
            let total = total_play_time_seconds(hours, minutes, seconds);
            assert_eq!(split_play_time(total), (u64::from(hours), minutes, seconds));
        }
    }

    #[test]
    fn validation_preserves_inclusive_9999_hour_limit() {
        assert!(is_play_time_valid(MAX_REASONABLE_PLAY_TIME_SECONDS));
        assert!(!is_play_time_valid(MAX_REASONABLE_PLAY_TIME_SECONDS + 1));
        assert!(!is_play_time_valid(total_play_time_seconds(9_999, 0, 1)));
        assert!(is_play_time_valid(total_play_time_seconds(9_999, 0, 0)));
    }
}
