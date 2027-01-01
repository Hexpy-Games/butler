import { useState } from "react";
import { startAgentImport, type AgentImportCounts, type AgentImportSource } from "../settings/agentImportApi";
import { allItems, countItems, type Choice } from "./agentItems";
import { useSessionImport } from "./useSessionImport";

export function useToolImport(source: AgentImportSource | undefined, open: boolean, reload: () => Promise<void>) {
  const sessions = useSessionImport(open);
  const [picked, setChoice] = useState<Choice | null>(null);
  const [settings, setSettings] = useState<AgentImportCounts | null>(null);
  const [settingsFailed, setSettingsFailed] = useState(false);
  const [sending, setSending] = useState(false);
  const [settingsProgress, setSettingsProgress] = useState({ total: 0, done: 0 });
  const [conversationStart, setConversationStart] = useState(0);

  const choice = picked ?? (source ? allItems(source) : { instructions: false, servers: [] });
  const settingsCount = source ? countItems(source, choice) : 0;
  const count = settingsCount + sessions.selected.length;
  const active = sessions.run && sessions.run.state !== "idle" ? sessions.run : null;
  const total = (active?.state === "undoing" ? 0 : settingsProgress.total)
    + (active?.total ?? (sessions.starting ? conversationStart : 0));
  const done = (active?.state === "undoing" ? 0 : settingsProgress.done) + (active?.done ?? 0);

  async function importSettings(source: AgentImportSource) {
    setSettingsProgress({ total: settingsCount, done: 0 });
    try {
      const latest = await startAgentImport(source.key, choice);
      setSettings(earlier => ({
        ...latest,
        instructions: latest.instructions + (earlier?.instructions ?? 0),
        servers: latest.servers + (earlier?.servers ?? 0),
        needs_secret: latest.needs_secret + (earlier?.needs_secret ?? 0),
        instructions_existing: Math.max(0, latest.instructions_existing - (earlier?.instructions ?? 0)),
        servers_existing: Math.max(0, latest.servers_existing - (earlier?.servers ?? 0)),
      }));
      setSettingsFailed(Boolean(latest.error));
      if (!latest.error) {
        setChoice({ instructions: false, servers: [] });
        void reload();
      }
    } catch {
      setSettingsFailed(true);
    } finally {
      setSettingsProgress({ total: settingsCount, done: settingsCount });
    }
  }

  async function start() {
    if (sending || sessions.busy || !count) return;
    sessions.clearError();
    setSending(true);
    const conversationCount = sessions.selected.length;
    setConversationStart(conversationCount);
    try {
      if (source && settingsCount > 0) await importSettings(source);
      if (conversationCount) await sessions.start();
    } finally {
      setSending(false);
    }
  }

  async function retrySettings() {
    if (sending || !source || !settingsCount) return;
    setSending(true);
    try {
      await importSettings(source);
    } finally {
      setSending(false);
    }
  }

  function more() {
    setSettings(null);
    setSettingsFailed(false);
    setSettingsProgress({ total: 0, done: 0 });
    setConversationStart(0);
    sessions.more();
  }

  return {
    sessions, choice, setChoice, settingsCount, count, start, sending, settings, settingsFailed,
    retrySettings, total, done, active,
    settingsFinished: settingsProgress.done > 0 && (!conversationStart || sessions.startFailed),
    more,
  };
}
