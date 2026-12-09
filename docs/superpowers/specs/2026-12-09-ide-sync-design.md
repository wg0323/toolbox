# IDE 配置同步（云端备份）设计文档

日期：2026-12-09
状态：待用户批准
作者：Qoder + 王刚

## 1. 背景与意图

用户在同一台 Windows 机器上安装了 VSCode、Cursor、Qoder CN、CodeBuddy CN 四个 IDE，均装有大量扩展；其中 Qoder、Cursor、CodeBuddy 还配置了 MCP 服务器。痛点是：

- 换电脑时四个 IDE 的扩展、MCP、用户设置全部要手工重装重配；
- 在任一机器上发现好用的扩展/MCP，其他机器无法快速获得。

目标是在 Toolbox（现有 Tauri 2 桌面工具）中新增「IDE 同步」模块：把本机四家 IDE 的**扩展清单、MCP 服务器配置、用户设置**导出到云端；换机时一键拉取恢复；日常双向合并同步——本地新增的推到云端，云端有而本地没有的拉下来；删除仅在手动勾选时执行。

## 2. 目标 / 非目标 / 反目标

### 目标

1. 检测四家 IDE 的安装状态、扩展目录、MCP 配置文件、用户设置文件、CLI 可执行文件位置。
2. 采集扩展清单（id + 版本）、MCP 服务器配置、用户 settings 为统一快照。
3. 快照上传到 Gitee 私有仓库（单 JSON 文件），从云端拉取并应用。
4. 合并式同步：上传为本地优先并集；下载为云端补缺、不删本地；删除操作只通过手动勾选执行。
5. 扩展批量安装走各 IDE 官方 CLI，逐个执行、进度可视化（复用现有 TaskDrawer 事件流）。
6. MCP 配置跨 IDE 格式转换（VSCode `servers` ↔ 其他 IDE `mcpServers`）。
7. 所有写文件操作前自动 `.bak` 备份。

### 非目标（首版不做）

- 不做自动/定时同步：全部由用户点按钮触发，无后台网络请求。
- 不支持 Trae CN、通义灵码、WorkBuddy 等其他 VSCode fork（检测器按注册表结构预留扩展位）。
- 不同步 keybindings / snippets / tasks / UI state。
- 不处理 workspace 级配置（项目内 `.vscode/mcp.json`）。
- 不做冲突自动裁决：同键不同值一律进差异清单，默认不覆盖。
- 不自建服务器、不做账号体系。
- 不自动创建 Gitee 仓库（用户在 Gitee 手动建私有仓库后填入 owner/repo/token）。

### 反目标（出现即视为失败）

- 同步过程损坏本地 IDE 配置且无法通过 `.bak` 恢复。
- 上传内容超出范围（如把扩展二进制目录、IDE 缓存传上云）。
- 换机恢复后 IDE 无法启动或扩展大面积不兼容（安装必须走官方 CLI，不复制目录）。

## 3. 约束与规范核对

### 3.1 desktop-stack 铁律核对

| 条款 | 本方案遵循方式 |
| --- | --- |
| 铁律 2：系统能力在 Rust 侧，前端只经 api.ts | 采集/Gitee 调用/合并/写回/扩展安装全部在 `idesync` Rust 模块，前端仅新增 api.ts 方法 |
| 铁律 3：命令返回 `Result<T, String>`，前端处理失败分支 | 所有 `ide_sync_*` 命令遵循；前端每个调用带 catch |
| 铁律 4：阻塞工作不占命令线程，长任务 emit 事件 | Gitee 网络请求、扩展安装、全盘采集均通过 `spawn_blocking` + 现有 `task://event` 流推进度 |
| 铁律 5：子进程隐藏控制台 `CREATE_NO_WINDOW` | 扩展安装的 CLI 子进程必须加（复用 `cli::CREATE_NO_WINDOW`） |
| 铁律 11：不做后端/账号/云同步，"确需时单独评估" | 见 3.2 单独评估 |

