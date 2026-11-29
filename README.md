# Pitcrew

A Windows tool that tells you the truth about your PC and fixes what is actually fixable.
No "driver updater" junk, no fake scans, no upsell. Every finding says what it saw, how sure it is, and what the trade-off is.

> Built with Rust and egui. Everything runs on your PC; nothing about it is uploaded.

## Get it

1. Go to the [Releases page](https://github.com/TeknoGod/PitCrew/releases) and download `pitcrew.exe`.
2. Right-click it and choose **Run as administrator** (needed for tweaks, restore points and driver installs).
3. Windows SmartScreen may warn about an unknown publisher, because the file isn't code-signed. Click *More info*, then *Run anyway*.

Pitcrew checks GitHub for new releases when it starts and shows an **Update now** button. It only installs a download that comes from this repo's releases **and** matches the SHA-256 checksum GitHub published for it. Use `--no-update-check` to turn the check off.

## What it does

| Tab | What you get |
|---|---|
| **Overview** | Your hardware at a glance: CPU, RAM (and whether it runs at its rated speed), GPU, drive type, power plan, startup load. |
| **Recommendations** | Plain-language advice from your hardware, including whether Windows 10 or 11 suits this PC better. Each has a severity, a confidence level and the trade-off. |
| **Health** | Reads Windows' own logs for the last 30 days: graphics-driver crashes, hardware (WHEA) errors, disk errors, unexpected shutdowns, blue screens, repeat app crashes. Also drive health, what's using RAM/CPU now, and a timeline of what changed recently. |
| **Game Doctor** | "It ran great before and now it lags." Type the program's name. It finds where it's installed (SSD or HDD?), watches disk, CPU, RAM and Defender while it runs, looks for crashes, and shows which updates/driver installs/programs landed just before the lag began. |
| **Community fixes** | Fixes people found on GitHub and forums, matched to your GPU, with symptoms, risk and how to undo. Includes the MPO fix for flicker and alt-tab stutter (see [MPO-GPU-FIX](https://github.com/RedDot-3ND7355/MPO-GPU-FIX)). |
| **Drivers** | Driver age per GPU, links to the official vendor pages, and one-click installs from Windows Update or approved vendor packages via winget. |
| **Tools for your PC** | Utilities chosen for your hardware and your findings: vendor tools (NVIDIA App, Samsung Magician, SeaTools...), HWiNFO, CrystalDiskInfo, DDU for clean GPU reinstalls, and more. |
| **Safe tweaks** | Small, single-purpose changes that can be reverted to your exact previous value (power plan, Game Mode, background game recording, mouse acceleration, transparency, MPO). |
| **Guides** | Step-by-step guides the findings link to: XMP/EXPO, SSD upgrade, clean driver install, Defender exclusion, RAM test and more. |

## Safety, in plain words

- **Nothing runs without you clicking it.** Scans only read. Changes need a button press, and installs ask for confirmation.
- **Reversible by default.** Tweaks store your previous value under `HKCU\Software\Pitcrew` so Revert restores exactly what you had. The one exception (temp-file cleanup) is labelled "cannot be undone".
- **Restore points.** Tweaks and installs can create a System Restore point first.
- **Driver installs use two routes only:** Windows Update (Microsoft-signed) and a short allowlist of vendor packages through winget, which verifies the installer's hash. Pitcrew never downloads an installer from an address it builds itself.
- **No guessing dressed up as fact.** Event counts are facts from your logs. Causes are listed as possibilities, and findings carry a confidence level. If nothing on your PC explains a problem, it says so.
- **Not a registry cleaner, not a "booster".** Things that sound impressive but do nothing are deliberately left out.

## Build it yourself

You need [Rust](https://rustup.rs) and, on Windows, the Visual Studio C++ build tools.

```
cargo run --release            # run
cargo run --release -- --demo  # run with sample data (works on any OS)
cargo run --release -- --report --demo   # text report, no window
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
