<div align="center">
  <h1>ZGit</h1>
  <p>基于 <a href="https://github.com/DetachHead/rebased">Rebased</a> 与 IntelliJ 平台二次开发的轻量级、低内存 Git 客户端</p>
  <p><b>简体中文</b> | <a href="./README.en.md">English</a></p>
</div>

## 为什么做 ZGit

[Rebased](https://github.com/DetachHead/rebased)（由 [@DetachHead](https://github.com/DetachHead) 创建）成功验证了一件事：将 IntelliJ IDEA Community Edition 裁剪为只保留 Git 核心能力，能够带来非常出色的独立 Git 客户端体验。

但在实际使用中，尽管它只面向 Git 场景，内存占用依然偏高。**ZGit** 希望基于 Rebased 做进一步优化与重构：

- **保留** IntelliJ 生态中公认好用的 Git 工作流（Commit、Git Log、交互式 Rebase、三方合并冲突解决、Diff 视图等）；
- **解决**“仅作为 Git 客户端却依然内存占用过大”的核心痛点；
- **共享**面向轻量级 IntelliJ 风格 Git 客户端的实践成果，回馈开源社区。

## 继承自 Rebased 的核心特性

以下基础能力均来自上游 [DetachHead/rebased](https://github.com/DetachHead/rebased) 与 JetBrains IntelliJ 平台：

- 完整的 IntelliJ Git Log、交互式 Rebase、三方合并冲突解决与代码对比体验
- 默认将 Git Log 展示在主编辑区域（可在 *Settings > Version Control > Log* 中切换）
- 支持关闭在项目根目录生成 `.idea` 文件夹，改为集中存储（*Settings > Appearance and Behavior > System Settings*）
- 支持关闭搜索文件索引以节省资源（*Settings > Appearance and Behavior > System Settings*）
- 通过 TextMate Bundles 提供轻量级多语言语法高亮

## 当前状态

项目目前处于早期规划与准备阶段，欢迎通过 [Issues](https://github.com/lcdzzz/ZGit/issues) 交流想法与反馈（中英文均可）。

## 致谢与开源协议

ZGit 的诞生离不开以下上游开源项目与作者的奠基性工作，特此致谢：

- **[@DetachHead](https://github.com/DetachHead)** — 上游项目 [DetachHead/rebased](https://github.com/DetachHead/rebased) 的原作者，完成了 IntelliJ 平台裁剪为独立 Git 客户端的关键工作
- **[@obiscr](https://github.com/obiscr)** — 早期探索项目 [obiscr/intellij-community](https://github.com/obiscr/intellij-community) 的作者，上游曾借鉴其部分提交
- **JetBrains** — 底层 [IntelliJ IDEA Community Edition](https://github.com/JetBrains/intellij-community) 平台与开源生态的创造者

本项目遵循上游开源协议，完整许可与版权声明请查看 [LICENSE.txt](./LICENSE.txt) 与 [NOTICE.txt](./NOTICE.txt)。
