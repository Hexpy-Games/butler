import { api } from "@/app/api.ts";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { notifyError } from "@/app/notifications.ts";
import { rememberDashboardLoadedCount, useProjectDashboardState } from "@/app/projectDashboardState.ts";
import { fileExtensionLabel, projectDocumentBadgeLabel } from "@/app/projectDocuments.ts";
import { useButlerStore } from "@/app/store.ts";
import type { ProjectDashboardDocument, SessionSummary } from "@/app/types.ts";
import { openLibraryItem } from "@/components/browser/LibraryItemCard.tsx";
import { useProjectMaterials, type ProjectMaterial, type ProjectMaterials } from "@/hooks/useProjectMaterials.ts";
import { Box, Button, ButtonContainer, ChevronRight, EmptyLine, FileText, Folder, Globe2, IconButton, ImageIcon, MessageSquarePlus, NavRow, Notice, Paperclip, Pin, Play, Section, Stack, Typo } from "@/butler-ds";

type Preferences = { revision: number; pinnedSourceRefs: Array<{ kind: string; id: string; revision: string }> };
type CountKey = "pinned" | "results" | "attached";
interface RowActions {
  open: (row: ProjectMaterial) => void;
  reference?: (row: ProjectMaterial) => void;
  pin?: { pinned: (row: ProjectMaterial) => boolean; toggle: (row: ProjectMaterial) => void };
}

const LIBRARY_ICON = { document: <FileText />, image: <ImageIcon />, video: <Play />, page: <Globe2 />, other: <Paperclip /> };

function materialIcon(row: ProjectMaterial) {
  if (row.library) return LIBRARY_ICON[row.library.type ?? "document"];
  if (row.document_type !== "artifact") return <FileText />;
  return row.artifact?.kind === "image" ? <ImageIcon /> : <Paperclip />;
}

function materialType(row: ProjectMaterial) {
  if (row.document_type !== "library" && row.document_type !== "artifact") return projectDocumentBadgeLabel(row);
  if (row.library?.kind === "output") return appCopy.library.types.page;
  const extension = fileExtensionLabel(row.safe_path_label);
  if (!extension) return appCopy.library.types[row.library?.type ?? "document"];
  return row.title.toUpperCase().endsWith(`.${extension}`) ? undefined : extension;
}

function materialMeta(row: ProjectMaterial, locale: string) {
  return [materialType(row), row.library?.sessionTitle ?? row.artifact?.session_title,
    row.updated_at && new Date(row.updated_at).toLocaleDateString(locale)].filter(Boolean).join(" · ");
}

function MaterialRows({ rows, actions }: { rows: ProjectMaterial[]; actions: RowActions }) {
  const locale = useAppLocale();
  return <Box border="hairline" radius="control" padding="xs"><Stack gap="xs">{rows.map((row) => <NavRow key={`${row.document_type}:${row.id}`} multiline icon={materialIcon(row)}
    label={<Typo.Text lineClamp={2} wrap="anywhere">{row.unavailable ? appCopy.projectSignpost.missingSource : row.title}</Typo.Text>}
    meta={<Typo.Caption tone="secondary">{materialMeta(row, locale)}</Typo.Caption>}
    disabled={row.unavailable} onClick={() => actions.open(row)} actions={<ButtonContainer size="sm">
      {actions.reference && !row.unavailable && <IconButton label={appCopy.projectSignpost.addToComposer}
        onClick={(event) => { event.stopPropagation(); actions.reference?.(row); }}><MessageSquarePlus /></IconButton>}
      {actions.pin && <IconButton label={actions.pin.pinned(row) ? appCopy.projectSignpost.unpin : appCopy.projectSignpost.pin}
        onClick={(event) => { event.stopPropagation(); actions.pin?.toggle(row); }}><Pin /></IconButton>}
      {!row.unavailable && <ChevronRight />}
    </ButtonContainer>} />)}</Stack></Box>;
}

