<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import {
  NAlert,
  NButton,
  NCard,
  NCheckbox,
  NDivider,
  NDrawer,
  NDrawerContent,
  NForm,
  NFormItem,
  NInput,
  NSwitch,
  NTabPane,
  NTabs,
  NTag,
  useDialog,
  useMessage,
} from "naive-ui";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  api,
  type ApplyAction,
  type CloudStatus,
  type GiteeConfig,
  type IdeDetection,
  type IdeDiff,
} from "../api";
import { startTask, store } from "../store";

const message = useMessage();
const dialog = useDialog();

const config = ref<GiteeConfig>({ owner: "", repo: "", branch: "master", path: "latest.json", token: "" });
const cloud = ref<CloudStatus | null>(null);
const detections = ref<IdeDetection[]>([]);
const selected = ref<Record<string, boolean>>({});
const showSetup = ref(false);
const loading = ref(false);

const diffOpen = ref(false);
const diffLoading = ref(false);
const activeTab = ref<string>("pull");
const diffs = ref<IdeDiff[]>([]);
const checked = ref<Record<string, boolean>>({});

const LOGO_COLORS: Record<string, string> = {
  vscode: "#3aa0e8",
  cursor: "#d8d8de",
  "qoder-cn": "#8f7bf0",
  codebuddy: "#63e2b7",
};
const LOGO_TEXT: Record<string, string> = {
  vscode: "VS",
  cursor: "CU",
  "qoder-cn": "QD",
  codebuddy: "CB",
};

const configured = computed(() => Boolean(cloud.value?.configured));
const selectedCount = computed(() => Object.values(checked.value).filter(Boolean).length);

function diffKey(ide: string, kind: string, name: string) {
  return `${ide}\u0001${kind}\u0001${name}`;
}

function formatTime(iso: string | null): string {
  if (!iso) return "未知时间";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleString();
}

async function loadAll() {
  loading.value = true;
  try {
    const [cfg, items] = await Promise.all([api.ideSyncConfigGet(), api.ideSyncDetect()]);
    config.value = cfg;
    detections.value = items;
    for (const item of items) {
      if (selected.value[item.id] === undefined) {
        selected.value[item.id] = item.installed;
      }
    }
    if (cfg.owner.trim() && cfg.repo.trim() && cfg.token.trim()) {
      cloud.value = await api.ideSyncCloudStatus();
    } else {
      cloud.value = {
        configured: false,
        exists: false,
        updatedAt: null,
        updatedBy: null,
        extensionCount: 0,
        mcpCount: 0,
        settingsCount: 0,
      };
    }
  } catch (error) {
    message.error(String(error));
  } finally {
    loading.value = false;
  }
}

onMounted(loadAll);
watch(() => store.revision, loadAll);

async function saveConfig(quiet = false): Promise<boolean> {
  if (!config.value.owner.trim() || !config.value.repo.trim() || !config.value.token.trim()) {
    message.warning("请填写用户名、仓库名与私人令牌");
    return false;
  }
  try {
    await api.ideSyncConfigSet(config.value);
    if (!quiet) message.success("配置已保存");
    return true;
  } catch (error) {
    message.error(String(error));
    return false;
  }
}

async function testConnection() {
  try {
    const repo = await api.ideSyncTestConnection();
    message.success(`连接成功：${repo}`);
  } catch (error) {
    message.error(String(error));
  }
}

async function saveAndTest() {
  if (!(await saveConfig(true))) return;
  await testConnection();
  showSetup.value = false;
  await loadAll();
}

async function openRepo() {
  try {
    await openUrl(`https://gitee.com/${config.value.owner}/${config.value.repo}`);
  } catch (error) {
    message.error(String(error));
  }
}

