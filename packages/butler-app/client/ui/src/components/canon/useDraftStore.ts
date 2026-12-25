import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { deleteCanonDraft, getCanonDrafts, getCanonTags, saveCanonDraft, type CanonAttachment, type EpicDraft, type EpicTag } from "@/app/canonApi.ts";
import { appCopy } from "@/app/copy.ts";
import { rememberSignedFileUrls } from "@/app/messageFileUrls.ts";
import { notifyError } from "@/app/notifications.ts";
import { draftBody, isBlank, mergeFiles, type EpicForm } from "./epicDraftForm.ts";

const requestFailed = (error: unknown) => notifyError(error, appCopy.interfaceFeedback.requestFailed);

/** The project's drafts, their files and the tags their ids name. */
function useDraftList(projectId: string) {
  const [loaded, setLoaded] = useState(false);
  const [drafts, setDrafts] = useState<EpicDraft[]>([]);
  const [files, setFiles] = useState<CanonAttachment[]>([]);
  const [question, setQuestion] = useState<EpicDraft | null>(null);
  const tags = useRef<EpicTag[]>([]);
  useEffect(() => {
    let active = true;
    Promise.all([getCanonDrafts(projectId), getCanonTags(projectId)]).then(([list, projectTags]) => {
      if (!active) return;
      tags.current = projectTags;
      setDrafts(list);
      setFiles(files => mergeFiles(files, list.flatMap(draft => draft.attachments)));
      setQuestion(list.find(draft => !draft.kept) ?? null);
      setLoaded(true);
    }, error => { if (active) { requestFailed(error); setLoaded(true); } });
    return () => { active = false; };
  }, [projectId]);
  /** The saved draft goes first; an answer under another id means the list changed elsewhere. */
  const listed = async (result: EpicDraft, sent: string | undefined) => {
    setDrafts(list => [result, ...list.filter(draft => draft.id !== result.id)]);
    setFiles(files => mergeFiles(files, result.attachments));
    if (sent && result.id !== sent) await getCanonDrafts(projectId).then(setDrafts, requestFailed);
  };
  const unlist = (id: string) => setDrafts(list => list.filter(draft => draft.id !== id));
  const refreshFiles = useCallback(async () => rememberSignedFileUrls(await getCanonDrafts(projectId)), [projectId]);
  return { loaded, drafts, files, question, setQuestion, tags, listed, unlist, refreshFiles };
}

/** Saves and deletes of one dialog's drafts; `current` holds the newest form. */
export function useDraftStore(projectId: string, current: RefObject<EpicForm>) {
  const { listed, unlist, ...list } = useDraftList(projectId);
  const [savedAt, setSavedAt] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const stored = useRef<Pick<EpicDraft, "id" | "revision" | "kept"> | null>(null);
  const dirty = useRef(false);
  const done = useRef(false);
  // One chain, so saves and deletes never overlap.
  const chain = useRef<Promise<unknown>>(Promise.resolve());
  const queue = <T>(run: () => Promise<T>): Promise<T> => {
    const next = chain.current.then(run);
    chain.current = next.catch(() => undefined);
    return next;
  };
  const settled = () => chain.current;
  const save = (kept: boolean) => queue(async () => {
    if (done.current) return false;
    const body = draftBody(current.current);
    dirty.current = false;
    const sent = stored.current?.id;
    try {
      const result = await saveCanonDraft(projectId, { id: sent, revision: stored.current?.revision, kept, body });
      stored.current = { id: result.id, revision: result.revision, kept: result.kept };
      setSavedAt(result.updated_at);
      setFailed(false);
      await listed(result, sent);
      return true;
    } catch {
      dirty.current = true;
      setFailed(true);
      return false;
    }
  });
  const discard = () => queue(async () => {
    if (stored.current) await deleteCanonDraft(projectId, stored.current.id);
    stored.current = null;
  }).catch(requestFailed);
  const remove = (id: string) => queue(async () => {
    await deleteCanonDraft(projectId, id);
    unlist(id);
    if (stored.current?.id !== id) return;
    stored.current = null;
    setSavedAt(null);
    // The text on screen is now the only copy.
    dirty.current = !isBlank(current.current);
  }).catch(requestFailed);
  /** Keeps a draft's own text, so it is not asked about again. */
  const keepAsIs = ({ id, revision, body }: EpicDraft) =>
    void queue(async () => listed(await saveCanonDraft(projectId, { id, revision, kept: true, body }), id)).catch(requestFailed);
  /** Makes `draft` the one the next save writes. */
  const adopt = (draft: EpicDraft) => {
    stored.current = { id: draft.id, revision: draft.revision, kept: draft.kept };
    dirty.current = false;
    setSavedAt(null);
    setFailed(false);
  };
  return { ...list, savedAt, failed, stored, dirty, done, settled, save, discard, remove, keepAsIs, adopt };
}
