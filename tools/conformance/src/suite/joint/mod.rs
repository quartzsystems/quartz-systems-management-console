// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! The joint gate, run by name: the console's release-signed test image
//! and a real QS/VS host (its test image at the pin, installed from its
//! own ISO, `QSMC_QSVS_ISO`) side by side under QEMU, the harness in a
//! browser's place over HTTPS. No simulator anywhere in it. `joint-host`
//! takes steps 1 to 8 in order on one console and one host, step 10
//! after each; `joint-standalone` is step 9 on a console of its own.
//!
//! 1. The console installed from its ISO and the host from its own; the
//!    host's pairing password made; the host added and Connected; its
//!    capabilities on the Capabilities tab.
//! 2. A switch with an uplink and a mirrored pool with a hot spare.
//! 3. QS/400's installation image uploaded to the media library, whole.
//! 4. A partition made by the wizard, activated from D, QS/400 installed
//!    through the terminal window with the harness typing
//!    (`QSMC_JOINT_QS400_ISO`, built without a response file), its codes
//!    on the partition's row as they happen, to Sign On.
//! 5. The partition's life: [`life`].
//! 6. A pool's disk pulled, its Serviceable event, the repair, the event
//!    closed.
//! 7. Updates: the host's (`QSMC_QSVS_UPDATE`) rolled back then confirmed,
//!    the console's rolled back then confirmed.
//! 8. A plan captured, the partition and its switch deleted, the plan
//!    deployed back, the partition activated on its kept disk.
//! 9. A standalone QS/400 (`QSMC_QS400_IMAGE`) paired; its console and
//!    control panel used; its Status tab read.
//! 10. [`health`]: no service of either product restarted, no problem a
//!     step did not cause, both products' dumps free of secrets.
//!
//! What waits on QS/VS (a device released with its group: the hello's
//! bit 29) is said in the report, not skipped silently.

#![allow(
    clippy::many_single_char_names,
    reason = "a gate's browser, console and page are `b`, `c` and `t` throughout"
)]

mod health;
mod host;
mod life;
mod resources;
mod service;
mod standalone;

use std::time::Instant;

use host::Host;

use super::base::{Run, SuiteFn};
use super::web::Console;

/// The suites, run by name.
pub const NAMED: &[(&str, SuiteFn)] = &[
    ("joint-host", gate),
    ("joint-standalone", standalone::standalone),
];

/// QS/VS's test image's installation ISO, signed with a release-style key.
pub const QSVS_ISO: &str = "QSMC_QSVS_ISO";
/// QS/VS's update image one level on, signed by the same key.
pub const QSVS_UPDATE: &str = "QSMC_QSVS_UPDATE";
/// QS/400's installation ISO without a response file: it asks.
pub const QS400_ISO: &str = "QSMC_JOINT_QS400_ISO";

/// How the gate's images are built: `docs/QUALIFICATION.md`.
pub const HOW: &str = "build the console's test image with QSMC_SIGNING_KEY, QS/VS's test image, \
                       ISO and update at its pin and QS/400's ISO at the commit QS/VS pins, as \
                       docs/QUALIFICATION.md says, then name them";

/// What waits on QS/VS: its hello does not say bit 29.
pub const WAITS: &str = "a device released with its group waits on QS/VS: its hello at the pin \
                         leaves bit 29 out";

/// The console and the host the steps share.
pub struct Gate<'r, 'a> {
    /// The suite's run.
    pub run: &'r Run<'a>,
    /// The console and its browser.
    pub c: Console<'a>,
    /// The host.
    pub host: Host<'a>,
    /// The host's name at the console.
    pub name: String,
    /// Step 10's readings.
    pub health: health::Health,
    /// What no dump may hold.
    pub secrets: Vec<String>,
    /// The partition, once made: its ID.
    pub part: String,
}

impl Gate<'_, '_> {
    /// A path of the host's Virtual resources.
    pub fn v(&self, p: &str) -> String {
        format!("/qsmc/server/{}/virtual/{p}", self.name)
    }

    /// The partition under test.
    pub(crate) fn p(&self) -> crate::suite::mgmt::host_pages::Part {
        crate::suite::mgmt::host_pages::Part {
            host: self.name.clone(),
            id: self.part.clone(),
        }
    }
}

/// One step: what it showed.
type Step = for<'r, 'a> fn(&mut Gate<'r, 'a>) -> Result<String, String>;

/// Steps 2 to 8, each with whether it may open problems.
const STEPS: [(u8, &str, bool, Step); 7] = [
    (2, "a switch and a mirrored pool", false, resources::two),
    (3, "the upload", false, resources::three),
    (4, "QS/400 installed in the window", false, life::four),
    (5, "the partition's life", true, life::five),
    (6, "a pool's disk pulled and repaired", true, service::six),
    (7, "updates", true, service::seven),
    (8, "a plan deployed back", false, service::eight),
];

/// `joint-host`: steps 1 to 8, step 10 after each and at the end.
pub fn gate(run: &Run<'_>) -> Result<String, String> {
    let t0 = Instant::now();
    let (mut g, one) = resources::one(run)?;
    let mut said = vec![format!("1. {one}")];
    let mut failed = None;
    for (n, what, opens, step) in STEPS {
        let r = step(&mut g).and_then(|s| {
            g.health
                .after(&format!("step {n}"), &mut g.c, &mut g.host, opens)
                .map(|()| s)
        });
        match r {
            Ok(s) => said.push(format!("{n}. {s}")),
            Err(e) => {
                let kept = g.host.keep_logs(&run.file("host-logs"));
                failed = Some(format!(
                    "step {n} ({what}): {e} (the host's logs: {} files under host-logs)",
                    kept.len()
                ));
                break;
            }
        }
    }
    let ten = if failed.is_none() {
        health::dumps_clean(run, &mut g.c.browser, Some(&g.name), &g.secrets).map(|d| {
            let caused: Vec<String> = g
                .health
                .caused
                .iter()
                .map(|(s, n)| format!("{s} {n:?}"))
                .collect();
            let known: Vec<String> = g
                .health
                .known
                .iter()
                .map(|(s, n, q)| format!("problem {n} after {s}: {q}"))
                .collect();
            format!(
                "10. no service of either product restarted from one IPL to the next the gate \
                 made; the problems opened were the steps' own ({}){}; dumps free of every \
                 password, key and hash: {d}",
                caused.join(", "),
                if known.is_empty() {
                    String::new()
                } else {
                    format!(
                        ", but for faults written as open questions: {}",
                        known.join("; ")
                    )
                }
            )
        })
    } else {
        Ok(String::new())
    };
    g.c.guest.kill();
    g.host.kill();
    if let Some(e) = failed {
        return Err(format!("{e}\nbefore it:\n{}", said.join("\n")));
    }
    said.push(ten.map_err(|e| format!("step 10: {e}\nbefore it:\n{}", said.join("\n")))?);
    said.push(format!("Waits: {WAITS}."));
    Ok(format!(
        "{} min:\n{}",
        t0.elapsed().as_secs() / 60,
        said.join("\n")
    ))
}
