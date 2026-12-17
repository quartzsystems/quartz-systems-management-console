// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Steps 1 to 3: both products installed from their ISOs and the host
//! added; a switch with an uplink and a mirrored pool; QS/400's image in
//! the media library.

use std::time::{Duration, Instant};

use super::health::Health;
use super::host::Host;
use super::{Gate, HOW, QS400_ISO, QSVS_ISO, WAITS};
use crate::suite::base::Run;
use crate::suite::mgmt::host::env;
use crate::suite::mgmt::{HOST, connected, page, until};
use crate::suite::parts::{expect, post_form, post_on};
use crate::suite::serv::row;
use crate::suite::web::{ADMIN, PASSWORD, follow, message_of, shows, signed_on, start, submit};

/// The switch with the uplink.
pub const SWITCH: &str = "JSW1";
/// The mirrored pool.
pub const POOL: &str = "JPOOL";
/// The partition's virtual disk in it.
pub const VDISK: &str = "JLS01";
/// QS/400's image in the media library.
pub const IMAGE: &str = "QS400";

/// The values of `name` the form's inputs of `kind` carry, in order.
fn inputs(html: &str, name: &str) -> Vec<String> {
    html.split(&format!("name=\"{name}"))
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(str::to_string)
        .collect()
}

/// Step 1: the console from its ISO, signed with a release-style key;
/// the host from its own; the host paired, added and Connected; its
/// capabilities shown. The gate, and what the step showed.
pub fn one<'r, 'a>(run: &'r Run<'a>) -> Result<(Gate<'r, 'a>, String), String> {
    let iso = env(QSVS_ISO, HOW)?;
    let mut c = start(run, "joint-host")?;
    signed_on(&mut c.browser, ADMIN, PASSWORD)?;
    let version = page(&mut c.browser, "/qsmc/console/version")?;
    if version.contains("development key") {
        return Err(format!(
            "the console's test image is signed with a development key: {HOW}"
        ));
    }
    let t0 = Instant::now();
    let mut host = Host::installed(run, &iso)?;
    let installed = t0.elapsed().as_secs();
    let pw = host.pairing_password()?;
    let b = &mut c.browser;
    let r = submit(
        b,
        "/qsmc/servers/add",
        &[
            ("host", HOST),
            ("port", &host.port.to_string()),
            ("pw", &pw),
            ("connect", "Connect"),
        ],
    )?;
    let t = r.text();
    if !shows(&t, "QMC1001") || !t.contains("QS/VS host") {
        return Err(format!("the host was not added: {}", message_of(&t)));
    }
    let name = t
        .split("<th>Name</th><td><span class=\"mono\">")
        .nth(1)
        .and_then(|s| s.split('<').next())
        .unwrap_or("")
        .to_string();
    let r = submit(b, "/qsmc/servers/add", &[("ms", &name), ("add", "Add")])?;
    follow(b, &r)?;
    until("the host Connected", Duration::from_mins(2), || {
        Ok(connected(&page(b, "/qsmc/connectivity")?, &name))
    })?;
    let servers = page(b, "/qsmc/servers")?;
    if !row(&servers, &name).contains("QS/VS host") {
        return Err("Servers does not show the host as a QS/VS host".into());
    }
    let caps = page(b, &format!("/qsmc/server/{name}/capabilities"))?;
    for want in ["Yes (QS/VS)", "Yes, 802.1Q VLAN aware"] {
        if !caps.contains(want) {
            return Err(format!(
                "the Capabilities tab lacks `{want}`: {}",
                crate::suite::parts::plain(&caps)
            ));
        }
    }
    let health = Health::first(&mut c, &mut host)?;
    let secrets = vec![
        PASSWORD.to_string(),
        crate::suite::mgmt::host::USER_PASSWORD.to_string(),
        pw.clone(),
        "Quartz1".into(),
        "PRIVATE KEY".into(),
        "$argon2".into(),
    ];
    let said = format!(
        "the console installed from its ISO, its image signed by a release-style key; QS/VS \
         installed from its own ISO unattended in {installed} s; its pairing password from \
         Service Tools; {name} added from the Add page, a QS/VS host on Servers, Connected; the \
         Capabilities tab from its hello (partitioning, virtual Ethernet, storage, optical); \
         {WAITS}"
    );
    Ok((
        Gate {
            run,
            c,
            host,
            name,
            health,
            secrets,
            part: String::new(),
        },
        said,
    ))
}

