// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Steps 6 to 8: a pool's disk pulled and the host's repair; the host's
//! update rolled back and confirmed, then the console's; a plan of the
//! host captured, what it holds deleted and deployed back.

use std::time::{Duration, Instant};

use super::life::PART;
use super::resources::{POOL, SWITCH};
use super::{Gate, HOW, QSVS_UPDATE};
use crate::streams::keys::test_key;
use crate::streams::server::{Release, Server};
use crate::suite::mgmt::host::{env, shown};
use crate::suite::mgmt::host_pages::{IPL, confirmed};
use crate::suite::mgmt::{connected, page, until};
use crate::suite::parts::{expect, post_form, post_on};
use crate::suite::plans::{create, deploy, ended, read};
use crate::suite::serv::console::{file_name, images, install_console, installed_level};
use crate::suite::serv::{
    CONSOLE_ROW, CUM, check, download, point, qsmc_here, qsmc_next, qsmc_release, row, server_url,
};
use crate::suite::web::{ADMIN, PASSWORD, message_of, shows, signed_on};

/// The release QS/VS's test image is at the pin, and its update's.
const QSVS_HERE: &str = "V1R0M1";
const QSVS_NEXT: &str = "V1R0M2";

/// The host's serial log holds `code` by `within`.
fn at_host(g: &mut Gate<'_, '_>, code: &str, within: Duration) -> Result<(), String> {
    g.host
        .guest()?
        .seen(&format!("REF {code}"), Instant::now() + within)
}

/// Step 6: a unit of the mirrored pool pulled while the host runs; the
/// host's event at the console with its code and location; the hot
/// spare taken and rebuilt to; the event noted and closed.
pub fn six(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let name = g.name.clone();
    let events = format!("/qsmc/events?s=All&ms={name}&rows=100");
    let before = super::health::problems(&page(&mut g.c.browser, &events)?);
    // hd0 is the load source; hd1 and hd2 the pool's units; hd3 its spare.
    g.host.monitor("drive_del hd2")?;
    // A write through the pool makes the set see it.
    let create = g.v("storage/create");
    let _ = post_form(
        &mut g.c.browser,
        &create,
        ("ok", "OK"),
        &[("n", "JPULL"), ("s", "1"), ("p", POOL), ("t", "thick")],
    );
    at_host(g, "A2007020", Duration::from_mins(10))?;
    let b = &mut g.c.browser;
    let mut n = 0;
    until(
        "the host's event for the unit",
        Duration::from_mins(5),
        || {
            n = super::health::problems(&page(b, &events)?)
                .into_iter()
                .find(|x| !before.contains(x))
                .unwrap_or(0);
            Ok(n > 0)
        },
    )?;
    let detail = crate::suite::parts::plain(&page(b, &format!("/qsmc/event/{n}"))?);
    if !detail.contains("A2007020") || !detail.contains("Location") {
        return Err(format!(
            "event {n} lacks the host's code or a location: {detail}"
        ));
    }
    at_host(g, "C2007040", Duration::from_mins(10))?;
    at_host(g, "C2007035", Duration::from_mins(30))?;
    let b = &mut g.c.browser;
    let history = format!("/qsmc/refcodes?ms={name}");
    until(
        "the rebuild in the host's history",
        Duration::from_mins(2),
        || Ok(page(b, &history)?.contains("C2007035")),
    )?;
    let text = "Unit replaced by the hot spare; the joint gate";
    let r = post_form(
        b,
        &format!("/qsmc/event/{n}/note"),
        ("ok", "OK"),
        &[("text", text)],
    )?;
    expect(b, &r, qmcmsg::EVENT_NOTED.id)?;
    let path = format!("/qsmc/confirm/event-close?n={n}");
    let html = page(b, &path)?;
    let r = post_on(b, &html, &path, ("ok", "OK"), &[])?;
    expect(b, &r, qmcmsg::EVENT_CLOSED.id)?;
    until(
        "the event closed at the host",
        Duration::from_secs(90),
        || {
            let t = page(b, &format!("/qsmc/events?s=Closed&ms={name}&rows=100"))?;
            Ok(t.contains(&format!("/qsmc/event/{n}\"")))
        },
    )?;
    Ok(format!(
        "a unit of {POOL} pulled while the host ran (QEMU's drive_del): A2007020 at the host and \
         as event {n} at the console with its location; the hot spare taken (C2007040) and \
         rebuilt to (C2007035, in the host's history at the console); a note from the console \
         and the event closed at the host"
    ))
}

/// The `qsvs` stream's release of the image at `path`.
fn qsvs(path: &std::path::Path) -> Result<Release, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file = file_name(path);
    let build = file
        .rsplit("-update-")
        .next()
        .unwrap_or("")
        .trim_end_matches(".upd")
        .to_string();
    Ok(Release {
        release: QSVS_NEXT.into(),
        build,
        updates_from: QSVS_HERE.into(),
        update: (file, bytes),
        released: "2026-12-16".into(),
        notes: (
            format!("QSVS-{QSVS_NEXT}-notes.txt"),
            format!("QS/VS {QSVS_NEXT}\n\nThe joint gate's update.\n"),
        ),
    })
}

