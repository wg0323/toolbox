<script setup lang="ts">
import { computed, h, onMounted, ref, watch } from "vue";
import {
  NAlert,
  NButton,
  NCard,
  NCollapse,
  NCollapseItem,
  NDataTable,
  NInput,
  NModal,
  NPopconfirm,
  NSpin,
  NSwitch,
  NTag,
  useMessage,
} from "naive-ui";
import type { DataTableColumns } from "naive-ui";
import { api, type RemoteVersion, type VersionItem, type VersionPage } from "../api";
import { startTask, store } from "../store";
import ModeTag from "./ModeTag.vue";

const props = defineProps<{ kind: "jdk" | "node"; title: string }>();
const message = useMessage();

const page = ref<VersionPage | null>(null);
const loading = ref(false);
const initLoading = ref(false);
const picking = ref(false);
const pendingSwitch = ref<VersionItem | null>(null);
const switching = ref(false);

const remoteShow = ref(false);
const remoteLoading = ref(false);
const remoteError = ref("");
const remoteAll = ref(false);
const remoteKeyword = ref("");
const remoteOnlyNew = ref(false);
const remoteList = ref<RemoteVersion[]>([]);

const source = ref("");
const sourceLoading = ref(false);

const isJdk = computed(() => props.kind === "jdk");
const needsInit = computed(() => page.value?.status.needsInit ?? false);
const broken = computed(() => (page.value?.status.mode ?? "").startsWith("broken"));
const busy = computed(() => needsInit.value || broken.value);

const loadPage = isJdk.value ? api.jdkStatus : api.nodeStatus;
const doSwitch = isJdk.value ? api.jdkSwitch : api.nodeSwitch;
const doRemove = isJdk.value ? api.jdkRemove : api.nodeUninstall;

const sourceOptions = computed(() =>
  isJdk.value
    ? [
        { value: "adoptium", label: "Adoptium 官方（api.adoptium.net）" },
        { value: "tuna", label: "清华镜像（mirrors.tuna.tsinghua.edu.cn）" },
      ]
    : [
        { value: "official", label: "nodejs.org 官方" },
        { value: "npmmirror", label: "npmmirror 镜像" },
      ],
);

const sourceLabel = computed(
  () => sourceOptions.value.find((option) => option.value === source.value)?.label ?? source.value,
);

const switchHint = computed(() => {
  const mode = page.value?.status.mode ?? "none";
  if (mode === "managed") {
    return "无需管理员权限，切换后新启动的进程生效。";
  }
  return "接管模式需要管理员权限，请确认应用已以管理员身份运行。";
});

async function load() {
  loading.value = true;
  try {
    page.value = await loadPage();
  } catch (error) {
    message.error(String(error));
  } finally {
    loading.value = false;
  }
}

async function loadSource() {
  sourceLoading.value = true;
  try {
    source.value = isJdk.value ? await api.jdkSource() : await api.nodeMirror();
  } catch (error) {
    message.error(String(error));
  } finally {
    sourceLoading.value = false;
  }
}

async function setSource(value: string) {
  if (value === source.value) return;
  try {
    if (isJdk.value) {
      await api.jdkSourceSet(value);
    } else {
      await api.nodeMirrorSet(value);
    }
    message.success("下载源已切换");
    await loadSource();
  } catch (error) {
    message.error(String(error));
  }
}

async function initEnv() {
  initLoading.value = true;
  try {
    await api.runtimeInit(props.kind);
    message.success("环境已初始化");
    store.env = await api.appEnv();
    await load();
  } catch (error) {
    message.error(String(error));
  } finally {
    initLoading.value = false;
  }
}

async function importJdk() {
  picking.value = true;
  try {
    const zipPath = await api.jdkPickZip();
    if (!zipPath) return;
    const taskId = await api.jdkImportZip(zipPath);
    const name = zipPath.split(/[\\/]/).pop() ?? "JDK";
    startTask(taskId, `导入 JDK（${name}）`);
  } catch (error) {
    message.error(String(error));
  } finally {
    picking.value = false;
  }
}

async function loadRemote() {
  remoteLoading.value = true;
  remoteError.value = "";
  try {
    remoteList.value = isJdk.value
      ? await api.jdkRemote(remoteAll.value)
      : await api.nodeRemote(remoteAll.value);
  } catch (error) {
    remoteError.value = String(error);
    remoteList.value = [];
  } finally {
    remoteLoading.value = false;
  }
}

async function openRemote() {
  remoteShow.value = true;
  await loadRemote();
}

const remoteFiltered = computed(() => {
  const key = remoteKeyword.value.trim().toLowerCase();
  return remoteList.value.filter((item) => {
    if (remoteOnlyNew.value && item.installed) return false;
    if (!key) return true;
    return item.version.toLowerCase().includes(key);
  });
});

