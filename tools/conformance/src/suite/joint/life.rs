// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Steps 4 and 5: QS/400 installed through the terminal window with the
//! harness typing at each screen, its codes on the partition's row as
//! they happen; then its life: its entitlement changed while it runs, a
//! main storage dump taken and downloaded, its settings changed and
//! saved as a profile it is activated with, the control panel, a shut
//! down through its operating system and one immediate, a restart of
//! the host with the partition starting with it, a scheduled shut down.

use std::time::{Duration, Instant};

use super::resources::{IMAGE, POOL, SWITCH, VDISK};
use super::{Gate, WAITS};
use crate::suite::mgmt::host::{shown, signed_on_with, typed};
use crate::suite::mgmt::host_pages::{
    IPL, IPL_COMPLETE, Wizard, activate, confirmed, date_as, offset, text_of, wizard,
};
use crate::suite::mgmt::{connected, page, until};
use crate::suite::parts::{expect, field, post_form, post_on};
use crate::suite::serv::row;
use crate::suite::web::{follow, message_of, shows, submit};
use crate::web::Browser;
use crate::web::form::OFF;

/// The partition.
pub const PART: &str = "JPART";
/// Its profile from the wizard, and the one its settings are saved as.
const PROFILE: &str = "INSTALL";
const RUN: &str = "RUN";
/// QSECOFR's password the install sets for service tools, then QS/400's.
const SECOFR: [&str; 2] = ["Quartz1", "QSECOFR"];
/// How long one screen of the install may take to come.
const SCREEN: Duration = Duration::from_mins(5);
/// How long the writing of the operating system may take.
const WRITING: Duration = Duration::from_mins(90);

/// What is typed at one screen of the install: the text it waits for,
/// how long, the keys.
struct Answer {
    wait: &'static str,
    within: Duration,
    keys: &'static [(&'static str, &'static str)],
}

const ENTER: (&str, &str) = ("key", "Enter");
const F10: (&str, &str) = ("key", "F:10");
const TAB: (&str, &str) = ("key", "Tab");

/// The attended install of QS/400 on a blank disk, screen by screen, as
/// QS/400's own install suite answers it at its service console.
const INSTALL: [Answer; 13] = [
    Answer {
        wait: "IPL or Install the System",
        within: IPL,
        keys: &[("type", "2"), ENTER],
    },
    Answer {
        wait: "Install Licensed Internal Code",
        within: SCREEN,
        keys: &[("type", "1"), ENTER],
    },
    Answer {
        wait: "Install Licensed Internal Code (LIC)",
        within: SCREEN,
        keys: &[("type", "2"), ENTER],
    },
    Answer {
        wait: "Select Load Source Device",
        within: SCREEN,
        keys: &[("type", "1"), ENTER],
    },
    Answer {
        wait: "Confirmation",
        within: SCREEN,
        keys: &[F10],
    },
    Answer {
        wait: "Dedicated Service Tools (DST) Sign On",
        within: WRITING,
        keys: &[("type", "QSECOFR"), TAB, ("type", "QSECOFR"), ENTER],
    },
    Answer {
        wait: "Change Service Tools User Password",
        within: SCREEN,
        keys: &[
            TAB,
            ("type", "QSECOFR"),
            TAB,
            ("type", "Quartz1"),
            TAB,
            ("type", "Quartz1"),
            ENTER,
        ],
    },
    Answer {
        wait: "Use Dedicated Service Tools (DST)",
        within: SCREEN,
        keys: &[("type", "2"), ENTER],
    },
    Answer {
        wait: "Install Device Type Selection",
        within: SCREEN,
        keys: &[("type", "2"), ENTER],
    },
    Answer {
        wait: "Confirm Install of the Operating System",
        within: SCREEN,
        keys: &[F10],
    },
    Answer {
        wait: "Select a Language Group",
        within: SCREEN,
        keys: &[("type", "1"), ENTER],
    },
    Answer {
        wait: "Confirm Language Feature Selection",
        within: SCREEN,
        keys: &[F10],
    },
    Answer {
        wait: "Type choices, press Enter.",
        within: SCREEN,
        keys: &[ENTER],
    },
];

/// After the operating system is written: the IPL's two screens.
const AFTER: [Answer; 2] = [
    Answer {
        wait: "IPL Options",
        within: WRITING,
        keys: &[ENTER],
    },
    Answer {
        wait: "Set Major System Options",
        within: SCREEN,
        keys: &[ENTER],
    },
];

