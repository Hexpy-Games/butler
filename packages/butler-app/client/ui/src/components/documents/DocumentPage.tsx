import { relativeAge } from "@/app/utils";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { DocumentEditor, DocumentEditorHeader, Button, ButtonContainer, VersionHistory, Typo, Stack, type DocumentEditorHeaderProps } from "@/butler-ds";
import { appCopy, useAppLocale } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { subscribeDocumentUpdates } from "@/app/documentEvents";
import { useHeaderSize } from "../file-viewer/FileViewerFrame";
import { DocumentSession } from "./DocumentSession";
import { DocumentBody } from "./DocumentBody";
import { DocumentReadView } from "./DocumentReadView";
import { useDocumentActions } from "./DocumentActions";
import { readDocument, revisions, type DocumentRevision, type EditableDocument } from "./documentApi";
export type DocumentFrame = (header: ReactNode, body: ReactNode) => ReactNode;
/** A document's page: one title row (the host's `leading` before the title, its `trailing` after the actions) and the body; the host's `frame` places the two (a fixed row over a scrolling body). */
export function DocumentPage({ id, leading, trailing, frame = (header, body) => <Stack gap="lg">{header}{body}</Stack> }: { id: string; leading?: ReactNode; trailing?: ReactNode; frame?: DocumentFrame }) {
  useAppLocale();
  const session = useMemo(() => new DocumentSession(id), [id]);
  const state = useSyncExternalStore(session.subscribe, session.snapshot);
  const [preview, setPreview] = useState<EditableDocument>();
  const previewRequest = useRef(0);
  const [history, setHistory] = useState<DocumentRevision[]>([]), [historyOpen, setHistoryOpen] = useState(false);
  const running = useButlerStore(store => {
    const chat = state.head?.chat_id;
    const view = chat ? (store.sessionViews[chat] ?? (store.sessionView?.session_id === chat ? store.sessionView : undefined)) : undefined;
    return Boolean(view?.active_turn && !["delivered", "failed", "cancelled"].includes(view.active_turn.state));
  });
  useEffect(() => { void session.load(); const unsubscribe = subscribeDocumentUpdates(event => { void session.remote(event); });
    return () => { unsubscribe(); void session.close(); }; }, [session]);
  useEffect(() => session.setRunning(running), [session, running]);
  useEffect(() => {
    if (!historyOpen || state.deleted) return;
    let active = true;
    void session.flush().then(() => session.read(() => revisions(id))).then(rows => { if (active && rows) setHistory(rows); });
    return () => { active = false; };
  }, [historyOpen, id, session, state.head?.rev, state.deleted]);
  const actionProps = useDocumentActions({ id, older: Boolean(preview), chatId: state.head?.chat_id, historyOpen, setHistoryOpen,
    prepare: async (latest) => {
      await session.flush();
      return !latest && preview ? preview : { ...session.state.head!, body: session.state.body };
    } });
  const copy = appCopy.documents, doc = state.head;
  if (!doc) return frame(<DocumentHeader title="" leading={leading} controls={trailing} />, <DocumentEditor title={null} data-test-class="editable-document"><Typo.Caption>{state.deleted ? appCopy.documents.deletedNotice : state.failed ? appCopy.library.failed : appCopy.artifacts.loading}</Typo.Caption></DocumentEditor>);
  const select = (rev: number) => {
    const request = ++previewRequest.current;
    if (rev === session.state.head?.rev) { setPreview(undefined); return; }
    void session.read(() => readDocument(id, rev)).then(doc => { if (doc && request === previewRequest.current) setPreview(doc); });
  };
  const restore = async () => { if (!preview) return; await session.restore(preview.rev); setPreview(undefined); setHistoryOpen(false); };
  return actionProps.wrap(frame(<DocumentHeader title={doc.title} leading={leading} note={state.deleted ? copy.deleted : state.editing ? copy.editing : state.saved ? copy.saved : undefined}
    {...actionProps.layout} share={actionProps.share} controls={trailing} />, <DocumentEditor title={null} data-test-class="editable-document">
    {actionProps.portal}
    <Stack gap="md">
      {preview || state.deleted ? <DocumentReadView doc={preview ?? { ...doc, body: state.body }} /> : <DocumentBody key={id} doc={doc} body={state.body} loadId={state.loadId} changed={state.changed} editing={state.editing} flush={session.flush} registerDraft={session.registerDraft} onDirty={session.draftChanged} onBlur={session.flush} />}
    </Stack>
  </DocumentEditor>), <VersionHistory label={copy.versions} currentLabel={copy.current} selectedId={String(preview?.rev ?? doc.rev)}
        entries={history.map(row => ({ id: String(row.rev), author: row.author, authorLabel: row.author === "butler" ? copy.butler : copy.me, time: relativeAge(row.updated_at), dateTime: row.updated_at }))}
        onSelect={rev => select(Number(rev))} action={preview ? <Button size="sm" onClick={() => { void restore(); }}>{copy.restore}</Button> : undefined} />);
}

function DocumentHeader({ title, leading, share, controls, ...props }: Omit<DocumentEditorHeaderProps, "title"> & { title: string; leading?: ReactNode; share?: (compact: boolean) => ReactNode }) {
  const [node, ref] = useState<HTMLDivElement | null>(null);
  const compact = useHeaderSize(node) === "compact";
  const heading = <Typo.PanelTitle as="h2" truncate>{title}</Typo.PanelTitle>;
  return <div ref={ref}><DocumentEditorHeader title={leading ? <Stack align="row" cross="center" gap="md" wrap={false}>{leading}<Stack gap="none" grow basis="0" minWidth="0">{heading}</Stack></Stack> : heading}
    {...props} controls={share ? <ButtonContainer size={compact ? "icon-sm" : "sm"} wrap={false}>{share(compact)}{controls}</ButtonContainer> : controls}
    data-test-class="document-title-row" /></div>;
}