async function install(version: string) {
  try {
    const taskId = isJdk.value
      ? await api.jdkInstall(version)
      : await api.nodeInstall(version);
    startTask(taskId, `安装 ${isJdk.value ? "JDK" : "Node"} ${version}`);
    remoteShow.value = false;
  } catch (error) {
    message.error(String(error));
  }
}

async function confirmSwitch() {
  if (!pendingSwitch.value) return;
  const version = pendingSwitch.value.version;
  switching.value = true;
  try {
    const taskId = await doSwitch(version);
    if (typeof taskId === "string") {
      startTask(taskId, `为 Node ${version} 安装 pnpm`);
    }
    message.success(`已切换到 ${version}，新启动的进程生效`);
    pendingSwitch.value = null;
    await load();
  } catch (error) {
    message.error(String(error));
  } finally {
    switching.value = false;
  }
}

async function remove(version: string) {
  try {
    await doRemove(version);
    message.success(`已卸载 ${version}`);
    await load();
  } catch (error) {
    message.error(String(error));
  }
}

const columns = computed<DataTableColumns<VersionItem>>(() => [
  {
    title: "版本",
    key: "version",
    width: 140,
    render: (row) => h("span", { class: "mono" }, row.version),
  },
  {
    title: "状态",
    key: "active",
    width: 96,
    render: (row) =>
      row.active
        ? h(NTag, { size: "small", type: "success" }, { default: () => "使用中" })
        : h("span", { class: "hint" }, "—"),
  },
  {
    title: "安装位置",
    key: "path",
    ellipsis: { tooltip: true },
    render: (row) => h("span", { class: "mono hint" }, row.path ?? "—"),
  },
  {
    title: "操作",
    key: "actions",
    width: 150,
    render: (row) =>
      h("div", { class: "row-actions" }, [
        h(
          NButton,
          {
            size: "tiny",
            quaternary: true,
            disabled: row.active || busy.value,
            onClick: () => (pendingSwitch.value = row),
          },
          { default: () => "切换" },
        ),
        h(
          NPopconfirm,
          { onPositiveClick: () => remove(row.version) },
          {
            trigger: () =>
              h(
                NButton,
                {
                  size: "tiny",
                  quaternary: true,
                  type: "error",
                  disabled: row.active || busy.value,
                },
                { default: () => "卸载" },
              ),
            default: () => `确认删除 ${row.version} 的安装文件？`,
          },
        ),
      ]),
  },
]);

watch(() => store.revision, load);

