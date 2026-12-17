// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Step 10, through all of it: no service of either product restarted
//! (each one's process and failures as PID 1 says them, from one IPL to
//! the next the gate made), no problem opened that a step did not
//! cause, and both products' dumps free of secrets.

use std::collections::BTreeMap;
use std::time::Duration;

use supervise::control::HostStatus;

use super::host::Host;
use crate::suite::base::channel;
use crate::suite::mgmt::page;
use crate::suite::serv::dumps::{files_under, zipfile};
use crate::suite::web::Console;
use crate::web::Browser;

/// Each service's process and failures.
type Services = BTreeMap<String, (u32, u32)>;

pub(super) fn services(s: &HostStatus) -> Services {
    s.services
        .iter()
        .map(|v| (v.name.clone(), (v.pid, v.failures)))
        .collect()
}

/// What changed between two readings: a service started again, or one
/// that failed.
pub(super) fn restarted(before: &Services, now: &Services) -> Vec<String> {
    now.iter()
        .filter_map(|(n, (pid, failures))| {
            let (was, failed) = before.get(n).copied().unwrap_or((*pid, 0));
            (*failures > failed || (was != 0 && *pid != was))
                .then(|| format!("{n} (process {was} to {pid}, {failures} failures)"))
        })
        .collect()
}

/// The problem numbers a page of Serviceable events lists.
pub fn problems(html: &str) -> Vec<u64> {
    html.split("<tr")
        .filter_map(|r| {
            r.split("/qsmc/event/")
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()
        })
        .collect()
}

/// The readings the gate holds to.
pub struct Health {
    console: Services,
    host: Services,
    problems: Vec<u64>,
    /// The problems each step opened, as it was allowed to.
    pub caused: Vec<(String, Vec<u64>)>,
    /// The problems of a fault already written as an open question:
    /// the step, the problem's number and the question.
    pub known: Vec<(String, u64, &'static str)>,
}

/// Faults of the other products the gate has found and written as open
/// questions (`docs/OPEN_QUESTIONS.md`): a problem with one of these
/// codes is reported, not failed on.
const KNOWN: [(&str, &str); 1] = [(
    "A2009030",
    "open question 54, a partition's first hello says Normal before it knows (QS/400)",
)];

impl Health {
    /// The first readings.
    ///
    /// # Errors
    /// A status could not be read.
    pub fn first(c: &mut Console<'_>, host: &mut Host<'_>) -> Result<Self, String> {
        let console = services(&channel(&mut c.guest)?.status()?);
        let host = services(&host.status()?);
        let problems = problems(&page(&mut c.browser, "/qsmc/events?s=All&rows=100")?);
        Ok(Self {
            console,
            host,
            problems,
            caused: Vec::new(),
            known: Vec::new(),
        })
    }

    /// The console's readings again after an IPL the gate made.
    ///
    /// # Errors
    /// Its status could not be read.
    pub fn console_ipl(&mut self, c: &mut Console<'_>) -> Result<(), String> {
        self.console = services(&channel(&mut c.guest)?.status()?);
        Ok(())
    }

    /// The host's readings again after an IPL the gate made.
    ///
    /// # Errors
    /// Its status could not be read.
    pub fn host_ipl(&mut self, host: &mut Host<'_>) -> Result<(), String> {
        self.host = services(&host.status()?);
        Ok(())
    }

    /// After step `step`: no service started again on either side, and
    /// no problem opened unless the step `opens` them.
    ///
    /// # Errors
    /// What restarted or opened.
    pub fn after(
        &mut self,
        step: &str,
        c: &mut Console<'_>,
        host: &mut Host<'_>,
        opens: bool,
    ) -> Result<(), String> {
        let console = services(&channel(&mut c.guest)?.status()?);
        let at_host = services(&host.status()?);
        let mut wrong: Vec<String> = restarted(&self.console, &console)
            .into_iter()
            .map(|s| format!("the console's {s}"))
            .chain(
                restarted(&self.host, &at_host)
                    .into_iter()
                    .map(|s| format!("the host's {s}")),
            )
            .collect();
        self.console = console;
        self.host = at_host;
        let now = problems(&page(&mut c.browser, "/qsmc/events?s=All&rows=100")?);
        let new: Vec<u64> = now
            .iter()
            .copied()
            .filter(|n| !self.problems.contains(n))
            .collect();
        let mut rest = Vec::new();
        for n in new {
            let t = page(&mut c.browser, &format!("/qsmc/event/{n}"))
                .map(|t| text_of(&t, &format!("Serviceable event {n}")))
                .unwrap_or_default();
            match KNOWN
                .iter()
                .find(|(code, _)| t.contains(&format!("Reference code {code}")))
            {
                Some((_, question)) => self.known.push((step.to_string(), n, question)),
                None => rest.push((n, t)),
            }
        }
        if !rest.is_empty() {
            if opens {
                self.caused
                    .push((step.to_string(), rest.iter().map(|(n, _)| *n).collect()));
            } else {
                let shown: Vec<String> = rest
                    .iter()
                    .map(|(n, t)| format!("{n}: {}", t.chars().take(600).collect::<String>()))
                    .collect();
                wrong.push(format!("problems no step caused: {}", shown.join(" | ")));
            }
        }
        self.problems = now;
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(format!("after {step}: {}", wrong.join("; ")))
        }
    }
}

/// The first of `secrets` in `bytes`, by its first characters.
fn holds(bytes: &[u8], secrets: &[String]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    secrets
        .iter()
        .find(|s| text.contains(s.as_str()))
        .map(|s| format!("{}...", &s[..s.len().min(6)]))
}

