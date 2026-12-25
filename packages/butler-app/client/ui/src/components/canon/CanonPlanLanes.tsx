import { useEffect, useRef, useState } from "react";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import type { EpicCard as CardData } from "@/app/canonApi.ts";
import { Box, Button, ButtonContainer, ArrowLeft, ArrowRight, Grid, IconButton, KanbanBoard, KanbanLane, Pencil, Plus, Section, Stack, Tooltip, Typo } from "@/butler-ds";
import { EpicCard } from "./EpicCard.tsx";
import { CANON_LANES, canonLaneId } from "./canonLanes.ts";
export function CanonPlanLanes({ plan, caption, selected, onSelect, onCreate, onEdit, matches, locked, bottomInset = 0, reveal }: {
  matches: (epic: CardData) => boolean;
  locked?: string;
  bottomInset?: number;
  reveal?: number;
  /** `id` is null for the backlog, which has no plan to edit. */
  plan: { id: string | null; title: string; works: CardData[] };
  caption: string; onEdit?: () => void; selected: string | null; onSelect: (id: string) => void; onCreate: (planId: string | null) => void;
}) {
  useAppLocale();
  const boardRef = useRef<HTMLElement | null>(null);
  const [edges, setEdges] = useState({ overflow: false, left: false, right: false });
  useEffect(() => {
    const board = boardRef.current;
    if (!board) return;
    // Resizes and scrolls fire often; re-render the lanes only when an edge actually changes.
    const update = () => {
      const next = { overflow: board.scrollWidth > board.clientWidth + 1,
        left: board.scrollLeft > 1, right: board.scrollLeft + board.clientWidth < board.scrollWidth - 1 };
      setEdges(edges => edges.overflow === next.overflow && edges.left === next.left && edges.right === next.right ? edges : next);
    };
    const observer = new ResizeObserver(update);
    observer.observe(board);
    board.addEventListener("scroll", update);
    update();
    return () => { observer.disconnect(); board.removeEventListener("scroll", update); };
  }, []);
  // A selected card outside the visible lanes scrolls into view; a visible one stays put.
  // The next frame has the board's final width, after the detail panel docks. The composer covers the page's bottom inset.
  const shown = plan.works.some(epic => epic.id === selected && matches(epic));
  useEffect(() => {
    if (!selected || !shown) return;
    const frame = requestAnimationFrame(() => {
      const card = boardRef.current?.querySelector(`[data-kanban-item="${CSS.escape(selected)}"]`);
      if (!card) return;
      const { top, bottom } = card.getBoundingClientRect();
      card.scrollIntoView({ block: top < 0 || bottom > innerHeight - bottomInset ? "center" : "nearest", inline: "nearest" });
    });
    return () => cancelAnimationFrame(frame);
  }, [selected, shown, reveal]);
  const scroll = (direction: number) => {
    const board = boardRef.current;
    if (board) board.scrollBy({ left: direction * board.clientWidth * 0.8 });
  };
  const ordinals = new Map(plan.works.map((epic, index) => [epic.id, index + 1]));
  return <Section title={<Stack align="row" cross="baseline" gap="sm" wrap>
    <Typo.H3 as="span">{plan.title}</Typo.H3><Typo.Caption tone="secondary">{caption}</Typo.Caption>
  </Stack>} actions={<ButtonContainer size="sm">
    {edges.overflow && <>
      <IconButton label={appCopy.canon.previousLanes} disabled={!edges.left} onClick={() => scroll(-1)}>
        <ArrowLeft size="xs" />
      </IconButton>
      <IconButton label={appCopy.canon.nextLanes} disabled={!edges.right} onClick={() => scroll(1)}>
        <ArrowRight size="xs" />
      </IconButton>
    </>}
    {onEdit && <Tooltip label={locked}>
      <IconButton label={appCopy.canon.edit} disabled={Boolean(locked)} onClick={onEdit}><Pencil size="sm" /></IconButton>
    </Tooltip>}
  </ButtonContainer>}>
    <Grid columns="1" ref={element => {
      // This wrapper owns the board as its direct child; keep DS internals untouched.
      boardRef.current = element?.firstElementChild as HTMLElement | null;
    }}><KanbanBoard scroll data-plan-id={plan.id ?? undefined} data-test-class="canon-plan-lanes">
    {CANON_LANES.map(status => {
      const cards = plan.works.filter(epic => matches(epic) && (epic.canon_status === "cancelled" ? "done" : epic.canon_status) === status);
      const label = status === "blocked" ? appCopy.canon.blockedLane : appCopy.canon.statuses[status];
      return <Box key={status} data-canon-lane={status}>
        <KanbanLane laneId={canonLaneId(plan.id, status)} label={`${plan.title} · ${label}`} height="content" title={`${label} · ${cards.length}`}>
          {cards.map(epic => <EpicCard key={epic.id} epic={epic} ordinal={ordinals.get(epic.id)}
            selected={selected === epic.id} onSelect={onSelect} />)}
          {status === "planned" && <Tooltip label={locked}><Button variant="borderless" size="xs" disabled={Boolean(locked)} onClick={() => onCreate(plan.id)}><Plus size="xs" />{appCopy.canon.newEpic}</Button></Tooltip>}
        </KanbanLane>
      </Box>;
    })}
  </KanbanBoard></Grid>
  </Section>;
}
