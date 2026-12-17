// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Step 9, `joint-standalone`: a standalone QS/400 started as QS/VS's
//! harness documents (its own machine, its `*QSI` listener forwarded),
//! paired from the Add page; QSECOFR signed on in its console's window;
//! its control panel's list and a function refused; its Status tab read
//! as its own Work with System Status counts. Step 10 for it: none of
//! the console's services started again, no problem opened, the
//! console's dump free of secrets.

use std::time::Duration;

use qsi::host::model::SYSTEM_ID;

use super::health::{dumps_clean, problems, restarted, services};
use crate::suite::base::{Run, channel};
use crate::suite::mgmt::host::signed_on_with;
use crate::suite::mgmt::page;
use crate::suite::mgmt::standalone::{options, paired, screen_of};
use crate::suite::web::{PASSWORD, follow, message_of, shows, submit};

/// QSECOFR's password in QS/400's image, and the one it ships with.
const SECOFR: [&str; 2] = ["Quartz2026", "QSECOFR"];

/// A row's value on the Status tab.
fn value(html: &str, label: &str) -> String {
    html.split(&format!("<th>{label}</th>"))
        .nth(1)
        .and_then(|s| s.split("</td>").next())
        .map(|s| s.rsplit('>').next().unwrap_or("").trim().to_string())
        .unwrap_or_default()
}

/// `joint-standalone`.
pub fn standalone(run: &Run<'_>) -> Result<String, String> {
    let (mut sys, mut c, name) = paired(run, "joint-standalone")?;
    let first = services(&channel(&mut c.guest)?.status()?);
    let b = &mut c.browser;
    let had = problems(&page(b, "/qsmc/events?s=All&rows=100")?);
    // Its console in the window: signed on.
    let window = format!("/qsmc/terminal/{name}/{SYSTEM_ID}");
    page(b, &window)?;
    screen_of(b, &window, "Sign On", Duration::from_mins(3))?;
    let after = signed_on_with(b, &window, &SECOFR)?;
    if !after.contains("===>") {
        return Err("no command line after the sign-on in the window".into());
    }
    // Its control panel: the system's list, 21 refused at a normal keylock.
    let panel = format!("/qsmc/partition/{name}/{SYSTEM_ID}/panel");
    let listed = options(&page(b, &panel)?);
    if listed.is_empty() {
        return Err("the control panel lists no function".into());
    }
    let r = submit(
        b,
        &panel,
        &[
            ("func", "21 - Start dedicated service tools"),
            ("select", "Select"),
        ],
    )?;
    let mut t = follow(b, &r)?;
    if let Some(to) = r
        .header("location")
        .filter(|l| l.starts_with("/qsmc/confirm/panel"))
    {
        let to = to.to_string();
        let a = submit(
            b,
            &to,
            &[
                ("ms", &name),
                ("p", &SYSTEM_ID.to_string()),
                ("f", "21"),
                ("ok", "OK"),
            ],
        )?;
        t = follow(b, &a)?;
    }
    let t = t.text();
    if !shows(&t, "QMC5010") {
        return Err(format!("21 at a normal keylock: {}", message_of(&t)));
    }
    // Its Status tab, with QSECOFR signed on.
    let status = page(b, &format!("/qsmc/server/{name}/status"))?;
    let jobs = value(&status, "Jobs in system");
    let users = value(&status, "Signed-on users");
    let asp = value(&status, "System ASP used");
    if jobs.parse::<u64>().unwrap_or(0) == 0 || users.parse::<u64>().unwrap_or(0) == 0 {
        return Err(format!(
            "the Status tab: {}",
            crate::suite::parts::plain(&status)
        ));
    }
    // Step 10 for it.
    let now = services(&channel(&mut c.guest)?.status()?);
    let again = restarted(&first, &now);
    if !again.is_empty() {
        return Err(format!("the console's {} started again", again.join(", ")));
    }
    let b = &mut c.browser;
    let new: Vec<u64> = problems(&page(b, "/qsmc/events?s=All&rows=100")?)
        .into_iter()
        .filter(|n| !had.contains(n))
        .collect();
    if !new.is_empty() {
        return Err(format!("problems no step caused: {new:?}"));
    }
    let secrets = vec![
        PASSWORD.to_string(),
        SECOFR[0].to_string(),
        "PRIVATE KEY".into(),
        "$argon2".into(),
    ];
    let dumped = dumps_clean(run, b, None, &secrets)?;
    c.guest.kill();
    sys.kill();
    Ok(format!(
        "9. standalone QS/400 {name} on its own machine, paired from the Add page; QSECOFR signed \
         on in its console's window to a command line; its control panel's {} functions listed, \
         21 at a normal keylock refused (QMC5010); its Status tab: {jobs} jobs, {users} signed on, \
         system ASP {asp} used. 10. none of the console's services started again, no problem \
         opened, its dump {dumped} free of every password, key and hash",
        listed.len()
    ))
}
