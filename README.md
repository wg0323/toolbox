# Toolbox

Windows 本地开发环境控制台，把日常命令行琐事放进一个窗口：

- JDK 与 Node 的下载、安装、切换、卸载全部由 Toolbox 直接完成；已安装 jvms / nvm 时自动接管它们的目录与链接。
- 枚举 TCP 监听端口，识别 Spring Boot 进程，一键结束并确认端口释放；概览页监控 WinNAT 服务状态，Docker 网络异常时一键重启。
- 把 VSCode / Cursor / Qoder CN / CodeBuddy CN 的扩展、MCP 服务器与用户设置备份到 Gitee 私有仓库，换机一键恢复。

![概览](assets/概览.png)

## 功能

### 概览

打开即是概览页：当前生效的 JDK、Node 版本，本机 Java 监听数量与 Spring Boot 端口。点击卡片进入对应页面。

下方是 WinNAT 服务卡：Docker 容器启动报 `bind` / socket 权限错误时，从这里一键重启服务释放被占用的 NAT 端口。重启需要管理员权限，期间 Docker / WSL 网络短暂中断，已有容器的端口映射需重启容器后恢复。

### JDK 管理

![JDK 管理](assets/jdk管理.png)

- 版本目录：接管模式下沿用 jvms 的 `store`，自管模式使用 `%LOCALAPPDATA%\Toolbox\runtime\jdk\store`。
- 安装来自 Adoptium API（可切换清华镜像），下载后做 sha256 校验再解压。
- 远程列表按版本线分组，LTS 版本线标注 `LTS`；打开「列出全部」可查看每条线的历史 GA 版本。
- 切换通过重建 current 链接完成：自管模式为目录 junction，无需管理员；接管 jvms 时沿用 `C:\Program Files\jdk` 链接，需要管理员权限。
- 当前版本、链接目标与 `java -version` 三方比对，不一致时给出告警。
- 当前使用中的版本禁止卸载。
- 支持从 zip 导入已有 JDK：选择压缩包后解压、按 `java -version` 识别版本并移入版本目录。

安装弹窗的版本列表（LTS 标注、已安装标记）：

![JDK 安装版本](assets/jdk管理-安装版本.png)

### Node 管理

![Node 管理](assets/node管理.png)

- 版本目录：接管模式下沿用 nvm `settings.txt` 中的 `root`，自管模式使用 `%LOCALAPPDATA%\Toolbox\runtime\node\store`。
- 安装来自 nodejs.org 或 npmmirror 镜像，sha256 校验后解压。
- 切换通过重建 current 链接完成：自管模式免管理员；接管 nvm 需要管理员权限，不再弹 nvm 的单次 UAC。
- 支持远程版本列表、安装、卸载；当前使用中的版本禁止卸载。
- 切换后若目标版本缺少 pnpm，自动在任务抽屉里后台安装（按 Node 版本选择 pnpm 规格，走 npmmirror 源），可查看进度或取消。
- 底部可切换下载源；接管模式下不再写入 nvm 的 `settings.txt`。

安装弹窗的版本列表（LTS / Current 分组、已安装标记）：

![Node 安装版本](assets/node管理安装版本.png)

### 端口占用

![端口占用](assets/ports.png)

- 通过 `GetExtendedTcpTable` 直接读取 TCP 监听表，只保留 LISTEN 状态，不解析 `netstat` 文本。
- 按命令行识别 `Spring Boot`、`Java`、`Java (IDE)`、`Node`、`Docker`，界面始终展示命令行原文供核对。
- 同一进程的 IPv4 / IPv6 双栈监听合并为一行，地址显示为 `0.0.0.0 / ::`。
- 默认只看 Java / Spring Boot；按端口号或进程名搜索时绕过过滤，显示真实占用者。
- 支持自动刷新、快捷端口、详情抽屉、结束进程并轮询确认端口释放。
- 系统关键进程禁止结束；Docker 端口代理会额外提示结束它不会停止容器。

### IDE 同步

- 自动检测本机 VSCode、Cursor、Qoder CN、CodeBuddy CN 四家 IDE 的扩展清单、MCP 服务器配置与用户设置。
- 云端存于 Gitee 私有仓库的单个 `latest.json` 快照：在页面填入用户名、仓库名、分支、文件路径与私人令牌（需 projects 权限），先测连接。
- Pull（云端 → 本地）只补缺不删本地；Push（本地 → 云端）按本地优先的并集合并后上传；同名不同值一律进差异清单，默认不覆盖。
- 恢复扩展走各 IDE 官方 CLI 逐个安装，进度在任务抽屉里可见、可取消；写回配置前自动生成 `.bak` 备份。
- 检测不到 CLI 的 IDE（例如本机 CodeBuddy CN）降级为仅同步清单，安装扩展需自行处理。
- VSCode 的 `settings.json` 常带注释（JSONC），读取时自动剥离注释，回写为标准 JSON（原文件有 `.bak`）。

### 设置

![设置](assets/设置.png)

- 展示 jvms / nvm 路径、`JAVA_HOME`、`NVM_SYMLINK`，可直接打开工具目录。
- 运行时区块：JDK / Node 的管理模式（自管 / 接管 / 失效）、store 路径与 current 链接目标。
- 切换深色 / 浅色主题。
- 非管理员时可从设置页重启提权。

### 下载与镜像

