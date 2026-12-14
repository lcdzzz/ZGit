# ZGit 0.8.4 on Windows

The first target is Windows 11 x64 with MSVC. Windows compilation, startup, packaging and performance tests are pending.
The macOS build runs the shared tests. It cannot validate the Windows controls or the Windows kernel calls.

## Build on Windows

Use an x64 Developer PowerShell session in `zgit-native`. Install these tools on the build computer.

- Use stable Rust for `x86_64-pc-windows-msvc`. Include rustfmt and Clippy.
- Use Visual Studio 2022 Build Tools with Desktop development with C++ and a Windows SDK.
- Make `rc.exe` and `fxc.exe` available. GPUI accepts the full path to the shader compiler in `GPUI_FXC_PATH`.
- Install Git for Windows 2.38 or later. Use an absolute path to `git.exe` for `ZGIT_EXECUTABLE` if necessary.
- Install Inno Setup 6.3 or later for the installer. Use `-Iscc` with the full path to `ISCC.exe` if necessary.

Use a writable checkout. Each script builds the release target with the lockfile. It replaces its own Windows outputs.
The scripts keep Cargo output under `target/` and test repositories under `build/windows/tmp/`.
Use a dedicated Git test profile without global hooks, signing, URL rewrites or external credential helpers.

| Command | Result |
| --- | --- |
| `.\build-windows.ps1` | Builds `dist/windows/ZGit.exe` with the icon, manifest and version from the Cargo package. |
| `.\package-windows.ps1 -ZipOnly` | Also writes `ZGit-windows-x64.zip` in the same directory and prints SHA-256 hashes. |
| `.\package-windows.ps1` | Also builds `ZGit-windows-x64-setup.exe` for a per-user installation. |
| `.\verify-windows.ps1` | Builds the ZIP. Checks the PE machine, GUI subsystem, product version, archived executable, formatting, Clippy and release tests. |
| `.\verify-windows.ps1 -Package -Desktop` | Also builds the installer, opens the app, checks the window and samples memory after five seconds. |

