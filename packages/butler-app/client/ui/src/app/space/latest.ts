import type { SpaceRowData } from "./projection";

const cache = new WeakMap<Map<string, SpaceRowData>, Map<string, string>>();

/** The newest activity inside each project and group; one pass per navigation snapshot. */
export function latestInside(rows: Map<string, SpaceRowData>): Map<string, string> {
  const known = cache.get(rows);
  if (known) return known;
  const latest = new Map<string, string>();
  for (const row of rows.values())
    for (const key of [row.node.key, ...row.ancestors])
      if (row.updatedAt > (latest.get(key) ?? "")) latest.set(key, row.updatedAt);
  cache.set(rows, latest);
  return latest;
}
