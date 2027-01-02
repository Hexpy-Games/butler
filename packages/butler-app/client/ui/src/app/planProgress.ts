import { useEffect } from "react";
import { create } from "zustand";
import { getCanon, type CanonOverview, type EpicCard } from "./canonApi.ts";
import { singleFlight, subscribeCanonChanges } from "./canonEvents.ts";

export interface PlanProgress { id: string; title: string; due: string | null; open: boolean; done: number; total: number;
  /** Every work; the sidebar read leaves out those with no conversation. */
  works: EpicCard[] }
const usePlans = create<Record<string, PlanProgress[]>>(() => ({}));

function progress(canon: CanonOverview): PlanProgress[] {
  const backlog: PlanProgress = { id: "backlog", title: "", due: null, open: false, done: 0, total: canon.backlog.length, works: canon.backlog };
  return [backlog, ...canon.plans.map((plan): PlanProgress => {
    const works = plan.works.filter(work => work.canon_status !== "cancelled");
    return { id: plan.id, title: plan.title, due: plan.due_on, open: plan.status === "open",
      done: works.filter(work => work.canon_status === "done").length, total: works.length, works: plan.works };
  })];
}
/** A project's plans with how far each is; read when shown, then again when its Canon changes. */
export function usePlanProgress(projectId: string): PlanProgress[] | undefined {
  useEffect(() => {
    let live = true;
    // A project whose Canon cannot be read keeps its chat count instead.
    const refresh = singleFlight(() => getCanon(projectId).then(canon => { if (live) usePlans.setState({ [projectId]: progress(canon) }); }, () => undefined));
    void refresh();
    const unsubscribe = subscribeCanonChanges(() => void refresh(), { projectId });
    return () => { live = false; unsubscribe(); };
  }, [projectId]);
  return usePlans(state => state[projectId]);
}
export const workFinished = (work: EpicCard) => work.canon_status === "done" || work.canon_status === "cancelled";
/** Closed, or with every work done. */
export const planFinished = (plan: PlanProgress) => plan.id !== "backlog" && (!plan.open || (plan.total > 0 && plan.done === plan.total));
/** The plan being worked on: the open one due first, then any open one. */
export function currentPlan(plans: PlanProgress[] | undefined): PlanProgress | undefined {
  return plans?.filter(plan => plan.open && plan.total > 0 && plan.done < plan.total)
    .sort((a, b) => (a.due ?? "9999").localeCompare(b.due ?? "9999"))[0];
}
export const dueText = (due: string, locale: string) =>
  new Intl.DateTimeFormat(locale, { month: "long", day: "numeric" }).format(new Date(`${due}T00:00:00`));
