<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { NButton, NCard, NModal, NSpin, NTag, useMessage } from "naive-ui";
import { api, type PortItem, type VersionPage } from "../api";
import { store } from "../store";

const emit = defineEmits<{ navigate: [key: string] }>();
const message = useMessage();

const jdk = ref<VersionPage | null>(null);
const node = ref<VersionPage | null>(null);
const ports = ref<PortItem[]>([]);
const winnat = ref("unknown");
const winnatConfirm = ref(false);
const winnatGuide = ref(false);
const restarting = ref(false);
const loading = ref(false);

const springPorts = computed(() => ports.value.filter((item) => item.kind === "spring-boot"));
const javaPorts = computed(() =>
  ports.value.filter((item) => ["spring-boot", "java", "java-ide"].includes(item.kind)),
);

const winnatInfo = computed(() => {
  const map: Record<string, { label: string; type: "success" | "error" | "default" | "warning" }> = {
    running: { label: "运行中", type: "success" },
    stopped: { label: "已停止", type: "error" },
    notFound: { label: "未安装", type: "default" },
    unknown: { label: "未知", type: "warning" },
  };
  return map[winnat.value] ?? map.unknown;
});

const winnatHint = computed(() => {
  if (winnat.value === "stopped") {
    return "服务当前已停止，Docker / WSL 网络不可用，重启后可恢复容器端口映射。";
  }
  if (winnat.value === "notFound") {
    return "未检测到 WinNAT 服务，可能未启用 WSL2 / Hyper-V 后端，无需重启。";
  }
  return "Docker Desktop 容器启动报 bind / socket 权限错误时，重启 WinNAT 可释放其占用的 NAT 端口。重启会短暂中断 Docker / WSL 网络，已有容器的端口映射需重启容器后恢复。";
});

async function load() {
  loading.value = true;
  try {
    const [jdkPage, nodePage, portList, winnatState] = await Promise.all([
      api.jdkStatus(),
      api.nodeStatus(),
      api.portsList(),
      api.winnatStatus(),
    ]);
    jdk.value = jdkPage;
    node.value = nodePage;
    ports.value = portList;
    winnat.value = winnatState;
  } catch (error) {
    message.error(String(error));
  } finally {
    loading.value = false;
  }
}

function askWinnat() {
  if (!store.env?.isAdmin) {
    winnatGuide.value = true;
    return;
  }
  winnatConfirm.value = true;
}

async function confirmWinnat() {
  winnatConfirm.value = false;
  restarting.value = true;
  try {
    message.success(await api.winnatRestart());
    winnat.value = await api.winnatStatus();
  } catch (error) {
    message.error(String(error));
  } finally {
    restarting.value = false;
  }
}

async function restartAsAdmin() {
  try {
    await api.restartAsAdmin();
  } catch (error) {
    message.error(String(error));
  }
}

watch(() => store.revision, load);

