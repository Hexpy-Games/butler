// Round 17: the product stage. Three coded simulations in rotation behind text tabs;
// each plays through into the next, the visitor can pick one or pause it with a click. No video.
import { useEffect, useState } from "react";
import { TABS } from "./copy";
import { RecipeSim } from "../features/browser/RecipeSim";
import { Guard } from "./Guard";
import { MailSim } from "./MailSim";
import { ProjectSim } from "./ProjectSim";
import type { SimSize } from "./parts";

// Round 44 (owner 2026-12-06): the recipe case plays here, and every case plays on a stage with a camera (engine.ts).
const SIMS = [{ Sim: MailSim, size: "tall" }, { Sim: RecipeSim, size: "tall" }, { Sim: ProjectSim, size: "wide" }] as const;

export function Stage({ active, size, still }: { active: boolean; size: SimSize; still: boolean }) {
  const [index, setIndex] = useState(() => { const asked = Number(new URLSearchParams(window.location.search).get("tab")); return asked >= 1 && asked <= SIMS.length ? asked - 1 : 0; });
  const [paused, setPaused] = useState(false);
  const [bar, setBar] = useState<HTMLElement | null>(null);
  useEffect(() => { setPaused(false); }, [index]);
  const { Sim, size: own } = SIMS[index]!;
  return (
    <div className="n-product">
      <div aria-label={TABS.join(", ")} className="k-tabs" role="tablist">
        {TABS.map((label, at) => (
          <button aria-selected={at === index} className="k-tab" key={label} onClick={() => setIndex(at)} role="tab" type="button">
            {label}
            {at === index && !still ? <span aria-hidden="true" className="k-tab-bar" ref={setBar} /> : null}
          </button>
        ))}
      </div>
      <div className="n-fit">
        <div className="n-window" data-size={size} data-stage="" onClick={() => setPaused((now) => !now)}>
          <Guard key={`${index}-${size}`}><Sim camera bar={still ? null : bar} onEnded={() => setIndex((index + 1) % SIMS.length)} playing={active && !paused} size={size === "phone" ? size : own} still={still} /></Guard>
        </div>
      </div>
    </div>
  );
}
