import { Tag } from "@/butler-ds";

export function CanonPriorityTag({ level }: { level: number }) {
  return <Tag size="sm" tone={level === 0 ? "danger" : level === 1 ? "warning" : "neutral"} data-test-class="canon-priority">P{level}</Tag>;
}
