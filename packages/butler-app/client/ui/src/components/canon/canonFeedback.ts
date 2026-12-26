import { apiErrorCode } from "@/app/api.ts";
import { useCanonOnlineStore } from "@/app/canonOnline.ts";
import { appCopy } from "@/app/copy.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
/** Writes never retry. Conflicts reload both board and selected detail. */
export async function canonWriteFailure(error: unknown, refresh: () => Promise<void>): Promise<void> {
  const code = apiErrorCode(error);
  if (code === "too_many_attachments" || code === "file_too_large") {
    notifyError(null, code === "too_many_attachments" ? appCopy.canon.tooManyAttachments : appCopy.canon.fileTooLarge);
  } else if (code === "conflict" || code === "running") {
    notifyStatus(code === "conflict" ? appCopy.canon.conflict : appCopy.canon.running, { tone: "error" });
    await refresh();
  } else if (code === "permission" || code === "canon_online_detached") {
    notifyStatus(code === "permission" ? appCopy.canon.online.lockedViewer : appCopy.canon.online.lockedDetached, { tone: "error" });
    await useCanonOnlineStore.getState().refresh();
    if (code === "canon_online_detached") await refresh();
  } else if (code === "git_ref_not_found" || code === "git_unavailable") {
    notifyStatus(code === "git_ref_not_found" ? appCopy.canon.git.notFound : appCopy.canon.git.unavailable, { tone: "error" });
  } else if (code === "git_hosting_off" || code === "git_hosting_unavailable") {
    notifyStatus(code === "git_hosting_off" ? appCopy.canon.git.off : appCopy.canon.git.problemDetails.unavailable, { tone: "error" });
  } else if (code === "butler_account_signed_out") {
    notifyStatus(appCopy.canon.online.signInNeeded, { tone: "error" });
  } else {
    notifyError(error, appCopy.interfaceFeedback.requestFailed);
    // A lost write may still have been applied on the server: show the truth (never retried).
    if (code === "cloud_unavailable") await refresh();
  }
}
