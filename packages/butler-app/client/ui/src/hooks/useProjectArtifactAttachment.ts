import { useRef } from "react";
import { api } from "@/app/api.ts";
import { appCopy } from "@/app/copy.ts";
import { notifyError } from "@/app/notifications.ts";
import { useComposerStore } from "@/components/conversation/composerStore.ts";
import type { MessageFileRef, ProjectDashboardDocument } from "@/app/types.ts";

function useProjectArtifactAttachment(projectId: string | undefined) {
  const copying = useRef(false);
  return async (source: { kind?: "artifact" | "library"; id: string; revision: string }) => {
    if (!projectId || copying.current) return;
    copying.current = true;
    const draft = useComposerStore.getState().draftSessionId;
    try {
      const { file } = await api<{ file: MessageFileRef }>(`/projects/${encodeURIComponent(projectId)}/dashboard/attachment`, {
        method: "POST", body: JSON.stringify(source),
      });
      const composer = useComposerStore.getState();
      if (composer.draftSessionId !== draft || draft !== `dashboard:${projectId}`) return;
      composer.setAttachments((current) => [...current, { id: file.file_id, file, kind: file.kind ?? "generic" }]);
      if (!composer.text.trim()) composer.setText(appCopy.projectSignpost.sourceQuestion);
    } catch (error) { notifyError(error, appCopy.feedback.dashboardRetry); }
    finally { copying.current = false; }
  };
}

/** Adds a project source to the dashboard composer: a file as a copy, anything else as a reference. */
export function useProjectDocumentReference(projectId: string | undefined) {
  const attachArtifact = useProjectArtifactAttachment(projectId);
  return (document: ProjectDashboardDocument) => {
    if (!projectId) return;
    const kind = document.document_type;
    if ((kind === "artifact" || kind === "library") && document.revision) {
      void attachArtifact({ kind, id: document.id, revision: document.revision });
      return;
    }
    const composer = useComposerStore.getState();
    if (!composer.text.trim()) composer.setText(appCopy.projectSignpost.sourceQuestion);
    void composer.addProjectDocument(document);
  };
}
