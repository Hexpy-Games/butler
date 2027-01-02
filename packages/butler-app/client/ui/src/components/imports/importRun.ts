import { apiErrorCode } from "@/app/api";
import type { PersonalizationProfileMigrationResultView } from "@/app/types";
import type { ImportWizard } from "@/stores/importWizardStore";
import { useSettingsUIStore } from "@/stores/settingsUIStore";
import { startAgentImport, type AgentImportCounts } from "../settings/agentImportApi";
import {
  startSessionImport, stopSessionImport,
  type SessionImportResult, type SessionImportRun,
} from "../settings/sessionImportApi";
import type { Choice } from "./agentItems";
import { mergeConversationCounts } from "./importRunCounts";
import type { WizardStep } from "./wizardSteps";

type Status = "waiting" | "running" | "done" | "failed" | "notImported";
type Tool = { key: string; name: string };
type Part =
  | { kind: "settings"; status: Status; tool: Tool; choice: Choice; counts?: AgentImportCounts }
  | { kind: "conversations"; status: Status; tool: Tool; ids: string[]; done: number; total: number;
      counts?: Extract<SessionImportResult, { kind: "import" }> }
  | { kind: "memory"; status: Status; text: string; counts?: PersonalizationProfileMigrationResultView };
export interface ImportRun {
  active: boolean;
  stopped: boolean;
  stopFailed: boolean;
  stopping: boolean;
  parts: Part[];
  steps: WizardStep[];
}
const pending = (part: Part) => part.status === "waiting" || part.status === "running";

export function createImportRun(set: (state: Partial<ImportWizard>) => void, get: () => ImportWizard, readRun: () => Promise<void>) {
  let expectedId: string | null | undefined;
  let startingChats = false;
  let stopSent = false;

  function updateRun(change: Partial<ImportRun>) {
    const run = get().run;
    if (run) set({ run: { ...run, ...change } });
  }

  function updatePart(index: number, update: (part: Part) => Part) {
    const run = get().run;
    if (run) updateRun({ parts: run.parts.map((part, i) => i === index ? update(part) : part) });
  }

  function complete() {
    const { run } = get();
    if (!run?.active || run.stopping || run.parts.some(pending)) return;
    updateRun({ active: false, stopFailed: false, stopped: run.parts.some(part => part.status === "notImported" || (part.kind === "conversations" && part.status === "done" && part.counts?.stopped)) });
    get().dropList();
    void get().load();
    void get().readKeys();
  }

  function observe(server: SessionImportRun) {
    const { run } = get();
    const index = run?.parts.findIndex(part => part.kind === "conversations" && part.status === "running") ?? -1;
    if (index < 0) return false;
    if (server.state === "importing") {
      if (expectedId === undefined) expectedId = server.run_id;
      updatePart(index, part => part.kind === "conversations" ? { ...part, done: server.done, total: server.total } : part);
      if (run?.stopped && !run.stopFailed) void stopServer();
    } else if (server.state === "idle" && !startingChats) {
      const counts = expectedId && expectedId === server.run_id && server.result?.kind === "import" ? server.result : undefined;
      expectedId = undefined;
      stopSent = false;
      updatePart(index, part => part.kind === "conversations" ? {
        ...part, counts: counts ? mergeConversationCounts(counts, part.counts) : part.counts,
        status: !counts || (counts.stopped && !run?.stopped && part.ids.length > 0) ? "failed" : "done",
      } : part);
      complete();
    }
    return true;
  }

  async function startChats(part: Extract<Part, { kind: "conversations" }>, index: number) {
    startingChats = true;
    stopSent = false;
    expectedId = undefined;
    try {
      const started = await startSessionImport(part.ids);
      expectedId = started.run_id;
      set({ server: { state: "importing", run_id: started.run_id, done: 0, total: part.total } });
    } catch (error) {
      if (apiErrorCode(error) !== "import_running") {
        updatePart(index, current => ({ ...current, status: "failed" }));
        return;
      }
      expectedId = null; // Follow progress without claiming the result.
      set({ server: null });
    } finally {
      startingChats = false;
    }
    if (get().run?.stopped && get().server?.state === "importing") void stopServer();
    void readRun();
  }

  async function importSettings(part: Extract<Part, { kind: "settings" }>, index: number) {
    try {
      const latest = await startAgentImport(part.tool.key, part.choice);
      const earlier = part.counts;
      updatePart(index, current => current.kind === "settings" ? { ...current, status: latest.error ? "failed" : "done", counts: {
        ...latest,
        instructions: latest.instructions + (earlier?.instructions ?? 0),
        servers: latest.servers + (earlier?.servers ?? 0),
        needs_secret: latest.needs_secret + (earlier?.needs_secret ?? 0),
        instructions_existing: Math.max(0, latest.instructions_existing - (earlier?.instructions ?? 0)),
        servers_existing: Math.max(0, latest.servers_existing - (earlier?.servers ?? 0)),
      } } : current);
    } catch {
      updatePart(index, current => ({ ...current, status: "failed" }));
    }
  }

  async function execute() {
    const parts = get().run?.parts ?? [];
    const chats = parts.findIndex(part => part.kind === "conversations" && part.status === "waiting");
    const conversationPart = parts[chats];
    if (conversationPart?.kind === "conversations") {
      updatePart(chats, current => ({ ...current, status: "running" }));
      await startChats(conversationPart, chats);
    }
    for (const [index, part] of (get().run?.parts ?? []).entries()) {
      if (get().run?.parts[index].status !== "waiting" || part.kind === "conversations") continue;
      updatePart(index, current => ({ ...current, status: "running" }));
      if (part.kind === "settings") await importSettings(part, index);
      else {
        const counts = await useSettingsUIStore.getState().importProfileMigration(part.text);
        updatePart(index, current => current.kind === "memory" ? { ...current, counts: counts ?? undefined, status: counts ? "done" : "failed" } : current);
      }
    }
    complete();
  }

  async function stopServer() {
    const { run, server } = get();
    if (!run || run.stopping || stopSent || server?.state !== "importing") return;
    stopSent = true;
    updateRun({ stopping: true, stopFailed: false });
    try {
      await stopSessionImport();
    } catch {
      stopSent = false;
      updateRun({ stopFailed: true });
    } finally {
      updateRun({ stopping: false });
      complete();
    }
  }

  return { observe, execute,
    async stop() {
      const { run, server } = get();
      if (!run || run.stopping || (run.stopped ? !run.stopFailed : !run.active)) return;
      updateRun({ stopped: true, stopFailed: false, parts: run.parts.map(part =>
        part.status === "waiting" ? { ...part, status: "notImported" } : part) });
      if (!startingChats && server?.state === "importing") await stopServer();
    },
  };
}
