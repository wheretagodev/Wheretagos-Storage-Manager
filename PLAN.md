# Storage Manager — Plan

Decided in the interview of 2026-12-11.

| Topic | Decision |
|---|---|
| Platform | Windows first. The core is built so macOS and Linux can be added later. |
| Stack | Rust core + Tauri 2 desktop app (web UI: Svelte + TypeScript). SQLite (`rusqlite`) for the index, the action journal and settings. |
| Audience | Public release. Fully local: no servers and no accounts. Updates come from GitHub Releases. |
| Deletion | Recycle Bin by default (`trash` crate). Permanent delete only with a second confirmation. |
| Migration | Launcher-native moves where a launcher supports them. Everything else: copy, verify, then leave a junction at the old path. |
| Autosort | Preview plan, then move. Every move is journaled and can be undone. |
| AI | Rules first. Optional AI for unclear cases comes later. |
| Extras in v1 | Duplicate finder, junk/cache cleaner, leftover detector, background watch + alerts. |

## Architecture

```
storage-manager/
  crates/core/      scanner, owners (app/game detection), later suggestions, actions, journal
  app/              Tauri shell (src-tauri) + SvelteKit UI (src)
```

Windows-only code lives in `#[cfg(windows)]` blocks inside `core`. Split it into its own crate when the macOS/Linux port starts.

### 1. Scanner
- **Fast path (admin, NTFS):** read the Master File Table directly. A full drive scans in seconds, as in WizTree.
  - Raw volume reads first; where a security/anti-cheat driver blocks them (error 50, seen on the dev PC), records come one by one through `FSCTL_GET_NTFS_FILE_RECORD` in parallel (C: with 1.7M files: ~17 s).
- **Fallback (no admin, FAT/exFAT, network):** parallel directory walk (`jwalk`).
- Stored per entry: path, size, allocated size, created/modified/accessed times, attributes, owner id.
- Results are cached in SQLite. The NTFS USN journal gives cheap incremental rescans.
- Hard links and junctions are counted once and are never followed into loops.

### 2. Owners: "a game is one thing"
Each folder may belong to an **owner** (an installed app or game). Everything under an owner's root is one unit. Its inner files are never listed one by one.

Sources, in priority order:
1. Steam: `libraryfolders.vdf` + `appmanifest_*.acf` (name, size, `LastPlayed`)
2. Epic: `ProgramData\Epic\EpicGamesLauncher\Data\Manifests\*.item`
3. GOG, EA, Ubisoft, Battle.net, Riot: registry keys and launcher configs
4. Xbox/Microsoft Store: `WindowsApps`. Shown, but marked "managed by Windows": never moved or deleted by us.
5. Windows `Uninstall` registry keys (`InstallLocation`, `DisplayName`, uninstall command)
6. Heuristic: a folder with an `.exe` plus DLLs or data folders and no other owner becomes an "unregistered program".

Later: deep search inside an owner for save files (`%USERPROFILE%\Saved Games`, `Documents\My Games`, `AppData`).

### 3. Protected zones (never suggested, never moved)
`C:\Windows`, `WinSxS`, `System Volume Information`, `$Recycle.Bin`, `pagefile.sys`, `hiberfil.sys`, `swapfile.sys`, driver stores, and the Program Files/ProgramData roots themselves. Also any file a running process holds open.

### 4. Delete suggestions
The units are **whole owners** or **standalone files** (files with no owner). Never a file inside an owner.

Score = size × staleness × category weight. Each suggestion shows its reasons, for example "12 GB, last played 14 months ago".

- Staleness signals: modified/created time, Steam `LastPlayed`, last run time (UserAssist registry; Prefetch with admin), last-access time if Windows records it.
  - Caveat: Windows often stops updating last-access times, so access time alone is not trusted.
- Standalone categories: videos, archives (`.rar`, `.zip`, `.7z`), disk images (`.iso`), installers (`.exe`/`.msi` in Downloads), and large old documents.
- Apps are removed with their own uninstaller (registry `UninstallString` or the launcher), not by deleting the folder.

### 5. Junk / cache cleaner
A list of known safe paths: `%TEMP%`, browser caches, GPU shader caches (NVIDIA/AMD/DirectX), crash dumps, `Windows\SoftwareDistribution\Download`, Delivery Optimization, leftover installers, and old Windows.old (needs admin).

### 6. Duplicate finder
Group by size, then hash the first and last 64 KB, then do a full `blake3` hash. Files inside owners are skipped, so game files are never flagged. Suggestion: keep one copy and send the rest to the Recycle Bin. Hard links are an option later.

### 7. Leftover detector
Folders in `AppData\{Local,Roaming}`, `ProgramData` and Program Files that match no installed owner. Matching uses the publisher/product name. Confidence is shown as low, medium or high, and only "high" is preselected.

### 8. Autosort
- **Rules:** extension or category, size, age, path, name pattern. Example: "all PDFs outside Documents go to `Documents\PDFs\<year>`".
- **Presets:** PDFs, photos by year/month, videos, installers, archives, screenshots.
- **Flow:** build plan, preview (from/to list, conflicts, sizes), execute, write journal. **Undo** reverses a whole run.
- Never touches owners, protected zones, cloud-sync placeholders (OneDrive files-on-demand) or files that are open.

