// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! What the panels of a session ask, and who answers. Nothing here
//! edits a state file: the network service applies and keeps the
//! network and sets the clock, PID 1 keeps the console's own settings
//! and does the power, the storage service has the disks. The service
//! tools users are this service's, kept through `base/users`' store.
//! The logs are read.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use appliance::time::{Zone, now_secs, parse_rfc3339};
use netd::control::{
    Calls as _, Client as NetClient, NetStatus, TRIAL_KEPT, TRIAL_RESTORED, TRIAL_TRYING,
};
use panels::Named;
use panels::forms::{LinkChoice, TimeChoice};
use panels::tools::{Host, LogLine, Trial};
use state::{Host as HostFile, Inventory, Network, Store};
use stgd::{Calls as _, Client as StorageClient};
use supervise::control::{Calls as _, Client, HostStatus};
use svcusers::FileStore;
use users::Users;
use webusers::control::{Calls as _, Client as WebClient, WebStatus};

/// The lines of a log a display reads: the newest.
const LOG_LINES: usize = 2000;

/// The service tools users, shared by the two sessions.
pub type SharedUsers = Arc<Mutex<Users<FileStore>>>;

/// The users of this console. A file that cannot be read is no users:
/// nobody signs on, and the reason is in the log.
pub fn open_users() -> SharedUsers {
    let path = Path::new(release::DATA_DIR).join("state").join(users::FILE);
    let users = Users::open(&path).unwrap_or_else(|e| {
        eprintln!("{e}");
        Users::open(PathBuf::from("/run/qsmccons.users")).expect("an empty store opens")
    });
    Arc::new(Mutex::new(users))
}

/// The machine's inventory, read now.
pub fn inventory() -> Inventory {
    inventory::read(&inventory::Roots::default(), None)
}

/// A service that did not answer, as a message line says it.
pub fn wire(e: impl std::fmt::Display, who: &str) -> String {
    format!("{who} does not answer: {e}.")
}

/// A reason as a message line words it: a capital first, a full stop.
pub fn sentence(reason: &str) -> String {
    let mut chars = reason.chars();
    let first: String = chars
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .collect();
    let rest = chars.as_str();
    let stop = if rest.ends_with('.') { "" } else { "." };
    format!("{first}{rest}{stop}")
}

/// One session's environment.
pub struct Env {
    /// Where the session is: `display` or `serial port`.
    pub place: &'static str,
    /// Who is signed on.
    pub user: String,
    users: SharedUsers,
    control: Client,
    net: NetClient,
    storage: StorageClient,
    store: Store,
    web: WebClient,
    /// The host name, as PID 1's status last said it.
    name: String,
}

impl Env {
    /// The environment of a session at `place`.
    pub fn new(place: &'static str, users: SharedUsers) -> Self {
        let appliance = release::appliance(|_| {}, |_, _| {});
        Self {
            place,
            user: String::new(),
            users,
            control: Client::new(appliance.control_socket()),
            net: NetClient::new(appliance.net_socket()),
            storage: StorageClient::of(&appliance),
            web: WebClient::new(release::WEBD_SOCKET),
            store: Store::at(appliance.state_dir()),
            name: release::NAME.into(),
        }
    }

