# ZGit 0.8.4

The macOS preview runs on Apple Silicon with macOS 14 or later.
The Windows source targets Windows 11 x64. It still requires a Windows build and desktop tests.
Both targets use one Rust package and the same GPUI pages. Install Git 2.38 or later.
The app does not require a JVM, Node.js or Rust at run time.

See the [Windows build guide and acceptance checklist](WINDOWS.md) and the [architecture](../docs/zgit-tier3-architecture-design.md).

## Windows controls

After a Windows build, open `dist/windows/ZGit.exe`. The instructions below use the macOS keys.
On Windows, use Ctrl for Command and Enter for Return. Use Alt+9 for History.

| Operation | Windows | macOS |
| --- | --- | --- |
| Open a repository, search, refresh | Ctrl+O, Ctrl+F, Ctrl+R | Command+O, Command+F, Command+R |
| Workspace, History, Diff | Ctrl+0, Alt+9, Ctrl+D | Command+0, Command+9, Command+D |
| Commit view, Push preview | Ctrl+K, Ctrl+Shift+K | Command+K, Command+Shift+K |
| Commit, Commit and Push | Ctrl+Enter, Ctrl+Shift+Enter | Command+Return, Command+Shift+Return |
| Next change, previous change, back | F7, Shift+F7, Escape | F7, Shift+F7, Escape |

On Windows, set `ZGIT_EXECUTABLE` to the full path of `git.exe` for a custom installation.
Otherwise, ZGit checks the Git installation directories and absolute entries in `PATH`.
Use **Git path** before you trust a repository to change the selection for restricted tabs.

## Use the app

