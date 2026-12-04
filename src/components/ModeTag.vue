<script setup lang="ts">
import { computed } from "vue";
import { NTag } from "naive-ui";

const props = defineProps<{ mode: string }>();

type TagType = "default" | "info" | "warning" | "success" | "error";

const meta = computed<{ text: string; type: TagType }>(() => {
  switch (props.mode) {
    case "managed":
      return { text: "Toolbox 自管", type: "info" };
    case "takeover-jvms":
      return { text: "接管 jvms", type: "default" };
    case "takeover-nvm":
      return { text: "接管 nvm", type: "default" };
    case "broken-jvms":
    case "broken-nvm":
      return { text: "接管失效", type: "warning" };
    case "none":
      return { text: "未初始化", type: "default" };
    default:
      return { text: props.mode, type: "default" };
  }
});
</script>

<template>
  <NTag size="small" :type="meta.type" :bordered="true">{{ meta.text }}</NTag>
</template>
