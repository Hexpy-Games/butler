import { diffArrays } from "diff";

export type SpecChange =
  | { kind: "criterion"; id: string; current?: string; proposed?: string }
  | { kind: "text"; current?: string; proposed?: string };

export function specChanges(current: string, proposed: string): SpecChange[] {
  const changes: SpecChange[] = [];
  const criteria = new Map<string, Extract<SpecChange, { kind: "criterion" }>>();
  const parts = diffArrays(current.split(/\r?\n/u), proposed.split(/\r?\n/u));
  for (let index = 0; index < parts.length;) {
    const runCriteria: SpecChange[] = [];
    const lines = { current: [] as string[], proposed: [] as string[] };
    for (; index < parts.length; index++) {
      const part = parts[index];
      if (!part.added && !part.removed) {
        index++;
        break;
      }
      const side = part.removed ? "current" : "proposed";
      for (const line of part.value) {
        if (!line.trim()) continue;
        const match = /^\s*[-*]\s+([A-Z][A-Z0-9]*-\d+)\s+(\S.*)$/u.exec(line);
        if (!match) {
          lines[side].push(line);
          continue;
        }
        const [, id, text] = match;
        let criterion = criteria.get(id);
        if (!criterion) {
          criterion = { kind: "criterion", id };
          criteria.set(id, criterion);
          runCriteria.push(criterion);
        }
        if (criterion[side] !== undefined) lines[side].push(line);
        else criterion[side] = text;
      }
    }
    if (lines.current.length || lines.proposed.length) {
      changes.push({ kind: "text", current: lines.current.join("\n") || undefined, proposed: lines.proposed.join("\n") || undefined });
    }
    changes.push(...runCriteria);
  }
  return changes;
}