    /// The console's own problem log.
    #[allow(
        clippy::unused_self,
        reason = "each service is reached through the session"
    )]
    pub fn problems(&self) -> problem::proto::Client {
        problem::proto::Client::new(problem::proto::socket(release::ID, release::RUN_DIR))
    }

    /// The console's own update service.
    #[allow(
        clippy::unused_self,
        reason = "each service is reached through the session"
    )]
    pub fn updd(&self) -> update::proto::Client {
        update::proto::Client::new(update::proto::socket(release::ID, release::RUN_DIR))
    }

    /// A console dump, asked of PID 1 for the signed-on user: its name.
    pub fn take_dump(&mut self) -> Result<String, String> {
        self.control
            .take_dump(format!("service tools user {}", self.user))
            .map_err(|e| wire(e, "PID 1"))?
    }

    /// Post `code` through PID 1.
    pub fn post(&mut self, code: &refcode::RefCode, detail: &str) {
        let _ = self
            .control
            .post(code.code.to_string(), code.text_with(detail));
    }

    /// PID 1's status.
    pub fn status(&mut self) -> HostStatus {
        let status = self.control.status().unwrap_or_default();
        if let Some(host) = status.fact(release::fact::HOST).filter(|h| !h.is_empty()) {
            self.name = host.to_string();
        }
        status
    }

    /// Every interface as the network service has it, `open` first.
    pub fn interfaces(&mut self) -> Vec<NetStatus> {
        self.net.interfaces().unwrap_or_default()
    }

    /// The storage service's status; `None` when it does not answer or
    /// has not yet looked at the disks.
    pub fn storage(&mut self) -> Option<stgd::Status> {
        self.storage
            .status()
            .ok()
            .filter(|status| !status.protection.is_empty())
    }

    /// Start mirrored protection with `disk`.
    pub fn start_protection(&mut self, disk: &str) -> Result<(), String> {
        let done = self
            .storage
            .start_protection(disk.to_string())
            .map_err(|e| wire(e, "The storage service"))?
            .map_err(|e| sentence(&e));
        if done.is_ok() {
            println!("mirrored protection started with {disk} by {}", self.user);
        }
        done
    }

    /// Put `disk` in the place of unit `number`.
    pub fn replace(&mut self, number: u32, disk: &str) -> Result<(), String> {
        let done = self
            .storage
            .replace(number, disk.to_string())
            .map_err(|e| wire(e, "The storage service"))?
            .map_err(|e| sentence(&e));
        if done.is_ok() {
            println!("unit {number} replaced by {disk} by {}", self.user);
        }
        done
    }

    /// The network as `network.toml` has it.
    pub fn network(&self) -> Network {
        self.store
            .load::<Network>()
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// The display zone.
    pub fn zone(&self) -> Zone {
        self.host_file().zone()
    }

    fn host_file(&self) -> HostFile {
        self.store
            .load::<HostFile>()
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Tell PID 1 a fact.
    pub fn note(&mut self, key: &str, value: &str) {
        let _ = self.control.note(key.to_string(), value.to_string());
    }

    /// The web server's status; `None` when it does not answer.
    pub fn web(&mut self) -> Option<WebStatus> {
        self.web.status().ok()
    }

    /// The enabled Administrators as `webusers.toml` has them: what the
    /// web server would say, read while it is down.
    pub fn administrators(&self) -> Vec<String> {
        self.store
            .load::<webusers::WebUsers>()
            .ok()
            .flatten()
            .map(|list| {
                list.users
                    .iter()
                    .filter(|u| u.enabled && u.role == webusers::Role::Administrator)
                    .map(|u| u.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// One of option 4's changes: asked of the web server, or of PID 1
    /// (`note` with `value`) when the web server does not answer. Says
    /// which answered: `true` for the web server.
    fn web_change<T>(
        &mut self,
        ask: impl FnOnce(&mut WebClient, String) -> Result<Result<T, String>, ipc::WireError>,
        note: &str,
        value: &str,
    ) -> Result<Option<T>, String> {
        let by = format!("{} at the {}", self.user, self.place);
        if let Ok(r) = ask(&mut self.web, by) {
            return r.map(Some).map_err(|e| sentence(&e));
        }
        self.note(note, value);
        let said = self
            .status()
            .fact(release::fact::WEB_REQUEST)
            .unwrap_or("")
            .to_string();
        match said.strip_prefix(note).and_then(|r| r.strip_prefix(": ")) {
            Some("done") => Ok(None),
            Some(why) => Err(sentence(why)),
            None => Err("PID 1 did not say how the change went.".into()),
        }
    }

    /// Reset or make Administrator `id` with the password of `hash`.
    pub fn reset_admin(&mut self, id: &str, hash: &str) -> Result<(), String> {
        let (i, h) = (id.to_string(), hash.to_string());
        let r = self
            .web_change(
                |w, by| w.reset_admin(i, h, by),
                webusers::control::NOTE_RESET,
                &format!("{id} {hash}"),
            )
            .map(|_| ());
        println!(
            "web interface Administrator {id} reset by {} at the {}: {}",
            self.user,
            self.place,
            r.as_ref().map_or_else(Clone::clone, |()| "done".into())
        );
        r
    }

    /// A new self-signed certificate: its SHA-256 when the web server
    /// made it, `None` when it makes one at its next start.
    pub fn new_certificate(&mut self) -> Result<Option<String>, String> {
        let r = self.web_change(
            WebClient::new_certificate,
            webusers::control::NOTE_CERTIFICATE,
            "",
        );
        println!(
            "web certificate renewed by {} at the {}: {}",
            self.user,
            self.place,
            r.as_ref().map_or_else(Clone::clone, |_| "done".to_string())
        );
        r
    }

    /// The default listening rule.
    pub fn default_listening(&mut self) -> Result<(), String> {
        let r = self
            .web_change(
                WebClient::default_listening,
                webusers::control::NOTE_LISTENING,
                "",
            )
            .map(|_| ());
        println!(
            "web listening rule restored by {} at the {}: {}",
            self.user,
            self.place,
            r.as_ref().map_or_else(Clone::clone, |()| "done".into())
        );
        r
    }
}

/// A record's time in the display zone `zone`, to the minute.
fn stamp(zone: Zone, value: &serde_json::Value) -> String {
    value["time"]
        .as_str()
        .and_then(parse_rfc3339)
        .map_or_else(String::new, |secs| {
            zone.display(secs).chars().take(16).collect()
        })
}

/// The lines of the log files named, newest first, at most
/// [`LOG_LINES`]: each parsed line through `line`.
fn log(files: &[String], line: impl Fn(&serde_json::Value) -> Option<LogLine>) -> Vec<LogLine> {
    let dir = Path::new(release::DATA_DIR).join("log");
    let mut out = Vec::new();
    // The files are named newest first.
    for file in files {
        let text = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
        for raw in text.lines().rev() {
            if out.len() >= LOG_LINES {
                return out;
            }
            if let Some(parsed) = serde_json::from_str(raw).ok().and_then(|v| line(&v)) {
                out.push(parsed);
            }
        }
    }
    out
}

impl Named for Env {
    fn system(&self) -> String {
        self.name.clone()
    }
}

impl Host for Env {
    fn now(&self) -> i64 {
        now_secs()
    }

    fn sign_on(&mut self, id: &str, password: &str) -> Result<String, String> {
        let now = u64::try_from(now_secs()).unwrap_or(0);
        let checked = self
            .users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sign_on(id, password, now);
        // The attempt is logged; the password never is.
        let asked = svcusers::normalize_name(id);
        match checked {
            Ok(id) => {
                println!("service tools user {id} signed on at the {}", self.place);
                Ok(id)
            }
            Err(refused) => {
                let why = match refused {
                    users::Refused::NotCorrect => "user ID or password not correct".to_string(),
                    users::Refused::Disabled(left) => format!("user ID disabled for {left} s"),
                };
                eprintln!(
                    "sign-on refused at the {} for service tools user {asked:?}: {why}",
                    self.place
                );
                Err(refused.to_string())
            }
        }
    }

    fn user_ids(&mut self) -> Vec<String> {
        self.users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .ids()
    }

    fn add_user(&mut self, id: &str, password: &str) -> Result<(), String> {
        let now = u64::try_from(now_secs()).unwrap_or(0);
        let done = self
            .users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .add(id, password, now);
        if done.is_ok() {
            println!("service tools user {id} added by {}", self.user);
        }
        done
    }

    fn set_password(&mut self, id: &str, password: &str) -> Result<(), String> {
        let now = u64::try_from(now_secs()).unwrap_or(0);
        let done = self
            .users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_password(id, password, now);
        if done.is_ok() {
            println!(
                "password of service tools user {id} changed by {}",
                self.user
            );
        }
        done
    }

    fn remove_user(&mut self, id: &str) -> Result<(), String> {
        let done = self
            .users
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        if done.is_ok() {
            println!("service tools user {id} removed by {}", self.user);
        }
        done
    }

    fn links(&mut self) -> Vec<LinkChoice> {
        inventory()
            .interfaces
            .into_iter()
            .map(LinkChoice::from)
            .collect()
    }

    fn settings(&mut self) -> (HostFile, Network) {
        let mut host = self.host_file();
        self.status();
        host.name = Some(self.name.clone());
        (host, self.network())
    }

    fn set_name(&mut self, name: &str) -> Result<(), String> {
        let host = self.host_file();
        self.control
            .set_host(name.to_string(), host.time_zone, host.ntp_servers)
            .map_err(|e| wire(e, "PID 1"))?
            .map_err(|e| sentence(&e))?;
        self.name = name.to_string();
        println!("host name changed to {name} by {}", self.user);
        // The network service gives the name to DHCP.
        let _ = self.net.reload();
        Ok(())
    }

    fn apply_network(&mut self, network: &Network) -> Result<(), String> {
        let text = state::store::render(network).map_err(|e| sentence(&e.to_string()))?;
        self.net
            .apply(text)
            .map_err(|e| wire(e, "The network service"))?
            .map_err(|e| sentence(&e))?;
        println!("open network change put on trial by {}", self.user);
        Ok(())
    }

    fn trial(&mut self) -> (Trial, String) {
        match self.net.trial() {
            Ok(t) => {
                let trial = match t.state.as_str() {
                    TRIAL_TRYING => Trial::Trying(t.seconds_left),
                    TRIAL_KEPT => Trial::Kept,
                    TRIAL_RESTORED => Trial::Restored(t.reason),
                    _ => Trial::Unknown,
                };
                (trial, t.line)
            }
            Err(e) => (Trial::Unknown, wire(e, "The network service")),
        }
    }

    fn confirm_network(&mut self) -> Result<(), String> {
        self.net
            .confirm()
            .map_err(|e| wire(e, "The network service"))?
            .map_err(|e| sentence(&e))
    }

    fn set_time(&mut self, choice: &TimeChoice) -> Result<(), String> {
        self.status();
        self.control
            .set_host(
                self.name.clone(),
                choice.zone.clone(),
                choice.servers.clone(),
            )
            .map_err(|e| wire(e, "PID 1"))?
            .map_err(|e| sentence(&e))?;
        // The network service keeps the time: it reads the servers again.
        let _ = self.net.reload();
        if let Some(secs) = choice.clock {
            self.net
                .set_clock(secs)
                .map_err(|e| wire(e, "The network service"))?
                .map_err(|e| sentence(&e))?;
        }
        println!("date and time settings changed by {}", self.user);
        Ok(())
    }

    fn history(&mut self) -> Vec<LogLine> {
        let zone = self.zone();
        // Every file of the history, which `base/logd` bounds and cuts,
        // newest first.
        let dir = Path::new(release::DATA_DIR).join("log");
        let files: Vec<String> = logd::files::history_files(&dir)
            .iter()
            .rev()
            .filter_map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        log(&files, |v| {
            let code = v["code"].as_str()?;
            Some(LogLine {
                time: stamp(zone, v),
                severity: match code.as_bytes().first() {
                    Some(b'A') => 1,
                    Some(b'B') => 2,
                    _ => 0,
                },
                text: format!("{code} {}", v["text"].as_str().unwrap_or("")),
            })
        })
    }

    fn system_log(&mut self) -> Vec<LogLine> {
        let zone = self.zone();
        let (name, ext) = (logd::files::SYSTEM, logd::files::EXT);
        log(&[format!("{name}.{ext}"), format!("{name}.1.{ext}")], |v| {
            Some(LogLine {
                time: stamp(zone, v),
                severity: match v["severity"].as_str()? {
                    "warning" => 1,
                    "error" => 2,
                    _ => 0,
                },
                text: format!(
                    "{}: {}",
                    v["source"].as_str().unwrap_or("?"),
                    v["message"].as_str().unwrap_or("")
                ),
            })
        })
    }

    fn power(&mut self, restart: bool) -> Result<(), String> {
        println!(
            "{} asked for by {} at the {}",
            if restart { "restart" } else { "power off" },
            self.user,
            self.place
        );
        let asked = if restart {
            self.control.restart()
        } else {
            self.control.power_off()
        };
        asked.map_err(|e| wire(e, "PID 1"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_read_as_sentences() {
        assert_eq!(sentence("disk vdb is in use"), "Disk vdb is in use.");
        assert_eq!(sentence("Already one."), "Already one.");
        assert_eq!(wire("refused", "PID 1"), "PID 1 does not answer: refused.");
    }
}
