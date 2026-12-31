import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { tintedGlassSurfaceClassName } from "../../components/TintedGlass";
import { cn } from "../../lib/utils";
import styles from "./NavDropPanel.module.css";

export interface NavDropPanelProps {
  title: string;
  /** The panel opens beside this element, level with the pointer. */
  anchor: Element;
  pointerY: number;
  children: ReactNode;
}

/** Where a dragged row can go, beside the list it left. Mount it while the drag lasts. */
export function NavDropPanel({ title, anchor, pointerY, children }: NavDropPanelProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: 0, top: 0 });
  useLayoutEffect(() => {
    const box = anchor.getBoundingClientRect();
    const height = ref.current?.offsetHeight ?? 0;
    setAt({ left: box.right + 8, top: Math.max(56, Math.min(pointerY - 48, window.innerHeight - height - 16)) });
  }, [anchor, pointerY]);
  return createPortal(
    <div ref={ref} className={cn(tintedGlassSurfaceClassName, styles.panel)} style={at} data-slot="nav-drop-panel">
      <div className={styles.title}>{title}</div>
      <div className={styles.items}>{children}</div>
    </div>,
    document.body,
  );
}

export function NavDropPanelItem({ icon, label, onDrop, dataTestClass }: { icon: ReactNode; label: string; onDrop: () => void; dataTestClass?: string }) {
  const [over, setOver] = useState(false);
  return (
    <div
      className={styles.item}
      data-over={over || undefined}
      data-test-class={dataTestClass}
      onDragOver={(event) => {
        event.preventDefault();
        event.dataTransfer.dropEffect = "move";
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(event) => {
        event.preventDefault();
        setOver(false);
        onDrop();
      }}
    >
      {icon}
      <span className={styles.label}>{label}</span>
    </div>
  );
}
