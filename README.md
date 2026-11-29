# Pitcrew

A Windows tool that tells you the truth about your PC and fixes what is actually fixable.
No "driver updater" junk, no fake scans, no upsell. Every finding says what it saw, how sure it is, and what the trade-off is.

> Built with Rust and egui. Everything runs on your PC; nothing about it is uploaded.

## Get it

**Installer (recommended).** Download `Pitcrew-Setup-<version>.exe` from the [Releases page](https://github.com/TeknoGod/PitCrew/releases) and run it. It installs to `C:\Users\<you>\AppData\Local\Programs\Pitcrew` by default (no admin needed, and Pitcrew can update itself there), or choose *all users* in the setup dialog for `C:\Program Files\Pitcrew`. You get a Start menu entry, an optional desktop shortcut and a normal uninstaller in *Settings > Apps*. There's an optional "always start as administrator" box, which tweaks, driver installs and frame capture need.

**Portable.** Download `pitcrew.exe` instead and run it from anywhere; right-click and choose **Run as administrator** for the features that need it.

Windows SmartScreen may warn about an unknown publisher, because the files aren't code-signed. Click *More info*, then *Run anyway*.

Uninstalling removes the program but leaves your game history and settings in `%APPDATA%\Pitcrew`; delete that folder too if you want everything gone.

Pitcrew checks GitHub for new releases when it starts and shows an **Update now** button. It only installs a download that comes from this repo's releases **and** matches the SHA-256 checksum GitHub published for it. Use `--no-update-check` to turn the check off.

## What it does

| Tab | What you get |
|---|---|
| **Overview** | Your hardware at a glance: CPU, RAM (and whether it runs at its rated speed), GPU, drive type, power plan, startup load. |
| **Recommendations** | Plain-language advice from your hardware, including whether Windows 10 or 11 suits this PC better. Each has a severity, a confidence level and the trade-off. |
| **Health** | Reads Windows' own logs for the last 30 days: graphics-driver crashes, hardware (WHEA) errors, disk errors, unexpected shutdowns, blue screens, repeat app crashes. Also drive health, what's using RAM/CPU now, and a timeline of what changed recently. |
| **Game Doctor** | "It ran great before and now it lags." **Pitcrew watches for games automatically while it's open.** It measures how long each game takes to load, remembers it, and tells you when loading gets much slower than your own usual, with a list of what changed on the PC since the last normal session. You can also type any program's name for a full check: where it's installed (SSD or HDD?), disk, CPU, RAM and Defender activity, crashes. |
| **Community fixes** | Fixes people found on GitHub and forums, matched to your GPU, with symptoms, risk and how to undo. Includes the MPO fix for flicker and alt-tab stutter (see [MPO-GPU-FIX](https://github.com/RedDot-3ND7355/MPO-GPU-FIX)). |
| **Drivers** | Driver age per GPU, links to the official vendor pages, and one-click installs from Windows Update or approved vendor packages via winget. |
| **Live monitor** | Built in: CPU, memory and GPU right now, with throttling warnings (NVIDIA cards via `nvidia-smi`). Doesn't show CPU temperature, because Windows doesn't expose it without a kernel driver, which Pitcrew won't install. |
| **Disk space** | Built in, read-only: which folders use your space, click to drill down. Replaces WinDirStat/TreeSize for the "my drive is full" case. |
| **Startup manager** | Built in: everything that starts with Windows, what each entry actually is (a program, leftover, or just an analytics ID), publisher and signature. Turn off the way Task Manager does, or remove with a backup you can restore. |
| **Tools for your PC** | Only things Pitcrew can't do itself: vendor tools (NVIDIA App, Samsung Magician, SeaTools...), HWiNFO for temperatures, DDU for clean GPU reinstalls, and more. |
| **Safe tweaks** | Small, single-purpose changes that can be reverted to your exact previous value (power plan, Game Mode, background game recording, mouse acceleration, transparency, MPO). Pitcrew reads the real state first, so anything already set (by you, Windows or another tool) is shown as **Already on** and is never offered again or touched. |
| **Guides** | Step-by-step guides the findings link to: XMP/EXPO, SSD upgrade, clean driver install, Defender exclusion, RAM test and more. |

## How the game watcher works

- Games are recognised by where they are installed (Steam, Epic, GOG, Riot, Xbox, EA, Ubisoft, Nexon). You can add names of your own, such as `maplestory`.
- Every two seconds it reads the game's CPU, memory and disk reads, using light native calls, so the watcher doesn't add to the lag it is looking for.
- A "load" is the first burst of heavy disk reading after the game starts. Once there are three sessions of a game, a load that is both 50% slower than your median and at least 10 seconds slower is flagged.
- Sessions are saved in `%APPDATA%\Pitcrew\sessions.json` (newest 30 per game). Nothing leaves your PC. You can turn watching off in Game Doctor.
- It can't know how a game loaded before Pitcrew started watching, so the first few sessions only build the baseline.

## Experimental: see what the game itself is doing

Off by default. Turn it on in **Game Doctor**. For about 30 seconds it reads Windows' own performance data for the game's process (GPU use, video memory, its busiest CPU thread, disk and memory pressure) and names the bottleneck with the numbers that prove it: *GPU-bound*, *one CPU thread maxed*, *disk*, *memory*, or *nothing on this PC is the limit*.

With **Also record real frame times** it also captures average FPS, 1% and 0.1% lows and stutters through [PresentMon](https://github.com/GameTechDev/PresentMon) (Intel, MIT license). Pitcrew downloads it once from its official releases, checks the SHA-256 GitHub publishes for the file, and needs to run as administrator for it.

Every capture is saved (`%APPDATA%\Pitcrew\captures.json`), so the next one shows a **measured before/after**, for example `Average 52 -> 61 FPS (+17%)`, together with which Pitcrew tweaks changed in between. Compare like with like: same place in the game, same settings.

Pitcrew never injects code into a game and never reads its memory. Even so, some online games' anti-cheat is strict about any monitoring tool, so check the game's rules first. This feature is experimental and untested against every game and every PresentMon version.

## Where the advice comes from

Pitcrew's advice is checked against careful public sources rather than "optimizer" folklore, and it says when a claim is only a source's own estimate:

- [valleyofdoom/PC-Tuning](https://github.com/valleyofdoom/PC-Tuning): evidence-oriented, and repeatedly says to benchmark each change. This is why Pitcrew has a *measure first* guide and a before/after capture instead of promising FPS.
- [Evetech's gaming guide](https://www.evetech.co.za/optimize-windows-11-gaming/e/3784): separates tweaks that move FPS from placebos. Its FPS figures are the shop's own workshop claims, not independent tests, so Pitcrew doesn't repeat them as promises.
- [Windows Central's 21 gaming tweaks](https://www.windowscentral.com/microsoft/windows-11/my-top-21-ways-to-improve-windows-11-to-increase-gaming-performance-without-hardware-upgrade): the per-game GPU, storage, startup and driver advice.

What Pitcrew **deliberately does not do**: disable telemetry or services, apply registry "ultra performance" packs, run debloat scripts, turn off Defender, or "clean" RAM. Published testing found no measurable FPS effect from these, and some break Windows Update or the Store. The *Tweaks that don't help* guide explains each one.

## Memory use

Pitcrew sits at a flat ~135 MB when idle (measured over a minute: no growth, constant threads and file handles). While watching a game it keeps at most 4,000 samples per session (the loading phase at full resolution, the rest thinned out), and the history files are capped, so memory stays bounded however long a game runs.

## Safety, in plain words

- **Nothing runs without you clicking it.** Scans only read. Changes need a button press, and installs ask for confirmation.
- **Reversible by default.** Tweaks store your previous value under `HKCU\Software\Pitcrew` so Revert restores exactly what you had. The one exception (temp-file cleanup) is labelled "cannot be undone".
- **Restore points.** Tweaks and installs can create a System Restore point first.
- **Driver installs use two routes only:** Windows Update (Microsoft-signed) and a short allowlist of vendor packages through winget, which verifies the installer's hash. Pitcrew never downloads an installer from an address it builds itself.
- **No guessing dressed up as fact.** Event counts are facts from your logs. Causes are listed as possibilities, and findings carry a confidence level. If nothing on your PC explains a problem, it says so.
- **Not a registry cleaner, not a "booster".** Things that sound impressive but do nothing are deliberately left out.

## Bundled software

The release build bundles [PresentMon](https://github.com/GameTechDev/PresentMon) (MIT, Intel) for deep capture, fetched from its official releases and checked against GitHub's published checksum during the build. Its licence text is in `THIRD-PARTY.txt`. If that fetch ever fails, Pitcrew downloads it the first time you use deep capture, with the same checksum check.

## Build it yourself

You need [Rust](https://rustup.rs) and, on Windows, the Visual Studio C++ build tools.

```
cargo run --release            # run
cargo run --release -- --demo  # run with sample data (works on any OS)
cargo run --release -- --report --demo   # text report, no window
cargo run --release -- --demo --tab=game # open a given tab (overview, recs, health, game, community, drivers, tools, tweaks, guides)
cargo test
```

Or let GitHub build it: push to `main` and download `pitcrew-windows` from the Actions run.

## Releasing a new version

1. Raise `version` in `Cargo.toml` (for example `0.3.0`) and push to `main`.
2. On GitHub open **Actions > Build Pitcrew > Run workflow**, tick **Publish a GitHub release**, and run it.
   (Pushing a `v0.3.0` tag does the same thing.)
3. The workflow builds and tests on Windows, then publishes release `v0.3.0` with `pitcrew.exe`.
4. Copies of Pitcrew that are already installed offer the update on their next start.

## Adding to it

- New community fix: add an entry to `FIXES` in `src/community.rs`.
- New guide: add one to `GUIDES` in `src/guides.rs`.
- New hardware-matched tool: add it in `src/tools.rs`. If it can be installed with winget, also add its package ID to `ALLOWED_WINGET` in `src/install.rs`.
- Windows-version facts that go stale (end-of-support dates) are marked in `src/rules.rs`.

## Honest limits

- Windows only. Everything is read through PowerShell and Windows' built-in APIs.
- It can't see inside a game, so Game Doctor reports what the PC was doing, not what the game was doing.
- Temperatures and clocks need a sensor tool. Pitcrew points you to HWiNFO rather than guess.
- Pitcrew is unsigned, so Windows warns on first run.
- The app has no console window. If it ever crashes, it leaves a note at `%APPDATA%\Pitcrew\crash.log`; send me that.