下载中断会自动重试（任务抽屉里可见“正在重试（N/3）”）；连续失败会给出错误详情。清华镜像只同步 LTS 版本线（8/11/17/21/25），非 LTS 版本（如 24/26/27）在镜像上不存在，会返回 404；而这些版本的官方包托管在 GitHub Releases，需要能访问 GitHub 才能下载。

![下载重试与镜像 404](assets/下载失败.png)

## 环境要求

- Windows 10 / 11
- 无需预装 jvms / nvm：全新机器初始化后即可使用；已安装时自动接管它们的目录与链接
- 安装 JDK / Node 需要能访问相应下载源（Adoptium、nodejs.org 或镜像），下载后做 sha256 校验
- 运行需要 WebView2 Runtime（Windows 11 自带）
- 构建需要 Node 20.19+、Rust 1.85+（edition 2024）、VS Build Tools（MSVC）
- IDE 同步需要自备 Gitee 私有仓库与具有 projects 权限的私人令牌，不配置时其它功能照常可用

## 技术栈

- 桌面壳：Tauri 2
- 前端：Vue 3 + TypeScript + Vite + Naive UI
- 系统调用：Rust + `windows` crate（TCP 表、进程信息、目录 junction、管理员检测、文件选择对话框、环境变量广播）；下载与解压用 reqwest / zip / sha2。

## 目录结构

| 路径 | 说明 |
|---|---|
| `src/` | 前端页面、组件与 API 封装 |
| `src-tauri/src/` | Rust 命令与系统调用 |
| `src-tauri/src/runtime/` | 自研运行时：模式判定、下载、解压、链接、环境变量 |
| `src-tauri/src/idesync/` | IDE 同步：IDE 探测、配置采集与写回、Gitee 客户端、合并与差异 |
| `docs/preview/` | 效果图：runtime.html、winnat.html、idesync.html（静态 HTML，可直接浏览器打开） |
| `assets/` | README 截图 |
| `package.bat` | 打包脚本 |

## 开发

```bash
npm install
npm run tauri dev
```

前端单独调试：

```bash
npm run dev
```

## 构建

推荐用项目根目录的 `package.bat`，双击或命令行运行均可：

```bat
package.bat
package.bat exe
package.bat debug
```

| 命令 | 作用 |
|---|---|
| `package.bat` | 完整打包：exe + MSI + NSIS 安装包 |
| `package.bat exe` | 只出单个 exe，不生成安装包（更快） |
| `package.bat debug` | debug 版本，便于定位问题 |

脚本会检查 node / cargo、缺依赖时自动 `npm install`、清理旧安装包，最后打印产物路径。

产物位置：

| 文件 | 路径 |
|---|---|
| 免安装 exe | `src-tauri/target/release/toolbox.exe` |
| MSI 安装包 | `src-tauri/target/release/bundle/msi/Toolbox_<version>_x64_en-US.msi` |
| NSIS 安装包 | `src-tauri/target/release/bundle/nsis/Toolbox_<version>_x64-setup.exe` |

也可以直接用原生命令：

```bash
npm run tauri build
```

## 权限说明

- 接管 jvms 时，切换需要管理员权限（重建 `C:\Program Files\jdk` 链接）；接管 nvm 时同样需要以管理员身份运行。
- Toolbox 自管环境的安装与切换都在用户目录内完成，不需要管理员权限。
- 初始化自管环境会写入用户级环境变量（`JAVA_HOME`、`PATH`），不修改系统级设置；其他已打开的程序需重启后生效。
- 端口查询与结束普通权限即可，但读取管理员进程的命令行、结束管理员进程需要提升权限。
- 重启 WinNAT 服务需要管理员权限；普通用户操作时会引导以管理员身份重启。
- IDE 同步读写当前用户的 IDE 配置与 Gitee 仓库，不需要管理员权限。

## 已知限制

- 旧工具留下的版本目录不会被自动导入：JDK 可用「导入 JDK」从 zip 手动导入，其它情况需按目录约定手动放入 store。
- 切换版本时会重建链接；若有进程占用目标目录，切换会失败并提示先结束相关进程。
- JDK 清华镜像只同步 LTS 版本线（8/11/17/21/25）；非 LTS 版本（24/26/27 等）需使用 Adoptium 官方源，官方包托管在 GitHub Releases，需要能访问 GitHub。
- 端口页只枚举 TCP 监听（HTTP 服务都在其中），不做 UDP 与已建立连接。
- 结束进程使用 `TerminateProcess`，Spring Boot 的 shutdown hook 不会执行，未刷盘的数据可能丢失。
- “只看 Java / Spring Boot”基于命令行启发式判断，只作为辅助，判断依据以详情里的命令行为准。
- 设置页展示的环境变量、jvms/nvm 路径探测是应用启动时的快照；JDK / Node 一致性探测已按注册表中的最新 PATH 解析，改完环境变量点「刷新」即可生效，无需重启应用。
- IDE 同步只覆盖上述四家 IDE 的扩展、MCP 与用户设置；keybindings、snippets、任务与 workspace 级 `.vscode/mcp.json` 不参与同步。
- 云端快照是明文 JSON，MCP 配置里的 API Key 会原样上传，只应存私有仓库；settings 中的本机路径字段跨机后可能失效，需在差异清单中手动处理。
- IDE 同步不做冲突自动裁决，删除只能在差异清单里手动勾选；Gitee 仓库需自行创建，云端被其他机器更新（409）时刷新后重试。
