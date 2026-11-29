# Windows pass for 0.22 — for an agent (or a person) on a Windows 11 machine

Everything on `feat/0.21` since v0.21.1 was built and tested on a Mac. The items below touch Windows code paths that **have never run**, or behave differently there. Run them before anything is pushed to `main` (a push to `main` publishes a release).

**How to use this file (agent):** work top to bottom. Each check says what to do, what should happen, and how to confirm it without a person where possible. Record each result in the table at the end of this file (✅ pass / ❌ fail + what you saw / ⏭ not run + why), commit it on `feat/0.21` as `docs(windows): 0.22 pass results`, and **do not push to `main`**. If something fails, write down what happened and the smallest reproduction; fix it only if the fix is obvious and covered by a test. If anything here needs a person (a physical touch, locking the screen), say so in the table rather than skipping silently.

## 0. Setup

```powershell
git fetch origin feat/0.21; git checkout feat/0.21; git pull
npm ci
npm run build                      # tsc + vite; must pass
cd src-tauri; cargo test --lib     # must pass; note the count (Mac: 681 passed, 14 ignored)
cargo build                        # debug app at src-tauri\target\debug\multizone.exe
cd ..
```

- `cargo test --lib` on Windows runs tests the Mac never compiled for real: `util::atomic` (atomic writes, permissions, symlinks — symlink tests may need Developer Mode) and `util::children` (the job object). Record any test that is skipped or fails *only* on Windows.
- **Use a test profile so the real data is never touched:** `$env:MULTIZONE_PROFILE = "winpass"` before launching. Its data lives in `%APPDATA%\com.multizone.desktop\profiles\winpass\`. A profile skips the single-instance hand-off.
- **API for scripted checks:** in the app, Settings → turn on the local API; port is `apiPort` (default 8765), token is `apiToken` in Settings. Then:
  ```powershell
  $H = @{ Authorization = "Bearer <token>" }
  Invoke-RestMethod http://127.0.0.1:8765/api/health
  Invoke-RestMethod http://127.0.0.1:8765/api/chats -Headers $H
  ```
  `GET /api/routes` lists every route.

## 1. Processes left behind after a crash — `src-tauri/src/util/children.rs` (never run on Windows)

Windows puts each child (terminal, MCP stdio server, Claude Code CLI, WSL shell, whisper-server) in a Job Object with `KILL_ON_JOB_CLOSE`, written by hand against kernel32.

1. Launch the debug app (profile `winpass`). Open a chat with the terminal tool and start a long command, e.g. `ping -t 127.0.0.1` (or `powershell -c "Start-Sleep 600"`).
2. Note the child: `Get-CimInstance Win32_Process | ? { $_.ParentProcessId -eq (Get-Process multizone).Id }`.
3. Kill the app hard: `taskkill /F /IM multizone.exe`.
4. **Expected:** the child is gone within a second or two (`Get-Process ping` finds nothing). On the Mac the same is done at the next start instead; on Windows it should be immediate.
5. Also: with an MCP stdio server configured, kill the app hard; its `node`/`python` process should be gone.

## 2. Crash-safe file writes — `util/atomic.rs`

Writes go to a temp file beside the target, then rename over it. On Windows, if the rename fails (file open elsewhere), it **falls back to a plain write**.

1. Ask the agent (any zone with file tools, inside a scratch folder) to `write` a file, then `edit` it. **Expected:** content correct, no `*.tmp`/`.mz-*` leftovers in the folder.
2. Open the same file in another program that holds it open (e.g. `$f=[IO.File]::Open("x.txt","Open","Read","ReadWrite")` in a second PowerShell) and ask for another edit. **Expected:** the edit succeeds via the fallback, or fails with a clear error — never a truncated or empty file. `$f.Close()` afterwards.
3. A read-only file (`attrib +r x.txt`): the edit is refused, the file unchanged.
4. Edit a UTF-8 file with a BOM: the BOM is kept. Edit a Windows-1252/Latin-1 file: refused, file unchanged.
5. CRLF file edited with an LF search block: stays CRLF.

## 3. Large drops by path — c11aa9a (never run on Windows)

1. Make a >256 KB text file (`1..20000 | % { "line $_ some text" } | Set-Content big.log`).
2. Drag it from Explorer onto the composer of a chat.
3. **Expected:** the message carries a note with the file's **path and size**, not the inlined text; the chat's folder list (`GET /api/chats/<id>/paths`) includes the file. A small file (<256 KB) is still inlined.

## 4. Screen-lock relock — `src-tauri/src/screen_lock.rs` (WTS, needs a person)

1. Set an app password, lock a chat, unlock it in the window.
2. Press **Win+L**, sign back in.
3. **Expected:** the chat is locked again (asks for the password). The log has no "no screen-lock relock" warning.
4. With "relock on screen lock" turned off in Settings: it stays unlocked.

## 5. Tray, close and the quick window

1. `closeToTray` on (default): X hides the window, the tray icon brings it back, tray Quit quits.
2. `closeToTray` off: open the quick window once (**Ctrl+Shift+Space**), close it, then close the main window. **Expected:** the process exits (was a bug on all platforms: a hidden quick window kept it alive).
3. Ctrl+Shift+Space opens the quick window from another app; a question gets an answer and is saved as a chat marked Quick.

## 6. Security checks that depend on the platform

These were fixed and tested on macOS (WebKit). WebView2 and NTFS can behave differently.

1. **The file viewer (`mzfile` scheme), 208d388 — most important.** Create `C:\mzpv\page\report.html` containing:
   ```html
   <img src="ok.png"><script>
   fetch("mzfile://localhost/C:/mzpv/secret.txt").then(r=>r.text()).then(t=>document.body.append(" LEAK:"+t)).catch(e=>document.body.append(" blocked"));
   </script>
   ```
   plus `C:\mzpv\page\ok.png` and `C:\mzpv\secret.txt`. Open `report.html` from the Files panel. **Expected:** the image shows; the page shows "blocked" (or the fetch 403s), never `LEAK:`. The fix relies on the `Referer` header — WebKit sends none for the top navigation; **check what WebView2 sends**, and that a page cannot read outside its folder with or without it. (The exact URL form for the scheme on Windows may be `http://mzfile.localhost/...`; check how the app opens the page and use the same form.)
