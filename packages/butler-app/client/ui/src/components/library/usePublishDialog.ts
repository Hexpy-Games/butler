import { useEffect, useState } from "react";
import { apiErrorCode } from "@/app/api";
import { confirmAction } from "@/app/confirmation";
import { appCopy } from "@/app/copy";
import { libraryChanged } from "@/app/libraryEvents";
import { notifyStatus } from "@/app/notifications";
import { listPublishedPages, previewPublish, publishItem, setPublishAccess, unpublishItem, unpublishPage, type PublishedPage, type PublishedPages, type ShareAccess } from "@/app/publishing";
import { closeLibraryDialogs, type ShareTarget } from "./libraryDialogs";
import { notifyPublishingError } from "./publishing";

type Stage = "loading" | "signedOut" | "choose" | "uploading" | "published" | "updating" | "limit" | "takenDown" | "failed";

function usePublishStages(item: ShareTarget["item"]) {
  const [stage, setStage] = useState<Stage>("loading");
  const [pages, setPages] = useState<PublishedPages>();
  const [preview, setPreview] = useState<Awaited<ReturnType<typeof previewPublish>>>();
  const [busy, setBusy] = useState(false);
  const [load, setLoad] = useState(0);

  useEffect(() => {
    let active = true;
    async function open() {
      try {
        const local = await previewPublish(item.id);
        if (!active) return;
        const listed = await listPublishedPages();
        if (!active) return;
        setPreview(local);
        setPages(listed);
        const page = listed.pages.find((entry) => entry.id === item.published?.page_id);
        setStage(page?.status === "taken_down" ? "takenDown" : item.published ? "published" : "choose");
      } catch (error) {
        if (!active) return;
        if (apiErrorCode(error) === "butler_account_signed_out") setStage("signedOut");
        else { notifyPublishingError(error); setStage("failed"); }
      }
    }
    void open();
    return () => { active = false; };
  }, [item.id, item.published, load]);

  async function run(operation: () => Promise<void>, previous = stage) {
    setBusy(true);
    try { await operation(); }
    catch (error) {
      const code = apiErrorCode(error);
      if (code === "butler_account_signed_out") setStage("signedOut");
      else if (code === "page_limit") {
        setStage("limit");
        try { setPages(await listPublishedPages()); }
        catch (refreshError) {
          if (apiErrorCode(refreshError) === "butler_account_signed_out") setStage("signedOut");
          else notifyPublishingError(refreshError, pages);
        }
      } else {
        setStage(previous);
        notifyPublishingError(error, pages);
      }
    } finally { setBusy(false); }
  }

  const reload = () => { setStage("loading"); setLoad((value) => value + 1); };
  return { stage, setStage, pages, setPages, preview, setPreview, busy, run, reload };
}

export function usePublishDialog({ item, html }: ShareTarget) {
  const { stage, setStage, pages, setPages, preview, setPreview, busy, run, reload } = usePublishStages(item);
  const [published, setPublished] = useState(item.published);
  const [draft, setDraft] = useState<ShareAccess>("owner");
  const access = published ? published.access ?? "link" : draft;
  const url = published?.url ?? "";
  const [confirming, setConfirming] = useState(false);
  const copy = appCopy.publishing;

  const publish = () => {
    if (pages && stage === "choose" && pages.used >= pages.limit) { setStage("limit"); return; }
    const updating = stage === "published";
    setStage(updating ? "updating" : "uploading");
    void run(async () => {
      const result = await publishItem(item.id, { access, html: await html?.() });
      setPublished(result);
      setPreview({ signed_in: true, file_count: result.file_count, size_bytes: result.size_bytes });
      setStage("published");
      notifyStatus(updating ? copy.updated : copy.linkCreated, { tone: "ok", id: "publishing" });
      libraryChanged();
      try { setPages(await listPublishedPages()); }
      catch (error) { notifyPublishingError(error, pages); }
    });
  };

  const confirmStop = async () => {
    setConfirming(true);
    const accepted = await confirmAction(copy.stopBody, { title: copy.shareStopConfirm, confirmLabel: copy.shareStop, destructive: true });
    setConfirming(false);
    return accepted;
  };

  const confirmPublic = async () => {
    setConfirming(true);
    const body = pages?.badge ? `${copy.publicConfirmBody} ${copy.badgeNote}` : copy.publicConfirmBody;
    const accepted = await confirmAction(body, { title: copy.publicConfirm, confirmLabel: copy.publicConfirmAction });
    setConfirming(false);
    return accepted;
  };

  const setAccess = async (next: ShareAccess) => {
    if (next === access || busy || confirming) return;
    if (next === "link" && !await confirmPublic()) return;
    if (!published) {
      setDraft(next);
      return;
    }
    await run(async () => {
      const result = await setPublishAccess(item.id, next);
      setPublished(result);
      notifyStatus(result.access === "link" ? copy.shareDone : copy.madePrivate, { tone: "ok", id: "publishing" });
      libraryChanged();
    });
  };

  const stop = async () => {
    if (!await confirmStop()) return;
    await run(async () => {
      await unpublishItem(item.id);
      notifyStatus(copy.shareStopped, { tone: "ok", id: "publishing" });
      libraryChanged();
      closeLibraryDialogs();
    });
  };

  const remove = async (page: PublishedPage) => {
    if (!await confirmStop()) return;
    await run(async () => {
      await unpublishPage(page);
      if (page.item_id) libraryChanged();
      setPages(await listPublishedPages());
    });
  };

  return { stage, setStage, pages, preview, url, access, busy, confirming, publish, setAccess, stop, remove, reload };
}