/// Step 2: a switch with an uplink on the host's second NIC, and a
/// mirrored pool of two blank disks with the third its hot spare, the
/// media repository, with the partition's virtual disk in it.
pub fn two(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let (sw, pool, store, create) = (
        g.v("ethernet/switch"),
        g.v("storage/pool"),
        g.v("storage"),
        g.v("storage/create"),
    );
    let eth = g.v("ethernet");
    let b = &mut g.c.browser;
    until("the host's storage tab", Duration::from_mins(2), || {
        Ok(b.get(&store)?.status == 200)
    })?;
    let form = page(b, &sw)?;
    let up = inputs(&form, "u\" value=\"")
        .into_iter()
        .next()
        .ok_or_else(|| "the switch form offers no interface for an uplink".to_string())?;
    let r = post_on(
        b,
        &form,
        &sw,
        ("ok", "OK"),
        &[("to", SWITCH), ("v", "1"), ("mtu", "1500"), ("u", &up)],
    )?;
    expect(b, &r, "QMC2425")?;
    // The form's value is the interface's location; the switch's row
    // names the interface, as the form does beside it.
    let name = form
        .split(&format!("value=\"{up}\""))
        .nth(1)
        .and_then(|s| s.split("<span class=\"grey\">").nth(1))
        .and_then(|s| s.split([',', '<']).next())
        .map(str::to_string)
        .ok_or_else(|| format!("the switch form names no interface at {up}"))?;
    let mut shown = String::new();
    until("the switch and its uplink", Duration::from_mins(2), || {
        shown = row(&page(b, &eth)?, SWITCH).to_string();
        Ok(shown.contains(&format!(">{name} ")) || shown.contains(&format!(">{name}<")))
    })
    .map_err(|e| format!("{e}: {}", crate::suite::parts::plain(&shown)))?;
    let form = page(b, &pool)?;
    let free = inputs(&form, "d_");
    let [a, bb, spare, ..] = free.as_slice() else {
        return Err(format!("the pool form offers {free:?}, not three disks"));
    };
    let (da, db, ds) = (format!("d_{a}"), format!("d_{bb}"), format!("s_{spare}"));
    let r = post_on(
        b,
        &form,
        &pool,
        ("ok", "Create"),
        &[
            ("to", POOL),
            ("pr", "Mirrored"),
            (&da, "on"),
            (&db, "on"),
            (&ds, "on"),
        ],
    )?;
    let made = message_of(&expect(b, &r, "QMC2420")?);
    let mut st = String::new();
    until("the mirrored pool", Duration::from_mins(3), || {
        st = row(&page(b, &store)?, POOL).to_string();
        Ok(st.contains(">mirrored ("))
    })
    .map_err(|e| format!("{e}: {}", crate::suite::parts::plain(&st)))?;
    until("the pool designated", Duration::from_mins(3), || {
        let r = post_form(
            b,
            &format!("{pool}?n={POOL}"),
            ("ok", "OK"),
            &[("repo", "on")],
        )?;
        let ok = shows(&follow(b, &r)?.text(), "QMC2421");
        if !ok {
            std::thread::sleep(Duration::from_secs(5));
        }
        Ok(ok)
    })?;
    let r = post_form(
        b,
        &create,
        ("ok", "OK"),
        &[
            ("n", VDISK),
            ("s", "9"),
            ("p", POOL),
            ("t", "thin"),
            ("a", "(none)"),
            ("c", ""),
        ],
    )?;
    expect(b, &r, "QMC2410")?;
    until("the virtual disk", Duration::from_mins(1), || {
        Ok(page(b, &store)?.contains(VDISK))
    })?;
    Ok(format!(
        "switch {SWITCH} with its uplink on {name} ({up}); pool {POOL} mirrored on {a} and {bb} with {spare} \
         its hot spare ({made}), the media repository, virtual disk {VDISK} in it; {WAITS}"
    ))
}

/// Step 3: QS/400's installation ISO uploaded through Virtual Optical,
/// streamed whole, in the library.
pub fn three(g: &mut Gate<'_, '_>) -> Result<String, String> {
    let iso = env(QS400_ISO, HOW)?;
    let dir = g.run.file("upload");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let upload = dir.join(IMAGE);
    let _ = std::fs::remove_file(&upload);
    if std::fs::hard_link(&iso, &upload).is_err() {
        std::fs::copy(&iso, &upload).map_err(|e| format!("{}: {e}", iso.display()))?;
    }
    let bytes = std::fs::metadata(&upload).map_err(|e| e.to_string())?.len();
    let optical = g.v("optical");
    let b = &mut g.c.browser;
    let csrf = b.csrf(&optical)?;
    let t0 = Instant::now();
    let a = b
        .stream_file(&optical, &csrf, &upload)?
        .ok_or("the upload had no answer")?;
    expect(b, &a, "QMC2401")?;
    let took = t0.elapsed().as_secs();
    until("the image in the library", Duration::from_mins(5), || {
        Ok(page(b, &optical)?.contains(&format!(">{IMAGE}<")))
    })?;
    Ok(format!(
        "QS/400's installation ISO, {bytes} bytes, streamed whole through Virtual Optical in \
         {took} s (QMC2401) and in the media library as {IMAGE}"
    ))
}
