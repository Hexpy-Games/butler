export function isSecondaryPress(input, platform = process.platform) {
  return input.button === "right" || (platform === "darwin" && input.button === "left" &&
    (input.control || input.modifiers?.includes("control")));
}

export function isCommandModifier(input, platform = process.platform) {
  return platform === "darwin" ? input.meta && !input.control : input.control && !input.meta;
}

/** OS-specific pick modifier belongs at the desktop platform boundary. */
export function isPickShortcut(input, platform = process.platform) {
  return input.type === "keyDown" && input.shift && !input.alt &&
    isCommandModifier(input, platform) && input.key.toLowerCase() === "s";
}

/** Browser history is available from App chrome and native pages. */
export function isHistoryShortcut(input, platform = process.platform) {
  return input.type === "keyDown" && !input.shift && !input.alt &&
    isCommandModifier(input, platform) && input.key.toLowerCase() === (platform === "darwin" ? "y" : "h");
}
