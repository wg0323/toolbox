<script setup lang="ts">
import { onMounted, ref, watch } from "vue";
import { NButton, NCard, NDescriptions, NDescriptionsItem, NSwitch, NTag, useMessage } from "naive-ui";
import { api, type VersionPage } from "../api";
import { store, toggleTheme } from "../store";
import ModeTag from "../components/ModeTag.vue";

const message = useMessage();
const jdk = ref<VersionPage | null>(null);
const node = ref<VersionPage | null>(null);

async function loadRuntime() {
  try {
    const [jdkPage, nodePage] = await Promise.all([api.jdkStatus(), api.nodeStatus()]);
    jdk.value = jdkPage;
    node.value = nodePage;
  } catch (error) {
    message.error(String(error));
  }
}

watch(() => store.revision, loadRuntime);
onMounted(loadRuntime);

async function restartAsAdmin() {
  try {
    await api.restartAsAdmin();
  } catch (error) {
    message.error(String(error));
  }
}

async function openPath(path: string | null) {
  if (!path) return;
  try {
    await api.openPath(path);
  } catch (error) {
    message.error(String(error));
  }
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h2 class="page-title">设置</h2>
        <div class="hint">工具路径由 PATH 自动探测，这里只做展示与诊断</div>
      </div>
    </div>

    <NCard size="small" class="block">
      <div class="block-title">运行环境</div>
      <NDescriptions :column="1" label-placement="left" label-style="width: 120px">
        <NDescriptionsItem label="权限">
          <NTag size="small" :type="store.env?.isAdmin ? 'success' : 'warning'">
            {{ store.env?.isAdmin ? "管理员" : "普通用户" }}
          </NTag>
          <NButton
            v-if="store.env && !store.env.isAdmin"
            size="tiny"
            class="inline-btn"
            @click="restartAsAdmin"
          >
            以管理员身份重启
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem label="jvms">
          <span class="mono">{{ store.env?.jvmsPath ?? "未找到" }}</span>
          <NButton size="tiny" quaternary :disabled="!store.env?.jvmsPath" @click="openPath(store.env?.jvmsPath ?? null)">
            打开目录
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem label="nvm">
          <span class="mono">{{ store.env?.nvmPath ?? "未找到" }}</span>
          <NButton size="tiny" quaternary :disabled="!store.env?.nvmPath" @click="openPath(store.env?.nvmPath ?? null)">
            打开目录
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem label="JAVA_HOME">
          <span class="mono">{{ store.env?.javaHome ?? "未设置" }}</span>
        </NDescriptionsItem>
        <NDescriptionsItem label="NVM_SYMLINK">
          <span class="mono">{{ store.env?.nvmSymlink ?? "未设置" }}</span>
        </NDescriptionsItem>
      </NDescriptions>

      <p class="hint note">
        环境变量在应用启动时读取。若你刚刚修改过系统环境变量，需要重启本应用才会刷新。
      </p>
    </NCard>

    <NCard size="small" class="block">
      <div class="block-title">运行时</div>
      <NDescriptions :column="1" label-placement="left" label-style="width: 120px">
        <NDescriptionsItem label="管理模式">
          <div class="mode-line">
            <ModeTag :mode="store.env?.jdkMode ?? 'none'" />
            <span class="hint">JDK</span>
            <ModeTag :mode="store.env?.nodeMode ?? 'none'" />
            <span class="hint">Node</span>
          </div>
        </NDescriptionsItem>
        <NDescriptionsItem label="JDK store">
          <span class="mono">{{ store.env?.jdkStore ?? "未初始化" }}</span>
          <NButton
            size="tiny"
            quaternary
            :disabled="!store.env?.jdkStore"
            @click="openPath(store.env?.jdkStore ?? null)"
          >
            打开目录
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem label="Node store">
          <span class="mono">{{ store.env?.nodeStore ?? "未初始化" }}</span>
          <NButton
            size="tiny"
            quaternary
            :disabled="!store.env?.nodeStore"
            @click="openPath(store.env?.nodeStore ?? null)"
          >
            打开目录
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem label="JDK 链接">
          <span class="mono link-text">
            {{ jdk?.status.linkPath ?? "—" }} → {{ jdk?.status.linkTarget ?? "—" }}
          </span>
        </NDescriptionsItem>
        <NDescriptionsItem label="Node 链接">
          <span class="mono link-text">
            {{ node?.status.linkPath ?? "—" }} → {{ node?.status.linkTarget ?? "—" }}
          </span>
        </NDescriptionsItem>
      </NDescriptions>

      <p class="hint note">
        环境变量在应用启动时读取；初始化后本应用即时刷新，其他程序需重启。
      </p>
    </NCard>

    <NCard size="small" class="block">
      <div class="block-title">外观</div>
      <div class="row">
        <span>深色主题</span>
        <NSwitch :value="store.isDark" @update:value="toggleTheme" />
      </div>
    </NCard>

    <NCard size="small" class="block">
      <div class="block-title">说明</div>
      <ul class="notes">
        <li>JDK 与 Node 由 Toolbox 直接下载与切换：接管模式沿用 jvms / nvm 的目录与链接，自管模式使用 Toolbox 目录，均不再调用原命令行工具。</li>
        <li>接管 jvms 的切换需要管理员权限；Toolbox 自管环境免管理员。接管模式下不再弹出 nvm 的单次 UAC。</li>
        <li>初始化自管环境会写入用户级环境变量（JAVA_HOME / PATH），不会修改系统级变量。</li>
        <li>端口页只枚举 TCP 监听，结束时强制终止进程，不执行 Spring Boot 的 shutdown hook。</li>
      </ul>
    </NCard>
  </div>
</template>

<style scoped>
.block {
  margin-bottom: 14px;
}

.block-title {
  font-size: 13px;
  font-weight: 600;
  margin-bottom: 12px;
}

.inline-btn {
  margin-left: 10px;
}

.mode-line {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.link-text {
  font-size: 12px;
  word-break: break-all;
}

.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.note {
  margin-top: 12px;
  margin-bottom: 0;
}

.notes {
  margin: 0;
  padding-left: 18px;
  font-size: 12px;
  line-height: 1.9;
  opacity: 0.8;
}
</style>
