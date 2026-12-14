import { useState } from "react";
import { Button, SettingsField, Spinner } from "@/butler-ds";
import { api } from "@/app/api.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";

interface RepairResult {
  turns: number;
  children: number;
  queued: number;
  queues: number;
}

/** Settings › General › App behavior: close stuck chats and subtasks. Messages and outputs stay. */
export function RepairConversationsField() {
  useAppLocale();
  const [busy, setBusy] = useState(false);
  const copy = appCopy.firstRun;

  async function repair() {
    setBusy(true);
    try {
      const result = await api<RepairResult>("/sessions/repair", { method: "POST", body: JSON.stringify({}) });
      const n = result.turns + result.children + result.queued;
      notifyStatus(n ? copy.repaired(n) : copy.repairedNone, { id: "repair-conversations", tone: "ok" });
    } catch (error) {
      notifyError(error, copy.repairFailed, { id: "repair-conversations" });
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingsField
      id="repair-conversations"
      settingId="repair-conversations"
      data-test-class="settings-field"
      label={copy.repairTitle}
      description={copy.repairDescription}
      descriptionId="repair-conversations-description"
      control={(
        <Button
          aria-busy={busy || undefined}
          aria-describedby="repair-conversations-description"
          disabled={busy}
          iconStart={busy ? <Spinner size={14} /> : undefined}
          id="repair-conversations"
          type="button"
          variant="outline"
          onClick={() => void repair()}
        >
          {copy.repairAction}
        </Button>
      )}
    />
  );
}
