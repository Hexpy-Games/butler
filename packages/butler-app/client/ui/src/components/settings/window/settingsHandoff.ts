import { useComputerChanges } from "@/app/computerEvents";
import type { SettingsHandoff } from "@/app/settingsWindow";
import { useLogTraceRoute } from "@/stores/logTraceStore";
import { useSettingsUIStore } from "@/stores/settingsUIStore";

/** Takes what the main window prepared for the settings page, leaving none of it behind. */
export function takeSettingsHandoff(): () => SettingsHandoff {
  const { signIn, setup } = useComputerChanges.getState();
  return () => {
    const { modelRoute, chatgptSignInKind, requestedAuthMethod } = useSettingsUIStore.getState();
    const { target } = useLogTraceRoute.getState();
    useSettingsUIStore.setState({ modelRoute: { page: "root" }, chatgptSignInKind: undefined, requestedAuthMethod: undefined });
    useLogTraceRoute.getState().close();
    useComputerChanges.setState({ signIn: null, setup: null });
    return { models: { modelRoute, chatgptSignInKind, requestedAuthMethod }, computers: { signIn, setup }, logs: { target } };
  };
}

export function applySettingsHandoff(handoff: SettingsHandoff | undefined): void {
  if (!handoff) return;
  const { models, computers, logs } = handoff as ReturnType<ReturnType<typeof takeSettingsHandoff>>;
  useSettingsUIStore.setState(models as object);
  useComputerChanges.setState(computers as object);
  useLogTraceRoute.setState(logs as object);
}