2. **Path tricks against approval rules:** in a zone with an edit-deny on `{project}\secret`, ask for edits to `{project}\SECRET\a.txt`, `{project}\secret\..\secret\a.txt`, `{project}/secret/a.txt` (forward slashes), and the 8.3 short name if one exists. **Expected:** all refused. Same for `.GIT\config` with "Protect .git folders" on.
3. **Shell chains:** with `dir` allowed and `del` denied in the shell rules: `dir & del x.txt`, `dir && del x.txt`, `dir | del x.txt`, `dir; del x.txt` (PowerShell). **Expected:** none runs unasked; denied ones are refused.
4. **Zone-library ids:** `POST /api/zone-library` with id `..\..\x` or `C:\x` → refused (400), no file written.

## 7. Other Windows-only items already on the plan

- **Installer and clean uninstall:** in Windows Sandbox or a VM snapshot, `scripts\uninstall-audit.ps1 -Phase before`, install the NSIS build (`npm run tauri build`), use it, `-Phase after`, uninstall, `-Phase diff`. Record what survived.
- **`docs/TEST_CHECKLIST.md`**: the 🖥️ items (7 of them) need a fresh machine.
- **Explorer address bar** (RELEASE_PLAN line ~387): type `multizone .` in Explorer's address bar in a folder — does the app open on that folder?
- **Glass (Acrylic/Mica) and the see-through window** still look right (nothing changed here; quick visual check).
- **Long press** (only if the machine has a touch screen): holding a finger on a chat in the sidebar opens its menu; a tap still opens the chat.

## Results

| # | Check | Result | Notes |
|---|-------|--------|-------|
| 0 | build, `cargo test --lib` count | | |
| 1 | children killed on a hard kill (terminal, MCP) | | |
| 2 | atomic writes, file held open, read-only, BOM/Latin-1, CRLF | | |
| 3 | large drop by path | | |
| 4 | screen-lock relock | | |
| 5 | tray, close with quick window, Ctrl+Shift+Space | | |
| 6.1 | viewer can't read outside its folder (WebView2 Referer) | | |
| 6.2 | path tricks vs edit-deny and .git | | |
| 6.3 | shell chains (cmd and PowerShell) | | |
| 6.4 | zone-library ids | | |
| 7 | installer / uninstall audit / checklist 🖥️ / Explorer / glass | | |
