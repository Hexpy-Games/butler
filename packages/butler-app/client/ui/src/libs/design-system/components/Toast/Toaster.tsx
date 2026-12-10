import { Toaster as SonnerToaster } from "sonner";
import { toastClassNames } from "./Toast";
import styles from "./Toast.module.css";

// The close badge overhangs the toast's top edge; start the region that much lower.
const top = "calc(var(--overlay-safe-top) + var(--toast-close-overhang))";

/**
 * Butler's toast region sits below the title bar at the top center, with a
 * close button and DS styling in both themes. Raise toasts with sonner's
 * `toast()` through the app notification helpers.
 */
export function Toaster() {
  return (
    <SonnerToaster
      className={styles.toaster}
      closeButton
      gap={8}
      offset={{ top }}
      mobileOffset={{ top }}
      position="top-center"
      richColors={false}
      toastOptions={{ classNames: toastClassNames }}
    />
  );
}
