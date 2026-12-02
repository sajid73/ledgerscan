# Register Scanner

Windows desktop app for digitising CPA stock register books: scan pages with a USB flatbed scanner, tag each page with its page number and part number, then verify the consumption transactions that Gemini extracts from the image.

The plan and every decision behind it are in the CNS project doc `register-scanner-app-plan.md`.

## Layout

| Path | What it is |
|---|---|
| `crates/domain` | Types and rules: natural sort key, file naming, verification rules, suggestions, export row types |
| `crates/store` | SQLite storage: one `book.db` per book folder, app database, folder/rename safety |
| `crates/extract` | Gemini request/response, error classification, API key pool, retry and rotation engine with live status events |
| `crates/xlsx` | Excel export (3 sheets) and equipment list import |
| `crates/scan` | Scanner trait, mock scanner, WIA scanner (PowerShell bridge, Windows only) |
| `crates/engine` | The application: settings, password gate, key storage, extraction orchestration, `Session` (every UI command) |
| `crates/cli` | `regscan` developer tool: `hash-password`, `check-password`, `scanners`, `books` |
| `app/ui` | Svelte 5 + Vite + TypeScript frontend (has a built-in mock backend for browser preview) |
| `app/src-tauri` | Tauri 2 shell: thin wrappers that call `engine::Session` |

## Build on Windows

Needs Rust (MSVC toolchain), Node 20+ and WebView2.

```powershell
.\scripts\build-windows.ps1 -Password "your long settings password"
```

The script stores only the Argon2id hash of the password in the build, runs the tests, builds the UI and creates the installer under `app/src-tauri/target/release/bundle`. **Without it the build accepts the development password `change-me-now`.** Changing the password later needs a new build.

## Try it without a scanner or API keys

- **Browser preview of the UI** (demo data, fake extraction): `cd app/ui; npm install; npm run dev`. Add `?scenario=server_error`, `daily_limit`, `all_failed`, `no_internet`, `all_unavailable`, `model_not_found`, `bad_answer`, `invalid_key` or `empty` to the URL to see each extraction state; add `&wait=4` to shorten the retry wait. Settings password in preview: `change-me-now`.
- **Real app with demo scanner**: set `REGSCAN_DEMO_IMAGES=<folder with page images>` before starting; the app then "scans" those images one by one.

## First run

1. Settings (password) → choose the root folder, add API keys, import the equipment Excel file, review the instruction.
2. Home → Create Register Book → Start Scanning.
3. Book view → Start Verification.

API keys are kept in Windows Credential Manager, not in any database file. Books live in `<root>\<book name>\` with `book.db` and the page images (`PN 101.jpg`, `PN 101 (1).jpg`, ...); copy the whole root folder to move everything.

## Tests

`cargo test --workspace` (104 tests) and, in `app/ui`, `npm run check && npm run build`.

## Not built yet

- Thumbnails in the book view (file name and status are shown instead)
- Import of the old `api_keys.json`
- "Copy existing books to a new root" helper
- Page number embedded in image metadata
- Bengali UI text
- Backup of book databases
