import { useEffect, useState } from "react";
import { GatewayError } from "../../../butler-protocol/src/client/index.ts";
import type { CanonSidebar } from "../../../butler-protocol/src/index.ts";
import { useConversation } from "./live";

/** Event-driven reads of a shared project start at most once a second (butler-cloud read budget). */
const REFETCH_GAP_MS = 1000;

/** Each listed project's Canon sidebar, reread on Canon and space changes for that project. */
export function useCanonSidebars(projectIds: readonly string[]): ReadonlyMap<string, CanonSidebar> {
  const { client, subscribe, reconcile } = useConversation();
  const [sidebars, setSidebars] = useState<ReadonlyMap<string, CanonSidebar>>(new Map());
  const key = projectIds.join("\n");
  useEffect(() => {
    if (!client || !key) return;
    let closed = false;
    const ids = key.split("\n");
    const online = new Set<string>();
    const load = (id: string) => client.request<CanonSidebar>(`/projects/${encodeURIComponent(id)}/canon/sidebar`)
      .then(sidebar => { if (!closed) setSidebars(previous => new Map(previous).set(id, sidebar)); })
      .catch(error => {
        if (closed || !(error instanceof GatewayError) || error.code !== "butler_account_signed_out") return;
        setSidebars(previous => { const next = new Map(previous); next.delete(id); return next; });
      });
    const flights = new Map<string, { busy: boolean; dirty: boolean; last: number }>();
    // Online projects only: one read at a time, starts at least REFETCH_GAP_MS apart.
    const gated = (id: string) => {
      const flight = flights.get(id) ?? { busy: false, dirty: false, last: -Infinity };
      flights.set(id, flight);
      if (flight.busy) { flight.dirty = true; return; }
      flight.busy = true;
      void (async () => {
        do {
          const wait = flight.last + REFETCH_GAP_MS - Date.now();
          if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
          flight.dirty = false;
          flight.last = Date.now();
          await load(id);
        } while (flight.dirty && !closed);
        flight.busy = false;
      })();
    };
    ids.forEach(id => void load(id));
    const unsubscribe = subscribe(event => {
      if (!event.type.startsWith("canon.") && event.type !== "space.changed") return;
      const project = event.payload?.project_id;
      if (typeof project === "string" && event.payload?.online === true) online.add(project);
      if (typeof project === "string" && event.payload?.ended === true) online.delete(project);
      for (const id of ids) {
        if (typeof project === "string" && project !== id) continue;
        if (event.type === "canon.changed" && online.has(id)) gated(id);
        else void load(id);
      }
    });
    return () => { closed = true; unsubscribe(); };
  }, [client, subscribe, key, reconcile]);
  return sidebars;
}
