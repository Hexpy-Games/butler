import { useEffect, useState } from "react";
import { api } from "@/app/api";
import { appCopy } from "@/app/copy";
import { useLibraryVersion } from "@/app/libraryEvents";
import { listPublishedPages } from "@/app/publishing";
import { CircleAlert, Link, Lock } from "@/butler-ds";
import type { LibraryItem } from "../browser/libraryStore";
import { closeLibraryDialogs, useLibraryDialogs, type ShareTarget } from "./libraryDialogs";
import { publishable, usePublishingAvailable } from "./publishing";

/** The open file's library item. */
function useViewerLibraryItem(id?: string): LibraryItem | undefined {
  const version = useLibraryVersion((state) => state.version);
  const [item, setItem] = useState<LibraryItem>();
  useEffect(() => {
    if (!id) return;
    let active = true;
    void api<LibraryItem>(`/library/${encodeURIComponent(id)}`).then(
      (next) => { if (active) setItem(next); }, () => { if (active) setItem(undefined); });
    return () => { active = false; };
  }, [id, version]);
  return item?.id === id ? item : undefined;
}

/** Whether the item's shared page was taken down; only the page list knows. */
function useTakenDown(item?: LibraryItem) {
  const page = item?.published?.page_id;
  const [takenDown, setTakenDown] = useState<string>();
  useEffect(() => {
    if (!page) return;
    let active = true;
    void listPublishedPages().then(({ pages }) => {
      if (active) setTakenDown(pages.some((entry) => entry.id === page && entry.status === "taken_down") ? page : undefined);
    }, () => undefined);
    return () => { active = false; };
  }, [page]);
  return page !== undefined && takenDown === page;
}

/** The open file's 공유 button; undefined when the file cannot be shared. */
export function useViewerSharing(id?: string, options?: Omit<ShareTarget, "item" | "anchor">, sha256?: string) {
  const item = useViewerLibraryItem(id);
  const takenDown = useTakenDown(item);
  const available = usePublishingAvailable();
  const expanded = useLibraryDialogs((state) => state.publish !== undefined && state.publish.item.id === id);
  if (!item || !available || !(publishable(item) || (item.kind === "doc" && options?.html))) return undefined;
  const older = options?.older || (sha256 !== undefined && item.file !== undefined && item.file.sha256 !== sha256);
  const copy = appCopy.publishing;
  const access = item.published ? item.published.access ?? "link" : "owner";
  const open = access === "link";
  const status = takenDown ? copy.takenDown : open ? copy.shareWithLink : copy.shareOnlyMe;
  return {
    label: copy.shareTitle,
    ariaLabel: copy.shareState(status),
    tooltip: copy.shareState(status),
    icon: takenDown ? <CircleAlert size="sm" /> : open ? <Link size="sm" /> : <Lock size="sm" />,
    expanded,
    run: (anchor?: HTMLElement) => {
      if (expanded) closeLibraryDialogs();
      else if (anchor) useLibraryDialogs.setState({ publish: { ...options, older, item, anchor } });
    },
  };
}

export type ViewerSharing = ReturnType<typeof useViewerSharing>;