/// Install the host's update from its confirmation, its partition given
/// 120 s, starting it again on each restart (`hooks` on the first): the
/// progress page once it says `done`.
fn host_install(g: &mut Gate<'_, '_>, hooks: &[&str], done: &str) -> Result<String, String> {
    let name = g.name.clone();
    let path = format!("/qsmc/confirm/update-install?t={name}");
    let b = &mut g.c.browser;
    let html = page(b, &path)?;
    let set: &[(&str, &str)] = if html.contains("name=\"timeout\"") {
        &[("timeout", "120")]
    } else {
        &[]
    };
    let r = post_on(b, &html, &path, ("ok", "OK"), set)?;
    expect(b, &r, qmcmsg::INSTALL_BEGUN.id)?;
    let progress = format!("/qsmc/updates/code/{name}/progress");
    let end = Instant::now() + Duration::from_mins(60);
    let mut restarts = 0;
    loop {
        if g.host.ended() {
            let on: &[&str] = if restarts == 0 { hooks } else { &[] };
            restarts += 1;
            g.host.boot(g.run, on)?;
        }
        let last = page(&mut g.c.browser, &progress).unwrap_or_default();
        if last.contains(done) && g.host.guest.is_some() {
            g.health.host_ipl(&mut g.host)?;
            return Ok(last);
        }
        if last.contains("<td class=\"error\">") && !done.contains("rolled back") {
            return Err(format!("the host's install: {}", message_of(&last)));
        }
        if Instant::now() > end {
            return Err(format!(
                "the progress page did not say `{done}` in 60 min: {}",
                crate::suite::parts::plain(&last)
            ));
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// The console's own install of what it downloaded, its QEMU started
/// again after each restart: the trial's boot with `oem`.
fn console_install(g: &mut Gate<'_, '_>, oem: Vec<String>) -> Result<(), String> {
    install_console(&mut g.c.browser)?;
    g.c.guest
        .wait_exit(Instant::now() + Duration::from_mins(10))?;
    let mut m = g.c.machine.clone();
    if !oem.is_empty() {
        m.oem = oem;
        let mut trial = g.run.boot(&m)?;
        // Its web server never answers: the trial ends by itself.
        trial.wait_exit(Instant::now() + Duration::from_mins(10))?;
        drop(trial);
        m.oem.clear();
    }
    g.c = crate::suite::web::boot(g.run, m)?;
    signed_on(&mut g.c.browser, ADMIN, PASSWORD)?;
    g.health.console_ipl(&mut g.c)?;
    let name = g.name.clone();
    let b = &mut g.c.browser;
    until("the host Connected again", Duration::from_mins(3), || {
        Ok(connected(&page(b, "/qsmc/connectivity")?, &name))
    })
}

/// Step 7: the host's update from the stream, rolled back by a trial
/// that cannot confirm, then confirmed; the console's, rolled back by
/// an image whose web server cannot start, then confirmed; the host
/// Connected again after each.
pub fn seven(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let update = env(QSVS_UPDATE, HOW)?;
    let (next, broken) = images(g.run).map(|(n, b)| (n.clone(), b.clone()))?;
    let streams = Server::start("127.0.0.1:0");
    let qsvs = qsvs(&update)?;
    let file = qsvs.update.0.clone();
    streams.publish("qsvs", 2, std::slice::from_ref(&qsvs), &test_key("qsvs"));
    streams.publish("qsmc", 2, &[qsmc_release(&broken)?], &test_key("qsmc"));
    streams.publish_catalog(2, "V1R2M0", CUM, &test_key("qs400"));
    let name = g.name.clone();
    let b = &mut g.c.browser;
    point(b, &server_url(&streams))?;
    let t = check(b)?;
    if !shows(&t, qmcmsg::CHECKED.id) {
        return Err(format!("Check now: {}", message_of(&t)));
    }
    download(b, &name, "qsvs", &file)?;
    let mut said = Vec::new();
    // The trial that cannot confirm: back on the old slot.
    let t = host_install(g, &["fail-trial", "short-trial"], "rolled back")?;
    if !t.contains("Save system plan") {
        return Err("the host's progress does not save its plan first".into());
    }
    let b = &mut g.c.browser;
    let code = page(b, "/qsmc/updates/code")?;
    if !row(&code, &name).contains(QSVS_HERE) {
        return Err(format!(
            "after the roll back the host's row is `{}`",
            crate::suite::parts::plain(row(&code, &name))
        ));
    }
    said.push(format!(
        "{QSVS_NEXT} from the qsvs stream, downloaded, its plan saved first, installed on a trial \
         that could not confirm (QS/VS's fail-trial): rolled back, {QSVS_HERE} still"
    ));
    // Then one that confirms.
    host_install(g, &[], "confirmed")?;
    let b = &mut g.c.browser;
    until("the new level shown", Duration::from_mins(3), || {
        let code = page(b, "/qsmc/updates/code")?;
        Ok(row(&code, &name).contains(QSVS_NEXT)
            && connected(&page(b, "/qsmc/connectivity")?, &name))
    })?;
    said.push(format!(
        "then installed again and confirmed: {QSVS_NEXT} on Code updates, Connected"
    ));
    // The console's: one whose web server cannot start, then the next.
    download(b, CONSOLE_ROW, "qsmc", &file_name(&broken))?;
    console_install(g, vec![qsmchook::oem_string(qsmchook::SHORT_TRIAL)])?;
    if installed_level(&mut g.c.browser)? != qsmc_here() {
        return Err(format!(
            "after its roll back the console does not run {}",
            qsmc_here()
        ));
    }
    said.push(format!(
        "the console's {} whose web server cannot start: on trial, back on {}, the host Connected",
        qsmc_next(),
        qsmc_here()
    ));
    streams.publish("qsmc", 3, &[qsmc_release(&next)?], &test_key("qsmc"));
    let b = &mut g.c.browser;
    check(b)?;
    download(b, CONSOLE_ROW, "qsmc", &file_name(&next))?;
    console_install(g, Vec::new())?;
    if installed_level(&mut g.c.browser)? != qsmc_next() {
        return Err(format!("the console does not run {}", qsmc_next()));
    }
    said.push(format!(
        "then {} confirmed, the host Connected again",
        qsmc_next()
    ));
    Ok(said.join("; "))
}

/// Step 8: a plan of the host captured; the partition (its disk kept)
/// and its switch deleted; the plan deployed back; the partition
/// activated on its kept disk to Sign On.
pub fn eight(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let p = g.p();
    let name = g.name.clone();
    let b = &mut g.c.browser;
    let plan = create(b, &name)?;
    let held = read(b, &plan)?;
    let ids: Vec<u32> = held
        .partitions
        .iter()
        .filter(|q| q.name == PART)
        .map(|q| q.id)
        .collect();
    if ids.is_empty() {
        return Err(format!("plan {plan} does not hold {PART}"));
    }
    if p.state(b)? != "Not activated" {
        confirmed(b, &p.at("shutdown"), &[("how", "imm")], "QMC3102")?;
        p.reaches(b, "Not activated", Duration::from_mins(5))?;
    }
    // Each a confirmation page itself: OK there, its disk kept.
    for (to, id) in [
        (
            format!("/qsmc/confirm/partition-delete?ms={name}&p={}", p.id),
            qmcmsg::PARTITION_DELETED.id,
        ),
        (
            format!("/qsmc/confirm/switch-delete?ms={name}&n={SWITCH}"),
            qmcmsg::SWITCH_DELETED.id,
        ),
    ] {
        let html = page(b, &to)?;
        let r = post_on(b, &html, &to, ("ok", "OK"), &[])?;
        expect(b, &r, id)?;
    }
    let eth = format!("/qsmc/server/{name}/virtual/ethernet");
    until(
        "the partition and switch gone",
        Duration::from_mins(2),
        || {
            let l = page(b, &format!("/qsmc/partitions?ms={name}"))?;
            Ok(!l.contains(&format!(">{PART}<")) && !page(b, &eth)?.contains(SWITCH))
        },
    )?;
    deploy(b, &plan, &name, &ids, true)?;
    let (id, steps) = ended(b, &plan, &name, Duration::from_mins(30))?;
    if id != qmcmsg::DEPLOYED.id {
        let failed: Vec<String> = steps
            .iter()
            .filter(|r| r.get(1).is_some_and(|s| s == "Failed"))
            .map(|r| r.join(" | "))
            .collect();
        return Err(format!("the deployment ended {id}: {}", failed.join("; ")));
    }
    let listing = page(b, &format!("/qsmc/partitions?ms={name}"))?;
    let made = row(&listing, &format!(">{PART}<"))
        .split(&format!("/qsmc/partition/{name}/"))
        .nth(1)
        .and_then(|s| s.split('/').next())
        .ok_or("the deployed partition is not listed")?
        .to_string();
    g.part.clone_from(&made);
    let window = format!("/qsmc/terminal/{name}/{made}");
    let b = &mut g.c.browser;
    let mut last = String::new();
    until("Sign On from its kept disk", IPL, || {
        last = shown(b, &window).unwrap_or_default();
        if !last.contains("Sign On") {
            std::thread::sleep(Duration::from_secs(5));
        }
        Ok(last.contains("Sign On"))
    })
    .map_err(|e| format!("{e}:\n{last}"))?;
    Ok(format!(
        "plan {plan} captured from {name}; {PART} deleted with its disk kept, {SWITCH} deleted; \
         deployed back in {} steps ({id}); {PART} (ID {made}) activated on its kept disk to Sign On",
        steps.len()
    ))
}
