# Wheretago's Storage Manager

A local, open-source disk space manager for Windows. It treats every installed game and app as **one item**, so you see what really uses your space.

[![Watch the one-minute video](docs/showcase.jpg)](https://cdn.jsdelivr.net/gh/wheretagodev/Wheretagos-Storage-Manager@main/docs/showcase.mp4)

**[▶ Watch the one-minute video](https://cdn.jsdelivr.net/gh/wheretagodev/Wheretagos-Storage-Manager@main/docs/showcase.mp4)** (with sound)

![The first page](docs/screenshots/1-home.jpg)

## Install
**[Download the installer](https://github.com/wheretagodev/Wheretagos-Storage-Manager/releases/latest/download/Wheretagos-Storage-Manager-Setup.exe)** (about 3 MB, Windows 10 and 11, 64-bit) and double-click it. It asks one thing (a desktop shortcut or not), needs no administrator, and opens the app when it is done. After that the app updates itself: it asks GitHub for a newer version every few hours and installs it while its window is closed, or when you press *Update now*. You can switch that off in Settings.

The installer is not signed, so Windows may show "Windows protected your PC". *More info*, then *Run anyway*, starts it. If you would rather not, [build it yourself](#build-from-source).

| | |
|---|---|
| ![What takes space](docs/screenshots/5-space.jpg) | ![Clean up](docs/screenshots/6-clean.jpg) |
| ![Sort files](docs/screenshots/3-sort.jpg) | ![Sort with AI](docs/screenshots/4-ai-sort.jpg) |
| ![Tidy up](docs/screenshots/2-tidy.jpg) | ![Free up RAM](docs/screenshots/7-ram.jpg) |

The files and apps in these pictures are made up. See [PLAN.md](PLAN.md) for the roadmap.

## What works now
- **Home**: your drive as a ring, coloured by what fills it, beside the four things to do (clear cache, smart clean, free up RAM, tidy up files) and a few shortcuts. Tidying shows where each kind of file goes (and lets you change it), asks up to three one-tap questions and can be undone. Folders are named in plain words; full Windows paths are a setting.
- **Search** (Ctrl+F): any file or folder of the last scan by parts of its name, accents or not.
- **Preview**: Space (or right click) on a file shows pictures, the first page of a PDF, a frame of a video or the text of a document, without opening it. It is made when you ask, in a separate process that closes right after. Files that are only in the cloud are not downloaded for it.
- **Smart clean**: estimates how much can go and walks you through it (cache, old installers, unused apps, big files, copies, leftovers, Recycle Bin), one question at a time.
- **What grew**: compares a scan with earlier ones and lists what got bigger.
- **Auto-sort** (off by default): new files in Downloads go to their folder a day after they arrive. A day of it is one entry to undo.
- **Learns your corrections**: move a sorted file to another folder, or pick "Always put files like this in…", and files with the same start of name, or of the same type from the same site, go there from then on. Settings lists what it learned.
- **Keep and lock**: star anything the app keeps suggesting and it moves to the bottom, never ticked. Lock a file or folder and the app refuses to move, sort or delete it.
- Drive overview with used/free bars.
- Fast scan as administrator: reads the NTFS Master File Table (a 1.7M-file drive in ~17 s). Without admin, a parallel folder walk.
- A drive is read once and every page uses that read for up to 6 hours. *Look again* reads it anew.
- Detects Steam, Epic and GOG games and programs from the Windows uninstall list. Each one shows up as a single block.
- AppData, ProgramData and saved-game folders are matched to the app they belong to.
- Real Windows icons for apps, drives, folders and file types.
- See the drive by folder or by kind (games, apps, videos, photos, documents and more), with each app's icon in its block.
- Treemap three levels deep, an "In this folder" list and an "Apps & games" list with install and data sizes.
- Right-click any item: Show in Explorer, Open folder, Look inside only this folder, Keep, Lock, send to the cloud, Copy path.
- **Clean up**
  - Suggested: what to remove first, with the reason for each. Only caches and old installers are ticked.
  - Unused stuff: apps and games you stopped using (uninstall in one click) and big loose files (to the Recycle Bin).
  - Junk & caches: temp files, GPU shader caches, browser and app caches, crash dumps, Windows Update downloads, and the Recycle Bin.
  - Duplicates: identical files outside apps; the newest copy is kept.
  - Leftovers: data folders that uninstalled apps left in AppData and ProgramData.
- **Sort files**: gathers PDFs, documents, photos, screenshots, videos, installers or archives into one folder, `Files` on your Desktop or any other you pick, with a folder inside per kind and year. Files on another drive stay on it, in its own `Files`. They are picked by the folder they sit in. Take only loose files or every one, per year or all together. "By name" groups files that start the same (`Math_1`, `Math_2`). Ignore any folder. Send each kind to any folder you pick. Preview first, undo any run.
- **Sort with AI**: school work, official documents, receipts and so on. Uses Claude Code or Codex when installed (with their own login), or any chat: copy the question, paste the answer. If the login ran out, its sign-in page opens and the sort goes on after it. Folders can be per topic, or per topic and year. Only file names are sent, only when you ask, and you see the folders before anything moves. **Deep** sends the first lines of each document and the site it came from too, with e-mails and long numbers hidden; what is in pictures, videos and locked files is never read.
- **Move apps** to another drive with a link left behind, so shortcuts keep working. Every file is checked by hash, the old copy stays until you have tried the app, and apps known to break (services, drivers, shared Windows folders) are refused. Steam games move to the Steam library on the other drive.
- **Free up RAM**: RAM by app, a polite close (never forced), startup apps, and a gaming mode that picks the big apps you do not need (or your own list), closes them and opens them again after.
- **Cloud**: browse, sort and delete what is in Google Drive and OneDrive, see how much it takes, and pick a favourite. It moves a file into your OneDrive or Google Drive folder and frees the local space only once it is uploaded. Uses their own desktop apps.
- **Minigame** while a drive is scanned: the pig is already searching, and the first key or click starts a round. WASD, the arrows or a held right click to move, hold to shoot, powerups and tougher enemies. It has nothing to do with the scan or your files.
- Borderless (default), normal or full screen window (F11).
- Tray icon, low-space alerts, start with Windows.
- Night (default) and light themes, English and Spanish (it starts in the language of Windows).

Nothing inside an app's folder, Windows, Program Files or AppData (except the listed caches) is ever offered for deletion or moving. Everything runs locally, apart from the check for updates, which sends nothing about you or your files. Only an AI sort you ask for sends anything: the names of the loose files, and their first lines if you choose Deep.

## Build from source
Requirements: Rust (MSVC toolchain), Node.js 20+, Visual Studio C++ Build Tools.

```powershell
cd app
npm install
npm run tauri dev
```

Run the core tests:

```powershell
cargo test -p wsm-core
```

## License
MIT
