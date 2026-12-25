import { create } from "zustand";
import type { SessionControlState, SessionControlsView, TimelineEvent } from "./types.ts";

/** The newest controls each chat was given outside its composer's own requests. */
export const useServerControls = create<{ bySession: Record<string, SessionControlsView> }>(() => ({
  bySession: {},
}));

export function publishSessionControls(view: SessionControlsView): void {
  useServerControls.setState((state) => (state.bySession[view.session_id]?.revision ?? -1) >= view.revision
    ? state
    : { bySession: { ...state.bySession, [view.session_id]: view } });
}

export function publishSessionControlsEvent(event: TimelineEvent): void {
  if (event.type !== "session.controls_updated") return;
  const { session_id, revision, catalog_generation, ...controls } = (event.payload ?? {}) as unknown as
    SessionControlState & Omit<SessionControlsView, "controls">;
  publishSessionControls({ session_id, revision, catalog_generation, controls });
}
