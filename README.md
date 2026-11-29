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

## First launch and the website

The first time Pitcrew opens it asks three things: why you're here, what you want out of it (more FPS, less stutter, faster loading, less clutter, or a game that got slow) and how far tweaks may go (safe, balanced or everything). That decides what the Tweaks screen shows first and which tab you land on. You can change it later in Tweaks.

A one-page site lives in [`docs/`](docs/index.html). To publish it, open the repo's *Settings > Pages* and choose *Deploy from a branch*, branch `main`, folder `/docs`.

## Game recipes

On the Tune tab, picking a game that Pitcrew has community advice for (Minecraft, CS2, Apex, Dota 2 so far) shows a *Community recipes* card: exact launch options or Java flags with a Copy button, where to paste them, who wrote them and how much evidence there is. Pitcrew never edits a launcher or game file for you. Recipes live in `assets/game_recipes.json`, so adding a game is a pull request with a link to the source.

## What it does

Pitcrew opens as a small window (about 480 x 800) with three main screens and a *More* menu.

| Screen | What you get |
|---|---|
| **Tune** | Your games, shown with their real icons. The first time a game runs, Pitcrew checks it straight away (which drive it's on, whether Defender scans it while loading, crashes, free space) and offers fixes, instead of waiting until it has learned the game's loading times. Live FPS and 1% lows while you play. **Auto-tune**: tests each instant performance tweak in three alternating rounds (without, with, with, without...) and keeps it only if the game is faster in every round, so the big moment-to-moment swings of online games cancel out. It also spots a frame cap (V-Sync or a game limit), where only the 1% lows can improve. Tweaks that need a restart are listed separately to apply and compare afterwards. |
| **Tweaks** | Over 100 tweaks in six groups (FPS, latency, loading, security trade-offs, privacy, debloat): Pitcrew's own, gaming tweaks collected from tuning repos such as [valleyofdoom/PC-Tuning](https://github.com/valleyofdoom/PC-Tuning), and a vetted part of [Chris Titus Tech's winutil](https://github.com/ChrisTitusTech/winutil). They are ranked by FPS gain, each with Enable and Disable. A gain measured by Pitcrew's own auto-tune on your PC comes first; otherwise a range published elsewhere is shown, named and marked as a claim that wasn't measured on your PC. Each one is labelled with what testing says (measured gains, depends on the PC, or no effect in tests), when it takes effect, and what it costs. Pitcrew records your real previous values before changing anything, and one click puts them back. Tweaks with a security cost ask first. |
| **Restarts** | Every tweak says whether it works instantly or needs the game or PC restarted. Changes waiting for a restart are listed in a banner with a *Restart now* button. |
| **PC** | Your hardware at a glance, recommendations and health findings. |
| **Overlay** | Button in the top bar. A small always-on-top box with FPS, 1% low, CPU and GPU load (and GPU temperature on NVIDIA). It doesn't take clicks, and it can't draw over exclusive-fullscreen games, so use borderless or windowed. |
| **More** | Recommendations, Health, Game Doctor, Live monitor (with a driver-latency check like LatencyMon's), Disk space, Startup manager (Run keys, Startup folders and sign-in scheduled tasks, like Autoruns), Community fixes, Drivers, Tools, Guides. |

**What auto-tune never does:** it only tries performance tweaks that work immediately and have no security cost. Mitigations, VBS, Defender, telemetry and debloat tweaks are available in the Tweaks screen, but only when you click them.

**Needs administrator:** live FPS and auto-tune read Windows' frame-timing events, which only administrators can do, and most tweaks change system settings. Pitcrew offers a "Restart as administrator" button, and the installer has an "always start as administrator" option.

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
- [Evetech's gaming guide](https://www.evetech.co.za/optimize-windows-11-gaming/e/3784): separates tweaks that move FPS from placebos. Its FPS figures are the shop's own workshop claims, not independent tests, so Pitcrew shows them only as named claims, never as measured results.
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
