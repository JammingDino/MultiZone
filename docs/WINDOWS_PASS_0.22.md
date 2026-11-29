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

Run on 2026-11-30, Windows 11 Home 26200, debug build of `feat/0.21`, profile `winpass`. An agent drove the checks through the local API, with `scripts/mock-provider.mjs` scripting the tool calls (`script=[…]`), so no real model was involved. Win32 calls handled the window close and the shortcut.

| # | Check | Result | Notes |
|---|-------|--------|-------|
| 0 | build, `cargo test --lib` count | ✅ after fixes | `npm run build` passes. `cargo test --lib`: first run **676 passed, 2 failed**, both tests that built macOS-shaped paths (`commands::layout::a_bare_id_is_not_a_tab`, `preview::a_served_page_loads_only_what_is_beside_it`); fixed in 062f83c. Now **678 passed, 14 ignored**. That is 3 fewer than the Mac's 681, because some tests are `cfg(unix)` and one is `cfg(windows)`. `util::atomic` and `util::children` tests pass on Windows with no Developer Mode needed. |
| 1 | children killed on a hard kill (terminal, MCP) | ✅ | Two terminals (`ping -t 127.0.0.1`, `powershell Start-Sleep 600`) and an MCP stdio server (`node` stub). After `taskkill /F`, all of them (the two `pwsh` wrappers, ping, powershell and node) were gone within 1.5 s. |
| 2 | atomic writes, file held open, read-only, BOM/Latin-1, CRLF | ✅ | write then edit gives the right content and no `.tmp`/`.mz-*` leftovers. File held open with share `ReadWrite`: the edit landed through the fallback, the content is correct and nothing was left behind. File held open with share `None`: `read` fails with os error 32 and `edit` is refused as unread; the file was unchanged when the lock was released. `attrib +r`: "is read-only", unchanged. A BOM is kept (`efbbbf`). Latin-1 is refused as not UTF-8, bytes unchanged. CRLF stays CRLF with an LF search block. |
| 3 | large drop by path | ⏭ needs a person | An Explorer drag (OLE) can't be faked from a script. `scripts/large-drop.test.mjs` passes in `npm test`. |
| 4 | screen-lock relock | ⏭ needs a person | Win+L would lock the tester's session. Partial: none of the three launches logged "no screen-lock relock", so the WTS session notification registered. |
| 5 | tray, close with quick window, Ctrl+Shift+Space | ✅ (tray icon ⏭) | `closeToTray` on: WM_CLOSE hides the main window and the process stays up. `closeToTray` off: open the quick window, hide it, close the main window, and **the process exits**. Ctrl+Shift+Space sent with `keybd_event` while Notepad had focus opens the quick window. A question typed there was answered and saved as a zone-less chat tagged **Quick**. Clicking the tray icon (show, Quit) needs a person. |
| 6.1 | viewer can't read outside its folder (WebView2 Referer) | ✅ | Page opened with `POST /api/layout/show`. WebView2 serves it as `http://mzfile.localhost/C%3A/mzpv/page/report.html?v=0` and **does send the full page URL as the Referer** to the scheme (path_of decodes `%3A`). Results: the image loads and the sibling file returns 200. These all get **403**: `../secret.txt`, `/C:/mzpv/secret.txt`, `.env`, a fetch with `referrerPolicy: "no-referrer"` (Referer `""`), and a **junction** inside the folder that points out of it. A fetch to `mzfile://localhost/…` is blocked by the webview. As designed, the page can still *send* to any origin, since there is no CSP. |
| 6.2 | path tricks vs edit-deny and .git | ✅ | With edit-deny `{project}\secret`, these writes were all refused: `SECRET\a.txt`, `secret\..\secret\a.txt`, forward slashes, the relative `secret\a.txt`, and **8.3 short names** (`LONGDI~1\a.txt` and `LONGDI~1\..\LONGDI~1\b.txt`, with a deny on `{project}\longdirectoryname`). `.GIT\config` and `.git\config` were refused with Protect .git on. Nothing was written. |
| 6.3 | shell chains (cmd and PowerShell) | ✅ | Rules: shell allow `dir`, deny `del`, shell category ask. `dir` runs unasked. These are all **refused** as denied: `dir & del`, `&&`, `\|`, `\|\|`, a newline, `& (del …)`, `^&` (cmd), and `dir; del` (PowerShell). `dir; Remove-Item x.txt` and `dir \| Remove-Item` **asked** (Remove-Item isn't in the deny list) and didn't run unanswered. The target file survived every case. |
| 6.4 | zone-library ids | ✅ | `..\..\x`, `C:\x`, `../../x`, `C:/mzwin/zl` and `\\server\share\x` each get 400 ("may only contain letters, digits, - and _"), and no file was written. `ok-id` gets 200. |
| 7 | installer / uninstall audit / checklist 🖥️ / Explorer / glass | ⏭ needs a person / a VM | Windows 11 **Home** has no Windows Sandbox, and installing on the dev machine would replace the real install, so the installer and uninstall audit need a VM. The TEST_CHECKLIST 🖥️ items need a fresh machine. Explorer address bar: `App Paths\multizone.exe` is registered (HKCU, pointing at the installed copy), so `multizone .` resolves; whether it opens on that folder needs a person. Glass and touch need a person, and this machine has no touch screen. |

### Found along the way

- **Fixed, 00ffc6f: a test profile read and wrote the real settings backup.** `%APPDATA%\MultiZone\settings-backup.json` sat outside the profile folder, so every `MULTIZONE_PROFILE` shared it. A fresh profile logged "restored 2 setting(s) from installer-safe backup" and started with the real profile's settings, **API token, LAN bind and bind address included**; the API then failed to start on the stale address. Any settings write in a profile would also have overwritten the real backup. It didn't happen in this pass, because the restored row already had every seeding flag set and the real backup is still dated 2026-11-27. A profile now keeps its backup in its own folder, and a fresh profile now starts with only its 5 seeded keys.
- **Fixed, 062f83c: `show_tab` on Windows refused `/…` tab ids that the window's `isTabId` accepts**, because it used `Path::is_absolute`, which on Windows needs a drive letter. It now takes `/` the way the window does.
- **Driver note, not an app bug:** a `POST /api/chats/:id/approval` that my script sent while the approval was being queued sometimes didn't land, and that turn waited out its 5 minutes. The outcome (nothing ran) is correct.
