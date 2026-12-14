# ZGit 原生桌面架构设计（0.8.0 双平台改造）

> 当前运行基线为 Apple Silicon 和 macOS 14+。Windows 首个验收目标为 Windows 11 x64 MSVC。
> Windows 适配代码已接入，尚未经过目标平台编译、运行和性能验收。详见 [迁移矩阵和真机清单](../zgit-native/WINDOWS.md)。
> 第 3.1 节记录当前实现。其余章节保留早期设计目标、备选方案和验收标准。路线图中的人周、拟拆分的 crate 和性能目标不表示已经交付。
> 写入安全、Git 语义和可复现证据优先。

---

## 1. 背景、定位与验收基线

### 1.1 产品定位
ZGit 源自 Rebased / IntelliJ IDEA Community 的独立 Git 客户端实践（见 [README.md](file:///Users/lanqi/zd_coding/ZGit/README.md)）：保留 IntelliJ 最核心的五大 Git 工作流（**Commit、Git Log、交互式 Rebase、三方合并冲突解决、代码级 Diff**），彻底脱离 JVM / Swing / VFS / PSI 底座，以原生架构实现数量级的内存与响应速度跃升。

### 1.2 性能目标预算与测量口径（待 M0 原型实测校准冻结）

所有性能对比必须基于**同一台 Apple Silicon 机器、同一批仓库、同一组端到端任务**，先采集现版 ZGit / Rebased 基线，再对比原生版本。统计时区分**冷缓存 / 热缓存**、**首次打开 / 重复打开**，报告 **p50 / p95、帧时间与掉帧率**。

| 指标维度 | 测量口径 | 中等仓库目标（~1 万 commits / 5 千文件） | 超大仓库目标（50 万+ commits / 5 万+ 文件，如 `intellij-community`） |
| :--- | :--- | :--- | :--- |
| **窗口可交互** | 进程启动到首帧可响应输入 | < 80 ms（待 M0 校准） | < 120 ms（待 M0 校准） |
| **首屏 Log 可见** | 打开仓库到视口 40 行可读（有 `commit-graph`） | < 100 ms | < 250 ms |
| **内存占用** | 同时记录 `phys_footprint`、RSS、Metal 分配与子进程峰值 | `phys_footprint` 25–55 MB | `phys_footprint` < 140 MB（稳态，含图与受限缓存） |
| **工作区刷新** | 分级计量：单文件变更 / 批量收敛 / 丢事件全量校准 | 单文件 < 25 ms（快路径防抖 10 ms） | 单文件 < 50 ms；批量 50–100 ms 防抖收敛 |
| **滚动流畅度** | 120 Hz ProMotion（8.33 ms/帧） | p95 帧时间 < 8.33 ms，掉帧率 < 1% | p95 帧时间 < 8.33 ms，掉帧率 < 1% |
| **空闲功耗** | 稳定空闲 30s 后 CPU 与每秒唤醒次数 | CPU < 0.2%，唤醒次数趋近 0 | CPU < 0.2%，唤醒次数趋近 0 |

> [!NOTE]
> Apple Silicon 采用统一物理内存架构，不能用“Metal 显存不计入 RSS”或“全部算进 RSS”一概而论。M0 起统一使用 macOS `task_vm_info.phys_footprint` + Instruments Metal Resource Allocations 联合归因。

---

## 2. 技术栈选型与合规边界

### 2.1 核心技术栈

| 层级 | 选型 | 选型理由与约束 |
| :--- | :--- | :--- |
| **核心语言** | **Rust** (2024 edition) | 零 GC、可控内存布局、无数据竞争并发，与 `gix` / `imara-diff` / `tree-sitter` 零 FFI 共享内存 |
| **UI 渲染框架** | **GPUI**（独立官方仓库 `zed-industries/gpui` / crates.io `0.3.x+`） | macOS 使用 Metal，Windows 使用 Direct3D 11。两端共用虚拟列表。**许可证硬约束**：仅使用 Apache-2.0 的 `gpui` 平台层，**严禁直接引入 Zed 的 GPL-3.0 UI 组件 crate**，自建薄封装 `zgit-ui-kit` |
| **Git 只读引擎** | **`gitoxide (gix)`**（固定版本 + 显式 feature 集） | 纯 Rust、零拷贝 mmap、原生支持单文件与 split `commit-graph`、`multi-pack-index`、并行 status |
| **Git 写操作引擎** | **系统原生 `git` CLI**（最低版本探测，如 Git >= 2.38） | commit / rebase / merge / push / pull / hooks / GPG & SSH 签名 / credential helper / LFS 语义 100% 一致 |
| **文本存储** | **`ropey`** (Rope) | O(log N) 编辑与行切片，支撑大文件 Diff 与三方合并中栏编辑 |
| **Diff 算法** | **`imara-diff`** | 极速 Histogram / Myers 行级 Diff，配合独立预算的词/字符级 inline diff |
| **语法高亮** | **`tree-sitter`** | 增量 AST 解析、无正则回溯爆炸、按需加载 grammar |
| **文件监听** | **`notify` 平台后端** | 仅作**失效提示（Invalidation Hint）**，必须显式处理 `MustScanSubDirs` / `UserDropped` / `KernelDropped`（`Flag::Rescan`） |

### 2.2 `gix` 与系统 `git` 兼容合同（Dual-Track Contract）
防止“界面显示一套状态、提交时写入另一套结果”：
1. **显式兼容矩阵**：固定 `gix` 与目标 `git` 版本，建立 `仓库特性 × 操作` 矩阵，使用同一批测试仓库对 `gix` 与 `git` 的 refs、status、Index stages、对象读取做差分测试（Differential Testing）。
2. **自动降级策略**：对于尚未通过差分验证的组合（如 `reftable`、`sparse-index`、`split-index`、`partial-clone`、自定义 `clean/smudge` filter），按操作自动降级到 `git --no-optional-locks status --porcelain=v2 -z` 或明确标为只读/受限。
3. **Finder 启动环境探测**：从 macOS Finder 启动时无终端 `PATH`，须显式探测并允许用户配置固定 `git` 可执行路径（如 `/opt/homebrew/bin/git`、`/usr/bin/git`），记录版本并做命令能力探测。
4. **原始字节保真**：CLI 解析统一使用 `-z` 零字节分隔，路径与文件名在内部保留原始 `BString` / `OsString`，绝不盲目假设 UTF-8。

---

## 3. 系统架构与并发资源所有权

### 3.1 当前工程与平台边界

```mermaid
flowchart TD
    UI["共享 GPUI 界面 · ui.rs 和 ui/"]
    Core["共享 Rust 核心 · Git、图、Diff、合并、Rebase、批处理"]
    Ports["platform.rs · ProcessTree、Endpoint、平台模块和 GPUI 接口"]
    Mac["macos · AppKit、Metal、Unix Socket、进程组"]
    Win["windows · Win32、Direct3D 11、命名管道、Job Object"]
    UI --> Core
    UI --> Ports
    Core --> Ports
    Ports --> Mac --> App["ZGit.app"]
    Ports --> Win --> Exe["ZGit.exe"]
```

工程保留一个 Cargo 包。入口在 `zgit-native/src/main.rs`，同一程序兼任 Git 编辑器和 AskPass 助手。
`Cargo.toml` 按目标选择依赖，`build.rs` 读取 `CARGO_CFG_TARGET_OS` 和 `TARGET`。两端共用 `ZGit.properties`。
macOS 构建编译 `native/macos/*.m`。Windows 构建编译 `native/windows/ZGit.rc`，嵌入版本、图标和清单。

| 能力 | 共享实现 | macOS 适配 | Windows 适配 |
| --- | --- | --- | --- |
| 界面 | GPUI 页面、快捷键、文件选择、剪贴板、弹窗参数 | AppKit 原生视图、菜单和面板 | Win32 EDIT 子窗口、菜单和模态窗口、DWM 标题栏 |
| Git | `git.rs` 参数、环境、读写并发与超时 | Git 路径、进程组、TERM 和 KILL | Git for Windows 路径、挂起启动、加入作业后恢复、关闭作业清理进程 |
| 交互 | `ipc.rs` 校验会话、请求角色、序号、响应、编辑目标和文件版本 | 临时目录内的 Unix 套接字 | 仅限当前用户的本地命名管道 |
| 写入 | `diff.rs`、`merge.rs`、`actions.rs`、`workflow.rs` 校验预览、索引和内容 | 路径字节、文件身份、禁止跟随链接、交换文件 | UTF-16 路径、卷和文件编号、重解析点检查、ReplaceFileW 与备份 |
| 监听 | `watch.rs` 合并事件，元数据变化、重命名、错误或超过 64 条路径时重新扫描 | notify 平台后端 | notify 平台后端，每 60 秒补一次全量刷新请求 |
| 内存 | `memory.rs` 读前预留，读取时检查应用和直接子进程，写入不中断 | physical footprint | 私有提交量与私有工作集取较大值。缺少私有工作集时用工作集替代。另记峰值，GPU 单列 |

**扩展规则**

1. Git 功能和状态只写在共享模块。页面只写在 `ui/`。先复用 GPUI 的系统能力。
2. 进程树和通信端点分别实现 `ProcessTree` 和 `Endpoint`。文件、内存和面板通过条件编译选择同名模块，避免每个函数都增加一层转发。
3. 新系统能力在 `src/platform/` 实现。新增平台还需要选择 GPUI 后端、目标依赖、资源和验收脚本。
4. 两个平台都运行共享用例。原生交互、进程清理、权限和资源测量另做平台验收。不得将一个系统的内存值换算成另一个系统的实测值。

**文件内容和路径**

Git 输出的路径只在展示时允许有损转换。写入使用原始路径。Windows 拒绝无法安全转换的名称、设备别名和备用数据流。
局部操作区分工作树字节、Git 内容和显示文本。共享代码读取属性、`core.autocrlf` 和 `core.eol`。
需要规范化时，用 Git 的 `hash-object --path` 核对转换。拒绝无法证明安全的过滤器、混合换行转换和过期预览。
恢复文件前重新检查身份、内容、权限和索引。替换后核对被换出的内容。发生竞争时保留恢复文件，并报告路径。

### 3.2 线程与运行时所有权（杜绝过载与死锁）
1. **GPUI 主线程**：唯一持有 UI 视图状态，使用 GPUI 原生帧调度（底层适配 macOS `NSWindow.displayLink`，不另起废弃的 `CVDisplayLink` 线程）。禁止同步磁盘 IO、子进程等待或重计算。
2. **Tokio IO 运行时（少量线程，如 2 线程）**：专管 `git` 子进程生命周期、流式排空 stdout/stderr（**绝不被 UI 反压阻塞**）、`FSEvents` 接收与防抖、以及独立于写队列的 `zgit-ipc`（UDS 监听）。
3. **统一有上限 CPU 计算池（单一 Rayon 池，线程数上限 `min(cores/2, 4)`）**：负责 `gix` 并行 status（显式限制 `gix` 内部线程数，避免嵌套并行）、拓扑与泳道计算、`imara-diff`、`tree-sitter`。使用 `gix::ThreadSafeRepository` 按工作线程按需获取局部 `Repository`。
4. **双通道通信模型**：
   - **Coalescing 通道（最新覆盖）**：用于视口滚动预取、文件状态刷新、搜索输入过滤，丢弃过期中间态；
   - **Reliable 通道（可靠必达）**：用于写操作结果、Rebase editor 回调、AskPass 凭据应答、进程退出事件。
5. **协作取消与子进程清理**：CPU 任务统一传入 `CancellationToken`（贯穿解码、Diff、高亮全链路）；外部 `git` 子进程放入独立进程组，取消时可控清理后代进程并回收状态。

---

## 4. 极限内存模型与状态一致性

### 4.1 紧凑 Commit Graph 与 SHA-1 / SHA-256 兼容
修复“固定 `[u8; 20]` 却宣称兼容 SHA-256”及 `hashbrown` 内存低估问题：

1. **优先零拷贝复用磁盘查找结构**：
   - 优先通过 `gix-commitgraph` 直接 mmap 读取单文件及 **split `commit-graph` 链**，直接利用其内置 Fanout 表 + 有序 OID 二分查找，**避免在堆上盲目复制 50 万项 `HashMap`（`hashbrown` 50 万项实测需 `2^20` 桶，仅表本身即占 ~26.2 MB）**。
2. **算法无关的内部表示**：
   - API 边界使用带算法标签的 `ObjectId`；内部图结构按仓库格式分派定宽存储：
     ```rust
     pub enum OidStorage {
         Sha1(Vec<[u8; 20]>),
         Sha256(Vec<[u8; 32]>), // 架构预留；v1.0 首发范围限定 SHA-1，SHA-256 独立验收后开放
     }
     ```
   - **分离 Generation 与 Flags**：不再硬塞进单个未定义 `u32`，而是保留 64-bit corrected commit date / generation 值（或直接复用 `gix-commitgraph` 解码接口）与独立 `flags: u32`。
   - **CSR 契约**：`parent_offsets` 长度严格为 `N + 1`，显式标记未知父节点（如 shallow clone 截断）与越界保护。
3. **首次打开与增量更新分离**：
   - 分开定义三个里程碑状态：**窗口可操作** -> **首批视口日志可见**（无图时先拉视口与少量预取，UI 明确显示“拓扑加载中”）-> **完整拓扑与泳道就绪**。
   - **应用私有缓存**与**写入仓库共享 `.git/objects/info/commit-graph`** 严格分离；后者为可选、可取消的后台维护任务，绝不静默长期霸占 IO。
   - 对象拓扑节点可复用，但**引用可达性、过滤结果与泳道布局**在分支切换、reset、force-push 后必须按查询重算（处理 shallow / replace refs / 时钟偏斜）。

### 4.2 分项内存预算与严格计费
除业务缓存外，显式为**在途任务、快照切换峰值、Metal/UI 纹理、子进程**设置独立预算：
- **Commit Metadata LRU**：上限 **8 MB**（按实际堆容量计费）
- **Diff / Blob LRU**：上限 **16 MB**（含 `ropey` 分配容量）
- **Tree-sitter AST & Highlight LRU**：上限 **16 MB**
- **稀疏泳道检查点（Sparse Layout Checkpoints）**：按确定排序与过滤条件，每隔固定步长（如 1,024 行）存一份轻量活跃泳道快照，跳转至第 10 万行时从最近检查点 O(1) 恢复窗口，上限 **4 MB**。
- 超出总预算时，优先收缩预取窗口与语法高亮缓存；关闭仓库标签页立即释放对应 `RepoSession`。
- **分配器策略**：M0 先完成分项内存归因（空窗口 / 开仓 / 连续看 Diff / 关仓），仅当稳定态主要膨胀来自堆保留页时，再对 `libmalloc` 与 `mimalloc` 做 A/B 测试。

### 4.3 Watcher、Worktree 与快照世代一致性
1. **真实 Git 路径解析**：打开仓库时通过 `git rev-parse --git-dir --git-common-dir --git-path index` 解析真实路径（完美兼容 linked worktree 中 `.git` 为文本文件的场景）与引用存储后端（files / reftable）。
2. **分域写协调**：Index 写入按 **worktree** 串行协调，引用（refs）写入按 **common-dir** 串行协调；外部进程并发交由 Git 原生锁文件与预期旧值校验裁决。
3. **分级失效与防陈旧覆盖**：
   - `FSEvents` 仅作失效提示：单路径事件 -> 增量校验（**已跟踪文件即使命中 `.gitignore` 也必须检查**）；收到 `MustScanSubDirs` -> 子树重扫；收到 `UserDropped` / `KernelDropped` -> 整仓校准。
   - 每次扫描产出的快照携带单调递增世代号 `(refs_gen, index_gen, worktree_gen)`，**旧世代后台结果严禁覆盖新世代状态**。

---

## 5. 四大核心功能与写入安全协议

### 5.1 Git Log 与分支泳道图
- 固定行高虚拟列表（默认 24px），通过**稀疏泳道检查点**支持任意位置秒级跳转；对超宽分支图设置最大泳道宽度预算与确定性折叠规则。
- 明确区分两种过滤语义：**“保留原图拓扑上下文”**（高亮匹配项）与**“按路径/条件简化历史”**（遵循 `git log` 历史简化语义，避免连线表达错误父子关系）。

### 5.2 Commit 工作流、Changelist 与事务性局部暂存（修复 P0-1 / P0-4）
1. **Changelist 语义边界（0.8.0）**
   - 列表分组和草稿独立。全部变更和批量提交使用各仓库的真实暂存区。
   - 单列表提交由 `workflow.rs` 构造临时索引。只提交所选列表已暂存的内容。检查分支和原索引，保留其他列表的暂存内容。
2. **安全局部暂存协议（取代不安全的 `git apply --cached --unidiff-zero`）**：
   - **严禁**对过期 Index 直接执行零上下文 `git apply --cached --unidiff-zero`。
   - 正确流程：
     1. 始终基于 **`Index -> Worktree`** 差异生成行/Hunk 选择；
     2. 记录目标路径的快照契约 `(path, stage=0, mode, old_index_oid, worktree_content_hash)`；
     3. 在内存中将选中变更合入 `old_index_oid` 对应原始内容，生成预期新字节流并写入对象库得到 `new_blob_oid`；
     4. 在提交到真实 Index 时，复核目标条目当前 `mode` 与 `oid` 是否仍等于 `old_index_oid`（CAS 语义）；若任何输入已变化，立即中止写入并提示用户刷新后重新确认。
   - **首版边界**：行/Hunk 级局部暂存仅对**普通文本文件**开放；改名、权限模式变更、未合并条目、二进制文件及未验证的 clean/smudge filter 文件统一走整文件暂存或禁用行级勾选。

### 5.3 交互式 Rebase 会话与恢复协议（修复 P0-3）
1. **独立 IPC 通道，彻底杜绝写队列死锁**：
   - `src/ipc.rs` 的 Unix 套接字或 Windows 命名管道监听与应答**完全独立于 `RepoWriteQueue`**，避免 `git rebase` 占着写队列等待 editor 应答、editor 应答又排队进写队列的死锁。
2. **Worktree 级操作会话**：
   - 按实际 worktree 维护 `RebaseSession`；每次启动 `git rebase -i` 生成唯一 `session_id`，环境变量注入私有 socket 路径、token 及角色（`GIT_SEQUENCE_EDITOR` / `GIT_EDITOR`）。
   - 每次 editor 回调携带 `(session_id, role, seq)`，helper 仅读写 Git 传入的受控目标文件。
   - Todo 编排以 **Git 实际生成的 `git-rebase-todo` 为基线**，固定编排时的 HEAD 与 base，完整保留并透传 Git 额外生成的指令（如 `label` / `reset` / `merge` / `update-ref` / `exec`）。
3. **无状态信任与外部变更恢复**：
   - 不依赖内存猜测 Rebase 进度；每次子进程退出、应用重启或外部终端执行 `git rebase --continue/--abort` 后，统一通过 `git rev-parse --git-path rebase-merge` 与 `rebase-apply` 重建真实状态。
   - 清晰区分：**等待 Editor / 冲突中 / `edit` 暂停 / Continue / Skip / Abort / Quit** 状态，支持多窗口并发与崩溃后无缝续接。

### 5.4 三方合并冲突解决器（修复 P0-2）
1. **完备的冲突输入模型**：
   - 每侧建模为可缺失的 `Option<MergeSide { path: BString, mode: EntryMode, oid: ObjectId }>`，并显式记录冲突类型（`both-modified`、`add/add`、`modify/delete`、`rename/delete`、`symlink`、`submodule gitlink`）与操作上下文（`Merge` / `Rebase` / `Cherry-pick` / `Revert` / `Stash`）。
   - **动态来源标签**：根据操作上下文准确显示来源（例如 Rebase 时 Stage 2 为 `Upstream / Target`，Stage 3 为 `Replaying Commit`，绝不写死误导性的 `Local / Remote`）。
   - 非普通文本冲突（删除/改名/符号链接/子模块）提供专门的结构化决策卡片，不强行塞进文本三栏。
2. **三栏编辑与 Magic Wand 边界**：
   - 优先保留 Git 已生成的工作区合并结果作为参考；三栏为 `Side A (只读) | Result (ropey 可编辑 + 撤销栈) | Side B (只读)` + GPU 贝塞尔连接带。
   - **Magic Wand** 仅对有明确三方语义（存在 Base、Ours、Theirs 三个文本侧）的冲突启用，单测必须覆盖：双方同位置插入、重叠修改、一侧删除一侧修改。
3. **明确的写回状态机（不伪造跨文件与 Index 的原子性）**：
   - Apply 前复核 Index 冲突 stages、目标工作区文件版本、文件类型与路径；
   - 若外部编辑器修改过目标文件，保留可恢复副本并提示合并/覆盖决策；
   - UI 明确区分三种状态：**“结果已写回工作区（未暂存）”** -> **“冲突已暂存（`git add` 成功）”** -> **“外部状态变化待复核”**，写回成功但 `git add` 因锁竞争失败时可一键重试暂存。

---

## 6. 信任边界、安全与熔断保护（修复 P0-5 / P1-9）

### 6.1 仓库信任模型（Restricted Mode）
“只读”不等于“不执行任意外部代码”（`core.fsmonitor`、`diff.*.textconv`、clean/smudge filter、hooks、credential helper 均可触发执行）。
- **首次打开未信任仓库**：默认进入**受限打开模式（Restricted Mode）**——仅读取基础 Git 对象与状态，显式禁用 `fsmonitor`、`textconv`、外部 filters、hooks 及网络访问。
- **用户显式确认信任后**：按操作启用 Hook、过滤器与凭据集成。
- **命令与凭据安全**：
  - 所有 CLI 调用采用参数数组 + `--` / `:(literal)` 显式字面 pathspec，杜绝参数注入；
  - `GIT_ASKPASS` / `SSH_ASKPASS` 使用独立隔离 IPC 会话，绑定请求与对应子进程，凭据内容**严禁进入任何日志或持久化文件**。

### 6.2 Diff 与大对象多维熔断
- **内容表示三分离**：严格区分 **Display 表示**（可能经编码转换或 `textconv`）、**Diff 输入表示**、**Git 写入原始字节表示**，绝不用 Display 文本反推补丁或写回工作区。
- **多维限流**：同时对**解码后体积**（而非压缩包大小）、**总行数**、**单行最大长度**、**Diff 计算超时（如 500 ms）**、**并发任务数**设硬上限。
- **二进制与编码识别**：结合 `.gitattributes`、BOM（区分 UTF-16 与真实二进制）及样本扫描判断；超出文本支持范围的文件提供只读查看或整文件操作。

---

## 7. macOS 专项工程验收项（M0 即启动验证）

不在末尾 M4 才踩 macOS 平台坑，以下项目在 **M0 真机原型**即纳入冒烟验收：
1. **中文系统拼音 IME**：实机验证 Commit Message 输入框与三方合并中栏的 `NSTextInputClient` 行为——marked text 下划线、Retina 屏幕下候选框精准锚点、选区替换、emoji 混输与撤销分组。
2. **原生 AppKit 集成**：`NSApplication.mainMenu` 菜单栏命令路由、焦点切换、多窗口管理、显示器热插拔（60Hz / 120Hz 切换）与基础 VoiceOver 可访问性。
3. **签名与公证链路**：早期即在 CI 跑通 Hardened Runtime、Developer ID 签名、Apple Notarization 与干净机器运行验证（确保内置 `zgit-ipc` / AskPass helper 同样完成签名）。

---

## 8. 分阶段路线图与务实工期估算（修复 P1-10）

> 以下工期以**具备 Rust + macOS 经验的 1–2 人小团队（按人周计）**为前提，区分**受限预览版**与**首个稳定版**；M0 跑完真实原型与差分测试后重算排期。

| 阶段 | 估算工期 | 范围与核心交付物 | 硬性验收门槛 |
| :--- | :--- | :--- | :--- |
| **M0：骨架、基线与高危验证** | **3 – 4 人周** | Rust Workspace、`gpui 0.3.x` macOS 可签名原型（含 IME/菜单冒烟）、现版 ZGit/Rebased 同机基线采集、`gix` vs `git` 差分测试框架 | 真机中文 IME 正常；跑通 Notarization；输出 `intellij-community` 级仓库实测内存/耗时基线并冻结指标 |
| **M1：极速 Git Log + Diff（只读预览）** | **6 – 8 人周** | `gix-commitgraph`（含 split graph）、稀疏泳道检查点、虚拟列表、多维过滤、`imara-diff` + `tree-sitter`、多维熔断 | 满足冻结后的启动/内存/帧率预算；受限打开模式不触发任何外部命令 |
| **M2：安全 Commit 工作流（预览版里程碑）** | **7 – 10 人周** | 工作区增量状态机、Changelist（本地分组）、CAS 事务性行/Hunk 局部暂存、Commit/Amend/Stash、Branch/Remote、独立 AskPass | **预览版可日常使用**（累计 ~16–22 人周）；差分测试覆盖外部并发修改、锁竞争与 Hook 失败 |
| **M3：三方合并器 + 交互式 Rebase** | **9 – 14 人周** | 完备多冲突模型三方合并器（含 Magic Wand 与三态写回）、独立 IPC 交互式 Rebase 会话与崩溃/外部操作恢复 | 验收复杂冲突（add/add、modify/delete、rebase 视角标签）、崩溃重开续跑、双窗口并发 |
| **M4：首个稳定版打磨与发布** | **5 – 8 人周** | IntelliJ 快捷键映射、多仓库标签页、内存归因与回归门禁、完整用户任务 E2E 验收、DMG 正式发布 | **首个稳定版**（累计 **30–44 人周**）；连续切换 10 个仓库无内存泄漏；所有 P0 写入安全用例 100% 通过 |
| **后续单列（v1.1+）** | 单独立项 | Intel 通用二进制、SHA-256 仓库完整验收、Linux 移植 | 按独立 RFC 评审后排期 |

---

## 9. 核心端到端验收清单（面向用户结果）

1. **局部暂存安全**：在终端修改并暂存同一文件后，在 ZGit 点击勾选旧视图中的某行，ZGit 必须拒绝错写并提示刷新，绝不静默破坏 Index。
2. **三方合并完整性**：在 `git rebase` 冲突中打开合并器，左右栏明确标示上游与当前重放提交；Apply 写回后若 `git add` 遭遇锁竞争，界面准确显示“已写回未暂存”并支持一键重试。
3. **Rebase 崩溃恢复**：在 10 个 commit 的交互式 Rebase 中途遇冲突，强杀 ZGit 并在外部终端执行 `git rebase --continue` 后重新打开 ZGit，界面能准确恢复到当前真实进度。
4. **信任边界防护**：首次打开包含恶意 `fsmonitor` / `textconv` 配置的未知仓库时，受限模式下零外部进程执行。
5. **性能与功耗回归**：在 `intellij-community` 级仓库上连续浏览 50 个 Diff 并关闭仓库后，`phys_footprint` 回落至基线附近，空闲状态 CPU < 0.2%。
