import type { AppView } from "./types.ts";

/** What a settings page was asked to open on; it crosses windows with the request. */
export type SettingsHandoff = Record<string, unknown>;
export interface SettingsWindowRequest { section?: string; handoff?: SettingsHandoff }
/** Where a link out of settings leads: the main window goes there. */
export interface SettingsWindowPlace { view?: AppView; sessionId?: string; title?: string; setup?: boolean }

interface SettingsWindowBridge {
  open(request: SettingsWindowRequest): Promise<unknown>;
  request(): Promise<SettingsWindowRequest | null>;
  onRequest(handler: (request: SettingsWindowRequest) => void): () => void;
  leave(place?: SettingsWindowPlace): Promise<void>;
  onLeft(handler: (place: SettingsWindowPlace) => void): () => void;
  held(): Promise<boolean>;
  onHeld(handler: (held: boolean) => void): () => void;
}
declare global { interface Window { butlerSettingsWindow?: SettingsWindowBridge } }

/** This page is the settings window, not the app's main window. */
export const isSettingsWindow = (): boolean =>
  typeof window !== "undefined" && new URLSearchParams(window.location.search).get("window") === "settings";

type Collect = () => () => SettingsHandoff;
let collect: Collect = () => () => ({});
export function setSettingsHandoff(next: Collect): void { collect = next; }

/** Opens settings in its own window; false where settings are a page (web, phone, the window itself). */
export function openSettingsWindow(section?: string): boolean {
  const bridge = typeof window === "undefined" ? undefined : window.butlerSettingsWindow;
  if (!bridge || isSettingsWindow()) return false;
  const finish = collect();
  // Callers name the page inside the section right after opening it.
  setTimeout(() => void bridge.open({ section, handoff: finish() }), 0);
  return true;
}
