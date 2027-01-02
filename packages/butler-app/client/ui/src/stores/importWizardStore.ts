import { create } from "zustand";
import { api } from "@/app/api";
import type { McpServerListView, PersonalizationProfileMigrationPromptView } from "@/app/types";
import { createImportRun, type ImportRun } from "../components/imports/importRun";
import type { Choice } from "../components/imports/agentItems";
import { wizardSelection, wizardSteps, type FolderKind, type View } from "../components/imports/wizardSteps";
import { listAgentImportSources, type AgentImportSource } from "../components/settings/agentImportApi";
import {
  listSessionImports, readSessionImportRun, SESSION_IMPORT_SOURCE, undoSessionImport, type SessionImportDays, type SessionImportList,
  type SessionImportResult, type SessionImportRun, type SourceConversation,
} from "../components/settings/sessionImportApi";
import { useSettingsUIStore } from "./settingsUIStore";

type LoadState = "loading" | "ready" | "failed";
interface UndoState {
  from: "tools" | "run";
  id?: string;
  pending: boolean;
  failed: boolean;
  counts?: Extract<SessionImportResult, { kind: "undo" }>;
}

interface WizardState {
  open: boolean;
  view: View;
  itemsKey?: string;
  sources: AgentImportSource[];
  sourcesState: LoadState;
  toolPicks: Record<string, boolean>;
  choices: Record<string, Choice>;
  memoryPicked: boolean;
  memoryText: string;
  prompt: { locale: string; state: LoadState; text: string } | null;
  days: SessionImportDays;
  search: string;
  list: SessionImportList | null;
  listState: LoadState;
  picks: Map<string, SourceConversation>;
  folders: Map<string, FolderKind>;
  run: ImportRun | null;
  server: SessionImportRun | null;
  undo: UndoState | null;
  needsKeys: { id: string; name: string }[];
}

interface WizardActions {
  load(): Promise<void>;
  readKeys(): Promise<void>;
  setOpen(open: boolean): void;
  move(direction: -1 | 1): void;
  setTool(key: string, checked: boolean): void;
  setChoice(key: string, choice: Choice): void;
  pickMemory(checked: boolean): void;
  writeMemory(text: string): void;
  loadPrompt(locale: string): Promise<void>;
  setSearch(search: string): void;
  setDays(days: SessionImportDays): void;
  readList(): Promise<void>;
  dropList(): void;
  pickChats(ids: string[], checked: boolean): void;
  finish(close: boolean): void;
  start(): void;
  stop(): Promise<void>;
  retry(target: string | null): void;
  beginUndo(): void;
  cancelUndo(): void;
  remove(): Promise<void>;
}

export type ImportWizard = WizardState & WizardActions;
const memoryEnabled = () => Boolean(useSettingsUIStore.getState().personalization?.profiling.enabled);
export const working = (state: WizardState) => Boolean(state.run?.active || state.undo?.pending
  || (state.server && state.server.state !== "idle"));

const emptyPicks = () => ({
  toolPicks: {}, choices: {}, memoryPicked: false, memoryText: "", search: "",
  picks: new Map<string, SourceConversation>(), folders: new Map<string, FolderKind>(),
});

