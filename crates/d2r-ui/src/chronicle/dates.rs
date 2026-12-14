//! Chronicle discovery times are whole minutes since the Unix epoch.

pub fn format(minutes: u32) -> String {
    let utc = SystemTime::utc(minutes);
    local_time(&utc).unwrap_or(utc).label()
}

// Win32 SYSTEMTIME layout. Keeping the UTC conversion portable also gives us
// a deterministic fallback when Windows cannot convert a timestamp.
#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

impl SystemTime {
    fn utc(minutes: u32) -> Self {
        let days = minutes / 1440;
        // Every 400 Gregorian years have exactly 146097 days.
        let mut year = 1970 + 400 * (days / 146_097) as u16;
        let mut remaining = days % 146_097;
        let leap = loop {
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let length = if leap { 366 } else { 365 };
            if remaining < length {
                break leap;
            }
            remaining -= length;
            year += 1;
        };
        let feb = if leap { 29 } else { 28 };
        let mut month = 1;
        for length in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
            if remaining < length {
                break;
            }
            remaining -= length;
            month += 1;
        }
        Self {
            year,
            month,
            weekday: ((days + 4) % 7) as u16, // Thursday, Sunday = 0
            day: remaining as u16 + 1,
            hour: (minutes / 60 % 24) as u16,
            minute: (minutes % 60) as u16,
            ..Self::default()
        }
    }

    fn label(&self) -> String {
        // ChronicleEntryFoundTimestampFormat
        format!(
            "{:02}/{:02}/{:04}, {:02}:{:02}",
            self.month, self.day, self.year, self.hour, self.minute
        )
    }
}

#[cfg(windows)]
fn local_time(utc: &SystemTime) -> Option<SystemTime> {
    // Win32 TIME_ZONE_INFORMATION, including both transition dates.
    #[repr(C)]
    #[derive(Default)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformationForYear(
            year: u16,
            dynamic_zone: *mut std::ffi::c_void,
            zone: *mut TimeZoneInformation,
        ) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const TimeZoneInformation,
            utc: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
    }

    let mut rules = TimeZoneInformation::default();
    // SAFETY: null requests the system zone. The output has the Win32 layout.
    let found = unsafe {
        GetTimeZoneInformationForYear(utc.year, std::ptr::null_mut(), &mut rules)
    };
    let zone = if found != 0 {
        &rules as *const TimeZoneInformation
    } else {
        // Let Windows use its default local rules if the year lookup failed.
        std::ptr::null()
    };
    let mut local = SystemTime::default();
    // SAFETY: zone is null or points to live rules. The two SYSTEMTIME
    // pointers are valid and distinct for the synchronous call.
    let ok = unsafe { SystemTimeToTzSpecificLocalTime(zone, utc, &mut local) };
    (ok != 0).then_some(local)
}

#[cfg(not(windows))]
fn local_time(_: &SystemTime) -> Option<SystemTime> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_labels() {
        // Use UTC fixtures so the expected wall clock is independent of the host.
        for (minutes, expected) in [
            (29_526_746, "02/20/2026, 16:26"),
            (29_522_493, "02/17/2026, 17:33"),
            (29_673_653, "06/02/2026, 16:53"),
            (29_576_840, "03/27/2026, 11:20"),
            (29_576_745, "03/27/2026, 09:45"),
        ] {
            assert_eq!(SystemTime::utc(minutes).label(), expected);
        }
    }

    #[test]
    fn gregorian_leap_days() {
        for (minutes, expected) in [
            (15_864_479, "02/29/2000, 23:59"),
            (15_864_480, "03/01/2000, 00:00"),
            (28_486_080, "02/29/2024, 00:00"),
            (68_459_039, "02/28/2100, 23:59"),
            (68_459_040, "03/01/2100, 00:00"),
        ] {
            assert_eq!(SystemTime::utc(minutes).label(), expected);
        }
    }

    #[test]
    fn full_minute_range() {
        for (minutes, expected) in [
            (0, "01/01/1970, 00:00"),
            (1, "01/01/1970, 00:01"),
            (u32::MAX, "02/16/10136, 04:15"),
        ] {
            assert_eq!(SystemTime::utc(minutes).label(), expected);
            #[cfg(not(windows))]
            assert_eq!(format(minutes), expected);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_converts_winter_and_summer() {
        for minutes in [29_526_746, 29_673_653] {
            let local = local_time(&SystemTime::utc(minutes)).unwrap();
            assert_eq!(format(minutes), local.label());
        }
    }
}
