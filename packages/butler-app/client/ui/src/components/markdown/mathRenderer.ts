import katex from "katex";
import "katex/dist/katex.min.css";
import { mathSelection } from "./mathSelection";

/** KaTeX draws a link or image command it refuses in this color instead of throwing. */
const REFUSED = "refused";

/** The formula as HTML, or null when it is not valid TeX or holds a refused command. */
export function renderMath(value: string, displayMode: boolean): string | null {
  try {
    const html = katex.renderToString(value, { displayMode, throwOnError: true, strict: "ignore", errorColor: REFUSED });
    return html.includes(`mathcolor="${REFUSED}"`) ? null : html;
  } catch {
    return null;
  }
}

document.addEventListener("copy", (event) => {
  if (event.defaultPrevented) return;
  const selected = mathSelection();
  if (!selected) return;
  event.clipboardData?.setData("text/plain", selected.text);
  event.clipboardData?.setData("text/html", selected.html);
  event.preventDefault();
});
