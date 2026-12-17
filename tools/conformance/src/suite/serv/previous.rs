// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! `serv-previous`, run by name: a console installed from the previous
//! release's test ISO (`QSMC_PREVIOUS_ISO`, V1R1M2, signed by this test
//! image's key) takes this release's update from the `qsmc` stream. Its
//! first trial is kept from confirming (`refuse-confirm`, `short-trial`):
//! the console comes back on the previous release with every state
//! folder as it was, put back by that release's own code from the copies
//! this one made. The second confirms, and the users, the managed
//! systems and the plans come across.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::console::{differ, file_name, install_console};
use super::{CONSOLE_ROW, download, point, publish, qsmc_here, row, server_url};
use crate::qemu::session::Session;
use crate::streams::server::{Release, Server};
use crate::suite::base::{Run, channel};
use crate::suite::install::{self, INSTALL_WITHIN, INSTALLER_ENDED, Media};
use crate::suite::mgmt::host::env;
use crate::suite::mgmt::{Fleet, keep, page, until};
use crate::suite::parts::user;
use crate::suite::web::{ADMIN, PASSWORD, boot, message_of, shows, signed_on};
use crate::web::{Browser, free_port};

/// The previous release's test ISO.
pub const PREVIOUS_ISO: &str = "QSMC_PREVIOUS_ISO";
/// Its release.
const PREVIOUS: &str = "V1R1M2";
/// Every folder of the console's state, the plans' too.
const FOLDERS: [&str; 5] = [
    "/data/state",
    "/data/mgmt",
    "/data/web",
    "/data/fetch",
    "/data/plans",
];

/// Each file of the console's state: its length and sum.
fn sums(guest: &mut Session) -> Result<BTreeMap<String, (u64, u64)>, String> {
    let ch = channel(guest)?;
    let mut out = BTreeMap::new();
    for dir in FOLDERS {
        for name in ch.ls(dir).unwrap_or_default() {
            let path = format!("{dir}/{name}");
            if let Ok(s) = ch.sum(&path) {
                out.insert(path, s);
            }
        }
    }
    Ok(out)
}

/// The release the console's row of Code updates says it runs.
fn runs(b: &mut Browser, level: &str) -> Result<bool, String> {
    let t = page(b, "/qsmc/updates/code")?;
    Ok(row(&t, CONSOLE_ROW).contains(&format!("{level} build")))
}

