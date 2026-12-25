import { useEffect, useState } from "react";
import { api } from "@/app/api.ts";
import { useLibraryVersion } from "@/app/libraryEvents.ts";
import type { ProjectDashboardDocument } from "@/app/types.ts";
import type { LibraryItem } from "@/components/browser/libraryStore.ts";
import type { DashboardArtifactPage } from "../../../../../butler-protocol/src/app-contracts.ts";

export type ProjectMaterial = ProjectDashboardDocument & { library?: LibraryItem & { sessionTitle?: string } };
export interface MaterialGroup { rows: ProjectMaterial[]; more: boolean }
export interface ProjectMaterials { pinned: ProjectMaterial[]; results: MaterialGroup; attached: MaterialGroup; incomplete: boolean }

type DrawerItem = NonNullable<ProjectMaterial["library"]>;
type Attachment = DashboardArtifactPage["items"][number];
interface Wanted { results: number; attached: number }

async function collect<T>(
  wanted: number,
  readPage: (limit: number, cursor?: string) => Promise<{ items: T[]; cursor?: string | null }>,
  keep: (item: T) => boolean,
) {
  const rows: T[] = [];
  let cursor: string | undefined;
  do {
    const page = await readPage(Math.min(wanted, 60), cursor);
    rows.push(...page.items.filter(keep));
    cursor = page.cursor ?? undefined;
  } while (cursor && rows.length < wanted);
  return { rows: rows.slice(0, wanted), more: rows.length > wanted || Boolean(cursor) };
}

function pageQuery(params: Record<string, string>, limit: number, cursor?: string) {
  return new URLSearchParams({ ...params, limit: String(limit), ...(cursor ? { cursor } : {}) });
}

function drawerMaterial(projectId: string, item: DrawerItem): ProjectMaterial {
  return { id: item.id, project_id: projectId, revision: item.previewKey, kind: "report", document_type: "library",
    title: item.title, markdown: "", safe_path_label: item.file?.safe_name ?? "", updated_at: item.updatedAt ?? item.capturedAt, library: item };
}

function attachedMaterial(projectId: string, item: Attachment): ProjectMaterial {
  return { id: item.id, project_id: projectId, revision: item.revision, kind: "report", document_type: "artifact",
    title: item.title, markdown: "", safe_path_label: item.title, updated_at: item.created_at, artifact: item };
}

async function readMaterials(projectId: string, wanted: Wanted): Promise<ProjectMaterials> {
  const base = `/projects/${encodeURIComponent(projectId)}/dashboard`;
  const { documents: pinned, status } = await api<{ documents: ProjectMaterial[]; status: string }>(`${base}/materials?pinned=true`);
  const pinnedItems = new Set(pinned.filter((document) => document.document_type === "library").map((document) => document.id));
  const pinnedArtifacts = pinned.filter((document) => document.document_type === "artifact");
  const pinnedArtifactIds = new Set(pinnedArtifacts.map((document) => document.id));
  const pinnedFileIds = new Set(pinnedArtifacts.flatMap((document) => document.artifact?.file_id ?? []));
  const [results, attached] = await Promise.all([
    collect<DrawerItem>(wanted.results, async (limit, cursor) => {
      const query = pageQuery({ kinds: "doc,document,output", project: projectId }, limit, cursor);
      const page = await api<{ items: DrawerItem[]; next_cursor?: string | null }>(`/library?${query}`);
      return { items: page.items, cursor: page.next_cursor };
    }, (item) => !pinnedItems.has(item.id)
      && ![item.file, ...(item.revisions ?? []).map((revision) => revision.file)].some((file) => file && pinnedFileIds.has(file.file_id))),
    collect<Attachment>(wanted.attached, async (limit, cursor) => {
      const page = await api<DashboardArtifactPage>(`${base}/artifacts?${pageQuery({ from: "user" }, limit, cursor)}`);
      return { items: page.items, cursor: page.nextCursor };
    }, (file) => !pinnedArtifactIds.has(file.id)),
  ]);
  return {
    pinned,
    incomplete: status !== "ready",
    results: { rows: results.rows.map((item) => drawerMaterial(projectId, item)), more: results.more },
    attached: { rows: attached.rows.map((item) => attachedMaterial(projectId, item)), more: attached.more },
  };
}

export function useProjectMaterials(projectId: string, wanted: Wanted, revision: string) {
  const version = useLibraryVersion((state) => state.version);
  const [materials, setMaterials] = useState<ProjectMaterials>();
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let cancelled = false;
    setFailed(false);
    readMaterials(projectId, wanted).then(
      (next) => { if (!cancelled) setMaterials(next); },
      () => { if (!cancelled) setFailed(true); },
    );
    return () => { cancelled = true; };
  }, [projectId, wanted.results, wanted.attached, revision, version, attempt]);
  return { materials, failed, retry: () => setAttempt((value) => value + 1) };
}
