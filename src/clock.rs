// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

//! The time of day for `landscaper serve`'s log, so a request, a wait and an export's steps can be put in order.

/// Now, UTC, to the millisecond: `12:34:56.789Z`.
pub(crate) fn now() -> String {
    of(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default())
}

/// The time of day `since` the epoch.
fn of(since: std::time::Duration) -> String {
    let s = since.as_secs() % 86_400;
    format!("{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, since.subsec_millis())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_time_of_day_is_utc_to_the_millisecond() {
        assert_eq!(super::of(std::time::Duration::from_millis(86_400_000 * 3 + 45_296_789)), "12:34:56.789Z");
        assert_eq!(super::of(std::time::Duration::ZERO), "00:00:00.000Z");
    }
}
