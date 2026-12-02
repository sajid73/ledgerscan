# Register Scanner

Windows desktop app for digitising CPA stock register books. Scan pages with a USB flatbed scanner, tag each page with its page number and part number, then verify the consumption transactions that Gemini extracts from the image. Everything can be exported to one Excel workbook.

The plan and the decisions behind it are in the CNS project doc `register-scanner-app-plan.md`. The current build status is in `register-scanner-build-status.md`.

## Contents

1. [How it works](#how-it-works)
2. [Project layout](#project-layout)
3. [Prerequisites](#prerequisites)
4. [Setup for development](#setup-for-development)
5. [Building the installer](#building-the-installer)
6. [Setup on the client's PC](#setup-on-the-clients-pc)
7. [First run and daily use](#first-run-and-daily-use)
8. [Where data is stored](#where-data-is-stored)
9. [Tests](#tests)
10. [Troubleshooting](#troubleshooting)
11. [Not built yet](#not-built-yet)

## How it works

- **Scanning** needs no internet. The operator scans a page, types the page number and part number (both required, both text such as `17A`), and saves. The image is saved as `PN <part number>.jpg`; further images of the same part number become `PN 101 (1).jpg`, `PN 101 (2).jpg`, and so on.
- **Verification** is a separate mode. When a page is opened and has no transactions yet, the app sends the image to Gemini with the saved instruction and shows what comes back. The verifier corrects the rows and clicks **Mark Verified**. Nothing is verified automatically.
- **API keys** rotate: the app uses one key until it hits its daily limit, then moves to the next. Server and network errors are retried on the same key (default: 5 attempts, 10 seconds apart) before moving on. The status panel shows what is happening, and the user can always click **Try again now** or **Cancel** and enter the rows by hand.
- **Settings** (root folder, API keys, instruction, equipment list, required fields, retry rules) are behind a password.

## Project layout

| Path | What it is |
|---|---|
| `crates/domain` | Types and rules: natural sort key, file naming, verification rules, part number suggestions, export row types |
| `crates/store` | SQLite storage: one `book.db` per book folder, the app database, folder and rename safety |
| `crates/extract` | Gemini request and response, error classification, API key pool, retry and rotation engine with live status events |
| `crates/xlsx` | Excel export (3 sheets) and equipment list import |
| `crates/scan` | Scanner interface, demo scanner, WIA scanner (PowerShell bridge, Windows only) |
| `crates/engine` | The application logic: settings, password gate, key storage, extraction, and `Session` (every UI command) |
| `crates/cli` | `regscan` support tool: `hash-password`, `check-password`, `scanners`, `books` |
| `app/ui` | Svelte 5 + Vite + TypeScript user interface, with a built-in demo backend for browser preview |
| `app/src-tauri` | Tauri 2 shell: thin wrappers that call `engine::Session` |
| `scripts/build-windows.ps1` | One-command build of the installer |

## Prerequisites

### A. On the build / development PC

You need these to run the tests, preview the UI, or build the installer. Use Windows 10 or 11, 64-bit. Allow about 10 GB of free disk space and an internet connection for the first build (it downloads packages).

| # | Software | Why | How to get it |
|---|---|---|---|
| 1 | **Git** | Get and push the source | git-scm.com, default options |
| 2 | **Visual Studio Build Tools 2022** with the workload **"Desktop development with C++"** | Rust on Windows needs the Microsoft C++ linker | Microsoft "Build Tools for Visual Studio 2022" installer; tick the workload, install, restart |
| 3 | **Rust** (stable, MSVC toolchain) | Compiles the backend | Download `rustup-init.exe` from rustup.rs, accept the defaults. Check with `rustc --version` |
| 4 | **Node.js 20 LTS or newer** (includes npm) | Builds the user interface | nodejs.org, LTS installer. Check with `node -v` |
| 5 | **WebView2 Runtime** | The app window | Already included in Windows 11. On Windows 10 install the "Evergreen" runtime from Microsoft |
| 6 | **A code editor** (optional) | Reading and changing code | Visual Studio Code, with the `rust-analyzer` and `Svelte for VS Code` extensions |
| 7 | **The scanner's driver** (only to test real scanning) | Makes the scanner visible to Windows | From the scanner manufacturer |

After installing 2 to 4, open a **new** PowerShell window (or restart) so the programs are found, then check:

```powershell
git --version
rustc --version
cargo --version
node -v
npm -v
```

All five must print a version.

You do **not** need a Gemini API key to build or run the tests. You need one only to extract real pages.

### B. On the client's PC

| # | Requirement | Notes |
|---|---|---|
| 1 | Windows 10 or 11, 64-bit | |
| 2 | **WebView2 Runtime** | Included in Windows 11. On Windows 10 the installer downloads it (needs internet once), or install it beforehand |
| 3 | **USB flatbed scanner with a Windows (WIA) driver** | Install the manufacturer's driver. Check that **Windows Fax and Scan** can see the scanner and scan a test page. If it can, the app can |
| 4 | **Internet access** | Needed only for extraction (verification mode). Scanning works offline |
| 5 | **Gemini API keys** | One or more, from Google AI Studio. They can come from different Google projects |
| 6 | **The equipment list** as an Excel file (`.xlsx`) | One column with the equipment numbers, for example `RST-4527` |
| 7 | **A local folder with enough free space** for the scans | For example `D:\CPA\Register Books`. Avoid network shares and cloud-synced folders such as OneDrive, which can lock or corrupt the book databases |
| 8 | **The Settings password** | Chosen by you when you build the installer |

The client's PC does **not** need Rust, Node.js, Git or Visual Studio.

## Setup for development

### 1. Get the code

```powershell
git clone <your-repository-url> register-scanner
cd register-scanner
```

### 2. Preview the user interface in a browser (no scanner, no keys)

This is the quickest way to see and change screens. It uses demo data.

```powershell
cd app\ui
npm install
npm run dev
```

Open the address it prints (normally `http://localhost:1420`). The Settings password in preview mode is `change-me-now`.

Add a scenario to the address to see each extraction state, for example `http://localhost:1420/?scenario=server_error&wait=4`:

`ok` (default), `server_error`, `daily_limit`, `all_failed`, `no_internet`, `all_unavailable`, `model_not_found`, `bad_answer`, `invalid_key`, `empty`. The `wait` value is the seconds between retries.

Before committing UI changes run:

```powershell
npm run check
npm run build
```

### 3. Run the backend tests

From the project root:

```powershell
cargo test --workspace
```

The first run downloads and compiles packages and can take several minutes. All tests should pass.

### 4. Run the full desktop app in development mode

```powershell
cargo install tauri-cli --version "^2" --locked     # once
cd app\src-tauri
cargo tauri dev
```

This opens the real app window with hot reload for the UI. Without a scanner, point the app at a folder of page images so it can "scan" them:

```powershell
$env:REGSCAN_DEMO_IMAGES = "D:\test-pages"      # a folder with .jpg or .png files
cargo tauri dev
```

Each press of **Scan page** then returns the next image from that folder.

In development builds the Settings password is `change-me-now`.

### 5. Useful support commands

```powershell
cargo run -p regscan-cli -- scanners                      # list scanners Windows can see
cargo run -p regscan-cli -- hash-password "my password"   # print a password hash
cargo run -p regscan-cli -- check-password "my password"  # does this build accept it?
cargo run -p regscan-cli -- books "D:\CPA\Register Books" # list books under a root folder
```

## Building the installer

Do this on the build PC (prerequisites in section A).

```powershell
Set-ExecutionPolicy -Scope Process Bypass
.\scripts\build-windows.ps1 -Password "your long settings password"
```

What the script does:

1. Creates an Argon2id hash of your password and builds it into the app. Only the hash is stored, not the password.
2. Checks that the build accepts that password.
3. Runs all tests.
4. Builds the user interface.
5. Installs the Tauri command-line tool (once) and builds the installer.

The first build takes roughly 15 to 30 minutes.

When it finishes, the installers are in `app\src-tauri\target\release\bundle\`:

- `nsis\Register Scanner_0.1.0_x64-setup.exe`: use this one
- `msi\Register Scanner_0.1.0_x64_en-US.msi`: alternative

Notes:

- **Without the script the app accepts the development password `change-me-now`.** Always build client installers with your own password.
- Choose a **long** password (a sentence). Someone holding the program file can try to guess a short password offline.
- Changing the password later means building a new installer. Keep the password somewhere safe.
- Do not commit the real password to Git.

## Setup on the client's PC

1. Make sure the prerequisites in section B are met. Check that Windows Fax and Scan sees the scanner.
2. Copy the `-setup.exe` to the PC (USB drive or network share).
3. Double-click it. Windows may show a blue **"Windows protected your PC"** screen because the installer is not code-signed. Click **More info**, then **Run anyway**.
4. Follow the installer. Start **Register Scanner** from the Start menu.
5. Do the first run steps below.

To update, run a newer installer over the old one. Books and settings are kept because they are stored outside the program folder.

## First run and daily use

### First run (once per PC)

1. Open **Settings** and enter the password.
2. **Root folder**: choose the folder where all register books will live, for example `D:\CPA\Register Books`, and click **Save settings**.
3. **API keys**: paste each key and click **Add key**. Give them names if you like.
4. **Equipment list**: click **Choose Excel file**, pick the file, select the column that holds the equipment number, and click **Import equipment list**.
5. **Instruction**: read the built-in instruction. Change it only if needed; each change is saved as a new version.
6. Check the **model name** (default `gemini-3.5-flash-lite`), the **required fields**, and whether quantities are **whole numbers** or fractional.

### Daily use

1. **Home** → **Create Register Book** (the name becomes a folder).
2. **Open** the book → **Start Scanning**. Place a page on the glass, click **Scan page**, look at the image, type the **Page no** and **Part no**, then click **Save and next** (or press Ctrl+Enter).
3. **Complete** returns to the book view. **Start Verification** opens the verification screen.
4. In verification, check the extracted rows against the image, fix them, and click **Mark Verified**. If extraction fails, use **Try again now**, or **Cancel** and enter the rows by hand.
5. **Home** → **Export to Excel** writes one workbook with all books.

To move everything to another PC, close the app and copy the whole root folder. On the other PC choose that folder as the root folder in Settings.

## Where data is stored

| Data | Location |
|---|---|
| Page images and each book's database | `<root folder>\<book name>\` (`book.db`, `PN 101.jpg`, ...) |
| Settings, instruction versions, equipment list, key names and status | `%APPDATA%\bd.gov.cpa.registerscanner\app.db` |
| API key secrets | Windows Credential Manager (entries named `regscan-register-scanner`) |

The root folder holds only books and images, so it is safe to copy. API keys and the password are not in it.

## Tests

- `cargo test --workspace`: backend and logic tests (more than 100)
- `cd app\ui; npm run check; npm run build`: UI type check and build

## Troubleshooting

| Problem | What to do |
|---|---|
| `link.exe not found` or linker errors during the build | Visual Studio Build Tools with "Desktop development with C++" is missing. Install it and restart |
| `cargo` or `node` is "not recognized" | Open a new PowerShell window, or restart the PC |
| Build script says scripts are disabled | Run `Set-ExecutionPolicy -Scope Process Bypass` first, in the same window |
| `git add` says `app/ui/` does not have a commit checked out | A stray `.git` folder is inside `app\ui`. Delete it: `Remove-Item -Recurse -Force app\ui\.git` |
| Git warns "LF will be replaced by CRLF" | Harmless. Optional: `git config core.autocrlf true` |
| Home shows the scanner as "Not connected" | Switch it on, check the USB cable, install the driver, and confirm Windows Fax and Scan sees it. Then click **Check scanner** |
| Scan fails with "busy" or "problem" | Close other scanner software, close the scanner lid, and try again |
| Extraction says "No API key is set up" | Add a key in Settings |
| Extraction says "The model is not available" | Change the model name in Settings |
| A key shows "Daily limit" | It resumes by itself after the reset time shown (Dhaka time). Add another key if you need to continue now |
| A key shows "Invalid" | Edit the key in Settings and paste it again |
| "The file is open in Excel" when exporting | Close the workbook in Excel and click Retry |
| Settings lock again after a few minutes | By design. Enter the password again. The time is a setting |
| Forgot the Settings password | It is built into the installer. Build a new installer with a new password |

## Not built yet

- Thumbnails in the book view (file name and status are shown instead)
- Import of the old `api_keys.json`
- "Copy existing books to a new root folder" helper
- Page number written into the image metadata
- Bengali user interface text
- Backup of book databases

## Status of testing

Logic and screens are covered by automated tests and a browser check. These parts need confirmation on a real Windows PC with the scanner: scanning through WIA (PowerShell bridge), Windows Credential Manager storage, the Tauri app shell build, real Gemini calls, and the installer.