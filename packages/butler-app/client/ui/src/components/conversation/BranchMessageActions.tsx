import { useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { Dialog, DialogContent, FolderPlus, IconButton, MessageSquarePlus } from "@/butler-ds";
import { SessionBranchForm } from "./SessionBranchForm";

type BranchSource = {
  sessionId: string; messageId: string; projectId?: string | null;
};
type BranchMode = "topic" | "project";

export function BranchMessageActions(source: BranchSource) {
  useAppLocale();
  const [mode, setMode] = useState<BranchMode | null>(null);
  return <>
    <IconButton label={appCopy.interfaceStatus.branchChat} onClick={() => setMode("topic")}>
      <MessageSquarePlus size="sm" />
    </IconButton>
    <IconButton label={appCopy.interfaceStatus.branchProject} onClick={() => setMode("project")}>
      <FolderPlus size="sm" />
    </IconButton>
    <BranchDialog {...source} mode={mode} onClose={() => setMode(null)} />
  </>;
}

export function BranchDialog({ sessionId, messageId, projectId = null, mode, onClose }: BranchSource & {
  mode: BranchMode | null;
  onClose: () => void;
}) {
  useAppLocale();
  const [pending, setPending] = useState(false);
  return (
    <Dialog open={mode !== null} onOpenChange={open => { if (!open && !pending) onClose(); }}>
      <DialogContent closeLabel={appCopy.common.close}>
        {mode && <SessionBranchForm key={mode} sourceSessionId={sessionId} sourceMessageId={messageId}
          project={mode === "project"} topicProjectId={projectId}
          onPendingChange={setPending} onClose={onClose} />}
      </DialogContent>
    </Dialog>
  );
}