/// `serv-previous`.
#[allow(clippy::too_many_lines, reason = "an install, a roll back, an update")]
pub fn previous(run: &Run<'_>) -> Result<String, String> {
    let iso = env(
        PREVIOUS_ISO,
        "build the previous release's test image (tag v1.1.2) with this test image's signing key \
         and name its ISO",
    )?;
    let update = run
        .image
        .update
        .clone()
        .ok_or("the test image has no update image (`--test-image all`)")?;
    // The previous release, installed from its own ISO.
    let disks = install::blank_disks(run, "previous", 1, install::DISK_BYTES)?;
    let serials: Vec<&str> = disks.iter().map(|d| d.serial.as_str()).collect();
    let seed = install::answers(&serials, &format!("name = \"{}\"", install::HOST), "")?;
    let mut m = install::installing(run, &disks, Media::Cdrom)?;
    m.cdrom = Some(iso);
    install::with_seed(run, &mut m, &seed)?;
    let mut g = run.boot(&m)?;
    let deadline = Instant::now() + INSTALL_WITHIN;
    g.seen(INSTALLER_ENDED, deadline)?;
    g.wait_exit(deadline)?;
    install::keep_vars(run, &m)?;
    drop(g);
    let mut machine = install::installed_machine(run, &disks);
    machine.forwards = vec![(free_port()?, 443), (free_port()?, 80)];
    let mut c = boot(run, machine.clone())?;
    let b = &mut c.browser;
    signed_on(b, ADMIN, PASSWORD)?;
    if !runs(b, PREVIOUS)? {
        return Err(format!(
            "the console installed from the ISO is not {PREVIOUS}"
        ));
    }
    // State in every folder: a user, two managed systems, a plan.
    let fleet = Fleet::start(vec![sim::fixture::qshqvs1(), sim::fixture::qshq400()])?;
    user(b, "witness", "Operator", "Observe-pass-42")?;
    keep(b, &fleet, 0)?;
    keep(b, &fleet, 1)?;
    let plan = crate::suite::plans::create(b, super::VS)?;
    // This release on the stream.
    let bytes = std::fs::read(&update).map_err(|e| format!("{}: {e}", update.display()))?;
    let file = file_name(&update);
    let here = qsmc_here();
    let streams = Server::start("127.0.0.1:0");
    publish(
        &streams,
        2,
        &[Release {
            release: here.clone(),
            build: "this".into(),
            updates_from: PREVIOUS.into(),
            update: (file.clone(), bytes),
            released: "2026-12-16".into(),
            notes: (
                format!("QSMC-{here}-notes.txt"),
                format!("QS/MC {here}\n\nThis release, from {PREVIOUS}.\n"),
            ),
        }],
    );
    point(b, &server_url(&streams))?;
    let t = super::check(b)?;
    if !shows(&t, qmcmsg::CHECKED.id) {
        return Err(format!("Check now: {}", message_of(&t)));
    }
    download(b, CONSOLE_ROW, "qsmc", &file)?;
    let before = sums(&mut c.guest)?;
    // Kept from confirming: back on the previous release.
    install_console(&mut c.browser)?;
    c.guest
        .wait_exit(Instant::now() + Duration::from_mins(10))?;
    drop(c);
    let mut trial = machine.clone();
    trial.oem = vec![
        qsmchook::oem_string(qsmchook::REFUSE_CONFIRM),
        qsmchook::oem_string(qsmchook::SHORT_TRIAL),
    ];
    let mut g = run.boot(&trial)?;
    g.expect(
        "IPL slot B (qsmc.slot=B)",
        Instant::now() + Duration::from_mins(5),
    )?;
    g.seen(
        &refcode::UPDATE_STATE_KEPT.tag(),
        Instant::now() + Duration::from_mins(2),
    )?;
    g.wait_exit(Instant::now() + Duration::from_mins(10))?;
    drop(g);
    let mut c = boot(run, machine.clone())?;
    if !c.guest.said("IPL slot A (qsmc.slot=A)") {
        return Err(format!(
            "the console did not come back on slot A, {PREVIOUS}'s"
        ));
    }
    c.guest.seen(
        &refcode::UPDATE_STATE_RESTORED.tag(),
        Instant::now() + Duration::from_secs(10),
    )?;
    // Before a sign-on, which writes its time.
    let after = sums(&mut c.guest)?;
    let changed = differ(&before, &after);
    if !changed.is_empty() {
        return Err(format!(
            "after the roll back the state differs: {changed:?}"
        ));
    }
    signed_on(&mut c.browser, ADMIN, PASSWORD)?;
    if !runs(&mut c.browser, PREVIOUS)? {
        return Err(format!(
            "after the roll back the console does not run {PREVIOUS}"
        ));
    }
    let folders = before.len();
    // Then for good.
    let ch = channel(&mut c.guest)?;
    let users = ch.text("/data/state/webusers.toml")?;
    let systems = ch.text("/data/mgmt/systems.toml")?;
    install_console(&mut c.browser)?;
    c.guest
        .wait_exit(Instant::now() + Duration::from_mins(10))?;
    drop(c);
    let mut c = boot(run, machine)?;
    signed_on(&mut c.browser, ADMIN, PASSWORD)?;
    let b = &mut c.browser;
    until(&format!("{here} confirmed"), Duration::from_mins(3), || {
        runs(b, &here)
    })?;
    let ch = channel(&mut c.guest)?;
    let ids = |t: &str| -> Vec<String> {
        t.lines()
            .filter(|l| l.starts_with("id = ") || l.starts_with("name = "))
            .map(str::to_string)
            .collect()
    };
    if ids(&ch.text("/data/state/webusers.toml")?) != ids(&users)
        || ids(&ch.text("/data/mgmt/systems.toml")?) != ids(&systems)
    {
        return Err("the users or the managed systems changed across the update".into());
    }
    let b = &mut c.browser;
    if !page(b, "/qsmc/plans")?.contains(&plan) {
        return Err(format!("plan {plan} did not come across"));
    }
    until("both systems connected", Duration::from_mins(2), || {
        let t = page(b, "/qsmc/connectivity")?;
        Ok(row(&t, super::VS).contains(">Connected<")
            && row(&t, super::STANDALONE).contains(">Connected<"))
    })?;
    let mut w = b.fresh();
    signed_on(&mut w, "witness", "Observe-pass-42")?;
    c.guest.kill();
    Ok(format!(
        "a console installed from {PREVIOUS}'s ISO with a user, two managed systems and plan \
         {plan}; {here} from the qsmc stream, its trial kept from confirming: back on slot A, \
         {PREVIOUS}, its {folders} files in /data/state, mgmt, web, fetch and plans as they were \
         (state, mgmt, web and fetch put back by {PREVIOUS}'s own code from this release's \
         copies); then {here} \
         confirmed, the users, systems and plan across, both systems Connected, the witness \
         signed on"
    ))
}
