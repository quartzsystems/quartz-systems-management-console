// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Option 8's removable volume, mounted by PID 1 for the local console,
//! which Landlock keeps from mounting (`docs/SECURITY.md`). The console
//! notes [`NOTE_MOUNT`] with `<n> <device> read|write`; PID 1 mounts it
//! by `base/panels`' rules at [`AT`] and says how in the fact
//! [`crate::fact::VOLUME`]: `<n> busy`, `<n> at <path>` or `<n> no
//! <why>`. [`NOTE_RELEASE`] has it written out and unmounted.

/// The note that asks for a volume.
pub const NOTE_MOUNT: &str = "volume.mount";

/// The note that releases it.
pub const NOTE_RELEASE: &str = "volume.release";

/// Where a volume is mounted.
pub const AT: &str = "/run/qsmccons/volume";

/// A request's value: `<n> <device> read|write`.
#[must_use]
pub fn request(n: u32, device: &str, write: bool) -> String {
    format!("{n} {device} {}", if write { "write" } else { "read" })
}

/// A request's value read: its number, device and whether to write.
#[must_use]
pub fn parse_request(value: &str) -> Option<(u32, String, bool)> {
    let mut it = value.split(' ');
    let n = it.next()?.parse().ok()?;
    let device = it.next()?.to_string();
    let write = match it.next()? {
        "write" => true,
        "read" => false,
        _ => return None,
    };
    it.next().is_none().then_some((n, device, write))
}

/// The fact while request `n` is under way.
#[must_use]
pub fn busy(n: u32) -> String {
    format!("{n} busy")
}

/// The fact once request `n` is done.
#[must_use]
pub fn outcome(n: u32, done: &Result<std::path::PathBuf, String>) -> String {
    match done {
        Ok(at) => format!("{n} at {}", at.display()),
        Err(why) => format!("{n} no {why}"),
    }
}

/// Request `n`'s outcome read from the fact; `None` while it is under
/// way or the fact is another request's.
#[must_use]
pub fn read_outcome(fact: &str, n: u32) -> Option<Result<std::path::PathBuf, String>> {
    let (num, rest) = fact.split_once(' ')?;
    if num.parse::<u32>().ok()? != n {
        return None;
    }
    if let Some(at) = rest.strip_prefix("at ") {
        Some(Ok(at.into()))
    } else {
        rest.strip_prefix("no ").map(|why| Err(why.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_and_its_outcome_go_both_ways() {
        let r = request(7, "sdb1", true);
        assert_eq!(parse_request(&r), Some((7, "sdb1".into(), true)));
        assert_eq!(
            parse_request("7 sdb1 read"),
            Some((7, "sdb1".into(), false))
        );
        for bad in [
            "",
            "7",
            "7 sdb1",
            "x sdb1 read",
            "7 sdb1 both",
            "7 sdb1 read more",
        ] {
            assert_eq!(parse_request(bad), None, "{bad}");
        }
        assert_eq!(read_outcome(&busy(7), 7), None);
        let at = outcome(7, &Ok(AT.into()));
        assert_eq!(read_outcome(&at, 7), Some(Ok(AT.into())));
        assert_eq!(read_outcome(&at, 8), None);
        let no = outcome(8, &Err("sda is a load-source disk of this console.".into()));
        assert_eq!(
            read_outcome(&no, 8),
            Some(Err("sda is a load-source disk of this console.".into()))
        );
        assert_eq!(read_outcome("", 1), None);
    }
}
