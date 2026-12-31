const FORMULA = "[data-math-source]";

/** The selection with each formula as its source, or null when no formula is selected. */
export function mathSelection(): { text: string; html: string } | null {
  const selection = window.getSelection();
  if (!selection?.rangeCount || selection.isCollapsed) return null;
  const range = selection.getRangeAt(0);
  const contents = range.cloneContents();
  const atFormula = (node: Node) => (node instanceof Element ? node : node.parentElement)?.closest(FORMULA);
  if (!contents.querySelector(FORMULA) && !atFormula(range.startContainer) && !atFormula(range.endContainer)) return null;
  return readRange(range);
}

export function readRange(selection: Range): { text: string; html: string } {
  const range = selection.cloneRange();
  const formulaAt = (node: Node) => (node instanceof Element ? node : node.parentElement)?.closest(FORMULA);
  const first = formulaAt(range.startContainer);
  const last = formulaAt(range.endContainer);
  if (first) range.setStartBefore(first);
  if (last) range.setEndAfter(last);
  const copy = document.createElement("div");
  copy.append(range.cloneContents());
  const formulas = copy.querySelectorAll<HTMLElement>(FORMULA);
  for (const formula of formulas) {
    formula.textContent = formula.dataset.mathSource ?? "";
    formula.style.whiteSpace = "pre-wrap";
  }
  // innerText needs layout to place line breaks; labels and buttons that cannot be selected stay out.
  copy.dataset.selectable = "";
  copy.style.cssText = "position:fixed;inset:0;opacity:0;pointer-events:none";
  const ancestor = range.commonAncestorContainer;
  const element = ancestor instanceof Element ? ancestor : ancestor.parentElement;
  if (element) copy.style.whiteSpace = getComputedStyle(element).whiteSpace;
  document.body.append(copy);
  for (const element of copy.querySelectorAll("*")) {
    if (getComputedStyle(element).userSelect === "none") element.remove();
  }
  // Pasted HTML has no page to resolve a relative address against.
  for (const link of copy.querySelectorAll("a[href]")) link.setAttribute("href", (link as HTMLAnchorElement).href);
  for (const image of copy.querySelectorAll("img")) image.setAttribute("src", image.src);
  const selected = { text: copy.innerText.replace(/^(?:[^\S\n]*\n)+|\s+$/g, ""), html: copy.innerHTML };
  copy.remove();
  return selected;
}