function confirmPush() {
  const ides = Object.entries(selected.value)
    .filter(([, value]) => value)
    .map(([id]) => id);
  if (ides.length === 0) {
    message.warning("请至少勾选一个参与同步的 IDE");
    return;
  }
  dialog.warning({
    title: "Push 到云端",
    content:
      `将把 ${ides.length} 个 IDE 的本地配置合并推送到云端快照（本地优先，不删除云端已有条目）。` +
      "快照会以明文包含 MCP 配置中的 API Key 等敏感信息，请确保目标仓库为私有仓库。",
    positiveText: "确认 Push",
    negativeText: "取消",
    onPositiveClick: async () => {
      try {
        const taskId = await api.ideSyncUpload(ides);
        startTask(taskId, "Push IDE 配置到云端");
        diffOpen.value = false;
      } catch (error) {
        message.error(String(error));
      }
    },
  });
}

async function openDiff(tab: "pull" | "push") {
  activeTab.value = tab;
  diffOpen.value = true;
  diffLoading.value = true;
  checked.value = {};
  try {
    diffs.value = await api.ideSyncDiff();
    for (const ide of diffs.value) {
      if (ide.error) continue;
      // Pull 默认勾选「云端有、本地缺」的条目；覆盖类默认不勾。
      for (const ext of ide.extensionsOnlyCloud) {
        checked.value[diffKey(ide.ide, "install-ext", ext.id)] = true;
      }
      for (const name of ide.mcpOnlyCloud) {
        checked.value[diffKey(ide.ide, "write-mcp", name)] = true;
      }
      for (const key of ide.settingsOnlyCloud) {
        checked.value[diffKey(ide.ide, "write-setting", key)] = true;
      }
      for (const pair of ide.extensionsVersionDiff) {
        checked.value[diffKey(ide.ide, "install-ext", pair.id)] = false;
      }
      for (const name of ide.mcpValueDiff) {
        checked.value[diffKey(ide.ide, "write-mcp", name)] = false;
      }
      for (const key of ide.settingsValueDiff) {
        checked.value[diffKey(ide.ide, "write-setting", key)] = false;
      }
    }
  } catch (error) {
    message.error(String(error));
  } finally {
    diffLoading.value = false;
  }
}

async function applySelected() {
  const actions: ApplyAction[] = [];
  for (const [key, value] of Object.entries(checked.value)) {
    if (!value) continue;
    const [ide, kind, ...rest] = key.split("\u0001");
    actions.push({ ide, kind, key: rest.join("\u0001") });
  }
  if (actions.length === 0) {
    message.warning("请先勾选要执行的项目");
    return;
  }
  try {
    const taskId = await api.ideSyncApply(actions);
    startTask(taskId, "应用云端同步");
    diffOpen.value = false;
  } catch (error) {
    message.error(String(error));
  }
}

function hasPullDiff(ide: IdeDiff): boolean {
  return (
    ide.extensionsOnlyCloud.length > 0 ||
    ide.extensionsVersionDiff.length > 0 ||
    ide.mcpOnlyCloud.length > 0 ||
    ide.mcpValueDiff.length > 0 ||
    ide.settingsOnlyCloud.length > 0 ||
    ide.settingsValueDiff.length > 0
  );
}

function hasPushDiff(ide: IdeDiff): boolean {
  return (
    ide.extensionsOnlyLocal.length > 0 ||
    ide.extensionsVersionDiff.length > 0 ||
    ide.mcpOnlyLocal.length > 0 ||
    ide.mcpValueDiff.length > 0 ||
    ide.settingsOnlyLocal.length > 0 ||
    ide.settingsValueDiff.length > 0
  );
}

