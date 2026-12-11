<div align="center">
  <h1>ZGit</h1>
  <p>A lightweight, low-memory Git client forked from <a href="https://github.com/DetachHead/rebased">Rebased</a> and built on the IntelliJ Platform.</p>
  <p><a href="./README.md">简体中文</a> | <b>English</b></p>
</div>

## Motivation

[Rebased](https://github.com/DetachHead/rebased) (created by [@DetachHead](https://github.com/DetachHead)) proved that stripping IntelliJ IDEA Community Edition down to its Git integration delivers a great standalone Git client.

However, even though it focuses solely on Git features, its memory usage remains high. **ZGit** is a fork and optimization effort built on top of Rebased with a clear goal:

- **Preserve** the beloved IntelliJ Git workflow (Commit, Git Log, interactive rebase, 3-way merge conflict resolution, and diff viewer);
- **Address** the high memory footprint of using it purely as a Git client;
- **Share** the resulting improvements openly with the community.

## Inherited Features from Rebased

ZGit builds on the foundation created by [DetachHead/rebased](https://github.com/DetachHead/rebased) and the JetBrains IntelliJ Platform:

- IntelliJ Git Log, interactive rebase, 3-way merge conflict resolution, and diff viewer
- Git Log shown in the main editor area by default (*Settings > Version Control > Log*)
- Optional centralized `.idea` project config instead of polluting repository roots (*Settings > Appearance and Behavior > System Settings*)
- Optional toggle to disable file indexing for search (*Settings > Appearance and Behavior > System Settings*)
- Lightweight syntax highlighting via TextMate bundles

## Status

ZGit is currently in early planning and preparation. Feedback and discussions are welcome in [Issues](https://github.com/lcdzzz/ZGit/issues) (both Chinese and English are welcome).

## Credits & License

ZGit would not exist without the foundational work of the upstream projects and authors below:

- **[@DetachHead](https://github.com/DetachHead)** — original author of [DetachHead/rebased](https://github.com/DetachHead/rebased), which pioneered stripping IntelliJ IDEA Community Edition into a standalone Git client
- **[@obiscr](https://github.com/obiscr)** — author of [obiscr/intellij-community](https://github.com/obiscr/intellij-community), whose earlier commits were referenced upstream
- **JetBrains** — creator of [IntelliJ IDEA Community Edition](https://github.com/JetBrains/intellij-community) and the IntelliJ Platform

This project follows the upstream open-source license. See [LICENSE.txt](./LICENSE.txt) and [NOTICE.txt](./NOTICE.txt) for full license and attribution details.
