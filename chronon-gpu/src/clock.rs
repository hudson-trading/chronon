//! The shim stamps records with CLOCK_MONOTONIC; profiles run on epoch
//! microseconds.

/// Maps CLOCK_MONOTONIC nanoseconds (what the shim stamps records with) onto
/// the profile's epoch microsecond timeline. Both readings are taken at the
/// same instant when the capture starts.
#[derive(Debug, Clone, Copy)]
pub struct ClockAnchor {
    pub monotonic_ns: u64,
    pub epoch_us: u64,
}

impl ClockAnchor {
    /// Reads both clocks now.
    ///
    /// # Errors
    /// Returns the OS error if `clock_gettime` fails or the wall clock is
    /// before the Unix epoch.
    pub fn now() -> std::io::Result<Self> {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: timespec is a plain C struct and the pointer is valid for
        // the duration of the call.
        let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?;
        let monotonic_ns = u64::try_from(ts.tv_sec)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            .saturating_add(u64::try_from(ts.tv_nsec).unwrap_or(0));
        Ok(Self {
            monotonic_ns,
            epoch_us: u64::try_from(epoch.as_micros()).unwrap_or(u64::MAX),
        })
    }

    #[must_use]
    pub fn to_epoch_us(self, monotonic_ns: u64) -> u64 {
        let delta_ns = i128::from(monotonic_ns) - i128::from(self.monotonic_ns);
        let delta_us = delta_ns.div_euclid(1_000);
        u64::try_from(i128::from(self.epoch_us) + delta_us).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_converts_both_directions() {
        let anchor = ClockAnchor {
            monotonic_ns: 5_000_000,
            epoch_us: 1_000,
        };
        assert_eq!(anchor.to_epoch_us(5_000_000), 1_000);
        assert_eq!(anchor.to_epoch_us(5_002_500), 1_002);
        assert_eq!(anchor.to_epoch_us(4_999_000), 999);
        assert_eq!(anchor.to_epoch_us(0), 0);
    }
}