### 9. Migration
- **Launcher-native:** Steam and Epic move or verify flows. Where the launcher cannot be driven safely, we guide the user step by step.
- **Generic:** check free space, then copy, then verify by hash, then rename the source to `*.sm-old`, then create a junction (`mklink /J`). After a test launch, the user confirms and the old copy is deleted. Every step can be rolled back.
- **Disk balancer:** suggests which owners to move so all drives stay under a target fill level.

### 10. Visuals
Per-drive usage bars, a zoomable treemap (owners drawn as single tiles), a category breakdown (games, apps, video, documents…), and a "biggest items" list.

### 11. Watch + alerts
- A tray icon, started with Windows (opt-in).
- Watches free space (threshold alerts) and fast-growing folders, using the USN journal.
- Windows toast notifications.

### Safety rules (whole app)
- Dry-run preview before every destructive action.
- Every action goes into the SQLite journal, with undo where possible.
- Admin is requested only when a feature needs it.
- Never act on files that are open or locked.

## Milestones
| # | Scope | Result |
|---|---|---|
| M0 | Workspace, Tauri shell, CI build | Done 2026-12-11 |
| M1 | Scanner (walk + MFT), owner detection, treemap, drive bars, icons, AppData by app | Done 2026-12-11 |
| M2 | Protected zones, delete suggestions, junk cleaner, Recycle Bin, journal | Done 2026-12-11. Journal is JSON files, not SQLite. Junk cleaning deletes for good (caches), with a confirm step. |
| M3 | Duplicate finder, leftover detector | Done 2026-12-11. Duplicates: size, then first/last 64 KB, then full BLAKE3. Leftovers: AppData/ProgramData folders no app claims, with a confidence level. |
| M4 | Autosort: rules, presets, preview, undo | Presets, preview, undo done 2026-12-11; custom rules not yet. |
| M5 | Migration (generic + junction, then launcher-native), disk balancer | Done 2026-12-11: copy, verify, keep the original as `.sm-old`, junction; confirm or roll back. Steam and Epic games open their launcher's own move. Balancer suggests least recently used apps until the drive reaches the chosen fill. |
| M6 | Tray, watch, alerts | Done 2026-12-11: tray icon, close to tray, start with Windows (hidden), free-space check every 10 min with one notification per drive per day. |
| M7 | Release: installer (NSIS/MSI), auto-update from GitHub Releases, signing, logo | Logo and NSIS/MSI installers done 2026-12-11. Auto-update and signing wait for the GitHub repo and a certificate. |
| M8 | Spanish UI | Done 2026-12-11: English/Español switch in Settings; also night/light/system themes. |
| Later | Optional AI classification, save-file deep search, macOS/Linux | |

## Answered (2026-12-11)
- **Name:** Wheretago's Storage Manager. Logo: pick one of the user's existing logos.
- **License:** open source, published on GitHub (MIT). Code signing via SignPath's free OSS program at release time.
- **UI language:** English first; Spanish later (strings kept in one i18n file from day 1).
- **Admin:** the fast MFT scan may ask for admin; the walk is the no-admin fallback.
- **Stale threshold:** 6 months by default, user-adjustable.

