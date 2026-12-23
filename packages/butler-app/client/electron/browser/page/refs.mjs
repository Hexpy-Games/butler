export function resolveRef({ ref, obs, epoch, action, scroll = false, offset }) {
  globalThis.__butlerPerceptionCache={styles:new WeakMap(),paint:new WeakMap(),clips:new WeakMap(),boxes:new WeakMap(),rectangles:new WeakMap(),luminances:new Map()};
  const state = globalThis.__butlerObservation;
  if (!state || state.obs !== obs || state.epoch !== epoch) return { reason: "stale_ref" };
  const element = state.refs.get(ref)?.deref();
  if (!element?.isConnected) return { reason: "stale_ref" };
  if (scroll) {
    const raw=boxOf(element),visible=rectangle(element);
    if (visible.width<raw.width || visible.height<raw.height) {
      element.scrollIntoView({ block: "nearest", inline: "nearest" });
      globalThis.__butlerPerceptionCache={styles:new WeakMap(),paint:new WeakMap(),clips:new WeakMap(),boxes:new WeakMap(),rectangles:new WeakMap(),luminances:new Map()};
    }
  }
  const hidden = rendering(element), meaning = semantic(element);
  if (meaning.keypad) return { reason: "user_required", user_required: "secure_keypad" };
  if (meaning.secure) return { reason: "secure_field" };
  if (hidden) return { reason: hidden === "invisible" ? "transparent_overlay" : "not_actionable" };
  if (element.disabled || element.matches(":disabled") || element.getAttribute("aria-disabled") === "true") return { reason: "disabled" };
  if (action === "select" && element.localName !== "select") {
    return { reason: "not_a_dropdown", recovery: "select works only on a native dropdown. Click this control, observe its options, then click one." };
  }
  if (action === "fill" && !element.isContentEditable && typeof element.select !== "function") {
    return { reason: "not_a_text_field", recovery: element.localName === "select"
      ? "This is a native dropdown: use a select step with the option's value or visible label."
      : "This element takes no typed text. Use the ref of the text field itself." };
  }
  const point = visiblePoint(element);
  if (point.blocker) return { reason: "blocked_by", hit: semantic(point.blocker) };
  const bounds = rectangle(element);
  if (offset) {
    point.x += offset[0]; point.y += offset[1];
    if (point.x < bounds.x || point.x >= bounds.x + bounds.width || point.y < bounds.y || point.y >= bounds.y + bounds.height) return { reason: "invalid_drag" };
    const hit = hitAt(element.getRootNode(), point.x, point.y);
    if (hit !== element && !element.contains(hit)) return { reason: "blocked_by" };
  }
  return { x: point.x, y: point.y, rect: { x: bounds.x, y: bounds.y, width: bounds.width, height: bounds.height }, hit: { role: meaning.role, name: meaning.name, frame: location.hostname, ref },
    payment: paymentForm(element),
    addons: currentAddons(),
    upload: element.localName === "input" && element.type === "file",
    submit: element.type === "submit" || /결제|구매|pay|purchase|checkout/iu.test(meaning.name),
    form_post: postsForm(element) };
}
export function selectValue({ ref, obs, epoch, value, listOptions }) {
  const target = resolveRef({ ref, obs, epoch, action: "select" });
  if (target.reason) return { status: "not_dispatched", ...target };
  const element = globalThis.__butlerObservation.refs.get(ref).deref();
  const options = [...element.options];
  const normalize = text => text.replace(/\s+/gu, " ").trim();
  const disabled = option => option.disabled || (option.parentElement?.localName === "optgroup" && option.parentElement.disabled);
  let matches = options.filter(option => option.value === value);
  if (!matches.length) matches = options.filter(option => normalize(option.label) === normalize(String(value)));
  const option = matches.find(option => !disabled(option)) ?? matches[0];
  if (!option || disabled(option)) {
    return { status: "not_dispatched", reason: option ? "option_disabled" : "invalid_option", hit: target.hit,
      recovery: "Use the value or visible label of an enabled option.",
      ...(listOptions ? { options_total: options.length, untrusted_content: { kind: "web_page_data",
        options: options.slice(0, 200).map(option => ({ ...(option.value.length <= 80 ? { value: option.value } : {}), label: [...option.label].slice(0, 80).join(""),
          ...(disabled(option) ? { disabled: true } : {}) })) } } : {}) };
  }
  element.focus({ preventScroll: true });
  // A focus handler can rebuild the options; the matched one is then gone.
  if (!option.isConnected) return { status: "not_dispatched", reason: "stale_ref", hit: target.hit };
  if (!option.selected) {
    option.selected = true;
    element.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
    element.dispatchEvent(new Event("change", { bubbles: true }));
  }
  return { status: "completed", hit: target.hit };
}