### 3.2 「云同步」单独评估（铁律 11 要求）

- **为什么必须云**：用户核心诉求是跨机器恢复，本地文件无法跨机。
- **为什么选 Gitee 仓库而非自建服务端**：备份是纯个人私有数据、体量 < 1MB、读写频率极低。Gitee 私有仓库免费提供存储、认证（私人令牌）与版本历史，自建服务端需要服务器、域名、认证、运维，收益为 0、成本远高于收益，按 solution-design 判定为「禁止采纳」。
- **为什么不选 Gist/WebDAV**：GitHub Gist 国内网络不稳定（用户已明确）；WebDAV 各网盘协议兼容性参差、还需存第二种凭据。统一用 Gitee Contents API（HTTP JSON）最贴合现状。

### 3.3 用户已确认的决策

| 决策点 | 结论 |
| --- | --- |
| 云端存储 | Gitee 私有仓库（国内网络友好） |
| 同步范围 | 扩展 + MCP + 用户 settings |
| 同步策略 | 合并叠加，删除需手动 |
| 密钥处理 | 明文上传（私有仓库，自担风险，UI 明示） |
| 触发方式 | 纯手动按钮 |
| IDE 范围 | 仅 VSCode / Cursor / Qoder CN / CodeBuddy CN |

## 4. 方案决策与备选

### 4.1 云端文件组织：单 JSON 快照（选定）

- **选定**：单个 `latest.json` 全量快照，一次 PUT 原子提交。
- 备选 A「按 IDE 拆多文件」：git diff 友好，但 Gitee Contents API 单文件单次调用、多文件非原子，实现与一致性成本高，否决。
- 备选 B「本地目录 + 网盘同步」：非应用内一键闭环，不满足诉求，否决。
- 快照带 `schema` 版本号，将来结构变更可迁移。

### 4.2 扩展恢复：官方 CLI 安装（选定）

- **选定**：`<cli> --install-extension <id>[@<version>]` 逐个安装；已装同版本跳过。
- 备选「复制扩展目录」：跨引擎版本兼容风险大、IDE 可能不识别，否决。

### 4.3 MCP 存储：云端规范化（选定）

云端统一 `mcpServers` 映射；读写时按目标 IDE 转换根键。VSCode 另有可能将 MCP 写在 `settings.json` 的 `mcp` 段（含 `servers`/`inputs`），读取时两处都读、以 `mcp.json` 为主；写回只写 `mcp.json`（不碰 settings 中的 mcp 段，避免双重来源）。

## 5. 参考项目清单

| 项目 | 链接 | 活跃度（2026-12-09 核实） | 参考维度 |
| --- | --- | --- | --- |
| sodeyama/sync-mcp-config | https://github.com/sodeyama/sync-mcp-config | 1 star，2025-06 创建、2025-10 停更 | dry-run 差异预览、同步前自动备份、工具格式转换矩阵 |
| mcpcm (npm) | https://www.npmjs.com/package/mcpcm | npm 包，个人维护 | 跨 agent 的 MCP 配置同步语义（sync --from --to） |
| Shan Khan code-settings-sync | https://github.com/shanalikhan/code-settings-sync | VSCode 市场常青扩展 | 快照式手动上传/下载模型、Gist 存储思路 |
| VSCode 官方 Settings Sync / Profiles | https://code.visualstudio.com/docs/configure/settings-sync | 官方 | 可选同步项（Extensions/Settings/MCP）的范围设计 |

适配差异：上述工具要么只做 MCP、要么只覆盖 VSCode 一家。本方案在其合并/转换/备份思路基础上，扩展为「四 IDE × 三配置维度 × Gitee 云端 × GUI 闭环」，属于改造而非照搬。

## 6. 数据模型

### 6.1 快照格式（云端 `latest.json`）