## Second round (2026-12-12)
Decided with the user, built in this order:
1. Fixes: user folders are never treated as a program (a `.vscode` in the profile hid everything below it); detect apps without an install location and Store apps; optional unused filter; hide Google Drive's virtual drive.
2. Sort looks on all drives and groups files by the folder they sit in. Files inside apps and code projects stay untouched.
3. Suggested tab: ranked, with reasons. Caches and old installers are ticked; apps and personal files never are.
4. Click-drag and Alt-click selection; mouse back/forward buttons.
5. Steam games: the app moves the game folder and its manifest to the library on the other drive, with Steam closed. The old copy stays until confirmed.
6. RAM: processes grouped by app, polite close, startup apps, gaming mode (user's own list, polite close, second click reopens; closed apps can be opened again at any time).
7. Cloud: through the installed OneDrive and Google Drive apps, no API. Local space is freed only after the upload is confirmed.
8. Scan game "Defend the scan" with real icons as enemies; action animations.

## Third round (2026-12-12)
Goal: an average person can use all of it without knowing what a path is.
1. Home page with quick clean, quick memory and quick tidy; everything technical stays one click away.
2. Star (bottom of the list, never ticked) and lock (the backend refuses to touch it), saved in `keep.json`.
3. By-kind view of a drive; app icons in the middle of their blocks.
4. Sort: every file or only loose ones, per year or one folder, by name pattern, ignored folders, and inside a cloud.
5. App moves: hash check, journal written before any rename, test launch, and a block list with the reason.
6. Cloud: files managed from the app. The plan size is picked by hand: neither desktop app tells other programs the quota, and an API login was ruled out.
7. Stopping Razer services was measured and skipped: about 105 MB of 16 GB, for a risk of broken peripherals.
8. The pig animations and a new scan game.

## Fourth round (2026-12-12)
Goal: less to read. Decided with the user.
1. Home is four buttons with one short line each; lead texts, badges and paths are gone or in tooltips. Night theme is the default.
2. "Clear cache", "Free up RAM" (never "memory": it reads as storage), "Deep clean" as a guided walkthrough.
3. Quick tidy asks what, Desktop too, and how to arrange. Undo shows that it works, runs once, and a file already back is not a failure.
4. Cloud plan size is detected, which replaces point 6 of the third round: Google Drive's app keeps total and used in its local SQLite file (read with the SQLite that ships with Windows); OneDrive only notes free or paid, so a paid size is still picked by hand.
5. Gaming mode picks apps by itself until the user changes the list. Sort can send files to the cloud.
6. The minigame accepts keys without a scan code (remapping tools send those) and starts on a movement key.

## Fifth round (2026-12-12)
1. "Deep clean" is now "Smart clean", with an estimate of what can go (each file counted once).
2. Each kind of file can go to a folder the user picks (`dests` in `settings.json`), also on another drive: copied, compared, then deleted.
3. Auto-sort Downloads: opt-in, only files that arrive after it is switched on, after ten quiet minutes, never what the user undid.
4. What grew: folder sizes of 30 looks per drive (one per day) in `sizes\`; fast and normal scans are not compared with each other.
5. AI sort: no API key and no server. An installed command-line AI runs without tools, or the user carries the question to a chat. The answer holds only file numbers and folder names, so it cannot name a path.
6. One copy of the app at a time; opening it again shows the one in the tray.
7. Minigame: keys work while Windows reports Ctrl or Alt as held, the page takes the keyboard on start and on click, and a held right click moves too.

## Sixth round (2026-12-12)
1. Everything is sorted into one folder the user chooses before the first file moves (`root` in `settings.json`), by default `Files` on the Desktop, or on the drive itself when OneDrive uploads the Desktop. Its full path is always shown. Other drives use their own `Files`.
2. Deep AI sort, off by default: the first lines of each document and the site it was downloaded from. Windows' own readers do PDFs and old Office files, in a separate process (`--peek`) that may crash or hang without harm. E-mails and long numbers are hidden.
3. Borderless window and F11 full screen; the header then moves the window.
4. One installer, per user, without questions: `installer.nsh` makes Tauri's NSIS installer passive, and it updates what is there. The MSI is gone. Unsigned: a certificate costs money every year.
5. Public on GitHub. A tag `v*` builds and publishes the installer.

## Seventh round (2026-12-12): the first tester
1. Closed as administrator, the app could not be opened again: Windows drops window messages from a normal program to an elevated one. A named event replaces the single-instance plugin, and the workflow checks it on every release.
2. Icons on the home cards and clearer shortcuts; Tidy up says what moves, from where and to where.
3. The installer asks about the desktop shortcut on a first install.
4. Every push to `main` that changes the app is tested, built and published as `0.3.<run number>`; installed copies update themselves from it (`update.rs`).

## Eighth round (2026-12-13): version 0.4
Decided with the user.
1. Home is the drive in the middle, with the four actions beside it, and fills the window. The ring's colours come from the last full scan of each drive and are kept.
2. The scan screen is the minigame, waiting: no lives or score until the player moves or shoots.
3. Preview with Space or right click, in a child process (`--preview`), like the document reader. Search over the last scan.
4. AI sort: signs in by itself when the login ran out (`ai_login` opens the tool's own login), a folder per year inside each topic as a switch, and Deep keeps its button while documents are read.
5. Corrections become rules (`lessons.json`): a moved file is found again by its NTFS file id. Auto-sort waits a day, so a new download stays where people look for it.
6. Borderless is the default window. App icon with a broom. "What's new" once after an update.
7. One read per drive, shared by all pages and kept for 6 hours (`look` in `lib.rs`); "Look again" forces a new one.
8. The minigame asks Windows which keys are down (`game_keys`), because in full screen the page sometimes got none.
9. Drop-down menus are drawn by the page (`Select.svelte`): the native ones did not open on one PC.

## Next (planned 2026-12-13, not started)
**0.5: trust and speed**
1. Faster releases: they take 14 to 19 minutes, and more than half of that is `cargo test` compiling the app a second time. Run it as a parallel job that publishing waits for.
2. Signed installer: apply to SignPath Foundation (free for open source), then sign in the workflow. Only the owner can apply.
3. A test channel: pushes to a `beta` branch publish a pre-release for testers, so `main` reaches everyone only after someone tried it.
4. Spanish tray menu and Windows notifications; they are English only.

**0.6: smarter sorting**
1. Try a real answer from Claude Code and Codex; so far only pasted answers were tried.
2. Deep sort for photos by date and place taken, read on the PC and never sent.

**Later**
- Monthly reminder with what grew and what can go.
- Microsoft Store, if the fast scan (administrator) can be allowed there.

**Waiting for the tester:** closing and reopening as administrator on Windows 11.