1. On macOS, follow the [build instructions](#build-and-test-on-macos). Open ZGit and press Command-O to select the root of a worktree.
2. Review the branch history in restricted mode. Select **Trust repository** only for a repository you know.
3. Press Command-K to open **Commit**. Select a file name to compare the two versions.
4. Check a file to stage it. **Include all tracked** leaves new files out. Check new files separately.
5. Select a file under **Included in commit** to compare HEAD with its staged version.
6. Enter a message. Press Command-Return for **Commit** or Command-Shift-Return for **Commit and Push**.
7. Review the target branch, commits and files. Select **Push to…** and check the destination in the confirmation dialog.
8. Select **Push** to send the commits. **Cancel** keeps the local commits and returns to the preview.

The notification shows the result. Select **Push…** after a local commit or **History** after a push.
Success notifications close after nine seconds. Select the result in the status bar to open it again.

### Work with several repositories

Press Command-0 or select **Workspace**. Click a repository name to open its tab.
Trust each repository separately. Only trusted repositories can run Git commands.
Use **Save as** to write the paths to a new .zgit file. Choose a new name for each file.
**Open workspace** adds the saved paths to the window. New tabs start in restricted mode.
A window holds up to 64 paths. Workspace files exclude trust, credentials, drafts and selections.

The table shows staged changes, unstaged changes and conflicts. Unstaged changes include new files.
A file with both versions counts in both columns. The arrows compare HEAD with the local upstream reference.
A dash means the count is unavailable. **Refresh** reads local state. **Fetch** updates tracking references.

1. Select the repositories. Use **New branch** or **Switch** only with clean worktrees.
2. Stage files in each tab. **Commit** uses one message and every staged file across all changelists in the selected repositories.
3. Check the paths, branches and files in the preview. ZGit skips repositories that fail the checks.
4. **Commit and Push** opens a second preview for successful commits. Cancel that preview to keep the local commits.
5. Click the last result to inspect an error. Use **Select failed** to retry after you fix the problem.
   If only the push failed, use **Push** to retry it.

ZGit runs one batch at a time. **Stop after current** lets the current operation finish.
Successful changes stay in place if another repository fails. The results last for this window.
The preview limit is 128 KiB. Use a tab for a first push or more than 256 outgoing commits per branch.

### Review the changes

The checkboxes change the Git index. **All changes** includes every staged file in a commit.
Right-click a file and select **Move to list…**. Select a list or create one.
Use **Changelist** above the file tree to select, create, rename or remove a list.
A list owns the path, including staged and unstaged edits. The app remembers the assignment when the path becomes clean.
Each list has its own draft in the current window. Removing a list returns its files to **Default** and discards its draft.
Select **Tree** to group files by folder.

When you select a list, **Include all tracked** and **Commit** apply only to that list.
Git runs the commit hooks with a temporary index. Other lists keep their staged changes.
Select **All changes** to finish a merge, rebase, cherry-pick or revert.
A file with staged and unstaged edits appears twice. **Changes** compares the index with the file on disk.
Click a changed line to select it. Click the diamond to select the whole hunk.
Use **Stage** in **Changes** or **Unstage** in **Included in commit**. Both actions keep the working file intact.
**Amend** loads the last message and replaces the last commit when you submit.

Use F7 and Shift-F7 to move between changes. Scroll horizontally to read long lines.
Select **Unified** for one column. Command-D opens the full text.
Select **Fold** to hide unchanged lines. Click a gap to expand it.
**Ignore spaces** ignores spaces and tabs during the comparison. Turn it off to stage individual lines.
For a large diff in **History**, the app can use the unified view to save memory.

### Review the history

Press Command-9 to open **History**. Each dot represents a commit. Follow the colored lines down to its parents.
History starts with local branches, remote branches, tags and HEAD. It shows children before their parents and favors newer commits.
The ring marks HEAD. Select **All branches** to show only HEAD and its ancestors. Select **HEAD** to restore all branches.
Filters show direct links between the commits in the results. Click the range above the list to go to a position.
Press Command-F to search. In restricted mode, the search checks the loaded commits.
After you trust the repository, search the full history by message or hash. Use at least seven digits for a short hash.
Use **Branch**, **Author**, **Since** and **Path** to filter the results.
Use the search options to match case or enter a regular expression.
Use the back and forward arrows to return to a previous search. Select **Tools** for repository actions.

Open **Branches** to search local and remote branches. Click the star to save a favorite.
Click a branch to see its history. Hold Command to select more branches.
Right-click to compare the branch with HEAD, switch branches or track a remote branch.

For a tracked file, select **File history** to follow renames that Git detects.
Select **Blame** to see the author and commit for each line. Click a line to open its commit.
In **Commit**, the app uses HEAD for these two actions. In **History**, it uses the selected commit.

Select a commit to compare it with its first parent. Click a blue parent ID to go to that commit.
Use the arrow keys to move through the list. Double-click a file or press Return to open its diff.
Press Escape to return to the list. Use **Set as base** and select another commit to compare them.
You can also hold Command and click a second commit. Press Escape to clear the base.

Right-click a commit to copy its hash or set the base.
In a trusted repository, you can also filter by author or create a branch.
For a commit with at most one parent, you can also cherry-pick or revert it.
These two actions require a clean worktree. The app asks for confirmation and checks the branch and HEAD again.

Select **Branches containing this commit** to see local branches and remote tracking branches.
Select a branch to open its history. For more than 128 results, the app shows a report.
The query checks up to 4,097 references. Use **Fetch** to update the local references first.

### Edit local history

Right-click an unpublished commit on the current branch. Select **Interactively rebase from this commit** to include it and all later commits.
Select **Edit this commit message** to set the first action to **Reword**.
Start with a clean index and no edits to tracked files. The app checks local remote tracking references for published commits.
The History shortcut requires a linear range of up to 512 commits. The first commit must have one parent.

Git supplies the plan in replay order. Move a row up or down and select its action.
**Pick** keeps the commit. **Reword** opens the message editor. **Edit** pauses after the commit.
**Squash** combines the commit with the previous one and opens the message editor.
**Fixup** keeps the previous message. **Drop** omits the commit and asks for confirmation.
Select **Start rebase** to apply the plan. You can also press Command-Return.

Use **Git → Interactive rebase** to specify a base. ZGit asks Git to preserve merges if the range contains a merge.
Complex plans and longer ranges use the text editor. Git can run commands from a plan. Review each line.
If Git pauses, the bar above the work area shows the current step.
Use **Edit plan** to change the remaining steps of an interactive rebase.
Resolve conflicts or amend the commit before you select **Continue**.
**Skip** discards the current patch. **Abort** restores the original branch. **Quit** keeps the current index and working files.

### Recover local work

Use **Roll back file** in **Commit** to restore the index version of a modified text file.
Select lines or a hunk first to roll back only those edits.
In **History**, right-click a changed file and select **Restore this version** to replace the working copy.
Review the proposed changes before you proceed. These actions keep the index intact.
The **Git** menu can undo the last file replacement until you switch repositories or close the tab.
ZGit refuses to overwrite a file that changed after the preview.

Use **Git → Undo last commit** for one unpublished commit with one parent.
To go back further, right-click an ancestor in **History** and select **Reset to here and keep changes staged**.
Both commands move the branch and keep the index and working files. Start with no staged changes.
ZGit blocks these commands if a local tracking reference contains a commit that the action would remove.
Fetch first. Local references can be stale.
Open **Git → HEAD reflog** to inspect a previous position. Right-click the commit to create a recovery branch.

### Manage stashes and branches

Select **Git → Stash** to name a stash. Choose whether to include untracked files.
To stash one file, right-click it in **Commit**. This includes staged and unstaged changes to the file.
Unstage other files first. Git includes all staged files in a stash, even when you select one path.
Select **Git → Browse stashes** to review the patch. You can apply, pop, delete or restore to a new branch.
A failed apply keeps the stash. Creating a branch from a stash also keeps the stash.
The stash list and the HEAD reflog show up to 128 entries each.

Right-click a branch to create a branch at its tip, merge it or rebase onto it.
Right-click a remote branch to set the upstream. Rename or delete a local branch from the same menu.
Deletion requires a branch that has merged into HEAD. Git can also require an upstream merge.
ZGit blocks branch deletion, renaming, reset, undo and rebase of `main`, `master` and `stable`.

### Update a branch

Select **Git → Update** to fetch the upstream. Review up to 50 incoming commits and a summary of the file changes.
Cancel to keep the fetched references without changing the working files.
Choose a fast-forward, merge or rebase. The available methods depend on the branch and its history.
Commit or stash staged changes before you update. Git uses autostash for tracked edits in the working tree.
Check for conflicts after Git restores the edits. Review the stash list if the operation stops.

### Review a push

Command-Shift-K opens **Push Commits**. The preview uses local tracking references. Use **Fetch** in **History** to update them.
The preview shows the total count and up to 256 recent commits. A push sends the branch tip and all necessary commits.
Select a target such as **old/dev2** or **origin/dev2**. ZGit updates the preview for that target.
Use **Change target… → Other branch…** to enter a different remote and branch.
Check the commits and select **Push to old/dev2…**. Confirm with **Push** to send them only to that target.
You can open **Push Commits** again to send the same commits to another remote. ZGit keeps the existing upstream.
If the branch has no upstream, the app sets one after a successful push. The app does not force a push.

If the selected remote has multiple push URLs, Git uses all of them in the configured order.
The preview shows the number of URLs. The results use the same order and hide the addresses.
The commit count uses one local tracking reference. It can reach zero after only one URL succeeds.
If a push fails, review the results and open **Push Commits** again to retry all URLs.
ZGit blocks pushes in mirror mode.

Use **Git path** before you trust a repository. On macOS, the app uses `/usr/bin/git` by default.
Closing a tab removes trust for that tab.
The app saves changelists, favorites and the tree setting in `zgit-view-v1.json` in the Git directory.
Press Command-R to refresh. Click the status message to read the full error.

### Resolve a text conflict

Open **Conflicts** and select **Resolve**. During a rebase, the left pane shows the target.
The center pane shows the working file. **Previous** and **Next** move between unresolved blocks.
Use **Take left**, **Take right** or **Take both** for the highlighted block.
**Take both** puts the left side first. The app leaves the common ancestor out of the result.
The side panes highlight a match only if the text occurs once.
Edit the result directly or press Command-Z to undo a choice. The two whole-file buttons replace all blocks.
Review the result and press Command-Return to save and stage it. Escape cancels the edit.
The editor and **Stage file** check for unresolved markers. Both use the marker width from Git.
If Git cannot stage a saved file, check the file and select **Retry staging**.
Resolve deletion conflicts, symlinks and submodules in Git. Then refresh the app.

## Build and test on macOS

Use a recent stable Rust toolchain, Xcode and the macOS SDK. Run these commands from this directory.

```sh
./package.sh
open dist/ZGit.app
```

Run `ZGIT_DIST=build/verification ./verify.sh` to verify a separate build and keep the current files in `dist/`.
The verification script builds the app, checks the signature and mounts the disk image in read-only mode.
It runs the editor test with the mounted executable. The benchmark reads the parent checkout.
The memory test opens a separate app on the parent checkout for five seconds. It requires a macOS desktop.
It checks the peak physical footprint of that process against 150 MB. It excludes child processes.
A separate test checks the memory of a direct child. Another test repeats 120 reviews across two repositories.
The high memory test holds 210 MB and reads history, commit details, status and a diff.
The remaining tests use disposable repositories. The scripts keep the build files in this directory.

## Preview limits

- The macOS app has a local signature. Apple has not notarized this build.
- Restricted mode uses gix for branch history. It checks up to 32,768 references. Trusted mode also uses gix for all branches when Git has indexed corrected dates.
  It uses Git for status and filtered history.
- History reads 256 commits at a time. It keeps up to 768 commits and a small set of lane positions.
- The inspector shows 2,000 files per page and up to 8 KiB of the message. It warns about incomplete results.
- The branch list reads the first 4,097 references and shows up to 4,096 branches.
- The tree uses a flat list for sections with more than 4,096 files.
- The app rejects more than 32,768 status records. It never stages changes from a partial scan.
- ZGit uses 150 MB as a performance target. You can open windows and continue working above the target.
- Above the target, ZGit keeps two history pages instead of three when you scroll. Each page holds up to 256 commits.
  After a read, it asks the allocator to release unused memory at most once every five seconds.
- During a history or tree walk, ZGit checks for an increase of 256 MB in the app.
  It stops the history query or marks the file list as incomplete if it detects this increase.
- Every 20 ms, ZGit checks the Git process for each read. It stops that read if the process reaches 512 MB.
  The check excludes other processes and lets writes finish. Memory can increase between samples.
- The output limit is 8 MiB. The editor accepts UTF-8 text up to 1 MiB, 25,000 lines and 4,096 bytes per line.
- Partial edits require regular text files. ZGit checks attributes and Git settings before it converts CRLF to LF.
  With `core.autocrlf=input` and no overriding attributes, both versions must use LF.
  Use Git for custom filters, unsupported encodings or ambiguous line conversions.
  Review new changes before you retry a blocked write. Keep any recovery file until you compare both versions.
- Restore requires a tracked working file at the same path. The preview shows up to 64 KiB of changes.
- Syntax colors cover Rust, Java and JavaScript. The app parses each selected version again.
- The watcher combines file events and checks the affected paths. It requests a full scan for changes to Git metadata.
- The benchmark measures a test process. It excludes the GPU, window and child processes.
- The memory, display, input method and accessibility checks for a stable release remain open.
- The tests do not contact a remote service. Check credentials and remote operations in a test repository first.