/// Download dump `key` to `file`; an archive opened into `dir`: each
/// entry's bytes, or the file's own.
fn opened(
    b: &Browser,
    key: &str,
    file: &std::path::Path,
    dir: &std::path::Path,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = std::fs::File::create(file).map_err(|e| e.to_string())?;
    let mut werr = None;
    let got = b.stream_get(&format!("/qsmc/dumps/download?d={key}"), None, |bytes| {
        if let Err(e) = std::io::Write::write_all(&mut out, bytes) {
            werr = Some(e);
        }
    })?;
    if let Some(e) = werr {
        return Err(e.to_string());
    }
    drop(out);
    if got.status != 200 || got.read == 0 {
        return Err(format!("dump {key} answered {}", got.status));
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    if !bytes.starts_with(b"PK") {
        return Ok(vec![(key.to_string(), bytes)]);
    }
    let _ = std::fs::remove_dir_all(dir);
    let path = file.to_string_lossy().into_owned();
    zipfile(&["-e", &path, &dir.to_string_lossy()])?;
    Ok(files_under(dir))
}

/// The console's dump, taken now, and every dump of `host`'s own
/// (partition 0) when one is named, downloaded and opened: none holds a
/// secret of `secrets`. What was looked at.
///
/// # Errors
/// A dump could not be had, or one holds a secret.
pub fn dumps_clean(
    run: &crate::suite::base::Run<'_>,
    b: &mut Browser,
    host: Option<&str>,
    secrets: &[String],
) -> Result<String, String> {
    let token = b.csrf("/qsmc/dumps")?;
    let r = b.post("/qsmc/dumps/take", &[("csrf", &token)])?;
    let t = crate::suite::parts::expect(b, &r, qmcmsg::DUMP_TAKEN.id)?;
    let name = t
        .split(consdump::KIND.prefix)
        .nth(1)
        .and_then(|r| r.split(".zip").next())
        .map(|r| format!("{}{r}.zip", consdump::KIND.prefix))
        .ok_or("the message names no dump")?;
    let mut keys = vec![format!(":0:{name}")];
    // Taken after the answer: listed once it is written.
    let mut list = String::new();
    crate::suite::mgmt::until("the console's dump written", Duration::from_mins(2), || {
        list = page(b, "/qsmc/dumps?rows=100")?;
        Ok(list.contains(&name))
    })?;
    if let Some(host) = host {
        keys.extend(
            dump_keys(&list)
                .into_iter()
                .filter(|k| k.starts_with(&format!("{host}:0:"))),
        );
        keys.dedup();
        if keys.len() < 2 {
            return Err(format!("the host {host} has no dump of its own listed"));
        }
    }
    let mut looked = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let files = opened(
            b,
            key,
            &run.file(&format!("dump-{i}")),
            &run.file(&format!("dump-{i}-opened")),
        )?;
        for (n, bytes) in &files {
            if let Some(s) = holds(bytes, secrets) {
                return Err(format!("dump {key}'s {n} holds a secret ({s})"));
            }
        }
        looked.push(format!("{key} ({} files)", files.len()));
    }
    Ok(looked.join(", "))
}

/// The dumps' keys the Dumps page links, decoded: the links' query
/// encodes them (`QSVSJOINT%3A1%3A...`).
pub(super) fn dump_keys(html: &str) -> Vec<String> {
    html.split("/qsmc/dumps/download?d=")
        .skip(1)
        .filter_map(|s| s.split(['"', '&']).next())
        .map(decode)
        .collect()
}

/// `s` with its `%XX` escapes decoded.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A page's words from its last `from` on (its heading, past the
/// title and the crumbs), without tags, spaces run together.
fn text_of(html: &str, from: &str) -> String {
    let body = html.split("<body").nth(1).unwrap_or(html);
    let mut out = String::new();
    let mut tag = false;
    for ch in body.chars() {
        match ch {
            '<' => {
                tag = true;
                out.push(' ');
            }
            '>' => tag = false,
            _ if !tag => out.push(ch),
            _ => {}
        }
    }
    let words = crate::suite::parts::plain(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    words
        .rfind(from)
        .map_or(words.clone(), |i| words[i..].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dump_key_is_read_decoded() {
        let html = "<a href=\"/qsmc/dumps/download?d=QSVSJOINT%3A1%3AJPART-17.core\">x</a>\
                    <a href=\"/qsmc/dumps/download?d=%3A0%3AQSMCDUMP-1.zip&amp;y=1\">";
        assert_eq!(
            dump_keys(html),
            ["QSVSJOINT:1:JPART-17.core", ":0:QSMCDUMP-1.zip"]
        );
    }

    #[test]
    fn an_event_is_read_from_its_heading() {
        let html = "<html><head><title>Serviceable event 2</title></head><body><p>Serviceable \
                    event 2</p><h1>Serviceable event 2</h1><td>Reference code</td><td>B3 &amp; x</td></body>";
        assert_eq!(
            text_of(html, "Serviceable event 2"),
            "Serviceable event 2 Reference code B3 & x"
        );
    }

    #[test]
    fn a_process_started_again_or_a_failure_is_a_restart() {
        let a: Services = [("webd".into(), (10, 0)), ("mgmtd".into(), (11, 0))].into();
        let same = a.clone();
        assert!(restarted(&a, &same).is_empty());
        let b: Services = [("webd".into(), (12, 0)), ("mgmtd".into(), (11, 1))].into();
        assert_eq!(restarted(&a, &b).len(), 2);
    }

    #[test]
    fn a_secret_is_found_and_shown_cut() {
        let s = vec!["service tools 1".to_string()];
        assert_eq!(
            holds(b"a service tools 1 b", &s).as_deref(),
            Some("servic...")
        );
        assert!(holds(b"nothing", &s).is_none());
    }
}
