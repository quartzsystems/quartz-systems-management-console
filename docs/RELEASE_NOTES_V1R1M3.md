# QS/MC V1R1M3 release notes

QS/MC, the Quartz Systems/Management Console, is the appliance from
which an operator manages QS/VS hosts with their QS/400 partitions, and
standalone QS/400 systems. It is its own small operating system, on its
own machine or virtual machine, managed from a web browser and, for the
basics, a local console on its display and serial port. It reaches the
systems it manages over QSI on TCP 2300.

V1R1M3 is a modification of V1R1M2: it is built on QS/VS V1R0M1's base
and QS/400's crates at the commit QS/VS pins, with nothing of either
kept here in place of theirs. A console on V1R0M0, V1R1M0, V1R1M1 or
V1R1M2 takes it as an update from the `qsmc` stream or a removable
volume, its state kept; a new console installs it from its ISO. It needs
nothing new of the QS/VS hosts or QS/400 systems it manages.

## Changed

- **The local console is confined** as every other service is: by the
  file-system rules as well as its system call filter. Option 8's
  removable volume is now mounted and released by PID 1 for it, so the
  local console itself can mount nothing (`docs/SECURITY.md`).
- **The local console speaks of the console.** The restart and power
  off confirmations say "The console will shut down in order and
  restart" (or "power off"), the stopping screen "The console is
  restarting", and the disk units' watch "while the console runs".
- **The console's own code history is bounded**: 4 MiB a file and
  32 MiB in all, the oldest going first. The local console's history
  reads every file of it, newest first.
- **The help window closes without a script handler of its own**: the
  navigation script's Close, as every QS/400 web product's.

## Fixed

- **A request that says its body's length two ways** (both
  `Content-Length` and chunked, or two lengths) is refused and its
  connection closed, by the web layer the console shares with QS/400.
- **An upload refused before its file** (larger than 64 GiB) is
  answered at once, not after the browser stops sending.
- **Libraries with advisories:** `curve25519-dalek` 5.1.0 and
  `serde_json` 1.0.157, as QS/VS V1R0M1 takes them.

## What it needs

| | |
|---|---|
| Processor | x86_64 with AVX2, ADX, AES and PCLMULQDQ (the web interface and QSI need them). In a virtual machine, give it the host's processor model |
| Firmware | UEFI. Secure Boot is optional: a release's images are signed for it with `qsmc-db.cer`, which an operator enrols to have the firmware check them (`docs/INSTALL.md`) |
| Memory | 2 GiB or more |
| Disks | one of at least 16 GiB, or two for a mirrored load source; 64 GiB or more is what a console wants. SATA, SAS, NVMe or virtual (virtio, VMware, Hyper-V) |
| Network | one Ethernet port for `open`, where operators reach the console; an optional second for `private`, toward the managed systems |
| Ports | the console listens on TCP 443 (HTTPS) and 80 (redirected to 443) of its `open` address, and nothing else. It connects out only by DHCP, DNS, NTP, QSI to the systems it is paired with (TCP 2300 unless a system says another port), and HTTPS to the configured product stream |
| A browser | any current browser. Two scripts: the terminal window's, and the navigation script that filters, sorts and pages lists in place. Every page works with script off |

## What it manages

| System | How far |
|---|---|
| QS/VS V1R0M0 and V1R0M1 hosts | wholly: the host, its partitions and their profiles, its virtual resources, its events and dumps, its code updates, system plans. Neither host's hello says bit 29, so a device for partitions is released at the host (below) |
| An older QS/VS host, whose hello lacks a capability | everything its hello offers; a page that needs what it lacks says so (`QMC1114`) and sends nothing |
| Standalone QS/400 systems | paired, their console and control panel, their status and dumps, their codes and events. Their fixes are compared with the `qs400` stream; they are installed on the system itself |
| QSI | version 1, mutual TLS 1.3 with both ends pinned, pairing by the system's one-time password |

## Known limits