function pinActions(projectId: string, preferences: Preferences, onUpdated?: () => void): NonNullable<RowActions["pin"]> {
  const kindOf = (row: ProjectMaterial) => row.document_type ?? row.kind;
  const pinned = (row: ProjectMaterial) => preferences.pinnedSourceRefs.some((ref) => ref.id === row.id && ref.kind === kindOf(row));
  const toggle = async (row: ProjectMaterial) => {
    if (!row.revision) return;
    const ref = { kind: kindOf(row), id: row.id, revision: row.revision };
    const pins = pinned(row) ? preferences.pinnedSourceRefs.filter((pin) => pin.id !== ref.id || pin.kind !== ref.kind)
      : [...preferences.pinnedSourceRefs, ref];
    try {
      await api(`/projects/${encodeURIComponent(projectId)}/dashboard/preferences`, {
        method: "PATCH", body: JSON.stringify({ expectedRevision: preferences.revision, pinnedSourceRefs: pins }),
      });
      onUpdated?.();
    } catch (error) { notifyError(error, appCopy.feedback.dashboardRetry); }
  };
  return { pinned, toggle: (row) => void toggle(row) };
}

async function openMaterial(row: ProjectMaterial, sessions: SessionSummary[], onSelect: (document: ProjectDashboardDocument) => void) {
  const item = row.library;
  if (!item || item.file) { onSelect(row); return; }
  if (item.kind === "output") {
    const store = useButlerStore.getState();
    if (item.session && sessions.some((session) => session.id === item.session)) await store.openSession(item.session);
    else await store.setView({ kind: "library", section: "artifact" });
  }
  await openLibraryItem(item);
}

/** The overview is one list: the pins, then everything else newest first. */
function materialGroups(materials: ProjectMaterials, counts: Record<CountKey, number>, limit?: number) {
  const { pinned, results, attached } = materials;
  if (limit !== undefined) {
    const rows = [...pinned, ...[...results.rows, ...attached.rows].sort((a, b) => b.updated_at.localeCompare(a.updated_at))];
    return [{ key: "results" as CountKey, title: "", rows: rows.slice(0, limit), more: rows.length > limit || results.more || attached.more }];
  }
  return [
    { key: "pinned" as CountKey, title: appCopy.projectSignpost.pinned, rows: pinned.slice(0, counts.pinned), more: pinned.length > counts.pinned },
    { key: "results" as CountKey, title: appCopy.library.kinds.artifact, ...results },
    { key: "attached" as CountKey, title: appCopy.sessionInfo.attachments, ...attached },
  ];
}

export function ProjectMaterialsPanel({ projectId, sessions, revision, preferences, onUpdated, onSelect, onReference, limit, onShowAll }: {
  projectId: string; sessions: SessionSummary[]; revision: string; preferences?: Preferences; onUpdated?: () => void;
  onSelect: (document: ProjectDashboardDocument) => void; onReference: (document: ProjectDashboardDocument) => void;
  limit?: number; onShowAll?: () => void;
}) {
  useAppLocale();
  const loaded = useProjectDashboardState((state) => state.projects[projectId]?.loadedCounts);
  const counts = { pinned: loaded?.pinned ?? 8, results: limit ?? loaded?.results ?? 8, attached: limit ?? loaded?.attached ?? 8 };
  const { materials, failed, retry } = useProjectMaterials(projectId, counts, revision);
  const actions: RowActions = {
    open: (row) => void openMaterial(row, sessions, onSelect),
    reference: onShowAll ? undefined : onReference,
    pin: onShowAll || !preferences ? undefined : pinActions(projectId, preferences, onUpdated),
  };
  const groups = materials && materialGroups(materials, counts, onShowAll ? limit : undefined);
  return <Stack gap="xl">
    {(failed || materials?.incomplete) && <Notice tone="error" message={appCopy.feedback.dashboardRetry} action={<Button variant="outline"
      onClick={retry}>{appCopy.feedback.retry}</Button>} />}
    {!groups && !failed && <Typo.Body role="status">{appCopy.feedback.dashboardLoading}</Typo.Body>}
    {groups?.filter((group) => group.rows.length > 0).map((group) => <Section key={group.key} title={group.title || undefined}>
      <Stack gap="md">
        <MaterialRows rows={group.rows} actions={actions} />
        {group.more && <Button variant="borderless" onClick={onShowAll
          ?? (() => rememberDashboardLoadedCount(projectId, group.key, counts[group.key] + 8))}>{appCopy.projectSignpost.loadMore}</Button>}
      </Stack>
    </Section>)}
    {!materials?.incomplete && groups?.every((group) => group.rows.length === 0) && <EmptyLine icon={<Folder size="md" />} message={appCopy.projectSignpost.noMaterials} />}
  </Stack>;
}
