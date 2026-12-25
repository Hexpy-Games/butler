import { useId, useState, type DragEvent } from "react";
import { Input } from "@/butler-ds";
import { useCanonInlineUploads } from "./CanonInlineDraft.tsx";
import { appCopy } from "@/app/copy.ts";
import { uploadCanonFile } from "@/app/canonApi.ts";
import { apiErrorCode } from "@/app/api.ts";
import { notifyError } from "@/app/notifications.ts";

/** The upload control and drop target of both epic forms; a finished upload's reference goes to `insert`. */
export function useEpicAttachments(projectId: string, disabled: boolean, insert: (markdown: string) => void) {
  const pickerId = useId();
  const [{ pendingFile, files }, setUpload] = useCanonInlineUploads();
  const uploading = Boolean(pendingFile);
  const upload = async (file?: File) => {
    if (!file) return;
    if (file.size > 10 * 1024 * 1024) { notifyError(null, appCopy.canon.fileTooLarge); return; }
    setUpload(current => ({ ...current, pendingFile: file }));
    try {
      const attached = await uploadCanonFile(projectId, file);
      setUpload(current => ({ ...current, files: [...current.files, attached] }));
      const name = attached.safe_name.replace(/[\\\[\]]/gu, "\\$&").replace(/[\r\n]/gu, " ");
      const reference = `${attached.kind === "image" ? "!" : ""}[${name}](attachment:${attached.file_id})`;
      insert(reference);
    } catch (error) {
      const code = apiErrorCode(error);
      const copy = code === "file_too_large" ? appCopy.canon.fileTooLarge
        : code === "too_many_attachments" ? appCopy.canon.tooManyAttachments : undefined;
      notifyError(copy ? null : error, copy ?? appCopy.interfaceFeedback.uploadFailed);
    }
    finally { setUpload(current => ({ ...current, pendingFile: null })); }
  };
  const [dropActive, setDropActive] = useState(false);
  const fileDrag = (event: DragEvent<HTMLElement>) => !disabled && !uploading && event.dataTransfer.types.includes("Files");
  // Props for the description field: a dropped file takes the button's upload path, at the editor's caret.
  const drop = {
    dropActive, "data-file-drop": true,
    onDragEnter: (event: DragEvent<HTMLElement>) => { if (fileDrag(event)) { event.preventDefault(); setDropActive(true); } },
    onDragOver: (event: DragEvent<HTMLElement>) => { if (fileDrag(event)) { event.preventDefault(); event.dataTransfer.dropEffect = "copy"; } },
    onDragLeave: () => setDropActive(false),
    onDrop: (event: DragEvent<HTMLElement>) => {
      if (!fileDrag(event)) return;
      event.preventDefault();
      setDropActive(false);
      const dropped = Array.from(event.dataTransfer.files);
      void (async () => { for (const file of dropped) await upload(file); })();
    },
  };
  const picker = <Input type="file" hidden aria-label={appCopy.canon.attachFile} id={pickerId} disabled={disabled || uploading}
    onChange={event => { void upload(event.target.files?.[0]); event.target.value = ""; }} />;
  const pick = () => { const input = document.getElementById(pickerId); if (input instanceof HTMLInputElement) input.click(); };
  return { picker, pick, drop, uploading, pendingFile, files };
}
