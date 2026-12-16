# ZGit

[简体中文](README.md) · **English** · [User guide](zgit-native/README.md) · [Report an issue](https://github.com/lcdzzz/ZGit/issues)

ZGit is a native desktop Git client with familiar IntelliJ workflows. Trace a change through the branch graph, stage individual lines, or manage several repositories in one window.

The **0.8.4 preview** uses Rust and GPUI. To run the app, install Git 2.38 or later. You do not need a JVM, Node.js, or Rust at runtime.

![The History view shows two merges in the branch graph and three files in the selected commit](docs/zgit/history.png)

In the sample repository `atlas-web`, the ring marks the tip of the current branch, `search`. Select the commit to see its files on the right. Double-click a file to open its diff.

## Quick start

| Platform | Status | Build from source |
| --- | --- | --- |
| macOS 14 or later on Apple Silicon | Preview with a verified macOS build and package | Follow the steps below |
| Windows 11 x64 | The source and scripts are available. Windows builds and desktop tests are pending. | [Windows build guide and checklist](zgit-native/WINDOWS.md) |

On a Mac, install Xcode, the macOS SDK, and stable Rust. Run these commands from the repository root.

```sh
cd zgit-native
./package.sh
open dist/ZGit.app
```

The script also writes a ZIP archive and a DMG to `dist/`. It signs the app locally. Apple has not notarized this build.

1. Press `⌘O` and open the root of a local Git repository. In restricted mode, you can browse history and search the loaded commits.
2. Select **Trust repository…** only for a repository you know. ZGit can then run Git commands, which can run repository hooks. Trust ends when you close the tab.
3. Press `⌘K` to open **Commit**. Click a file name to see the diff. Check the file to stage it. To stage part of a file, click a changed line or the diamond beside a hunk. Then select **Stage**.

## Commit only the code and tests

Suppose you made place searches case-insensitive and also edited the guide. You want to commit the code and tests together and save the guide for later.

![The Commit view shows search.js and search.test.js staged, search.md under Changes, and the staged diff on the right](docs/zgit/commit.png)

1. Check `search.js` and `search.test.js`. Verify that **Included in commit** contains only those two files. Leave `search.md` under **Changes**.
2. Select the staged `search.js` to compare **HEAD** with **Staged version**. If the file also appears under **Changes**, it still has unstaged edits.
3. Enter a message and press `⌘Return` to commit locally. Press `⌘⇧K` to review the outgoing commits, files, and target branch. If you cancel the push, you keep the local commit.

For separate tasks, use **Move to list…** to group files into changelists. Each list has its own draft. When you commit one list, the other lists keep their staged changes.

## Common tasks

| Task | How to do it |
| --- | --- |
| Trace a line of code | Filter **History** by branch, author, date, or path. Use **File history** to follow renames. Select a line in **Blame** to open its commit. |
| Compare two revisions | Select a commit, click **Set as base**, and select another commit. Switch between unified and side-by-side views or fold unchanged lines. |
| Organize local commits | Right-click an unpublished commit in **History** to start an interactive rebase. Reorder, reword, squash, or drop commits. |
| Resolve a text conflict | Select **Resolve** in **Conflicts**. For each block, take the left side, the right side, or both. Edit the center pane, then save and stage the result. |
| Recover work | Use **Stash** to set work aside. **Undo last commit** keeps your changes staged. To recover an earlier state, create a branch from **HEAD reflog**. |
| Coordinate repositories | Press `⌘0` to open **Workspace**. Check branches, staged files, conflicts, and sync status. Fetch, switch branches, commit, or push in a batch. Retry failed operations separately. |

A **batch commit** includes staged files from every changelist in each selected repository. If one repository fails, the others keep their successful commits.

## Memory and verification

ZGit targets **150 MB** for daily use. Above that target, the app reduces its history cache. You can still open windows and continue working. Memory use varies with the repository and the operation.

Run `ZGIT_DIST=build/verification ./verify.sh` from `zgit-native/` on a Mac with a desktop session. The script checks formatting, runs Clippy, builds and verifies the package, checks the signature, and runs the tests. The memory test opens this repository and reads the app’s peak physical footprint after five seconds. It excludes Git child processes.

See the [preview limits](zgit-native/README.md#preview-limits), [keyboard shortcuts](zgit-native/README.md#windows-controls), and [architecture notes in Chinese](docs/zgit-tier3-architecture-design.md).

## Credits and license

This repository started as a fork of [Rebased](https://github.com/DetachHead/rebased) by [@DetachHead](https://github.com/DetachHead). The [`zgit-native/`](zgit-native/) directory contains the source, tests and build scripts for 0.8.4. The Git history retains the upstream IntelliJ Platform source.

We thank [@obiscr for the earlier work](https://github.com/obiscr/intellij-community) and JetBrains for [IntelliJ IDEA Community Edition](https://github.com/JetBrains/intellij-community). See [LICENSE.txt](LICENSE.txt) and [NOTICE.txt](NOTICE.txt) for the terms and notices.