/// The codes on the partition's row of Partitions, as they come.
struct Row {
    path: String,
    seen: Vec<String>,
}

impl Row {
    fn new(host: &str) -> Self {
        Self {
            path: format!("/qsmc/partitions?ms={host}"),
            seen: Vec::new(),
        }
    }

    /// Look at the row once.
    fn look(&mut self, b: &mut Browser) {
        let Ok(t) = page(b, &self.path) else {
            return;
        };
        let r = row(&t, &format!(">{PART}<"));
        for w in text_of(r).split_whitespace() {
            let code = w.len() == 8
                && w.starts_with(['A', 'B', 'C', 'D'])
                && w.chars().all(|c| c.is_ascii_hexdigit());
            if code && self.seen.last().is_none_or(|l| l != w) {
                self.seen.push(w.to_string());
            }
        }
    }
}

/// Wait for `wait` on the window's screen with its keyboard open, the
/// row looked at meanwhile: the screen.
fn screen(
    b: &mut Browser,
    window: &str,
    wait: &str,
    within: Duration,
    r: &mut Row,
) -> Result<String, String> {
    let end = Instant::now() + within;
    let mut last = String::new();
    while Instant::now() < end {
        r.look(b);
        if let Ok(s) = shown(b, window) {
            last = s;
        }
        let open = last.contains("\"kb\":") && !last.contains("\"kb\":\"X SYSTEM\"");
        if open && last.contains(wait) {
            return Ok(last);
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    Err(format!("no `{wait}` in the window:\n{last}"))
}

/// Step 4: the partition by the wizard, activated from D, QS/400
/// installed through the window, its codes on its row, to Sign On.
pub fn four(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let name = g.name.clone();
    let b = &mut g.c.browser;
    let backing = format!("{POOL}/{VDISK}");
    let (id, made) = wizard(
        b,
        &Wizard {
            host: &name,
            part: PART,
            about: "The joint gate's",
            profile: PROFILE,
            switch: SWITCH,
            backing: &backing,
            image: IMAGE,
        },
    )?;
    g.part.clone_from(&id);
    until(
        "the partition at the console",
        Duration::from_mins(1),
        || {
            Ok(b.get(&format!("/qsmc/partition/{name}/{id}/activate"))?
                .status
                == 200)
        },
    )?;
    activate(
        b,
        &name,
        &id,
        &[
            ("key", "Manual"),
            ("src", "D"),
            ("type", "Attended"),
            ("tw", OFF),
        ],
    )?;
    let window = format!("/qsmc/terminal/{name}/{id}");
    let mut r = Row::new(&name);
    let t0 = Instant::now();
    for a in INSTALL.iter().chain(&AFTER) {
        screen(b, &window, a.wait, a.within, &mut r)?;
        typed(b, &window, a.keys)?;
    }
    screen(b, &window, "Sign On", IPL, &mut r)?;
    let took = t0.elapsed().as_secs() / 60;
    r.look(b);
    if !r.seen.iter().any(|c| c == IPL_COMPLETE) || r.seen.len() < 3 {
        return Err(format!(
            "the partition's row showed {:?}, not its IPL to {IPL_COMPLETE}",
            r.seen
        ));
    }
    let after = signed_on_with(b, &window, &SECOFR)?;
    if !after.contains("===>") {
        return Err("no command line after the sign-on".into());
    }
    Ok(format!(
        "{PART} (ID {id}) made by the wizard with {backing}, an adapter on {SWITCH} and OPT01 \
         holding {IMAGE} ({made}); activated from D; QS/400 installed in {took} min through the \
         window, the harness answering its {} screens; {} codes on its row as they came ({}), \
         to {IPL_COMPLETE} and Sign On; QSECOFR signed on to a command line",
        INSTALL.len() + AFTER.len(),
        r.seen.len(),
        r.seen.join(" ")
    ))
}

/// Activate the partition with profile `prof` from its disk in
/// `key`, to Sign On in the window.
fn up(g: &mut Gate<'_, '_>, prof: &str, key: &str) -> Result<(), String> {
    let p = g.p();
    let b = &mut g.c.browser;
    activate(
        b,
        &p.host,
        &p.id,
        &[
            ("prof", prof),
            ("key", key),
            ("src", "A"),
            ("type", "Unattended"),
            ("tw", OFF),
        ],
    )?;
    let window = format!("/qsmc/terminal/{}/{}", p.host, p.id);
    let mut r = Row::new(&p.host);
    screen(b, &window, "Sign On", IPL, &mut r)?;
    p.reaches(b, "Running", Duration::from_mins(5))
}

/// Step 5: the partition's life.
#[allow(
    clippy::too_many_lines,
    reason = "one partition's life, a page at a time"
)]
pub fn five(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let mut said = Vec::new();
    let p = g.p();
    let panel = p.at("panel");
    {
        let b = &mut g.c.browser;
        // Its entitlement changed while it runs.
        let r = post_form(
            b,
            &p.at("processors"),
            ("apply", "Apply"),
            &[("des", "0.75")],
        )?;
        let t = follow(b, &r)?.text();
        if !shows(&t, "QMC3122") {
            return Err(format!(
                "the running partition's entitlement: {}",
                message_of(&t)
            ));
        }
        said.push(format!(
            "entitlement 0.75 while running ({})",
            message_of(&t)
        ));
        // A main storage dump in manual, through its confirmation, then
        // downloaded whole.
        let before = page(b, "/qsmc/dumps?rows=100")?;
        let r = submit(
            b,
            &panel,
            &[
                ("func", "22 - Force main storage dump"),
                ("select", "Select"),
            ],
        )?;
        let Some(to) = r
            .header("location")
            .filter(|l| l.contains("/confirm/panel"))
            .map(str::to_string)
        else {
            let t = follow(b, &r)?.text();
            return Err(format!("22 led to no confirmation: {}", message_of(&t)));
        };
        let html = page(b, &to)?;
        let r = post_on(b, &html, &to, ("ok", "OK"), &[])?;
        let t = follow(b, &r)?.text();
        if !shows(&t, "QMC5003") {
            return Err(format!("22 in manual: {}", message_of(&t)));
        }
        let prefix = format!("{}:{}:", p.host, p.id);
        let old = super::health::dump_keys(&before);
        let mut key = String::new();
        let mut last = String::new();
        until(
            "the partition's dump listed",
            Duration::from_mins(20),
            || {
                let t = page(b, "/qsmc/dumps?rows=100")?;
                let keys = super::health::dump_keys(&t);
                let named = t.matches(&format!("{PART}-")).count();
                last = format!(
                    "links {keys:?}, `{PART}-` named {named} times, {}",
                    message_of(&t)
                );
                key = keys
                    .into_iter()
                    .find(|k| k.starts_with(&prefix) && !old.contains(k))
                    .unwrap_or_default();
                Ok(!key.is_empty())
            },
        )
        .map_err(|e| format!("{e}: the page listed {last}"))?;
        let got = b.stream_get(&format!("/qsmc/dumps/download?d={key}"), None, |_| {})?;
        if got.status != 200 || got.read == 0 || got.read != got.length {
            return Err(format!(
                "the dump answered {} with {} of {} bytes",
                got.status, got.read, got.length
            ));
        }
        said.push(format!(
            "22 from the control panel through its confirmation (QMC5003), dump {key} listed and \
             downloaded whole ({} bytes)",
            got.read
        ));
        // Ended, whatever the dump left it doing.
        confirmed(b, &p.at("shutdown"), &[("how", "imm")], "QMC3102")?;
        p.reaches(b, "Not activated", Duration::from_mins(10))?;
        // Its settings: from its disk, normal, started with the host;
        // saved as a profile.
        let r = post_form(
            b,
            &p.at("settings"),
            ("ok", "OK"),
            &[
                ("src", "A"),
                ("bm", "Normal"),
                ("key", "Normal"),
                ("as", "on"),
            ],
        )?;
        follow(b, &r)?;
        let s = page(b, &p.at("settings"))?;
        if field(&s, &p.at("settings"), "src") != "A" {
            return Err("the IPL source is not A after Settings".into());
        }
    }
    // A running partition's configuration is what a profile saves.
    up(g, PROFILE, "Normal")?;
    {
        let b = &mut g.c.browser;
        let r = post_form(b, &p.at("profiles?save=1"), ("ok", "OK"), &[("n", RUN)])?;
        expect(b, &r, "QMC3202")?;
        confirmed(b, &p.at("shutdown"), &[("how", "imm")], "QMC3102")?;
        p.reaches(b, "Not activated", Duration::from_mins(10))?;
    }
    up(g, RUN, "Normal")?;
    said.push(format!(
        "settings changed to IPL source A, normal, auto start, saved as profile {RUN} (QMC3202) \
         and activated with it to Sign On"
    ));
    {
        let b = &mut g.c.browser;
        // 21 at a normal keylock: refused in the host's words.
        let r = submit(
            b,
            &panel,
            &[
                (
                    "func",
                    "21 - Force dedicated service tools (DST) on the console",
                ),
                ("select", "Select"),
            ],
        )?;
        let t = follow(b, &r)?.text();
        if !shows(&t, "QMC5010") {
            return Err(format!("21 in normal: {}", message_of(&t)));
        }
        said.push(format!(
            "21 at a normal keylock refused ({})",
            message_of(&t)
        ));
        // Shut down through its operating system.
        let m = confirmed(
            b,
            &p.at("shutdown"),
            &[("how", "os"), ("delay", "60")],
            "QMC3102",
        )?;
        p.reaches(b, "Not activated", Duration::from_mins(15))?;
        said.push(format!("shut down through its operating system ({m})"));
    }
    // The host restarted from the console; the partition starts with it.
    up(g, RUN, "Normal")?;
    let name = g.name.clone();
    {
        let b = &mut g.c.browser;
        let r = submit(
            b,
            &format!("/qsmc/server/{name}/confirm?op=restart"),
            &[("ms", &name), ("how", "delayed"), ("ok", "OK")],
        )?;
        let t = follow(b, &r)?.text();
        if !shows(&t, "QMC2203") {
            return Err(format!("the host's restart: {}", message_of(&t)));
        }
    }
    g.host.ends(Duration::from_mins(20))?;
    until("the host away", Duration::from_mins(2), || {
        Ok(!connected(
            &page(&mut g.c.browser, "/qsmc/connectivity")?,
            &name,
        ))
    })?;
    g.host.boot(g.run, &[])?;
    g.health.host_ipl(&mut g.host)?;
    {
        let b = &mut g.c.browser;
        until("the host back", Duration::from_mins(15), || {
            Ok(connected(&page(b, "/qsmc/connectivity")?, &name))
        })?;
        let window = format!("/qsmc/terminal/{}/{}", p.host, p.id);
        let mut r = Row::new(&p.host);
        screen(b, &window, "Sign On", IPL, &mut r)?;
        said.push(format!(
            "the host restarted from the console (QMC2203) with the partition running, away and \
             back, the partition started with it to Sign On ({})",
            r.seen.join(" ")
        ));
        // Immediately.
        let m = confirmed(b, &p.at("shutdown"), &[("how", "imm")], "QMC3102")?;
        p.reaches(b, "Not activated", Duration::from_mins(5))?;
        said.push(format!("shut down immediately ({m})"));
    }
    // A scheduled shut down, a minute or so ahead.
    up(g, RUN, "Normal")?;
    let b = &mut g.c.browser;
    let add = "/qsmc/schedule/add";
    let form = page(b, add)?;
    let off = offset(&form);
    let sample = field(&form, add, "d");
    let now = appliance::time::now_secs();
    let due = (now + 90 + 59) / 60 * 60;
    let c = appliance::time::civil(due + off * 60);
    let (d, t) = (
        date_as(c.year, c.month, c.day, &sample),
        format!("{:02}:{:02}", c.hour, c.minute),
    );
    let target = format!("{PART} on {}", p.host);
    let r = post_on(
        b,
        &form,
        add,
        ("ok", "OK"),
        &[
            ("d", &d),
            ("t", &t),
            ("r", "once"),
            ("op", "Shut down partition (immediate)"),
            ("tg", &target),
        ],
    )?;
    expect(b, &r, "QMC3401")?;
    let wait = u64::try_from(due - now).unwrap_or(0) + 300;
    p.reaches(b, "Not activated", Duration::from_secs(wait))?;
    let list = text_of(&page(b, "/qsmc/schedule")?);
    if !list.contains("Completed") {
        return Err(format!("the schedule shows `{list}`"));
    }
    said.push(format!(
        "a shut down scheduled at {d} {t}: Completed, the partition Not activated"
    ));
    said.push(WAITS.into());
    // Running again for the steps after.
    up(g, RUN, "Normal")?;
    Ok(said.join("; "))
}