onMounted(load);
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h2 class="page-title">概览</h2>
        <div class="hint">当前机器上实际生效的 JDK、Node 与 Java 服务端口</div>
      </div>
      <NButton size="small" :loading="loading" @click="load">刷新</NButton>
    </div>

    <NSpin :show="loading">
      <div class="cards">
        <NCard size="small" class="card" hoverable @click="emit('navigate', 'jdk')">
          <div class="card-head">
            <span class="card-title">JDK</span>
            <span class="status-tag">当前生效</span>
          </div>
          <div class="big mono">{{ jdk?.status.current ?? "未识别" }}</div>
        </NCard>

        <NCard size="small" class="card" hoverable @click="emit('navigate', 'node')">
          <div class="card-head">
            <span class="card-title">Node</span>
            <span class="status-tag">当前生效</span>
          </div>
          <div class="big mono">{{ node?.status.current ?? "未识别" }}</div>
        </NCard>

        <NCard size="small" class="card" hoverable @click="emit('navigate', 'ports')">
          <div class="card-head">
            <span class="card-title">端口</span>
          </div>
          <div class="big">{{ javaPorts.length }} <span class="unit">个 Java 监听</span></div>
          <div class="card-line">全部 TCP 监听 {{ ports.length }} 个</div>
          <div class="card-line mono">
            {{ springPorts.slice(0, 6).map((item) => item.port).join("  ") || "暂无 Spring Boot 端口" }}
          </div>
        </NCard>
      </div>

      <NCard size="small" class="winnat">
        <div class="winnat-head">
          <span class="winnat-title">WinNAT 服务</span>
          <NTag size="small" :type="winnatInfo.type">{{ winnatInfo.label }}</NTag>
          <div class="spacer" />
          <NButton
            size="small"
            :loading="restarting"
            :disabled="winnat === 'notFound'"
            @click="askWinnat"
          >
            重启服务
          </NButton>
        </div>
        <div class="hint">{{ winnatHint }}</div>
      </NCard>

      <NCard size="small" class="guide">
        <div class="guide-title">常用动作</div>
        <div class="guide-actions">
          <NButton size="small" @click="emit('navigate', 'ports')">查 8080 被谁占用</NButton>
          <NButton size="small" @click="emit('navigate', 'jdk')">切换 JDK 版本</NButton>
          <NButton size="small" @click="emit('navigate', 'node')">切换 Node 版本</NButton>
        </div>
      </NCard>
    </NSpin>

    <NModal
      :show="winnatConfirm"
      preset="dialog"
      type="error"
      title="重启 WinNAT 服务"
      positive-text="重启"
      negative-text="取消"
      :loading="restarting"
      @positive-click="confirmWinnat"
      @negative-click="winnatConfirm = false"
      @update:show="(value: boolean) => { if (!value) winnatConfirm = false; }"
    >
      <div class="confirm">
        <p>
          WinNAT 异常时会占用 Docker 需要的 NAT 端口，导致容器启动报
          <span class="mono">bind: An attempt was made to access a socket in a way forbidden by its access permissions.</span>
          重启本服务可释放这些端口。
        </p>
        <pre class="cmd">net stop winnat
net start winnat</pre>
        <p class="warn">
          重启期间 Docker / WSL2 网络会短暂中断；已有容器的端口映射需要重启容器后才能恢复。
        </p>
      </div>
    </NModal>

    <NModal
      :show="winnatGuide"
      preset="dialog"
      type="warning"
      title="需要管理员权限"
      positive-text="以管理员身份重启"
      negative-text="取消"
      @positive-click="restartAsAdmin"
      @negative-click="winnatGuide = false"
      @update:show="(value: boolean) => { if (!value) winnatGuide = false; }"
    >
      <div class="confirm">
        <p>重启 WinNAT 服务需要管理员权限。请以管理员身份重启 Toolbox 后再操作。</p>
      </div>
    </NModal>
  </div>
</template>

<style scoped>
.cards {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 14px;
  margin-bottom: 14px;
}

.card {
  cursor: pointer;
}

.card-head {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 8px;
}

.card-title {
  font-size: 15px;
  font-weight: 600;
  letter-spacing: 0.3px;
}

.big {
  font-size: 26px;
  font-weight: 600;
  margin-bottom: 8px;
}

.unit {
  font-size: 12px;
  font-weight: 400;
  opacity: 0.6;
}

.card-line {
  font-size: 11px;
  opacity: 0.65;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  margin-top: 2px;
}

.guide-title {
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 10px;
}

.guide-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.winnat {
  margin-bottom: 14px;
}

.winnat-head {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 8px;
}

.winnat-title {
  font-size: 15px;
  font-weight: 600;
  letter-spacing: 0.3px;
}

.spacer {
  flex: 1;
}

.confirm p {
  margin: 0 0 8px;
  line-height: 1.7;
}

.warn {
  color: #e0a030;
}

.cmd {
  margin: 6px 0 12px;
  padding: 10px 12px;
  font-family: "Cascadia Mono", Consolas, monospace;
  font-size: 11px;
  line-height: 1.6;
  white-space: pre-wrap;
  background: rgba(128, 128, 128, 0.1);
  border-radius: 6px;
}
</style>