```json
{
  "schema": 1,
  "updatedAt": "2026-12-09T12:00:00+08:00",
  "updatedBy": { "machine": "DESKTOP-XXXX", "user": "admin" },
  "ides": {
    "vscode": {
      "extensions": [{ "id": "vue.volar", "version": "3.4.1" }],
      "mcpServers": { "playwright": { "command": "npx", "args": ["@playwright/mcp@latest"] } },
      "settings": { "editor.formatOnSave": true }
    },
    "cursor": { "...": "同构" },
    "qoder-cn": { "...": "同构" },
    "codebuddy": { "...": "同构" }
  }
}
```

- `ides` 键固定枚举：`vscode | cursor | qoder-cn | codebuddy`。
- `extensions` 只存 id 与版本（不存路径、时间戳等本机信息）。
- `mcpServers` 条目保留原始字段（command/args/env/url/type/headers），不做裁剪。
- `settings` 为顶层 key → 任意 JSON 值。
- Rust 结构体 `#[serde(rename_all = "camelCase")]`、`#[serde(default)]` 容忍缺字段。

### 6.2 本机检测结果（前端展示用）

```ts
interface IdeDetection {
  id: "vscode" | "cursor" | "qoder-cn" | "codebuddy";
  name: string;
  installed: boolean;
  extensionsDir: string | null;
  mcpFile: string | null;          // null = 未配置
  settingsFile: string | null;
  cliPath: string | null;          // null = 无 CLI，安装功能禁用
  extensionCount: number;
  mcpCount: number;
  settingsCount: number;
  warnings: string[];
}
```

## 7. IDE 探测矩阵（本机已实证）

| IDE | 扩展清单 | MCP 配置 | 用户设置 | CLI |
| --- | --- | --- | --- | --- |
| VSCode | `~/.vscode/extensions/extensions.json` | `%APPDATA%\Code\User\mcp.json`（根键 `servers`；另读 `User\settings.json` 的 `mcp` 段） | `%APPDATA%\Code\User\settings.json` | `code`（PATH 已验证） |
| Cursor | `~/.cursor/extensions/extensions.json` | `~/.cursor/mcp.json`（根键 `mcpServers`） | `%APPDATA%\Cursor\User\settings.json` | `cursor`（PATH 已验证） |
| Qoder CN | `~/.qoder-cn/extensions/extensions.json` | 候选：`~/.qoder-cn/mcp.json` → `~/.qoder/mcp.json` → `%APPDATA%\QoderCN\SharedClientCache\mcp.json`（实现期实测确认优先级） | 候选：`%APPDATA%\Qoder\SharedClientCache\settings.json` → `~/.qoder-cn/settings.json` | `qoder-cn`（PATH 已验证） |
| CodeBuddy CN | `~/.codebuddycn/extensions/extensions.json` | `~/.codebuddy/mcp.json`（官方文档；本机尚未创建，需处理文件不存在） | 候选：`%APPDATA%\CodeBuddyCN\User\settings.json`（实现期探测） | 无 PATH CLI；探测 `%LOCALAPPDATA%\Programs\CodeBuddy CN\bin\*.cmd` |

实现要求：

- 每个 IDE 的路径以「候选列表 + 存在性检测」实现，不硬编码单一结论；`~` 用 `USERPROFILE` 展开，`%APPDATA%` 用 `appdata` 环境变量。
- CLI 探测顺序：`where <cli>`（PATH）→ 已知安装目录候选。找不到 CLI 时该 IDE 的"安装扩展"禁用、其余功能可用。
- 所有候选路径与探测结论写入 `detect.rs` 单元测试常量，便于后续机器验证。

## 8. 合并与同步算法

### 8.1 上传（本地 → 云端）

1. 采集选中 IDE 的三类数据，生成「本地快照」。
2. GET 云端快照（404 视为空）。
3. 按维度合并（本地优先并集）：
   - `extensions`：按 id 并集；同 id 以本地版本为准。
   - `mcpServers`：按 name 并集；同名以本地定义整体为准。
   - `settings`：按顶层 key 并集；同 key 以本地值为准。