onMounted(() => {
  load();
  loadSource();
});
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h2 class="page-title">{{ title }}</h2>
        <div class="hint">切换后新启动的进程生效，已运行的进程不受影响</div>
      </div>
      <div class="page-actions">
        <NButton size="small" type="primary" :disabled="busy" @click="openRemote">安装版本</NButton>
        <NButton
          v-if="isJdk"
          size="small"
          :disabled="busy"
          :loading="picking"
          @click="importJdk"
        >
          导入 JDK
        </NButton>
        <NButton size="small" :loading="loading" @click="load">刷新</NButton>
      </div>
    </div>

    <NSpin :show="loading">
      <NCard v-if="page && needsInit" size="small" class="status-card">
        <div class="init-head">
          <span class="init-title">尚未初始化 {{ isJdk ? "JDK" : "Node" }} 环境</span>
          <ModeTag mode="none" />
        </div>
        <p class="hint init-desc">
          未检测到 {{ isJdk ? "jvms" : "nvm" }}，也没有 Toolbox 自管环境。初始化后由 Toolbox
          直接下载与管理{{ isJdk ? " JDK" : " Node" }}，不再依赖{{ isJdk ? " jvms" : " nvm" }}。
        </p>
        <ol class="steps">
          <li v-for="(step, index) in page.status.initSteps" :key="index">{{ step }}</li>
        </ol>
        <NAlert
          v-for="(issue, index) in page.status.legacy"
          :key="`legacy-${index}`"
          type="warning"
          :bordered="false"
          size="small"
          class="warning"
        >
          {{ issue }}
        </NAlert>
        <div class="init-actions">
          <NButton size="small" type="primary" :loading="initLoading" @click="initEnv">
            初始化环境
          </NButton>
          <span class="hint">会写入用户级环境变量；其他已打开的程序需重启后生效</span>
        </div>
      </NCard>

      <NCard v-else-if="page" size="small" class="status-card">
        <div class="status-top">
          <span class="current mono">{{ page.status.current ?? "未识别" }}</span>
          <span class="status-tags">
            <ModeTag :mode="page.status.mode" />
            <span v-if="page.status.current" class="status-tag">当前生效</span>
          </span>
        </div>
        <NAlert
          v-for="(warning, index) in page.status.warnings"
          :key="index"
          type="warning"
          :bordered="false"
          size="small"
          class="warning"
        >
          {{ warning }}
        </NAlert>
        <NAlert v-if="page.error" type="error" :bordered="false" size="small" class="warning">
          {{ page.error }}
        </NAlert>
        <div v-if="broken" class="init-actions">
          <NButton size="tiny" type="primary" :loading="initLoading" @click="initEnv">
            初始化为 Toolbox 自管
          </NButton>
        </div>
      </NCard>

      <NDataTable
        v-if="page"
        class="version-table"
        :columns="columns"
        :data="page.versions"
        :row-key="(row: VersionItem) => row.version"
        size="small"
        :bordered="false"
      />

      <NCollapse class="extra">
        <NCollapseItem title="下载源（影响 Toolbox 下载）" name="source">
          <div v-if="sourceLoading" class="hint">读取中…</div>
          <template v-else>
            <div class="mirror-line mono">{{ sourceLabel || "未设置" }}</div>
            <div class="mirror-actions">
              <NButton
                v-for="option in sourceOptions"
                :key="option.value"
                size="tiny"
                :type="source === option.value ? 'primary' : 'default'"
                :secondary="source === option.value"
                @click="setSource(option.value)"
              >
                {{ option.label }}
              </NButton>
            </div>
            <p class="hint">
              {{
                isJdk
                  ? "安装 JDK 由 Toolbox 直接完成，不再调用 jvms，也不再依赖 GitHub 索引。"
                  : "只影响 Toolbox 自身下载，不再写入 nvm 的 settings.txt；nvm 命令行如需镜像请自行设置。"
              }}
            </p>
          </template>
        </NCollapseItem>
      </NCollapse>
    </NSpin>

    <NModal
      :show="remoteShow"
      preset="card"
      title="安装版本"
      style="width: 720px"
      @update:show="(value: boolean) => (remoteShow = value)"
    >
      <div class="remote-toolbar">
        <NInput v-model:value="remoteKeyword" clearable placeholder="搜索版本号" style="width: 200px" />
        <span class="hint">列出全部</span>
        <NSwitch v-model:value="remoteAll" @update:value="loadRemote" />
        <span class="hint">只看未安装</span>
        <NSwitch v-model:value="remoteOnlyNew" />
        <div class="spacer" />
        <NButton size="small" :loading="remoteLoading" @click="loadRemote">重新加载</NButton>
      </div>

      <NAlert v-if="remoteError" type="error" :bordered="false" class="warning">
        {{ remoteError }}
      </NAlert>

      <div class="remote-list">
        <NSpin :show="remoteLoading">
          <div v-for="item in remoteFiltered" :key="item.version" class="remote-row">
            <span class="mono remote-version">{{ item.version }}</span>
            <NTag v-if="item.group" size="small">{{ item.group }}</NTag>
            <NTag v-if="item.installed" size="small" type="success">已安装</NTag>
            <div class="spacer" />
            <NButton
              size="tiny"
              type="primary"
              secondary
              :disabled="item.installed"
              @click="install(item.version)"
            >
              安装
            </NButton>
          </div>
          <div v-if="!remoteLoading && remoteFiltered.length === 0" class="hint remote-empty">
            没有可显示的版本
          </div>
        </NSpin>
      </div>
    </NModal>

    <NModal
      :show="Boolean(pendingSwitch)"
      preset="dialog"
      type="warning"
      title="确认切换版本"
      positive-text="切换"
      negative-text="取消"
      :loading="switching"
      @positive-click="confirmSwitch"
      @negative-click="pendingSwitch = null"
      @update:show="(value: boolean) => { if (!value) pendingSwitch = null; }"
    >
      <p class="hint">{{ switchHint }}</p>
    </NModal>
  </div>
</template>

<style scoped>
.status-card {
  margin-bottom: 14px;
}

.status-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.status-tags {
  display: flex;
  align-items: center;
  gap: 8px;
}

.current {
  font-size: 24px;
  font-weight: 600;
}

.warning {
  margin-top: 8px;
}

.init-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}

.init-title {
  font-size: 15px;
  font-weight: 600;
}

.init-desc {
  margin: 0;
}

.steps {
  margin: 12px 0;
  padding-left: 18px;
  font-size: 12px;
  line-height: 2;
  opacity: 0.85;
}

.init-actions {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-top: 12px;
}

.version-table {
  margin-bottom: 14px;
}

.row-actions {
  display: flex;
  gap: 2px;
}

.extra {
  margin-top: 8px;
}

.mirror-line {
  font-size: 12px;
  margin-bottom: 6px;
  word-break: break-all;
}

.mirror-actions {
  margin: 8px 0;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.remote-toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 10px;
}

.spacer {
  flex: 1;
}

.remote-list {
  max-height: 420px;
  overflow: auto;
  margin-top: 8px;
}

.remote-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 4px;
  border-bottom: 1px solid rgba(128, 128, 128, 0.12);
}

.remote-version {
  width: 160px;
}

.remote-empty {
  padding: 24px 0;
  text-align: center;
}
</style>
