// Round 17: the product visuals below the hero.
// 브라우저: the recorded carry-on question, played through (the work card, 버틀러's tabs, the answer). 프로젝트: the board. 금고: the app's own "버틀러 금고" settings section, in its protected state,
// rebuilt from the component's source with the same blocks and the app's strings.
import "@/butler-ds/tokens.css";
import { SettingsField, SettingsSection, Typo } from "@/butler-ds";
import { useEffect, useRef, useState } from "react";
import { useSiteTheme } from "../../ds/web/hooks/useSiteTheme";
import { useMedia } from "./site";
import { CarrySim } from "./CarrySim";
import { Guard } from "./Guard";
import { ProjectSim } from "./ProjectSim";
import "./sim.css";
import { L } from "../lang";

const nothing = () => undefined;
// The app's strings (butlerVault.name / protected / stored / kinds).
const VAULT = { name: L("버틀러 금고", "Butler Vault"), state: L("사용자 데이터를 안전하게 보호하고 있어요", "Your data is protected."), stored: L("보관 중", "Stored"), kinds: L("API 키 2 · 사이트 로그인 5 · 카드 1", "2 API keys · 5 site logins · 1 card") };

export function useInView<T extends HTMLElement>() {
  const ref = useRef<T | null>(null);
  const [inView, setInView] = useState(false);
  const [near, setNear] = useState(false);
  useEffect(() => {
    if (!ref.current) return undefined;
    const observer = new IntersectionObserver(([entry]) => setInView(Boolean(entry?.isIntersecting && entry.intersectionRatio > 0.35)), { threshold: [0, 0.35, 0.6] });
    // Within a screen of the viewport. Farther away the window is kept out of rendering, so the browser pane inside
    // it stops measuring itself on every scroll (it watches the page for the app's native view).
    const around = new IntersectionObserver(([entry]) => setNear(Boolean(entry?.isIntersecting)), { rootMargin: "100% 0px" });
    observer.observe(ref.current); around.observe(ref.current);
    return () => { observer.disconnect(); around.disconnect(); };
  }, []);
  return { ref, inView, near };
}

export function Shot({ kind }: { kind: "browser" | "board" | "vault" }) {
  const theme = useSiteTheme() ?? "light";
  // One window shape at every width: the desktop app, scaled down on a narrow screen.
  const size = "desktop" as const;
  const calm = useMedia("(prefers-reduced-motion: reduce)");
  const { ref, inView, near } = useInView<HTMLDivElement>();
  const [round, setRound] = useState(0);
  if (kind === "vault") {
    return (
      <div className={`theme-${theme} s-vault`} ref={ref}>
        <SettingsSection description={VAULT.state} id="butler-vault" kind="form" title={VAULT.name}>
          <SettingsField control={<Typo.Body>{VAULT.kinds}</Typo.Body>} id="butler-vault-stored" label={VAULT.stored} />
        </SettingsSection>
      </div>
    );
  }
  return (
    <div className={`theme-${theme} n-window s-window`} data-far={near ? undefined : ""} data-rest={kind === "board" || !inView ? "" : undefined} data-size={size} ref={ref}>
      <Guard>
        {kind === "board" ? <ProjectSim at={99000} bar={null} key={size} onEnded={nothing} playing={false} size={size} still />
          : calm ? <CarrySim at={99000} bar={null} key={`${size}-still`} onEnded={nothing} playing={false} size={size} still />
            : <CarrySim bar={null} key={`${size}-${round}`} onEnded={() => setRound((now) => now + 1)} playing={inView} size={size} still={false} />}
      </Guard>
    </div>
  );
}
