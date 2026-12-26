import { useEffect, useRef, useState } from "react";
import type { CanonPlan, EpicDraft } from "@/app/canonApi.ts";
import { appCopy } from "@/app/copy.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import { formFromDraft, isBlank, sameForm, type EpicForm } from "./epicDraftForm.ts";
import { useDraftStore } from "./useDraftStore.ts";

const AUTOSAVE_MS = 800;
const notSaved = () => notifyError(null, appCopy.canon.drafts.notSaved);

/** The new task's form and the drafts it is saved in. */
export function useEpicDrafts(projectId: string, plans: CanonPlan[], initial: EpicForm, busy: boolean) {
  const [form, setForm] = useState(initial);
  const [formKey, setFormKey] = useState(0);
  const [switching, setSwitching] = useState(false);
  const current = useRef(initial);
  /** The description typed since the form last read it, and whether it is blank. */
  const typed = useRef<(() => string) | null>(null);
  const [typing, setTyping] = useState<{ blank: boolean } | null>(null);
  const store = useDraftStore(projectId, () => latest());
  const { stored, dirty, done, question, save, settled } = store;
  const apply = (next: EpicForm) => { current.current = next; setForm(next); };
  const change = (patch: Partial<EpicForm>) => {
    // A tag made in this dialog is one a draft can name.
    const added = patch.tags;
    if (added) store.tags.current = [...store.tags.current.filter(tag => !added.some(item => item.id === tag.id)), ...added];
    const next = { ...current.current, ...patch };
    if (sameForm(current.current, next)) return;
    dirty.current = true;
    apply(next);
  };
  const edit = (read: () => string, blank: boolean) => { typed.current = read; setTyping({ blank }); };
  /** The form with everything typed so far. */
  const latest = (): EpicForm => {
    const read = typed.current;
    if (read) { typed.current = null; setTyping(null); change({ description: read() }); }
    return current.current;
  };
  const blank = !form.title.trim() && (typing ? typing.blank : !form.description.trim());
  useEffect(() => {
    if (busy || question || (!typed.current && !dirty.current)) return;
    const timer = window.setTimeout(() => { if (!isBlank(latest()) && dirty.current) void save(false); }, AUTOSAVE_MS);
    return () => window.clearTimeout(timer);
  }, [form, typing, busy, question]);
  // Closed from outside (the page changed): keep what was typed.
  useEffect(() => () => { if (!done.current && !isBlank(latest()) && dirty.current) void save(false); }, []);

  const leave = (onClose: () => void) => { done.current = true; onClose(); };
  const close = async (onClose: () => void) => {
    await settled();
    if (isBlank(latest())) await store.discard();
    // Text typed while a save ran is saved too.
    else while (!isBlank(latest()) && dirty.current) {
      if (!await save(false)) { notSaved(); return; }
    }
    leave(onClose);
  };
  const keep = async (onClose: () => void) => {
    // Text typed while a save ran is kept too.
    do { if (!await save(true)) { notSaved(); return; } } while (!isBlank(latest()) && dirty.current);
    notifyStatus(appCopy.canon.drafts.kept);
    leave(onClose);
  };
  const load = (draft: EpicDraft) => {
    apply(formFromDraft(draft, plans, store.tags.current));
    store.adopt(draft);
    setFormKey(key => key + 1);
  };
  const select = async (draft: EpicDraft) => {
    setSwitching(true);
    try {
      await settled();
      if (draft.id === stored.current?.id) return;
      while (!isBlank(latest()) && (dirty.current || !stored.current?.kept)) if (!await save(true)) return;
      load(draft);
    } finally { setSwitching(false); }
  };
  const resume = () => { if (question) load(question); store.setQuestion(null); };
  const startNew = () => { if (question) store.keepAsIs(question); store.setQuestion(null); };
  const finish = () => { done.current = true; return store.discard(); };

  const { loaded, drafts, savedAt, failed, files, remove, refreshFiles } = store;
  return { form, formKey, loaded, switching, drafts, question, savedAt, failed, files, change, close, keep, select, resume, startNew, remove,
    settled, finish, refreshFiles, blank, edit, latest };
}
