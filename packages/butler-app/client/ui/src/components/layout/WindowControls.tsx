import { useAppLocale } from "@/app/copy.ts";
import { ButtonContainer, IconButton, Minus, Square, X } from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import {
  closeNativeWindow,
  minimizeNativeWindow,
  shouldShowAppWindowControls,
  toggleNativeWindowMaximize,
} from "@/app/nativeWindowControls.ts";

/** `closeOnly`: a window that belongs to another one (settings) only closes. */
export function WindowControls({ closeOnly = false }: { closeOnly?: boolean }) {
  useAppLocale();
  if (!shouldShowAppWindowControls()) return null;

  return (
    <ButtonContainer size="icon-sm" data-test-class="app-window-controls">
      {closeOnly ? null : <><IconButton
        data-test-class="app-window-minimize"
        label={appCopy.titlebar.minimizeWindow}
        onClick={() => void minimizeNativeWindow()}
      >
        <Minus size="md" />
      </IconButton>
      <IconButton
        data-test-class="app-window-maximize"
        label={appCopy.titlebar.maximizeWindow}
        onClick={() => void toggleNativeWindowMaximize()}
      >
        <Square size="sm" />
      </IconButton></>}
      <IconButton
        data-test-class="app-window-close"
        label={appCopy.titlebar.closeWindow}
        onClick={() => void closeNativeWindow()}
      >
        <X size="md" />
      </IconButton>
    </ButtonContainer>
  );
}
