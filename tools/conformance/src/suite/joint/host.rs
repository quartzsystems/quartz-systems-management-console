// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! The QS/VS host of the gate, started as QS/VS's `docs/CONFORMANCE.md`
//! says for an outside harness: installed from its own ISO with an
//! answers file on a `QSVSSEED` volume, then started from its disk with
//! three blank pool disks, a second NIC for a switch's uplink, its
//! hooks' channel and QEMU's monitor. The harness's QEMU ends at every
//! restart the host makes, so the gate starts it again, as its firmware
//! would.

use std::path::Path;
use std::time::{Duration, Instant};

use supervise::control::HostStatus;

use crate::qemu::channel::Channel;
use crate::qemu::session::{Disk, Machine, Size};
use crate::qemu::term::key;
use crate::suite::base::{Guest, Run};
use crate::suite::install::{option, titled};
use crate::suite::mgmt::host::{
    MAC, MAIN_MENU, PAIRING, SIGN_ON, USER, USER_PASSWORD, password_of,
};
use crate::web::free_port;

/// The host's load-source disk, installed from its ISO.
const LOAD_SOURCE: &str = "QSVSHD0";
/// Its blank pool disks: two mirrored, the third a hot spare.
pub const POOL_DISKS: [&str; 3] = ["QSVSPOOL0", "QSVSPOOL1", "QSVSPOOL2"];
/// The size of each of its disks.
const DISK_BYTES: u64 = 16 << 30;
/// The uplink's NIC.
pub const UPLINK_MAC: &str = "52:54:00:12:34:57";
/// The host's name, from its answers file.
pub const NAME: &str = "QSVSJOINT";
/// QS/VS's seed label (its `release::SEED_LABEL`).
const SEED_LABEL: &str = "QSVSSEED";
/// What QS/VS's installer says last (`base/install`, as QS/MC's).
const INSTALLER_ENDED: &str = "The installer has ended:";
/// How long the installation may take.
const INSTALL_WITHIN: Duration = Duration::from_mins(30);
/// How long an IPL of the host may take, three levels deep.
const IPL: Duration = Duration::from_mins(15);

/// The host's answers: its disk, its user, its name and the
/// management interface on the first NIC, by DHCP.
fn answers() -> Result<String, String> {
    Ok(format!(
        "schema_version = 2\n\n[host]\nname = \"{NAME}\"\n\n[network]\ndevice = \"{MAC}\"\n\
         mode = \"dhcp\"\n\n[install]\ndisks = [\"{LOAD_SOURCE}\"]\nuser_id = \"{USER}\"\n\
         password_hash = \"{}\"\n",
        users::hash(USER_PASSWORD).map_err(|e| e.to_string())?
    ))
}

/// The host under test.
pub struct Host<'a> {
    /// Its machine, booted again after each restart.
    pub machine: Machine,
    /// The build machine's port forwarded to its QSI port.
    pub port: u16,
    /// Its guest while QEMU runs.
    pub guest: Option<Guest<'a>>,
    /// How many times QEMU has been started from its disk.
    pub boots: u32,
}

impl<'a> Host<'a> {
    /// Install the host from `iso` and start it.
    ///
    /// # Errors
    /// The installation or the IPL failed.
    pub fn installed(run: &Run<'a>, iso: &Path) -> Result<Self, String> {
        let blank = |serial: &str| -> Result<Disk, String> {
            let path = run.file(&format!("{serial}.img"));
            driver::disk::blank(&path, DISK_BYTES)?;
            Ok(Disk {
                path,
                serial: serial.into(),
                snapshot: false,
            })
        };
        let load_source = blank(LOAD_SOURCE)?;
        let seed = run.file("qsvs-seed.img");
        crate::image::seed_volume(&seed, SEED_LABEL, &answers()?)?;
        let vars = run.vars("qsvs")?;
        let installing = Machine {
            disks: vec![
                load_source.clone(),
                Disk {
                    path: seed,
                    serial: "QSVSSEED0".into(),
                    snapshot: false,
                },
            ],
            vars: vars.clone(),
            nic: Some(MAC.into()),
            cdrom: Some(iso.to_path_buf()),
            keys: true,
            size: Some(Size {
                memory_mb: 4096,
                cpus: 4,
                prealloc: false,
            }),
            ..Machine::default()
        };
        let mut guest = run.boot(&installing)?;
        let deadline = Instant::now() + INSTALL_WITHIN;
        guest
            .seen(INSTALLER_ENDED, deadline)
            .map_err(|e| format!("QS/VS's installation from its ISO: {e}"))?;
        guest.wait_exit(deadline)?;
        drop(guest);
        let mut disks = vec![load_source];
        for d in POOL_DISKS {
            disks.push(blank(d)?);
        }
        let port = free_port()?;
        let machine = Machine {
            disks,
            vars,
            nic: Some(MAC.into()),
            second_nic: Some(UPLINK_MAC.into()),
            forwards: vec![(port, 2300)],
            keys: true,
            hook: Some(run.socket("qsvs-hook.sock")),
            monitor: Some(run.socket("qsvs-monitor.sock")),
            size: Some(Size {
                memory_mb: 5120,
                cpus: 6,
                prealloc: true,
            }),
            ..Machine::default()
        };
        let mut host = Self {
            machine,
            port,
            guest: None,
            boots: 0,
        };
        host.boot(run, &[])?;
        Ok(host)
    }

