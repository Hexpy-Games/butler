import { Toaster as SonnerToaster } from "sonner";
import { toastClassNames } from "./Toast";

/**
 * Butler's toast region sits below the title bar at the top center, with a
 * close button and DS styling in both themes. Raise toasts with sonner's
 * `toast()` through the app notification helpers.
 */
export function Toaster() {
  return (
    <SonnerToaster
      closeButton
      gap={8}
      offset={{ top: "var(--overlay-safe-top)" }}
      mobileOffset={{ top: "var(--overlay-safe-top)" }}
      position="top-center"
      richColors={false}
      toastOptions={{ classNames: toastClassNames }}
    />
  );
}
