import { useEffect, useRef, useState } from "react";
import type { File } from "expo-file-system";
import { useNavigation } from "expo-router";
import { useConversation } from "@/conversation/live";
import { downloadFile } from "./fileAccess";
import { fileMime } from "./fileTypes";
import type { ResultTarget } from "./results";

type ViewerFile = { status: "loading" } | { status: "failed" } | { status: "ready"; file: File; canOpen: boolean };

export function useViewerFile(target: Extract<ResultTarget, { kind: "file" }>, autoOpen: boolean, onFile: (file: File) => void) {
  const { access } = useConversation();
  const navigation = useNavigation();
  const [state, setState] = useState<ViewerFile>({ status: "loading" });
  const onFileRef = useRef(onFile);
  onFileRef.current = onFile;
  const loading = state.status === "loading";
  const { id, name, mime, title } = target;
  const open = (file: File) => file.preview({ title, mimeType: fileMime(name, mime) });

  useEffect(() => {
    if (!access || !loading) return;
    const controller = new AbortController();
    let closed = false;
    void (async () => {
      try {
        const file = await downloadFile(access, "/message-files/" + encodeURIComponent(id), name, mime, controller.signal);
        const canOpen = await file.canPreview({ mimeType: fileMime(name, mime) }).catch(() => false);
        if (closed) return;
        onFileRef.current(file);
        setState({ status: "ready", file, canOpen });
        if (autoOpen && canOpen && navigation.isFocused()) await open(file).catch(() => {});
      } catch {
        if (!closed) setState({ status: "failed" });
      }
    })();
    return () => { closed = true; controller.abort(); };
  }, [access, loading, id, name, mime]);

  return { state, retry: () => setState({ status: "loading" }), open };
}
