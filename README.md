# ZGit

**简体中文** · [English](README.en.md) · [使用手册](zgit-native/README.md) · [反馈问题](https://github.com/lcdzzz/ZGit/issues)

ZGit 是一款面向习惯 IntelliJ 工作流的原生桌面 Git 客户端。你可以沿分支图追查改动，按行整理提交，也可以在一个窗口里管理多个仓库。

**0.8.4 预览版**使用 Rust 和 GPUI 开发。运行时需要 Git 2.38 或更高版本，无需安装 JVM、Node.js 或 Rust。

![ZGit 的 History 视图。左侧分支图显示两次合并，右侧列出选中提交修改的三个文件](docs/zgit/history.png)

在示例仓库 `atlas-web` 中，圆环标出当前分支 `search` 的最新提交。选中它后，右侧会列出改动的文件。双击文件即可查看差异。

## 快速开始

| 平台 | 当前状态 | 从源码构建 |
| --- | --- | --- |
| macOS 14 及以上，Apple Silicon | 预览版，已在 macOS 上验证构建和打包 | 按下方步骤操作 |
| Windows 11 x64 | 已提供适配源码和脚本，尚待 Windows 编译和桌面验证 | [Windows 构建与验收指南](zgit-native/WINDOWS.md) |

在 Mac 上安装 Xcode、macOS SDK 和稳定版 Rust。进入仓库根目录后执行以下命令。

```sh
cd zgit-native
./package.sh
open dist/ZGit.app
```

脚本也会在 `dist/` 下生成 ZIP 和 DMG。应用使用本地签名，尚未经过 Apple 公证。

1. 按 `⌘O` 打开本地 Git 仓库的根目录。默认的受限模式允许浏览历史和搜索已加载的提交。
2. 确认仓库来源可信后，选择 **Trust repository…**。此后 ZGit 可以运行 Git 命令，Git 也可能执行仓库中的钩子。关闭标签页后信任失效。
3. 按 `⌘K` 进入 **Commit**。点击文件名查看差异，勾选文件将它暂存。要只暂存一部分，点击改动行或行号旁的菱形，再选择 **Stage**。

## 只提交代码和测试

假设你让地名搜索忽略大小写，还顺手改了说明文档。这次只想提交实现和测试。

![Commit 视图中已勾选 search.js 和 search.test.js，search.md 留在 Changes。右侧并排显示暂存前后的代码](docs/zgit/commit.png)

1. 勾选 `search.js` 和 `search.test.js`。确认 **Included in commit** 里只有这两个文件，`search.md` 仍在 **Changes**。
2. 点击已暂存的 `search.js`，对照 **HEAD** 和 **Staged version**。如果同一文件还出现在 **Changes**，说明它还有未暂存的改动。
3. 输入提交说明，按 `⌘Return` 在本地提交。按 `⌘⇧K` 预览待推送的提交、文件和目标分支。取消推送会保留本地提交。

如果同时在做几件事，可以用 **Move to list…** 把文件分到不同的变更列表。每个列表有独立的提交草稿。提交当前列表时，其他列表的暂存内容会保留。

## 常用操作

| 要做的事 | 操作方法 |
| --- | --- |
| 追查某行代码的来源 | 在 **History** 中按分支、作者、日期或路径筛选。用 **File history** 追踪重命名，用 **Blame** 跳到改动该行的提交。 |
| 比较两个版本 | 选中一条提交，点击 **Set as base**，再选另一条。可切换并排和统一视图，折叠未修改的代码。 |
| 整理本地提交 | 在 **History** 中右键点击未推送的提交，启动交互式 Rebase。可调整顺序、改写说明、合并或丢弃提交。 |
| 解决文本冲突 | 在 **Conflicts** 中选择 **Resolve**。逐块选择左侧、右侧或两者，在中间编辑结果，保存并暂存。 |
| 恢复工作 | 用 **Stash** 暂存未完成的工作，用 **Undo last commit** 撤销最近一次未发布的提交并保留暂存内容，或从 **HEAD reflog** 创建恢复分支。 |
| 协调多个仓库 | 按 `⌘0` 打开 **Workspace**，查看分支、暂存、冲突和同步状态。可批量抓取、切换分支、提交和推送，失败后可单独重试。 |

**批量提交**会包含所选仓库中所有变更列表的已暂存内容。各仓库独立执行，某个仓库失败时，已成功的提交会保留。

## 性能与验证

ZGit 的日常内存目标为 **150 MB**。超过目标时，应用会缩小历史缓存，仍可打开新窗口并继续工作。实际占用随仓库和操作变化。

在 `zgit-native/` 中运行 `ZGIT_DIST=build/verification ./verify.sh`，可检查格式、Clippy、打包、签名和测试。该流程需要 macOS 桌面。内存测试会打开本仓库，五秒后读取应用进程的峰值物理内存，不计 Git 子进程。

更多细节见[使用手册与预览版限制](zgit-native/README.md#preview-limits)、[快捷键对照表](zgit-native/README.md#windows-controls)和[架构设计](docs/zgit-tier3-architecture-design.md)。

## 项目来源与致谢

本仓库源自 [@DetachHead](https://github.com/DetachHead) 的 [Rebased](https://github.com/DetachHead/rebased)。0.8.4 的源码、测试和打包脚本均在 [`zgit-native/`](zgit-native/) 目录中。上游 IntelliJ 平台源码可在 Git 历史中查阅。

感谢 [@obiscr 的早期探索](https://github.com/obiscr/intellij-community) 和 JetBrains 的 [IntelliJ IDEA Community Edition](https://github.com/JetBrains/intellij-community)。许可和版权声明见 [LICENSE.txt](LICENSE.txt) 与 [NOTICE.txt](NOTICE.txt)。