function pushSummary(ide: IdeDiff): string {
  const add = ide.extensionsOnlyLocal.length + ide.mcpOnlyLocal.length + ide.settingsOnlyLocal.length;
  const override = ide.extensionsVersionDiff.length + ide.mcpValueDiff.length + ide.settingsValueDiff.length;
  const parts: string[] = [];
  if (add > 0) parts.push(`云端新增 ${add} 项`);
  if (override > 0) parts.push(`以本地值覆盖云端 ${override} 项`);
  return parts.join(" · ") || "无变更";
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h2 class="page-title">IDE 同步</h2>
      </div>
    </div>

    <NCard v-if="!configured || showSetup" size="small" class="block">
      <div class="block-title">连接 Gitee 仓库</div>
      <NForm label-placement="left" label-width="90" size="small" class="setup-form">
        <NFormItem label="用户名">
          <NInput v-model:value="config.owner" placeholder="Gitee 用户名" />
        </NFormItem>
        <NFormItem label="仓库名">
          <NInput v-model:value="config.repo" placeholder="私有仓库名（必须是私有仓库）" />
        </NFormItem>
        <NFormItem label="分支">
          <NInput v-model:value="config.branch" placeholder="master" />
        </NFormItem>
        <NFormItem label="文件路径">
          <NInput v-model:value="config.path" placeholder="latest.json" />
        </NFormItem>
        <NFormItem label="私人令牌">
          <NInput
            v-model:value="config.token"
            type="password"
            show-password-on="click"
            placeholder="Gitee 私人令牌（需 projects 权限）"
          />
        </NFormItem>
      </NForm>
      <NAlert type="warning" :bordered="false" class="token-tip">
        令牌需要「projects」读写权限；明文保存在本机 config.json，仅用于访问该私有仓库。
        可在 Gitee「设置 → 安全设置 → 私人令牌」生成或吊销。快照会以明文包含 MCP 中的
        API Key，请务必使用私有仓库。
      </NAlert>
      <div class="row">
        <NButton size="small" type="primary" :loading="loading" @click="saveAndTest">保存并测试连接</NButton>
        <NButton size="small" @click="testConnection">测试连接</NButton>
        <NButton v-if="configured" size="small" quaternary @click="showSetup = false">取消</NButton>
      </div>
    </NCard>

    <NCard v-else size="small" class="block">
      <div class="gitee-line">
        <div class="gitee-repo">
          <NTag size="small" type="success">已连接</NTag>
          <span class="mono">gitee.com/{{ config.owner }}/{{ config.repo }}</span>
          <NTag size="small" :bordered="false">{{ config.branch }}</NTag>
        </div>
        <div class="row">
          <NButton size="small" @click="testConnection">测试连接</NButton>
          <NButton size="small" @click="openRepo">打开仓库</NButton>
          <NButton size="small" quaternary @click="showSetup = true">修改配置</NButton>
        </div>
      </div>
      <NDivider style="margin: 10px 0" />
      <div class="cloud-line">
        <div class="cloud-stats">
          <template v-if="cloud?.exists">
            <span>上次快照 <b>{{ formatTime(cloud.updatedAt) }}</b></span>
            <span>来自 <b>{{ cloud.updatedBy ?? "未知机器" }}</b></span>
            <span>
              云端合计 扩展 <b>{{ cloud.extensionCount }}</b> · MCP <b>{{ cloud.mcpCount }}</b> · 设置
              <b>{{ cloud.settingsCount }}</b>
            </span>
          </template>
          <span v-else class="hint">云端还没有快照：先上传一次完成初始化</span>
        </div>
        <div class="row">
          <NButton size="small" :disabled="!cloud?.exists" @click="openDiff('pull')">
            Pull（云端 → 本地）
          </NButton>
          <NButton size="small" type="primary" @click="openDiff('push')">Push（本地 → 云端）</NButton>
        </div>
      </div>
    </NCard>

    <div class="ide-grid">
      <NCard
        v-for="item in detections"
        :key="item.id"
        size="small"
        class="ide-card"
        :class="{ 'ide-static': item.installed && !item.cliPath }"
      >
        <div class="ide-head">
          <div class="ide-id">
            <span class="ide-logo" :style="{ background: LOGO_COLORS[item.id] ?? '#888' }">
              {{ LOGO_TEXT[item.id] ?? "?" }}
            </span>
            <div>
              <div class="ide-name">{{ item.name }}</div>
              <div class="ide-ver">
                <template v-if="item.installed">
                  {{ item.cliPath ? "已安装 · CLI 可用" : "已安装 · 无 CLI" }}
                </template>
                <template v-else>未检测到</template>
              </div>
            </div>
          </div>
          <NSwitch v-model:value="selected[item.id]" size="small" :disabled="!item.installed" />
        </div>
        <div class="ide-counts">
          <div class="count-block"><b>{{ item.extensionCount }}</b><span>扩展</span></div>
          <div class="count-block"><b>{{ item.mcpCount }}</b><span>MCP</span></div>
          <div class="count-block"><b>{{ item.settingsCount }}</b><span>设置项</span></div>
        </div>
        <div v-for="warning in item.warnings" :key="warning" class="ide-warn">{{ warning }}</div>
      </NCard>
    </div>

    <NDrawer v-model:show="diffOpen" :width="520" placement="right">
      <NDrawerContent closable>
        <template #header>
          <div>
            <div class="drawer-title">同步</div>
            <div class="hint drawer-sub">Pull：云端 → 本地；Push：本地 → 云端</div>
          </div>
        </template>
        <div v-if="diffLoading" class="hint">正在对比本地与云端…</div>
        <NTabs v-else v-model:value="activeTab" type="segment" size="small" class="sync-tabs">
          <NTabPane name="pull" tab="Pull · 云端 → 本地">
            <div class="tab-note">
              把云端有的配置拉到本地；覆盖类默认保留本地，勾选后以云端为准。不会删除本地已有内容。
            </div>
            <div v-for="ide in diffs" :key="'pull-' + ide.ide" class="diff-ide">
              <div class="diff-ide-name">{{ ide.name }}</div>
              <NAlert v-if="ide.error" type="error" :bordered="false">{{ ide.error }}</NAlert>
              <div v-else-if="!hasPullDiff(ide)" class="hint">与云端一致</div>
              <template v-else>
                <template v-if="ide.extensionsOnlyCloud.length">
                  <div class="diff-group-title">扩展 · 云端有、本地缺，勾选后安装（{{ ide.extensionsOnlyCloud.length }}）</div>
                  <div v-for="ext in ide.extensionsOnlyCloud" :key="'ic-' + ext.id" class="diff-item">
                    <NCheckbox v-model:checked="checked[diffKey(ide.ide, 'install-ext', ext.id)]" size="small">
                      <span class="badge green">扩展</span>{{ ext.id }}
                      <span class="diff-meta">{{ ext.version }}</span>
                    </NCheckbox>
                  </div>
                </template>
                <template v-if="ide.mcpOnlyCloud.length">
                  <div class="diff-group-title">MCP · 云端有、本地缺，勾选后写入（{{ ide.mcpOnlyCloud.length }}）</div>
                  <div v-for="name in ide.mcpOnlyCloud" :key="'mc-' + name" class="diff-item">
                    <NCheckbox v-model:checked="checked[diffKey(ide.ide, 'write-mcp', name)]" size="small">
                      <span class="badge blue">MCP</span>{{ name }}
                    </NCheckbox>
                  </div>
                </template>
                <template v-if="ide.settingsOnlyCloud.length">
                  <div class="diff-group-title">设置 · 云端有、本地缺，勾选后写入（{{ ide.settingsOnlyCloud.length }}）</div>
                  <div v-for="key in ide.settingsOnlyCloud" :key="'sc-' + key" class="diff-item">
                    <NCheckbox v-model:checked="checked[diffKey(ide.ide, 'write-setting', key)]" size="small">
                      <span class="badge">设置</span>{{ key }}
                    </NCheckbox>
                  </div>
                </template>

                <template v-if="ide.extensionsVersionDiff.length">
                  <div class="diff-group-title">扩展版本不同 · 勾选后安装云端版本（{{ ide.extensionsVersionDiff.length }}）</div>
                  <div v-for="pair in ide.extensionsVersionDiff" :key="'vd-' + pair.id" class="diff-item">
                    <NCheckbox v-model:checked="checked[diffKey(ide.ide, 'install-ext', pair.id)]" size="small">
                      <span class="badge green">扩展</span>{{ pair.id }}
                      <span class="diff-meta">本地 {{ pair.local }} → 云端 {{ pair.cloud }}</span>
                    </NCheckbox>
                  </div>
                </template>
                <template v-if="ide.mcpValueDiff.length">
                  <div class="diff-group-title">MCP 配置不同 · 勾选后以云端覆盖本地（{{ ide.mcpValueDiff.length }}）</div>
                  <div v-for="name in ide.mcpValueDiff" :key="'mv-' + name" class="diff-item">
                    <NCheckbox v-model:checked="checked[diffKey(ide.ide, 'write-mcp', name)]" size="small">
                      <span class="badge blue">MCP</span>{{ name }}
                    </NCheckbox>
                  </div>
                </template>
                <template v-if="ide.settingsValueDiff.length">
                  <div class="diff-group-title">设置值不同 · 勾选后以云端覆盖本地（{{ ide.settingsValueDiff.length }}）</div>
                  <div v-for="key in ide.settingsValueDiff" :key="'sv-' + key" class="diff-item">
                    <NCheckbox v-model:checked="checked[diffKey(ide.ide, 'write-setting', key)]" size="small">
                      <span class="badge">设置</span>{{ key }}
                    </NCheckbox>
                  </div>
                </template>
              </template>
            </div>
          </NTabPane>
          <NTabPane name="push" tab="Push · 本地 → 云端">
            <div class="tab-note">把本地配置合并推送到云端（本地优先）；不会删除云端已有条目。</div>
            <div v-for="ide in diffs" :key="'push-' + ide.ide" class="diff-ide">
              <div class="diff-ide-name">{{ ide.name }}</div>
              <NAlert v-if="ide.error" type="error" :bordered="false">{{ ide.error }}</NAlert>
              <div v-else-if="!hasPushDiff(ide)" class="hint">无待推送变更</div>
              <template v-else>
                <div class="push-line">{{ pushSummary(ide) }}</div>
                <template v-if="ide.extensionsOnlyLocal.length">
                  <div class="diff-group-title">扩展 · 云端将新增（{{ ide.extensionsOnlyLocal.length }}）</div>
                  <div v-for="ext in ide.extensionsOnlyLocal" :key="'pl-' + ext.id" class="push-item">
                    <span class="badge green">扩展</span>{{ ext.id }}
                    <span class="diff-meta">{{ ext.version }}</span>
                  </div>
                </template>
                <template v-if="ide.mcpOnlyLocal.length">
                  <div class="diff-group-title">MCP · 云端将新增（{{ ide.mcpOnlyLocal.length }}）</div>
                  <div v-for="name in ide.mcpOnlyLocal" :key="'plm-' + name" class="push-item">
                    <span class="badge blue">MCP</span>{{ name }}
                  </div>
                </template>
                <template v-if="ide.settingsOnlyLocal.length">
                  <div class="diff-group-title">设置 · 云端将新增（{{ ide.settingsOnlyLocal.length }}）</div>
                  <div v-for="key in ide.settingsOnlyLocal" :key="'pls-' + key" class="push-item">
                    <span class="badge">设置</span>{{ key }}
                  </div>
                </template>
                <template v-if="ide.extensionsVersionDiff.length">
                  <div class="diff-group-title">扩展版本 · 云端将以本地为准（{{ ide.extensionsVersionDiff.length }}）</div>
                  <div v-for="pair in ide.extensionsVersionDiff" :key="'pv-' + pair.id" class="push-item">
                    <span class="badge green">扩展</span>{{ pair.id }}
                    <span class="diff-meta">云端 {{ pair.cloud }} → 本地 {{ pair.local }}</span>
                  </div>
                </template>
                <template v-if="ide.mcpValueDiff.length">
                  <div class="diff-group-title">MCP 配置 · 云端将以本地值为准（{{ ide.mcpValueDiff.length }}）</div>
                  <div v-for="name in ide.mcpValueDiff" :key="'pvm-' + name" class="push-item">
                    <span class="badge blue">MCP</span>{{ name }}
                  </div>
                </template>
                <template v-if="ide.settingsValueDiff.length">
                  <div class="diff-group-title">设置值 · 云端将以本地值为准（{{ ide.settingsValueDiff.length }}）</div>
                  <div v-for="key in ide.settingsValueDiff" :key="'pvs-' + key" class="push-item">
                    <span class="badge">设置</span>{{ key }}
                  </div>
                </template>
              </template>
            </div>
          </NTabPane>
        </NTabs>
        <template #footer>
          <div class="drawer-foot">
            <span v-if="activeTab === 'pull'" class="hint">已勾选 {{ selectedCount }} 项</span>
            <span v-else class="hint">按上方勾选的 IDE 推送</span>
            <div class="row">
              <NButton size="small" @click="diffOpen = false">取消</NButton>
              <NButton v-if="activeTab === 'pull'" size="small" type="primary" @click="applySelected">
                执行 Pull
              </NButton>
              <NButton v-else size="small" type="primary" @click="confirmPush">执行 Push</NButton>
            </div>
          </div>
        </template>
      </NDrawerContent>
    </NDrawer>
  </div>
</template>

<style scoped>
.block {
  margin-bottom: 14px;
}

.block-title {
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 10px;
}

.setup-form {
  max-width: 560px;
}

.token-tip {
  margin: 4px 0 12px;
}

.row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.gitee-line,
.cloud-line {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.gitee-repo {
  display: flex;
  align-items: center;
  gap: 8px;
}

.cloud-stats {
  display: flex;
  gap: 16px;
  font-size: 12px;
  opacity: 0.85;
  flex-wrap: wrap;
}

.cloud-stats b {
  font-weight: 600;
}

.ide-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}

.ide-card.ide-static {
  border-color: rgba(240, 160, 32, 0.35);
}

.ide-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}