4. 更新 `updatedAt` / `updatedBy` 后 PUT（带 sha；409 冲突时提示重试）。
5. 上传前确认对话框列出各 IDE 将上传的条目数。

### 8.2 下载（云端 → 本地）

1. GET 云端快照；无快照则提示先上传。
2. 计算差异报告并按以下规则应用（默认动作）：
   - `extensions`：云端有本地无 → 安装；同 id 不同版本 → 进差异清单，默认不降级不升级。
   - `mcpServers`：云端有本地无 → 写入本地 MCP 文件；同名不同值 → 进差异清单，默认不覆盖。
   - `settings`：云端有本地无的顶层 key → 写入；同 key 不同值 → 进差异清单，默认不覆盖。
3. 写文件前 `.bak`（`mcp.json.bak-<yyyyMMddHHmmss>`、`settings.json.bak-<...>`），写入用临时文件 + rename 保证原子性。

### 8.3 删除（仅手动）

差异清单三项分组：仅本地有 / 双方都有 / 仅云端有。手动勾选后可执行：

- 扩展：本地卸载走 `<cli> --uninstall-extension <id>`；云端删除仅更新快照。
- MCP：本地删除对应条目；云端删除对应条目。
- Settings：本地删除对应顶层 key；云端删除对应 key。
- 所有删除二次确认，并受 `.bak` 保护。

### 8.4 差异报告结构

```ts
interface DiffReport {
  ide: string;
  extensions: { onlyLocal: Ext[]; onlyCloud: Ext[]; versionDiff: ExtPair[] };
  mcp: { onlyLocal: string[]; onlyCloud: string[]; valueDiff: string[] };
  settings: { onlyLocal: string[]; onlyCloud: string[]; valueDiff: string[] };
}
```

## 9. 扩展安装执行器

- 输入：目标 IDE 的 CLI 路径 + 待装列表（id + 可选版本）。
- 串行逐个执行，每项前 emit "正在安装 xxx"，结果 emit 成功/失败/跳过。
- 命令形态：`<cli> --install-extension <id>@<version>`；版本缺失时只传 id。
- 子进程 `CREATE_NO_WINDOW`；stdout/stderr 用 UTF-8 尝试解码，失败按 GBK 兜底（与项目现有 CLI 调用方式一致）。
- 结束汇总：成功 N / 失败 M / 跳过 K；失败项列出原因（下架、网络、引擎不兼容）。
- 提示用户：安装后需重启对应 IDE 生效。

## 10. Gitee 客户端（`gitee.rs`）

- 基础地址：`https://gitee.com/api/v5`。
- 认证：`access_token` 作为 query 参数（Gitee 两种方式均支持，query 最稳）。
- 读：`GET /repos/{owner}/{repo}/contents/{path}?ref={branch}` → 返回 base64 `content` 与 `sha`；404 视为「云端尚无快照」。
- 写：`PUT /repos/{owner}/{repo}/contents/{path}`，body：`{ access_token, content(base64), message, sha?, branch }`。带 sha 为更新、不带为新建；409 提示「云端已被其他机器更新，请刷新后重试」。
- 提交信息：`toolbox: sync from <machine> at <ISO8601>`。
- 超时 15s，单次请求不自动重试（手动按钮天然可重试）。
- 连接测试命令：`ide_sync_test_connection` → GET 仓库信息，校验 token/owner/repo。

## 11. 安全与可靠性

- Gitee 配置（token、owner、repo、分支、文件路径）存入现有 `config.json`（`AppConfig` 扩展 `gitee` 字段），与项目现行存储方式一致；UI 明示「token 等同账号写权限，请仅存于本机」。
- 明文上传已由用户确认；上传前确认弹窗展示「将上传扩展清单/MCP/设置，其中可能包含 API Key」。
- 快照中不含任何本机绝对路径的扩展文件、不含 IDE 缓存；settings 原样上传（其中路径类字段的跨机失效问题在差异清单中自然暴露，本版不做字段过滤）。
- 写入类操作：先备份、后临时文件原子替换；单 IDE 失败不影响其他 IDE。

