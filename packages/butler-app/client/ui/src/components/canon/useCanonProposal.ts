import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCanonProposal, observeCanonProposal, replyProposals, type CanonProposal, type CanonProposalAnchor } from "@/app/canonProposals.ts";
/** Loads each anchored proposal and re-reads one when its pending ask changes. */
export function useCanonProposals(anchors: readonly CanonProposalAnchor[], running: boolean) {
  const [loaded, setLoaded] = useState<ReadonlyMap<string, CanonProposal | null>>(() => new Map());
  const latest = useRef(new Map<string, number>());
  const key = anchors.map(anchor => anchor.proposal_id).join("\n");
  const refresh = useCallback(async (id: string, signal?: AbortSignal) => {
    const request = (latest.current.get(id) ?? 0) + 1;
    latest.current.set(id, request);
    const value = await getCanonProposal(id, signal);
    if (!signal?.aborted && latest.current.get(id) === request) setLoaded(current => new Map(current).set(id, value));
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    const stops = key.split("\n").filter(Boolean).map(id => {
      const read = () => { void refresh(id, controller.signal).catch(() => {
        if (!controller.signal.aborted) setLoaded(current => current.has(id) ? current : new Map(current).set(id, null));
      }); };
      read();
      return observeCanonProposal(id, read);
    });
    return () => { controller.abort(); for (const stop of stops) stop(); };
  }, [key, refresh]);
  // By value: the transcript rebuilds its anchors on every change. A running reply reserves nothing: its cards are drawn as they come.
  const places = JSON.stringify(anchors.map(({ proposal_id, epic_ids }) => ({ proposal_id, epic_ids: running ? undefined : epic_ids })));
  const proposals = useMemo(() => replyProposals(JSON.parse(places) as CanonProposalAnchor[], loaded), [places, loaded]);
  return { proposals, refresh };
}