export const useImportWizardStore = create<ImportWizard>()((set, get) => {
  let loading: { run: ImportRun | null; undo: UndoState | null; promise: Promise<void> } | undefined;
  let keyRequest = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let reading = false;
  let listRequest = 0;
  const run = createImportRun(set, get, readRun);

  async function readKeys() {
    const run = get().run;
    const request = ++keyRequest;
    const names = new Set(run?.parts.flatMap(part => part.kind === "settings" && part.status !== "notImported" ? part.choice.servers : []));
    try {
      const result = await api<McpServerListView>("/mcp-servers");
      if (request !== keyRequest || run !== get().run) return;
      set({ needsKeys: result.servers.filter(server => names.has(server.display_name)
        && [...server.env, ...server.headers].some(slot => !slot.has_value))
        .map(server => ({ id: server.id, name: server.display_name })) });
    } catch {
      if (request === keyRequest && run === get().run) set({ needsKeys: [] });
    }
  }

  function scheduleRead() {
    if (timer !== undefined || reading || get().server?.state === "idle") return;
    timer = setTimeout(() => {
      timer = undefined;
      void readRun();
    }, 1000);
  }

  async function readRun() {
    if (reading) return;
    reading = true;
    try {
      observe(await readSessionImportRun());
    } catch {
      // Keep the last counts. An accepted request or an observed run is still being tracked.
    } finally {
      reading = false;
      scheduleRead();
    }
  }

  function adopt(server: Exclude<SessionImportRun, { state: "idle" }>) {
    const { run } = get();
    if (server.state === "undoing") {
      set({ view: "undo", undo: { from: run ? "run" : "tools", id: server.run_id, pending: true, failed: false } });
      return;
    }
    const tool = get().sources.find(source => source.key === SESSION_IMPORT_SOURCE) ?? { key: SESSION_IMPORT_SOURCE, name: SESSION_IMPORT_SOURCE };
    set({ view: "run", itemsKey: undefined, run: {
      active: true, stopped: false, stopFailed: false, stopping: false,
      steps: [{ view: "tools" }, { view: "chats" }, { view: "review" }, { view: "run" }],
      parts: [{ kind: "conversations", status: "running", tool, ids: [], done: server.done, total: server.total }],
    } });
  }

  function observe(server: SessionImportRun) {
    set({ server });
    const { undo } = get();
    if (server.state !== "idle") {
      if (!run.observe(server) && !undo?.pending) {
        adopt(server);
        run.observe(server);
      }
      scheduleRead();
    } else if (undo?.pending) {
      const counts = server.run_id === undo.id && server.result?.kind === "undo" ? server.result : undefined;
      set({ ...(counts ? { view: "undone", run: null, needsKeys: [] } : { view: "undo" }),
        undo: { ...undo, pending: false, failed: !counts, counts } });
      get().dropList();
      void get().load();
    } else run.observe(server);
  }

  function restoreView() {
    const state = get();
    if (state.view === "undo" || state.view === "undone" || state.view === "run") return;
    if (!wizardSteps(state, memoryEnabled()).some(step => step.view === state.view && step.itemsKey === state.itemsKey)) {
      set({ view: "tools", itemsKey: undefined });
    }
    if (get().open && get().view === "chats" && !state.list) void state.readList();
  }

  return {
    open: false, view: "tools", sources: [], sourcesState: "loading", ...emptyPicks(),
    prompt: null, days: 30, list: null, listState: "loading",
    run: null, server: null, undo: null, needsKeys: [],
    stop: run.stop,
    start() {
      const state = get();
      if (state.view !== "review" || state.run || working(state)) return;
      const enabled = memoryEnabled();
      const selection = wizardSelection(state, enabled);
      if (!selection.any) return;
      const parts: ImportRun["parts"] = selection.settings.map(({ source, choice }) => ({
        kind: "settings", tool: source, choice, status: "waiting",
      }));
      if (selection.chatSource && selection.chats.length) parts.push({
        kind: "conversations", tool: selection.chatSource, ids: selection.chats.map(chat => chat.id),
        status: "waiting", done: 0, total: selection.chats.length,
      });
      if (selection.memory) parts.push({ kind: "memory", text: selection.memory, status: "waiting" });
      set({ view: "run", itemsKey: undefined, run: {
        parts, steps: wizardSteps(state, enabled), active: true, stopped: false, stopFailed: false, stopping: false,
      } });
      void run.execute();
    },
    retry(target) {
      const state = get();
      if (state.view !== "run" || !state.run || working(state)) return;
      const parts = state.run.parts.map(part => part.status === "failed" && (part.kind === "memory" ? null : part.tool.key) === target
        ? { ...part, status: "waiting" as const } : part);
      if (!parts.some(part => part.status === "waiting")) return;
      set({ run: { ...state.run, parts, active: true, stopped: false, stopFailed: false } });
      void run.execute();
    },
    readKeys,
    load() {
      const state = get();
      if (state.run?.active || state.undo?.pending) return Promise.resolve();
      if (loading && loading.run === state.run && loading.undo === state.undo) return loading.promise;
      set({ sourcesState: "loading" });
      const promise = Promise.allSettled([listAgentImportSources(true), readSessionImportRun()]).then(([sources, server]) => {
        if (loading?.promise !== promise || get().run !== state.run || get().undo !== state.undo) return;
        set({
          ...(sources.status === "fulfilled" ? { sources: sources.value.sources } : {}),
          sourcesState: sources.status === "fulfilled" && server.status === "fulfilled" ? "ready" : "failed",
        });
        if (server.status === "fulfilled") observe(server.value);
        restoreView();
      }).finally(() => { if (loading?.promise === promise) loading = undefined; });
      loading = { run: state.run, undo: state.undo, promise };
      return promise;
    },
    setOpen(open) {
      const state = get();
      if (state.open === open) return;
      set({ open });
      if (!open) return;
      if (state.undo?.pending) set({ view: "undo" });
      else if (state.run) {
        set({ view: "run" });
        if (!state.run.active) void readKeys();
      } else void state.load();
    },
    move(direction) {
      const state = get();
      const steps = wizardSteps(state, memoryEnabled());
      const index = steps.findIndex(step => step.view === state.view && step.itemsKey === state.itemsKey);
      const next = steps[index + direction];
      if (index < 0 || !next || next.view === "run" || working(state)) return;
      set({ view: next.view, itemsKey: next.itemsKey });
      if (next.view === "chats" && !state.list) void state.readList();
    },
    setTool: (key, checked) => set(state => ({ toolPicks: { ...state.toolPicks, [key]: checked } })),
    setChoice: (key, choice) => set(state => ({ choices: { ...state.choices, [key]: choice } })),
    pickMemory: checked => set({ memoryPicked: checked && memoryEnabled() }),
    writeMemory: text => set({ memoryText: text }),
    async loadPrompt(locale) {
      const current = get().prompt;
      if (current?.locale === locale && current.state !== "failed") return;
      const request = { locale, state: "loading" as const, text: "" };
      set({ prompt: request });
      try {
        const result = await api<PersonalizationProfileMigrationPromptView>(
          `/personalization/profile-import-prompt?${new URLSearchParams({ locale })}`,
        );
        if (get().prompt === request) set({ prompt: { ...request, state: result.prompt ? "ready" : "failed", text: result.prompt } });
      } catch {
        if (get().prompt === request) set({ prompt: { ...request, state: "failed" } });
      }
    },
    setSearch: search => set({ search }),
    setDays(days) {
      if (get().days === days) return;
      set({ days });
      void get().readList();
    },
    async readList() {
      const { days } = get();
      const request = ++listRequest;
      set({ list: null, listState: "loading" });
      try {
        const list = await listSessionImports(days);
        if (request !== listRequest) return;
        const picks = new Map(get().picks);
        const folders = new Map(get().folders);
        for (const item of list.conversations) {
          if (item.imported) picks.delete(item.id);
          else if (picks.has(item.id)) picks.set(item.id, item);
        }
        for (const folder of list.folders) folders.set(folder.path, folder.project);
        set({ list, listState: "ready", picks, folders });
      } catch {
        if (request === listRequest) set({ listState: "failed" });
      }
    },
    dropList() {
      listRequest += 1;
      set({ list: null, listState: "loading" });
    },
    pickChats(ids, checked) {
      const picks = new Map(get().picks);
      if (checked) {
        const wanted = new Set(ids);
        for (const item of get().list?.conversations ?? []) {
          if (wanted.has(item.id) && !item.imported) picks.set(item.id, item);
        }
      } else for (const id of ids) picks.delete(id);
      set({ picks });
    },
    beginUndo() {
      const { run, server, view } = get();
      if (run?.active || server?.state !== "idle" || !server.undoable || !server.run_id || (view !== "tools" && view !== "run")) return;
      set({ view: "undo", undo: { from: view, id: server.run_id, pending: false, failed: false } });
    },
    cancelUndo() {
      const { undo } = get();
      if (undo && !undo.pending) {
        set({ view: undo.from, undo: null });
        void get().load();
      }
    },
    async remove() {
      const { undo, server } = get();
      if (get().view !== "undo" || !undo?.id || undo.pending || server?.state !== "idle") return;
      set({ undo: { ...undo, pending: true, failed: false } });
      try {
        const started = await undoSessionImport(undo.id);
        set({ server: { state: "undoing", run_id: started.run_id, done: 0, total: 0 } });
        void readRun();
      } catch {
        set({ undo: { ...undo, pending: false, failed: true } });
        get().dropList();
        void get().load();
      }
    },
    finish(close) {
      if (working(get())) return;
      set({ ...emptyPicks(), run: null, undo: null, needsKeys: [], view: "tools", itemsKey: undefined, open: !close });
      if (!close) void get().load();
    },
  };
});
