import katex from "katex";
import "katex/dist/katex.min.css";
import { mathSelection } from "./mathSelection";

/** KaTeX draws a link or image command in red instead of throwing; a refused formula shows its source like any other. */
function refuseUntrusted(): boolean {
  throw new Error("Untrusted TeX command");
}

/** The formula as HTML, or null when it is not valid TeX. */
export function renderMath(value: string, displayMode: boolean): string | null {
  try {
    return katex.renderToString(value, { displayMode, throwOnError: true, strict: "ignore", trust: refuseUntrusted });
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
