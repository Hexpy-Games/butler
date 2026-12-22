import { readFileSync } from "node:fs";
import { areas, parts } from "../../client/ui/src/libs/design-system/glossary/glossary";
import { renderGlossary } from "../../client/ui/src/libs/design-system/scripts/glossaryMarkdown";

const root = "packages/butler-app/client/ui/src/libs/design-system";

const problems: string[] = [];
if (readFileSync(`${root}/skills/butler-design-system/references/glossary.md`, "utf8") !== renderGlossary()) {
  problems.push("the agent glossary stays in sync (bun run ds:glossary)");
}

const hierarchyMessage = "canonical glossary ids and hierarchy are retained";
if (areas.length !== 13) problems.push(`${hierarchyMessage}: expected 13 areas, found ${areas.length}`);
if (parts.length !== 156) problems.push(`${hierarchyMessage}: expected 156 parts, found ${parts.length}`);
if (new Set(parts.map((part) => part.id)).size !== parts.length) problems.push(`${hierarchyMessage}: duplicate part ids`);
for (const part of parts) {
  if (!areas.some((area) => area.id === part.area)) problems.push(`${hierarchyMessage}: ${part.id} uses unknown area ${part.area}`);
  const visited = new Set([part.id]);
  let parent = part.parent;
  while (parent) {
    if (visited.has(parent)) {
      problems.push(`${hierarchyMessage}: ${part.id} has a cycle through ${parent}`);
      break;
    }
    visited.add(parent);
    const ancestor = parts.find((item) => item.id === parent);
    if (ancestor?.area !== part.area) problems.push(`${hierarchyMessage}: ${part.id} has invalid ancestor ${parent}`);
    parent = ancestor?.parent ?? null;
  }
}

for (const problem of problems) console.error(`ds-glossary-lint: ${problem}`);
if (problems.length > 0) process.exit(1);