## 12. UI 设计（含效果图门禁）

新增左侧菜单「IDE 同步」，页面分四区：

1. **Gitee 连接卡**：owner / repo / 分支 / token 输入 + 「测试连接」；未配置时页面以引导态呈现。
2. **IDE 状态卡 ×4**：图标、安装状态、扩展数/MCP 数/设置数、CLI 可用性、勾选框（参与同步）。
3. **云端状态条**：上次快照时间、来源机器、云端条目摘要；「Pull（云端 → 本地）」「Push（本地 → 云端）」两个主按钮（仿 git 的方向模型）。
4. **同步抽屉**：双页签结构——Pull 页签只展示“云端有、本地缺/不同”的项目（补齐类默认勾选，覆盖类手动勾选，执行后只改变本地）；Push 页签只读展示“本地有、云端缺/不同”的项目摘要（云端新增/将以本地覆盖的数量与明细），确认后执行合并推送。两个方向互不混排，删除本地内容不属于 Pull/Push 语义，暂不提供入口。

按 common_rule「界面效果图确认门禁」：本工程属于 Windows 桌面小工具，进入实现前必须先产出静态 HTML 效果图（含上述四区与差异抽屉的关键状态），经用户确认后方可编码。

## 13. 模块划分与 Tauri 命令

```
src-tauri/src/idesync/
├── mod.rs      # 命令编排与注册
├── model.rs    # Snapshot / IdeDetection / DiffReport 等结构
├── detect.rs   # IDE、路径、CLI 探测（含路径常量表与单测）
├── collect.rs  # 扩展/MCP/settings 采集与写回（含 .bak 与原子写）
├── gitee.rs    # Gitee Contents API 客户端
└── merge.rs    # 规范化、合并、差异计算
```

命令清单（前端 api.ts 一一对应）：

- `ide_sync_detect()` → `IdeDetection[]`
- `ide_sync_config_get()` / `ide_sync_config_set(config)` → Gitee 参数读写
- `ide_sync_test_connection()` → 连接测试
- `ide_sync_cloud_status()` → 云端快照元信息（无快照时区分 404 与网络错误）
- `ide_sync_upload(ides: string[])` → 长任务（task 事件流）
- `ide_sync_diff()` → `DiffReport[]`
- `ide_sync_apply(actions)` → 长任务（安装扩展/写回配置/删除）
- `ide_sync_task_cancel(task_id)` → 复用现有 `task_cancel` 机制

前端改动：`views/IdeSyncView.vue`、`api.ts` 增接口、`AppShell.vue` 菜单与视图注册、必要的 `styles.css`。不引入新依赖。

## 14. 错误处理清单

| 场景 | 行为 |
| --- | --- |
| IDE 未安装 | 状态卡显示未安装，自动跳过，不参与同步 |
| MCP/settings 文件不存在 | 视为 0 条；下载时按需创建文件与父目录 |
| 文件为空（本机 Cursor mcp.json 即为空文件） | 按空对象处理，不报错 |
| JSON 解析失败 | 该 IDE 标记错误并跳过，绝不覆盖原文件 |
| Gitee 401/403 | 提示 token 无效或权限不足（需 projects 权限） |
| Gitee 404 | 区分「仓库不存在」与「快照不存在」 |
| Gitee 409 | 云端已被他机更新，提示刷新后重试 |
| 扩展安装失败 | 记录并继续，结束时汇总 |
| 写入失败 | 回滚提示 + `.bak` 路径展示 |

## 15. 验收标准