.ide-id {
  display: flex;
  align-items: center;
  gap: 10px;
}

.ide-logo {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 30px;
  border-radius: 7px;
  font-size: 11px;
  font-weight: 700;
  color: #101014;
}

.ide-name {
  font-size: 14px;
  font-weight: 600;
}

.ide-ver {
  font-size: 11px;
  opacity: 0.55;
}

.ide-counts {
  display: flex;
  gap: 22px;
  margin: 8px 0;
}

.count-block {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.count-block b {
  font-size: 16px;
  font-weight: 600;
}

.count-block span {
  font-size: 11px;
  opacity: 0.55;
}

.ide-warn {
  margin-top: 6px;
  font-size: 11px;
  color: #f0a020;
}

.drawer-title {
  font-size: 15px;
  font-weight: 600;
  margin-bottom: 6px;
}

.drawer-sub {
  line-height: 1.6;
}

.diff-ide {
  margin-bottom: 18px;
}

.diff-ide-name {
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 8px;
}

.sync-tabs {
  margin-top: 4px;
}

.tab-note {
  padding: 8px 12px;
  margin: 10px 0 4px;
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 4px;
  background: rgba(128, 128, 128, 0.06);
  font-size: 12px;
  line-height: 1.7;
  opacity: 0.85;
}

.push-line {
  margin: 6px 0;
  font-size: 12px;
  color: #63e2b7;
}

.push-item {
  padding: 6px 10px;
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 4px;
  margin-bottom: 6px;
  font-size: 12.5px;
}

.diff-group-title {
  font-size: 12px;
  font-weight: 600;
  opacity: 0.75;
  margin: 10px 0 6px;
}

.diff-item {
  padding: 6px 10px;
  border: 1px solid rgba(128, 128, 128, 0.18);
  border-radius: 4px;
  margin-bottom: 6px;
}

.badge {
  display: inline-block;
  padding: 1px 7px;
  margin-right: 6px;
  border-radius: 3px;
  background: rgba(128, 128, 128, 0.15);
  font-size: 10px;
}

.badge.green {
  background: rgba(99, 226, 183, 0.14);
  color: #63e2b7;
}

.badge.blue {
  background: rgba(58, 160, 232, 0.16);
  color: #6cbbf0;
}

.diff-meta {
  margin-left: 6px;
  font-size: 11px;
  opacity: 0.55;
}

.drawer-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
}
</style>
