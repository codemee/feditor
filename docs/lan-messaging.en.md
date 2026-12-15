# Design proposal: sending messages to a FEditor on another machine in the LAN

[繁體中文](lan-messaging.md)

[← Back to the README](../README.en.md)

> **Status: the phase 1 prototype is implemented (see "What phase 1 looks like now" in [section 10](#10-phases)); phase 2 onwards is not.** This page evaluates whether the current communication design (see [Command line and single-instance communication](cli-ipc.en.md)) can be extended so that `feditor terminal send` on one machine reaches a terminal in a FEditor on another machine in the LAN, and how to do it safely.

## Contents

1. [Goals and non-goals](#1-goals-and-non-goals)
2. [Today: what can be reused](#2-today-what-can-be-reused)
3. [Architecture](#3-architecture)
4. [Security: threats and requirements](#4-security-threats-and-requirements)
5. [What a remote request may do](#5-what-a-remote-request-may-do)
6. [Identity and addressing](#6-identity-and-addressing)
7. [Authentication and encryption](#7-authentication-and-encryption)
8. [Settings panel and user experience](#8-settings-panel-and-user-experience)
9. [Platform differences](#9-platform-differences)
10. [Phases](#10-phases)
11. [Phase 0: validate the need with SSH forwarding](#11-phase-0-validate-the-need-with-ssh-forwarding)
12. [Open questions](#12-open-questions)

---

## 1. Goals and non-goals

**Goals**

- On machine A run `feditor terminal send --host B -t review "hello" -e` and the text lands in the terminal named "review" in the FEditor on machine B.
- Typical use: AI assistants such as Claude Code and Codex on several machines messaging each other and handing off work.
- Local usage does not change at all.

**Non-goals**

| Not done | Why |
|---|---|
| Opening files remotely (`open`) | The path is a local path and means nothing remotely |
| Remote install / uninstall (`install`, `uninstall`) | They change the config folder and need the user to confirm in the window |
| Across the internet (NAT traversal, relay servers) | The scope is the LAN; use a VPN or SSH to cross networks |
| Replacing SSH | This is not a remote shell, only "put text into a terminal that is already open" |

## 2. Today: what can be reused

| Today | What it means for the LAN |
|---|---|
| `serve()` parses a request into a `Request`, queues it on an `mpsc` channel, and the UI thread's `handle_send` handles it | Only the "accept a connection and parse" part has to change; the terminal handling is reused as is |
| The protocol is plain text, one line at a time, with size limits per line and overall (32 KB per line, at most 2000 lines) | There is already basic protection against stray data, usable on a network as well |
| The client has timeouts, the reply is `OK` / `ERR` | LAN latency is no problem |
| No network dependencies (standard library only) | No baggage, but encryption needs a new crate |

**What cannot be reused directly**

1. The server requires the first line to be `FEDITOR3 <its own user name>`. If the two machines have different user names it is dropped as stray data; and it is only a filter, not authentication, so it can be forged on a LAN.
2. `read_request(stream: Stream)` is tied to the Unix socket type; make it generic or abstract. `TcpStream` has the same `try_clone` and `set_read_timeout`, so the change is small.
3. One thread per connection with no limit: fine locally, must be limited on a network.
4. A terminal id (uid) is unique only inside its own process; `FEDITOR_TERMINAL` and the `from` / `to` prefix have no notion of a machine.
5. `new` without a folder uses "the client process's current folder", which has no meaning remotely.

## 3. Architecture

**Keep the local socket exactly as it is and add a separate network listener that is off by default.**

```
  Machine A                                           Machine B
 ┌─────────────────────┐                      ┌────────────────────────────────┐
 │ feditor terminal    │                      │ FEditor                        │
 │   send --host B …   │                      │                                │
 │        │            │   TCP (encrypted,    │  ┌───────────────┐             │
 │        ▼            │ ──authenticated)────▶│  │ network       │ off by      │
 │  network client     │                      │  │ listener:     │ default     │
 └─────────────────────┘                      │  │ auth → filter │             │
                                              │  └──────┬────────┘             │
                                              │         │ the same Request     │
                       local socket (unchanged)│         ▼                      │
   feditor terminal ──────────────────────────▶│  mpsc channel → handle_send    │
                                              └────────────────────────────────┘
```

- **Two entrances, one handling path**: the network listener and the local socket both produce the same `Request`, so the terminal logic is not written twice.
- **An extra filter at the network entrance**: after authentication only the requests allowed in section 5 pass; the rest are refused before they reach the UI thread.
- **Why not simply expose the local socket**: its isolation comes from file permissions and it has neither authentication nor encryption; the network version must have both.

## 4. Security: threats and requirements

**The most important point: `send` is running commands on the other machine.** Text plus Enter into a terminal lets the shell or AI assistant inside do anything. The target is often an assistant such as Claude Code, and remote text can become a **prompt injection** against the local assistant. Today the `[from SENDER #id to RECIPIENT #id]` prefix only helps parsing; it is not a basis for trust.

| Threat | Requirement |
|---|---|
| Anyone on the LAN can connect | **Off by default**, enabled explicitly in the settings panel; authentication required to send |
| Impersonating another machine | Authentication tied to the machine's key, not to a user-name string |
| Eavesdropping (the text may be confidential) | Encrypted transport |
| Replaying an old request | The handshake carries a one-time random value; repeated handshakes are not accepted |
| Denial of service | Limit concurrent connections, the rate per source and the request size (the existing limits stay) |
| An assistant misled by remote text | A per-terminal "allow remote input" switch (off by default); messages from remote are labelled with their source machine on screen |
| The user does not know someone is sending | A visible indicator in the window (for example an icon in the status bar and the latest source) |

## 5. What a remote request may do

| Request | Local | Remote | Note |
|---|---|---|---|
| `send` (text, keys) | yes | **yes, per terminal allowed** (the design; the phase 1 implementation removed it and the master switch decides) | the core feature |
| `list` | yes | yes | lists only terminals that "allow remote input" |
| `lookup` (name by id) | yes | yes | same |
| `send` + `new` (open a terminal) | yes | **refused by default** (optional) | opening a terminal is opening a shell, a higher risk; without a folder it cannot use "the client's current folder" |
| `open` | yes | **refused** | the path is a local path |
| `install`, `uninstall` | yes | **refused** | they change the config folder |
| `wait` | yes | refused | tied to opening files |

The network entrance is an **allow list** (only the lines marked "yes" are understood), not a deny list: request kinds added later cannot be triggered remotely by default.

## 6. Identity and addressing

**Machine identity**: the first time the LAN feature is enabled, a machine generates a key pair; the fingerprint of the public part is its identity. There is also a readable **machine name** (the host name by default, editable in the settings panel).

**Addressing**:

```
feditor terminal send --host MACHINE -t review "hello"
feditor terminal send --host 192.168.1.20:49800 -t id:5 "hello"
feditor terminal list --host MACHINE
```

- `--host` is a machine name (paired beforehand, or found by discovery) or an address with a port.
- Without `--host` it is local and nothing changes.

**Ids and the prefix must carry the machine**: a uid is unique only inside its own process, and a `#3` on each of A and B would be confused.

| Item | Local (unchanged) | LAN |
|---|---|---|
| Prefix | `[from dev #3 to review #5] ` | `[from dev #3@machineA to review #5] ` (the receiver knows who it is, so `to` has no machine) |
| Reply | `--as id:5` | `--host machineA --as id:5`; the `@machineA` in the prefix gives the value for `--host` |
| Environment variables | `FEDITOR_TERMINAL`, `FEDITOR_INSTANCE` | unchanged; the prefix is added by the receiving FEditor with the source machine, and the sender cannot claim a machine itself |

**The receiver adds the source**: the machine name is filled in by the receiver from the identity authenticated on that connection; the content sent by the sender cannot name the source, which prevents impersonation.

## 7. Authentication and encryption

**Needs**: mutual identity checks, an encrypted transport, no certificate authority, and a pairing flow users can understand.

| Option | Pros | Cons |
|---|---|---|
| **Noise protocol (`snow` crate) + remembering the peer's public key after pairing** | Pure Rust, easy to build on all three platforms; a simple handshake; like SSH's known_hosts | The pairing flow has to be designed |
| TLS (`rustls`) + self-signed certificates + pinned fingerprints | Standard, lots of tooling | The crypto backend (`ring` or `aws-lc-rs`) must be checked on each platform and on arm64; certificate handling is heavier |
| A shared secret + HMAC challenge-response (no encryption) | The simplest | **No encryption**, and the text may be confidential; not recommended |
| Do not build it, use SSH forwarding | No code | A tunnel to open by hand each time; user names must match (see section 11) |

**Recommendation: Noise (`snow`), pinning the public key after pairing.**

**Pairing flow** (like Bluetooth):

```
 Machine B (receiver)                              Machine A (sender)
 Settings → LAN → "Add pairing"
 shows a 6-digit pairing code                      feditor pair B-ADDRESS --code 123456
        │                                                │
        │◀──────── Noise handshake carrying the code ────│
        ▼                                                ▼
 shows "machine A wants to pair, allow?"            (waiting)
 the user presses "Allow"
        │                                                │
        ▼                                                ▼
 remembers A's public key and name                 remembers B's public key and name
```

- Later connections authenticate each other with the remembered public keys; no code is needed, and a key mismatch is refused (the machine may have been replaced or impersonated, and the user is told).
- The pairing code is valid only for the short time after "Add pairing" is pressed, and the number of attempts is limited.
- The trust list lives in the config folder, and the settings panel can remove entries one by one.

## 8. Settings panel and user experience

On the "Interface" page (or a new "LAN" page):

| Item | Description |
|---|---|
| **Allow LAN messages** (master switch) | Off by default. When off, nothing listens at all |
| This machine's name | The host name by default |
| Interface and port to listen on | Only private ranges (10/8, 172.16/12, 192.168/16) by default; selectable with several adapters, a VPN or Docker; a fixed default port, changeable |
| Paired machines | A list, removable; shows the fingerprint |
| Add pairing | Shows the pairing code and a countdown |
| Terminals that accept remote input | A switch on each terminal tab (off by default), and one list showing them all |

**What the user sees**:

- The status bar shows that LAN messaging is on, and the source and time of the latest remote message.
- Text arriving from remote carries the `[from … @machine]` prefix, so both the user and the assistant can see where it came from.
- Refused requests (not paired, terminal not allowing) are logged in the output pane.

## 9. Platform differences

**The code can be shared**: the standard library's `TcpListener` / `TcpStream` are the same on all three platforms; `snow` is pure Rust; the settings panel and the protocol logic are fully shared. (Only the local part needs `cfg(unix)` / `cfg(windows)`; the network part does not.)

The differences are in **behavior**, not code:

| Item | Difference | Handling |
|---|---|---|
| Firewall | **Expected**: Windows shows a firewall dialog the first time something listens; with the system firewall on, macOS may ask whether to allow incoming connections for a program without notarization (ours is only ad-hoc signed); on Linux `ufw` or `firewalld` silently blocks it with no prompt. **Observed**: macOS showed no block or prompt, and this Linux machine did not block either (**`ufw` was `inactive`, so there was no firewall at all**; it was not that 49800 had been allowed but that nothing was blocking; macOS's system firewall was **not enabled** either); whether the Windows dialog appeared was not recorded | Explain it in the settings panel and docs; when listening fails or nothing connects, hint at the firewall |
| Discovery (mDNS) | The operating system's `.local` name resolution is not uniform: Linux needs avahi and nss-mdns | Do not rely on the system resolver; use a pure-Rust crate such as `mdns-sd` (check first that it builds on all four release targets) |
| Several or virtual adapters | VPN, Docker and WSL adapters may get bound | Let the user pick the adapter; bind only private ranges by default |
| Laptop sleep | The connection drops after waking | Client timeouts and retries (behavior, not platform code) |

The release targets are Windows x64, macOS (Apple Silicon), Linux x64 and Linux arm64; a dependency must build on all four.

## 10. Phases

| Phase | Content | Size |
|---|---|---|
| **0** | Forward the local socket with SSH to check whether messaging across machines is really needed (section 11; the mechanism has been verified on one machine) | no code |
| **1** | Make `read_request` generic; add a TCP listener that is off by default; first use a pairing code with an HMAC challenge-response (**trusted LANs only, no encryption**; the settings panel must warn clearly); allow only `send` / `list` / `lookup`; a per-terminal remote-input switch; a `--host` option on the client | a few hundred lines |
| **2** | Switch to Noise encryption and public-key pairing, a trust list, connection and rate limits, a visible status indicator | medium, adds `snow` |
| **3** | Machine-name addressing (`-t` with `--host MACHINE`), the machine in the prefix, mDNS discovery | medium, adds `mdns-sd` |

Phase 1 is only a prototype to get the flow running and **must not be released to ordinary users**; the encryption of phase 2 should be done at least before a release.

### What phase 1 looks like now

It is implemented in `ui/src/lan.rs`, `single_instance.rs`, `terminal_pane.rs` and others. How it differs from the design above:

| Item | Design | Implementation |
|---|---|---|
| Authentication | Public-key identities, a pairing code to pair | **One shared key per pair of machines** (made at pairing, 20 letters and digits, about 100 bits) in an HMAC-SHA256 challenge-response; the handshake carries ids and each side looks the key up by id in its own address book. No public keys and no encryption (phase 2). The pairing code is 20 letters and digits, not 6 digits: without encryption captured packets can be guessed offline, which 6 digits cannot withstand |
| Replay and tampering | The handshake carries a one-time random value | The MAC is bound to the random value and the **whole request**, so both a replay and a modified body fail |
| What passes | An allow list | As designed: `send`, `list`, `lookup`; `open`, `wait`, `install`, `uninstall`, `new`, `from` are refused |
| Per-terminal switch | A switch on the tab, off by default | Phase 1 once had "Allow LAN input" in the terminal tab's right-click menu (off by default, not saved in the session) and it was **later removed**: the project has a single user for now, and ticking every terminal again after each restart was a nuisance, so the master switch of LAN messaging now decides: while it is on, **all** terminals of this machine can be written to. The cost is that a leaked key reaches every terminal on the machine, so keep the key like a password; the per-terminal switch of sections 4 and 5 does not exist in this implementation |
| Source label | The prefix carries the machine name (phase 3) | The prefix `[from MACHINE@SOURCE-ADDRESS #SENDER-TERMINAL-ID to NAME #id] `: the machine name is the one settled at pairing and the address is the connection's source, both filled in by the receiver; when the sender's receiving port is not the default 49800 the prefix reads `MACHINE@ADDRESS:PORT` (the sender puts the port in the request, which the MAC covers). **The prefix is added only when the sender used `--from`** (`#ID` is the terminal id it carries, so the receiver can reply); text sent without `--from` goes in as is, like between local terminals, so sending commands straight to a shell needs no setting change. Whether to prefix is decided by the sender's `--from` alone; the receiver has no switch (the former `lan_prefix` setting is gone) |
| Adapter | Choose it in the settings panel; private ranges only by default | Binds `0.0.0.0`, but a connection whose **peer address** is not private, in `100.64.0.0/10` (VPNs such as Tailscale; missing at first and found in the first trial between two machines), link-local or local is closed at once; there is no adapter setting |
| Connection limits | Connections and rate | At most 8 concurrent connections and a one-second wait after a failed authentication; no per-source rate limit |
| Settings panel | A LAN page | A new "LAN" page in four sections that each have a title and a note and are separated by lines: the basic settings (the master switch (off by default), the port, this machine's name, the warning "not encrypted"), "Wait for another machine to pair" ("Add pairing" with the pairing code, a countdown and this machine's addresses), "Pair with another machine" (address, code, alias) and "Paired machines" (rename, remove); no fingerprint display for a trust list and no status-bar indicator |
| Client | `--host` | `feditor pair ADDRESS --code CODE [--name ALIAS]` pairs; `--host ADDRESS[:PORT]` sends (the machines must be paired, and **the address is named every time, the address book stores none**, default port 49800); `feditor machines list／remove／rename` manages the address book; `terminal new` is refused on the client already; `--from` works and the sender's terminal id is folded into the source label (`[from MACHINE@ADDRESS #ID to NAME #ID] `); `--secret` and `FEDITOR_SECRET` are gone |
| Server checks | Mutual | **Only the server checks the client**; the client does not verify the server (it cannot be done reliably without encryption, phase 2) |

**Not done yet**: encryption (Noise), a public-key trust list, the status-bar indicator, mDNS, a per-source rate limit, choosing an adapter, IPv6, and the client verifying the server (decided against: the aim is that no arbitrary machine can instruct the agent, and the receiver checking that the sender is a paired machine achieves it; the cost is that the content is seen by the other side when the sender connects to the wrong machine).

**Tests**: `lan.rs` has unit tests that play two machines with two address books inside one process (`127.0.0.1`): the RFC 4231 test vector for HMAC; after pairing both sides hold the same key and remember each other's name and id; a pairing code works once, dies after five wrong tries, and an expired code or nobody pairing is refused; **the new key and the pairing code never appear on the network** (a proxy that forwards packets plays the eavesdropper); a paired machine gets in with its name and address marked, the port shown only when it is not the default; an unpaired machine is stopped before anything is sent (the proxy confirms the content did not leave); a machine the receiver removed is refused; a wrong key, a tampered body and a replay fail; forbidden requests (opening files, install, opening new terminals, …) are refused even when sent straight at the protocol layer; and nothing is reachable after the server stops. `main.rs` tests the settings panel's actions (switch, rename, adding and cancelling a pairing, removing, renaming, changing the port) and the source prefix, and `lan_machines.rs` tests the address book. 

### Phase 1 trial between two machines (2026-12-09)

> This trial was done **before pairing existed** (with one key shared by the whole machine and `--secret`). Since pairing (a key for each pair of machines, `feditor pair`) was added, the connections, the source-range filter and the firewall behavior below are unchanged, but the authentication flow has changed, and **the pairing flow itself has not been tried between two real machines yet**.

| Item | Detail |
|---|---|
| Setup | Linux aarch64, Windows and macOS (`main` after FEditor 0.23.0), **tested between each other in both directions**, all correct; the connections included **Tailscale** (`100.x`) and **one private range** (without Tailscale) |
| Passed | With the right key `terminal list` lists the other side's terminals (the folder is the other side's Windows path); the text and Enter of `terminal send` arrive together with Chinese intact; a wrong key is refused ("authentication failed"); (at the time there was a per-terminal switch: a terminal that was not ticked was neither visible nor reachable; it has since been removed) |
| A hole found | The receiver accepted only private ranges at first, so Tailscale's `100.64.0.0/10` was blocked: the connection succeeded but was closed before the challenge was sent, while the client said "the other side is not a FEditor in LAN mode". `100.64.0.0/10` is now accepted and the error improved (it now says "closed the connection at once" and lists the likely causes) |
| Effect of the source prefix | When on, the text reached PowerShell as is: `[from @100.101.26.11 to Terminal 1 #1] echo …`; PowerShell took the leading `[from` for a type expression and answered `ParserError: Missing ] at end of attribute or type literal`, so the command did not run. at that time, to send text as commands to a shell, "Prefix remote text with its source" had to be turned off, and once off `echo` ran as usual (this was when all remote text was prefixed; now only text sent with `--from` is and that switch is gone, so sending commands without `--from` is not affected) |
| Not a transport issue | PowerShell's `echo` prints each of three unquoted arguments on its own line; to get one line, quote the content you send |

**A firewall blocking the port (simulated with `iptables`)**: with `sudo iptables -I INPUT -p tcp --dport 49800 -j DROP` on the Linux receiver (it drops only packets to 49800 and leaves other connections alone; remove it with `-D` afterwards), connecting from another machine made the client **time out**, after about 3 seconds (`connect_timeout`), with the message "cannot reach … (timed out). Is "Allow LAN messages" on over there? Is the firewall letting it through?", which already names the firewall as a likely cause. This is the same packet dropping as `ufw`'s `deny`, so the client sees the same behavior; `Connection refused` means that machine answered but nothing is listening.

**Not verified yet**: a really enabled `ufw` (on this machine enabling `ufw` made Claude Code unable to reach the API, which has nothing to do with FEditor, so only port 49800 was tested with `iptables` instead), macOS with its system firewall on and FEditor set to "Block incoming connections", and a declined Windows firewall dialog.

**Testing**:

- The protocol and the filter (the allow list, refusing `open` / `install`) can be tested inside one process with a `TcpStream` to `127.0.0.1`; two machines are not needed.
- The pairing flow and the trust list are unit tests.
- Two-machine trials (firewall, mDNS) have to be done by hand.

## 11. Phase 0: validate the need with SSH forwarding

OpenSSH can forward a Unix socket. Forward machine B's FEditor socket to machine A and point `--instance` at it, **with no code change** (how it works today: see [cli-ipc](cli-ipc.en.md#7-the-transport)):

```
# Machine A: turn B's "default" instance into a local "hostB" instance
ssh -N -o StreamLocalBindUnlink=yes \
    -L $XDG_RUNTIME_DIR/feditor-<A-user>-hostB.sock:/run/user/<B-uid>/feditor-<B-user>-default.sock \
    user@B

# In another terminal
feditor terminal send --instance hostB -t review "hello" -e
```

- SSH takes care of authentication and encryption.
- **Limits**: the server requires the user name on the first line to equal its own, so **the user names on the two machines must be the same**, otherwise the handshake is refused; a tunnel has to be opened first.

**Test results (2026-12-09, Linux aarch64, OpenSSH 9.6, FEditor 0.23.0)**

Setup: a private sshd (port 2222, throw-away keys) on the same machine stands in for the "remote", so this verifies the **forwarding mechanism and the protocol handshake**, not a real network between two machines.

| Item | Result |
|---|---|
| Sending locally (control) | works |
| Forwarding the socket with `ssh -L`, then `--instance hostB` with text plus Enter | **works**, the command runs in the remote terminal |
| `terminal list` through the tunnel | works, lists the remote terminals |
| Sending 3000 characters through the tunnel | works, received in full |
| Sending to a terminal that does not exist | reports "terminal not found", exit code 1; the error message comes back correctly |
| Sender account differs from the server's account | **fails**: "FEditor did not respond", nothing runs (as predicted) |
| Sending after the tunnel is gone | "FEditor is not running, cannot send", exit code 1 |

- The local path of the tunnel uses the **sender's** user name (`feditor-<sender user>-<name>.sock`) and the remote path the **server's**; the file names match up even when the names differ, but the user name in the handshake differs and is still refused.
- After a tunnel dies the local socket file is left behind, so use `-o StreamLocalBindUnlink=yes` to let the next one recreate it; a leftover file never misdelivers, it only yields "not running".
- **Not verified**: a real network and firewall between two machines, Windows OpenSSH with Unix-socket forwarding, and macOS.

## 12. Open questions

| Question | Options |
|---|---|
| What is the real need? | AI assistants on several machines talking to each other, or a person sending one line from another machine? The latter is already covered by SSH |
| Strength and flow of the pairing code | 6 digits with an attempt limit, or both sides showing a phrase to compare (like Bluetooth SAS)? |
| Can a remote open a new terminal | Refuse by default (recommended); offer an option or not |
| Default of the per-terminal switch | All off (safest), or a master switch "paired machines may send into every terminal" |
| Port | One fixed default that can be changed; search upwards automatically when it is taken? |
| IPv6 | IPv4 only in the first version? |
| Where the machine key lives | A file in the config folder (mode 0600), or the system keychain? |
| Compatibility with the `from` / `to` prefix | After adding `@machine`, must parsing by older versions (assistants replying from the prefix) keep working? |

---

**Related documents**: [Command line and single-instance communication](cli-ipc.en.md) | [What you need to know to build a terminal](terminal-guide.en.md) | [README](../README.en.md) | [繁體中文版](lan-messaging.md)