- **A device for partitions** is released at the QS/VS host (Service
  Tools option 10), not from the console: QSI can release one, but no
  QS/VS host's hello says it yet (bit 29). The I/O tab says where. It
  comes to the console once QS/VS's does (`docs/OPEN_QUESTIONS.md`,
  item 53).
- **A partition installed in Manual** may show a serviceable event
  `A2009030 Partition identity differs` (its keylock normal, the
  definition's manual) after its Licensed Internal Code is installed:
  QS/400 says Normal for a moment before it has read its keylock. The
  partition runs in Manual as asked; close the event. The fix is
  QS/400's (`docs/OPEN_QUESTIONS.md`, item 54).
- **Power on.** A managed system that is off cannot be powered on from
  the console: V1 has no page for a machine's BMC (`QMC2201`).
- **Standalone systems' and partitions' fixes** are shown against the
  `qs400` stream and installed on the system itself, not by the console.
- **What the design offers that V1 does not:** a backup copied to a
  remote host or scheduled; the console as a time server or a DHCP
  server; SSH; languages other than English; renaming a managed system;
  system profiles; fetching an image by URL; pass-through tape drives; a
  partition's firmware and console adapters; a plan that changes what it
  finds. Each answers with a message saying it is not in V1.
  `docs/DESIGN_REVIEW.md` has every one, each with a recommendation.
- **The sign-on notice** is set only in `web.toml` or a seed; no page
  sets it.
- **The network settings page** has no VLAN or `private` listening
  fields; they are set from a seed or at the local console.
- **Check now** reads the three streams at once and waits for the
  slowest, up to 30 seconds, when a server is slow.
- **The local console's time and log help** say "the host" where they
  mean the machine: their words are QS/VS's base's (item 51).

## Reporting a problem

1. Note the reference code the console shows (the status screen's
   Reference row, or Serviceable events), and its problem's number.
2. Take a console dump: at the local console, option 8 and then 2
   (Take a console dump), or from Manage dumps. A dump holds the console's logs, state and the codes it
   posted, and no password, hash, key or passphrase.
3. Download the dump from Manage dumps, or copy it to a removable volume
   at option 8 and then 3 (Work with dumps), and send it with the code and what was being done.

`docs/REFCODES.md` explains every code of the console and what to do.

## For developers

The pins are QS/VS `cdc7db3` (V1R0M1) and QS/400 `523c7f6`, the commit
it pins. No stand-in is left: each V1R1M2 kept for QS/VS or QS/400 is
gone, for the change made there.

| Item | V1R1M2's stand-in | Now |
|---|---|---|
| 35 | the base's first line and stopping words in the power confirmation | the console's words in `PowerWords`, `units::Product`'s machine (QS/VS `9f5f6a3`) |
| 36 | `tools/build/src/host/fuzz.rs` | `buildaid::fuzz` with the fuzzer's manifest (QS/VS `8142dad`) |
| 39 | the harness's own sign-on request | `httpc` with the browser's `Host` (QS/400 `96ba03b65`) |
| 40 | `parts-upload` sending the first parts only | the answer at once; whole uploads in the suites (QS/400 `9104b4131`) |
| 41 | `lic/qsmcinit/src/ipl/carry.rs` | `update::state_copy` over the console's five folders (QS/VS `1a3e991`) |
| 42 | `svc/console/src/service/volume.rs` | `base/panels`' volume, mounted by PID 1; the local console under Landlock (QS/VS `a15eb4b`) |
| 49 | `webd::serve::framing_refused` | `qsweb` refusing and closing (QS/400 `b51027e0b`) |
| 50 | `lic/sandbox/src/landlock.rs` | `base/confine`'s Landlock (QS/VS `bd50e9d`, `f41ead8`) |

The web server's security headers are `qsweb`'s (QS/400 `de2bc7c21`),
with `Strict-Transport-Security` kept at `max-age=0` for a console's
own certificate (item 52). The joint gate (`joint-host`,
`joint-standalone`) runs this console beside a real QS/VS host with no
simulator; `docs/PHASE8.md` has its run.
