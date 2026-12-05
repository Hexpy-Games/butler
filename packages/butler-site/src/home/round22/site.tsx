// Round 22: the two small helpers the page's islands share, kept in this round's folder
// so nothing here depends on the earlier rounds' modules.
import { useEffect, useState, type ReactNode } from "react";
import { useSiteTheme } from "../../ds/web/hooks/useSiteTheme";

/** The app's theme scope for what an island renders, following the site's theme. */
export function ThemeScope({ children }: { children: ReactNode }) {
  const theme = useSiteTheme();
  return <div className={theme === "dark" ? "theme-dark" : "theme-light"}>{children}</div>;
}

/** A media query, live. */
export function useMedia(query: string): boolean {
  const [matches, setMatches] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const media = window.matchMedia(query);
    const update = () => setMatches(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, [query]);
  return matches;
}