1. 本机四 IDE 全部检测成功，扩展数/MCP 数/设置数与 IDE 内实际一致（抽查 ≥ 3 项）。
2. 上传后 Gitee 私有仓库出现 `latest.json`，内容为规范化快照，无本机路径、无扩展二进制。
3. 修改本地某 IDE 的 MCP（新增一台服务器）→ 上传 → 云端快照包含该服务器；在另一路径模拟的本地环境下载 → 服务器被写入目标 IDE 配置文件，且原文件已生成 `.bak`。
4. VSCode 与 Cursor 之间 MCP 条目转换正确（`servers` ↔ `mcpServers`）。
5. 差异清单三分组正确；勾选删除扩展时执行 `--uninstall-extension` 并成功。
6. 扩展安装任务可在 TaskDrawer 查看进度、可取消；安装后 IDE 重启可见新扩展。
7. Rust 单测覆盖：快照序列化/反序列化容错、MCP 根键转换、合并算法（并集/本地优先）、差异计算。
8. `cargo test`、`cargo check`、`npm run build`（vue-tsc）全部通过。

## 16. 技能绑定表（方案阶段）

| 方案中的对象 | 必载技能 | 本次情况 |
| --- | --- | --- |
| 后端选型与工程骨架 | backend-stack + springboot-spec | 本次不涉及：纯桌面端本地应用，无 Java 后端 |
| 前端选型与工程骨架（桌面） | frontend-stack + desktop-stack | 已载 desktop-stack 并核对铁律（见 §3）；frontend-stack 锁定栈与存量一致，不重复选型；编码规范 frontend-spec 于实现阶段加载 |
| 移动端跨端方案 | frontend-stack + uniapp-spec | 本次不涉及 |
| 数据模型与表结构 | db-spec | 本次不涉及：快照为 JSON 文件，无数据库表 |
| 接口草案与分层 | springboot-spec | 本次不涉及：仅客户端调用 Gitee 第三方 API |
| 缓存策略 | cache-spec | 本次不涉及 |
| 消息与异步方案 | rabbitmq-reliability | 本次不涉及 |

冲突预案：desktop-stack 铁律 11「不做云同步」与用户明确需求存在张力，已在 §3.2 按「确需时单独评估」完成评估，不构成冲突停机事项；实现阶段如出现新冲突（如铁律与用户新指令冲突）按 common_rule 停机上报。

# 17. 实施期实测确认（2026-12-09 完成）

首版实现与真实链路验证结论，与 §7 探测矩阵的差异已回写：

- **Qoder CN**：实际读取 `~/.qoder-cn/mcp.json`（5 个服务器）与 `~/.qoder-cn/settings.json`（2 项），扩展目录 `~/.qoder-cn/extensions`（35 项）；候选顺序首位命中。
- **CodeBuddy**：扩展在 `~/.codebuddycn/extensions`（41 项），MCP 在 `~/.codebuddy/mcp.json`（9 个，官方文档路径命中）；未探测到 CLI，扩展安装功能按设计降级为“仅同步清单”并在 UI 橙色提示。
- **VSCode**：settings.json 为带注释的 JSONC（`//` 注释），serde_json 无法直接解析；已在 `collect.rs` 实现 `strip_jsonc`（去行/块注释与尾逗号，字符串内 `//` 不误删），回写为标准 JSON（原文件有 `.bak`）。
- **Gitee 空仓库**：新文件必须用 `POST contents` 创建；`PUT contents` 仅用于更新且必须携带 sha（缺失报 400 "sha is missing"）。`put_snapshot` 已按“无 sha 走 POST、有 sha 走 PUT”实现。
- **端到端验证**：`e2e_gitee_roundtrip`（`#[ignore]`，凭据走 GITEE_OWNER/GITEE_REPO/GITEE_TOKEN 环境变量）已验证 采集 → 首次创建 → sha 更新 → 回读一致 → 上传后本地与云端零差异。

代码结构最终为：`src-tauri/src/idesync/{mod,model,detect,collect,gitee,merge}.rs`（非设计稿的 7 文件拆分，`model` 并入模块内单文件）、前端 `src/views/IdeSyncView.vue` + `api.ts` 扩展。

