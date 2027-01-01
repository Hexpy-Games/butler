import { appCopy } from "@/app/copy";
import type { SessionSummary } from "@/app/types";

/** The other computer a conversation runs on; nothing for one on this computer. */
export const sessionComputer = (session: SessionSummary | undefined): string | undefined =>
  session?.computer_name ?? (session?.computer_id ? appCopy.computers.removedComputer : undefined);
