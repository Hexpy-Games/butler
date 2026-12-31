import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { motionDuration, prefersReducedMotion } from "../../lib/motion";
import styles from "./SidebarStage.module.css";

type Side = "before" | "after";
interface Place { key: string; path: readonly string[] }

const holds = (outer: readonly string[], inner: readonly string[]) =>
  outer.length < inner.length && outer.every((part, index) => part === inner[index]);

export interface SidebarStageProps {
  /** Where the list stands: `["projects"]` holds `["projects", id]`. */
  path: readonly string[];
  /** One SidebarShell with `surface="list"`. */
  children: ReactNode;
}

/** Goes between a list and what one of its rows holds: inward pushes the list out to the left, outward brings it back. Other changes swap at once. */
export function SidebarStage({ path, children }: SidebarStageProps) {
  const key = path.join("/");
  const [here, setHere] = useState<Place & { from?: Side }>({ key, path });
  const [leaving, setLeaving] = useState<{ key: string; content: ReactNode; to: Side } | null>(null);
  const shown = useRef(children);
  if (here.key !== key) {
    const from: Side | undefined = prefersReducedMotion() ? undefined
      : holds(here.path, path) ? "after" : holds(path, here.path) ? "before" : undefined;
    setHere({ key, path, from });
    setLeaving(from ? { key: here.key, content: shown.current, to: from === "after" ? "before" : "after" } : null);
  }
  useLayoutEffect(() => { shown.current = children; });
  useEffect(() => {
    if (!leaving) return undefined;
    const timer = window.setTimeout(() => setLeaving(null), motionDuration("flight") + 60);
    return () => window.clearTimeout(timer);
  }, [leaving]);
  const frames = [
    { key, content: children, place: "here" as const },
    ...(leaving && leaving.key !== key ? [{ key: leaving.key, content: leaving.content, place: leaving.to }] : []),
  
    // One order both ways: a frame moved in the document would drop its motion halfway.
  ].sort((a, b) => a.key.length - b.key.length);
  return (
    <div className={styles.stage} data-slot="sidebar-stage">
      {frames.map((frame) => (
        <div key={frame.key} className={styles.frame} data-place={frame.place} data-from={frame.place === "here" ? here.from : undefined}
          inert={frame.place !== "here"} aria-hidden={frame.place !== "here" || undefined}>
          {frame.content}
        </div>
      ))}
    </div>
  );
}