    /// Start QEMU from the host's disk with the test hooks `hooks` on for
    /// this IPL, and wait for its QSI server.
    ///
    /// # Errors
    /// It did not come up.
    pub fn boot(&mut self, run: &Run<'a>, hooks: &[&str]) -> Result<(), String> {
        self.machine.oem = hooks.iter().map(|h| format!("qsvs.hook={h}")).collect();
        let mut guest = run.boot(&self.machine)?;
        self.boots += 1;
        guest
            .expect("QSI server started", Instant::now() + IPL)
            .map_err(|e| format!("the host's IPL {}: {e}", self.boots))?;
        self.guest = Some(guest);
        Ok(())
    }

    /// The running guest.
    ///
    /// # Errors
    /// QEMU is not running.
    pub fn guest(&mut self) -> Result<&mut Guest<'a>, String> {
        self.guest
            .as_mut()
            .ok_or_else(|| "the host is not running".into())
    }

    /// Whether QEMU has ended: the host restarted or powered off.
    pub fn ended(&mut self) -> bool {
        match self.guest.as_mut() {
            Some(g) => {
                if g.wait_exit(Instant::now()).is_ok() {
                    self.guest = None;
                    true
                } else {
                    false
                }
            }
            None => true,
        }
    }

    /// Wait up to `within` for QEMU to end.
    ///
    /// # Errors
    /// It did not.
    pub fn ends(&mut self, within: Duration) -> Result<(), String> {
        let g = self.guest()?;
        g.wait_exit(Instant::now() + within)?;
        self.guest = None;
        Ok(())
    }

    /// The password Service Tools' option 4 shows, signed on at the
    /// serial port as the installed user.
    ///
    /// # Errors
    /// A screen did not come.
    pub fn pairing_password(&mut self) -> Result<String, String> {
        let host = self.guest()?;
        let deadline = Instant::now() + Duration::from_mins(10);
        host.expect("Press Enter to sign on", deadline)?;
        host.type_keys(key::ENTER)?;
        titled(host, SIGN_ON, deadline)?;
        host.type_keys(&format!("{USER}{}{USER_PASSWORD}{}", key::TAB, key::ENTER))?;
        titled(host, MAIN_MENU, deadline)?;
        option(host, 4, PAIRING, deadline)?;
        let screen = option(host, 2, "Start Pairing", deadline)?;
        password_of(&screen).ok_or_else(|| format!("no password on:\n{screen}"))
    }

    /// PID 1's status, through the hooks' channel.
    ///
    /// # Errors
    /// The channel did not answer.
    pub fn status(&mut self) -> Result<HostStatus, String> {
        let at = self.machine.hook.clone().ok_or("the host has no channel")?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut ch = Channel::connect(&at, deadline)?;
        ch.wait_ready(deadline)?;
        ch.status()
    }

    /// Copy the host's logs (`/data/log`: the system log, the code
    /// history, each boot's kernel log) under `to`, each file to 1 MiB,
    /// for a step that failed: the files kept.
    pub fn keep_logs(&mut self, to: &std::path::Path) -> Vec<String> {
        let Some(at) = self.machine.hook.clone() else {
            return Vec::new();
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        let Ok(mut ch) = Channel::connect(&at, deadline) else {
            return Vec::new();
        };
        let _ = std::fs::create_dir_all(to);
        let mut kept = Vec::new();
        let mut todo = vec!["/data/log".to_string()];
        while let Some(dir) = todo.pop() {
            for name in ch.ls(&dir).unwrap_or_default() {
                let path = format!("{dir}/{name}");
                if ch.ls(&path).is_ok() {
                    todo.push(path);
                } else if let Ok(bytes) = ch.cat(&path) {
                    let file = to.join(path.trim_start_matches('/').replace('/', "_"));
                    if std::fs::write(&file, bytes).is_ok() {
                        kept.push(file.display().to_string());
                    }
                }
            }
        }
        kept
    }

    /// A command of QEMU's monitor.
    ///
    /// # Errors
    /// The monitor refused it.
    pub fn monitor(&mut self, command: &str) -> Result<(), String> {
        self.guest()?.monitor(command)
    }

    /// End QEMU.
    pub fn kill(&mut self) {
        if let Some(mut g) = self.guest.take() {
            g.kill();
        }
    }
}
