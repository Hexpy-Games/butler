import { create } from "zustand";
import type { SessionControlState, SessionControlsView, TimelineEvent } from "./types.ts";

/** The newest controls each chat was given outside its composer's own requests, and the stream gaps seen. */
export const useServerControls = create<{ bySession: Record<string, SessionControlsView>; gaps: number }>(() => ({
  bySession: {},
  gaps: 0,
}));

export function publishSessionControls(view: SessionControlsView): void {
  useServerControls.setState((state) => (state.bySession[view.session_id]?.revision ?? -1) >= view.revision
    ? state
    : { bySession: { ...state.bySession, [view.session_id]: view } });
}

export function publishSessionControlsEvent(event: TimelineEvent): void {
  if (event.type === "stream.reconcile_required") useServerControls.setState((state) => ({ gaps: state.gaps + 1 }));
  if (event.type !== "session.controls_updated") return;
  const { session_id, revision, catalog_generation, ...controls } = (event.payload ?? {}) as unknown as
    SessionControlState & Omit<SessionControlsView, "controls">;
  publishSessionControls({ session_id, revision, catalog_generation, controls });
}
