import styles from "./NavList.module.css";

export type NavListStatusKind = "planned" | "in_progress" | "in_review" | "blocked" | "done" | "cancelled";

/** How far a row's work is, as one ring that fills. The row names it in words. */
export function NavListStatus({ status }: { status: NavListStatusKind }) {
  return (
    <svg className={styles.status} data-status={status} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="8" cy="8" r="6" strokeDasharray={status === "planned" ? "2.1 2.61" : undefined} />
      {status === "in_progress" ? <path d="M8 4.9a3.1 3.1 0 0 1 0 6.2Z" fill="currentColor" stroke="none" /> : null}
      {status === "in_review" ? <path d="M8 4.9A3.1 3.1 0 1 1 4.9 8H8Z" fill="currentColor" stroke="none" /> : null}
      {status === "done" ? <path d="m5.6 8.2 1.7 1.7 3.1-3.6" /> : null}
      {status === "blocked" ? <path d="M8 5v3.5M8 10.9v.1" /> : null}
      {status === "cancelled" ? <path d="m6.1 6.1 3.8 3.8m0-3.8-3.8 3.8" /> : null}
    </svg>
  );
}
