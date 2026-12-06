import { reactive } from "vue";
import type { AppEnv } from "./api";

export interface TaskState {
  id: string;
  title: string;
  status: "running" | "done" | "error";
  lines: string[];
  message: string | null;
  startedAt: number;
}

export const store = reactive({
  isDark: localStorage.getItem("toolbox.theme") !== "light",
  env: null as AppEnv | null,
  tasks: [] as TaskState[],
  taskPanelOpen: false,
  revision: 0,
});

/** 后端事件可能先于 startTask 到达，先在这里缓存，登记任务时回填。 */
const earlyLines = new Map<string, string[]>();
const earlyFinish = new Map<string, { status: "done" | "error"; message: string | null }>();

export function toggleTheme() {
  store.isDark = !store.isDark;
  localStorage.setItem("toolbox.theme", store.isDark ? "dark" : "light");
}

export function startTask(id: string, title: string) {
  const early = earlyFinish.get(id);
  const task: TaskState = {
    id,
    title,
    status: early?.status ?? "running",
    lines: earlyLines.get(id) ?? [],
    message: early?.message ?? null,
    startedAt: Date.now(),
  };
  earlyLines.delete(id);
  earlyFinish.delete(id);
  store.tasks.unshift(task);
  store.taskPanelOpen = true;
}

export function appendTaskLine(id: string, line: string) {
  const task = store.tasks.find((item) => item.id === id);
  if (!task) {
    const lines = earlyLines.get(id) ?? [];
    lines.push(line);
    earlyLines.set(id, lines);
    return;
  }
  task.lines.push(line);
  if (task.lines.length > 2000) {
    task.lines.splice(0, task.lines.length - 2000);
  }
}

export function finishTask(id: string, status: "done" | "error", message: string | null) {
  const task = store.tasks.find((item) => item.id === id);
  if (!task) {
    earlyFinish.set(id, { status, message });
    return;
  }
  task.status = status;
  task.message = message;
}