The scripts do not sign or publish files. The installer does not bundle Git or the Microsoft runtime.
Use a Direct3D 11 driver and Git for Windows on the test computer.
Check the x64 Microsoft Visual C++ runtime on a clean computer. Check the DLL imports before distribution.
The installer allows Windows 10 build 17763 or later. Treat Windows 10 as untested.
See the [keyboard table](README.md#windows-controls) for normal use.

## Migration checklist

Each row has an implementation in the source tree. The last column identifies the Windows integration.
All rows still require a Windows build and a test on the target system.

| Scope | Shared source under `src/` | Windows integration |
| --- | --- | --- |
| Repository tabs, restricted history, trust, search, copy, settings | `ui.rs`, `git.rs`, `ui/history.rs` | GPUI window, pickers, clipboard, search control and Git discovery |
| Status, staging, unstaging, Commit, Amend, Commit and Push | `git.rs`, `workflow.rs`, `ui/review.rs` | Native editor, file locks and Git process |
| Push preview, Fetch, Pull, Update, local branches and remote tracking | `actions.rs`, `workflow.rs`, `ipc.rs` | Preview, confirmation, Git credential helpers and AskPass |
| Cherry-pick, Revert, Stash, Reflog, Undo Commit, Soft Reset | `actions.rs`, `ui/history.rs`, `ui.rs` | Context menus, input and confirmation |
| File history, Blame, rollback and restore | `inspect.rs`, `actions.rs`, `ui/workspace.rs` | Path conversion, file identity and replacement |
| 0.5 — three-way merge | `merge.rs`, `blocks.rs` | Three panes, block navigation, left, right, both, whole file, automatic result, save and staging recovery |
| 0.5.1 — graph | `graph.rs`, `graph/`, `ui/render/history.rs` | GPUI draws branches, remotes, tags, HEAD, parents and continuous lanes across pages |
| 0.6 — changelists | `ui/changelists.rs`, `workflow.rs` | Create, rename, remove, move, switch drafts and commit one list with a temporary index |
| 0.6 — Diff | `diff.rs`, `alignment.rs`, `ui/review.rs` | Side by side, unified, fold, whitespace, line and hunk edits, stale index checks |
| 0.7 — advanced History | `ui/history.rs`, `rebase.rs` | Context menu for reword, containing branches and rebase from a commit |
| 0.7 — interactive Rebase | `rebase.rs`, `ipc.rs`, `actions.rs` | Pick, Reword, Edit, Squash, Fixup, Drop, reorder, pause, continue, skip, abort and edit the remaining plan |
| 0.8 — workspace | `batch.rs`, `ui/dashboard.rs`, `ui/render/dashboard.rs` | Save and open paths, show branches, upstream, staged, unstaged, conflicts, ahead and behind |
| 0.8 — batch actions | `batch.rs`, `ui/dashboard.rs` | Fetch, create or switch branches, Commit, Commit and Push, separate results and retry |
| Resource limits | `memory.rs`, `watch.rs`, `git.rs`, `ui.rs` | Windows counters, file events, reconciliation, read limits, serial batches and release of inactive views |

### Platform contracts

- `platform.rs` selects an adapter at compile time. The GPUI backend handles file selection, folder selection, Save As and the clipboard.
- `platform/windows/editor.rs` positions native text controls in the GPUI layout. The controls own the selection, undo state and IME input.
- `platform/windows/dialog.rs` provides modal controls. `panel.rs` supplies context menus. The shared code validates the chosen operations.
- `platform/windows/process.rs` starts Git without a console. It assigns the suspended process to a job before it resumes the thread.
  Cancellation terminates the job. Job setup failure stops the command. Check [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects).
- `platform/windows/ipc.rs` limits the pipe to the current user and rejects remote clients.
  Each command has a random address and a separate session token. The helper checks the response identifier.
  Remote operations accept only AskPass. Local edits require an allowed file under the Git directory.
  See [pipe permissions](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights).
- `platform/windows/filesystem.rs` uses Unicode paths. It rejects invalid Git path bytes and unsafe relative names.
  File edits check for reparse points, locks and identity changes. [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew) uses a sibling backup.
  If a save fails, compare the original, edited copy and backup that remain. Keep them until you recover the intended content.
- `watch.rs` treats notifications as refresh requests. A Windows subscription also requests a scan every 60 seconds.
  Dropping the subscription stops the timer and releases the watcher.

## Windows acceptance checklist

Record the OS build, GPU driver, monitor scales, Rust version, Git version, package hash and test results.
Use disposable repositories and local bare remotes under the checkout. Use synthetic credentials. Keep secrets out of test logs.

### Build and desktop

- [ ] Run the default verification script. Review all tests, including Windows path, sharing, memory, cancellation and helper tests.
- [ ] Run the package and desktop checks. Extract the ZIP. Install, launch, upgrade and uninstall as a standard user.
- [ ] Check the icon, version, taskbar, dark title bar, scrollbars and console visibility during launch, Git calls and helper calls.
- [ ] Move the app between 100%, 125%, 150% and 200% monitors. Check text, clipping, menus, wheel input and horizontal scrolling.
- [ ] Exercise every shortcut, focus change and keyboard action in the README. Try Chinese composition, selection, cut, paste, undo and emoji.
- [ ] Switch tabs and windows with drafts. Check that hidden editors do not intercept input. Close the active window during a prompt.

### Git and file safety

- [ ] Try a missing Git, an old Git, an absolute custom path, a standard installation and a PATH-only installation.
- [ ] Check drives, Chinese names, spaces, long paths, UNC shares and case-only renames. Compare the exact paths with Git.
- [ ] Try invalid names, a locked file, a read-only file, a junction, a symlink and an existing index lock. Check the original bytes.
- [ ] Change the index, file identity, attributes and branch after a preview. Check rejection and recovery. Repeat in a linked worktree.
- [ ] Combine LF, CRLF, mixed endings, BOM and missing final newline with attributes, autocrlf, core.eol, clean and smudge filters.
- [ ] Compare raw bytes and staged blobs after line edits, hunk edits, unstaging, rollback, merge and restore. Verify unsafe conversions stop.
- [ ] Rename and delete files in bulk. Change HEAD, index and refs externally. Confirm recovery after missed events and release after tab close.
- [ ] Cancel Git and a waiting helper. Close the app during a request. Check for orphan processes, open handles and stale pipes.
- [ ] Check Git Bash hooks, SSH and Git Credential Manager with isolated fixtures. Test two sessions, wrong roles, bad tokens and timeouts.

### Workflows and resource limits

- [ ] Exercise each migration row. Compare history with Git across page boundaries in HEAD and all-branch modes.
- [ ] Commit one list. Compare all other staged blobs and unstaged files. Repeat with a failing hook and an external index change.
- [ ] Navigate conflicts with Unicode and custom markers. Try each resolution, undo, save failure, failed staging and retry.
- [ ] Exercise all six Rebase operations. Check published commits, protected branches, pending plan edits, a conflict, continue, skip and abort.
- [ ] Save and reopen a workspace. Check that trust does not persist. Fail one hook and one push. Retry only the failed operation.
- [ ] Check the limits of 64 repositories, 512 plan rows, 128 KiB per batch preview and 256 outgoing commits per branch in a batch.
- [ ] Measure cold start, large history, repeated reviews, merge, Rebase, batch actions and tab close. Check memory and handles after idle.

### Memory measurements

Windows reports bytes. Working Set counts resident pages, including shared pages. Private Working Set counts private resident pages.
Private Bytes measures private committed memory. Peak Working Set records the highest resident size since process start.
The adapter takes the larger of Private Bytes and Private Working Set. It uses Working Set if the private resident counter is unavailable.
ZGit samples the Git process for each read. The sample excludes its descendants. Report the full job separately during acceptance.
Record dedicated and shared GPU counters separately. A missing counter means the measurement is unavailable.

The daily target is 150 MB. Above this target, ZGit reduces the history cache and requests heap compaction.
A walk checks for a 256 MB increase in the app. A Git read stops if its process reaches 512 MB.
Writes can finish. These thresholds cannot enforce a hard ceiling. The macOS physical footprint uses different accounting.
