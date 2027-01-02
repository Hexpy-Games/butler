import { listConnectors } from "@/components/settings/connections/connectionsApi.ts";
import { api } from "./api.ts";
import type { NewChatBriefingView } from "./types.ts";

/** What a new chat opens with. `mailConnected` is null when it wasn't read. */
export interface NewChat {
  briefing: NewChatBriefingView | null;
  mailConnected: boolean | null;
}

export async function readMailConnected(): Promise<boolean> {
  const { connectors } = await listConnectors();
  return connectors.some((entry) => entry.plugin === "mail" && entry.connector === "mail"
    && entry.accounts.some((account) => account.enabled));
}

/** The general new chat's briefing with the mail state, or a project's briefing. A failed read is logged. */
export async function readNewChat(projectId?: string): Promise<NewChat> {
  const query = projectId ? `?${new URLSearchParams({ project_id: projectId })}` : "";
  const mail = projectId ? Promise.resolve(null) : readMailConnected().catch(() => null);
  try {
    const briefing = await api<NewChatBriefingView>(`/new-chat-briefing${query}`);
    return { briefing, mailConnected: await mail };
  } catch (error) {
    // The fallback cards keep the view usable; the failed request still reaches the App log.
    const { code, status } = (error ?? {}) as { code?: unknown; status?: unknown };
    window.butlerApp?.log?.({
      level: "ERROR",
      category: "app.ui",
      event: "ui.error",
      attrs: {
        request: "new-chat-briefing",
        ...(typeof code === "string" ? { code } : {}),
        ...(typeof status === "number" ? { status } : {}),
      },
    });
    throw error;
  }
}
