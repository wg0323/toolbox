import { invoke } from "@tauri-apps/api/core";

export interface VersionItem {
  version: string;
  active: boolean;
  path: string | null;
}

export interface EnvStatus {
  toolPath: string | null;
  current: string | null;
  linkPath: string | null;
  linkTarget: string | null;
  probe: string | null;
  consistent: boolean;
  warnings: string[];
  mode: string;
  storeDir: string | null;
  needsInit: boolean;
  initSteps: string[];
  legacy: string[];
}

export interface VersionPage {
  status: EnvStatus;
  versions: VersionItem[];
  error: string | null;
}

export interface RemoteVersion {
  version: string;
  group: string | null;
  installed: boolean;
}

export interface PortItem {
  port: number;
  address: string;
  pid: number;
  processName: string;
  exePath: string | null;
  cmdline: string | null;
  startTime: number | null;
  kind: string;
  protected: boolean;
}

export interface KillResult {
  success: boolean;
  message: string;
  released: boolean;
}

export interface AppEnv {
  isAdmin: boolean;
  jvmsPath: string | null;
  nvmPath: string | null;
  javaHome: string | null;
  nvmSymlink: string | null;
  jdkMode: string;
  nodeMode: string;
  jdkStore: string | null;
  nodeStore: string | null;
}

export interface ExtEntry {
  id: string;
  version: string;
}

export interface IdeDetection {
  id: string;
  name: string;
  installed: boolean;
  extensionsDir: string | null;
  mcpFile: string | null;
  settingsFile: string | null;
  cliPath: string | null;
  extensionCount: number;
  mcpCount: number;
  settingsCount: number;
  warnings: string[];
}

export interface GiteeConfig {
  owner: string;
  repo: string;
  branch: string;
  path: string;
  token: string;
}

export interface CloudStatus {
  configured: boolean;
  exists: boolean;
  updatedAt: string | null;
  updatedBy: string | null;
  extensionCount: number;
  mcpCount: number;
  settingsCount: number;
}

export interface ExtPair {
  id: string;
  local: string;
  cloud: string;
}

export interface IdeDiff {
  ide: string;
  name: string;
  error: string | null;
  extensionsOnlyLocal: ExtEntry[];
  extensionsOnlyCloud: ExtEntry[];
  extensionsVersionDiff: ExtPair[];
  mcpOnlyLocal: string[];
  mcpOnlyCloud: string[];
  mcpValueDiff: string[];
  settingsOnlyLocal: string[];
  settingsOnlyCloud: string[];
  settingsValueDiff: string[];
}

export interface ApplyAction {
  ide: string;
  kind: string;
  key: string;
}

export const api = {
  appEnv: () => invoke<AppEnv>("app_env"),
  restartAsAdmin: () => invoke<void>("restart_as_admin"),
  openPath: (path: string) => invoke<void>("open_path", { path }),
  taskCancel: (taskId: string) => invoke<void>("task_cancel", { taskId }),

  runtimeInit: (kind: "jdk" | "node") => invoke<void>("runtime_init", { kind }),

  jdkStatus: () => invoke<VersionPage>("jdk_status"),
  jdkSwitch: (version: string) => invoke<void>("jdk_switch", { version }),
  jdkRemote: (all: boolean) => invoke<RemoteVersion[]>("jdk_remote", { all }),
  jdkInstall: (version: string) => invoke<string>("jdk_install", { version }),
  jdkRemove: (version: string) => invoke<void>("jdk_remove", { version }),
  jdkPickZip: () => invoke<string | null>("jdk_pick_zip"),
  jdkImportZip: (zipPath: string) => invoke<string>("jdk_import_zip", { zipPath }),
  jdkSource: () => invoke<string>("jdk_source"),
  jdkSourceSet: (source: string) => invoke<void>("jdk_source_set", { source }),

  nodeStatus: () => invoke<VersionPage>("node_status"),
  nodeSwitch: (version: string) => invoke<string | null>("node_switch", { version }),
  nodeRemote: (all: boolean) => invoke<RemoteVersion[]>("node_remote", { all }),
  nodeInstall: (version: string) => invoke<string>("node_install", { version }),
  nodeUninstall: (version: string) => invoke<void>("node_uninstall", { version }),
  nodeMirror: () => invoke<string>("node_mirror"),
  nodeMirrorSet: (source: string) => invoke<void>("node_mirror_set", { source }),

  portsList: () => invoke<PortItem[]>("ports_list"),
  portKill: (pid: number) => invoke<KillResult>("port_kill", { pid }),

  winnatStatus: () => invoke<string>("winnat_status"),
  winnatRestart: () => invoke<string>("winnat_restart"),

  ideSyncDetect: () => invoke<IdeDetection[]>("ide_sync_detect"),
  ideSyncConfigGet: () => invoke<GiteeConfig>("ide_sync_config_get"),
  ideSyncConfigSet: (gitee: GiteeConfig) => invoke<void>("ide_sync_config_set", { gitee }),
  ideSyncTestConnection: () => invoke<string>("ide_sync_test_connection"),
  ideSyncCloudStatus: () => invoke<CloudStatus>("ide_sync_cloud_status"),
  ideSyncDiff: () => invoke<IdeDiff[]>("ide_sync_diff"),
  ideSyncUpload: (ides: string[]) => invoke<string>("ide_sync_upload", { ides }),
  ideSyncApply: (actions: ApplyAction[]) => invoke<string>("ide_sync_apply", { actions }),
};
