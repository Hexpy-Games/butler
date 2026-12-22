import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { renderSkillCatalog } from "../../client/ui/src/libs/design-system/scripts/skillCatalog.ts";

// The butler-design-system skill ships a catalog generated from showcase meta
// and guidance, so agents read the same "need -> component" map as the viewer.

const designSystemRoot = resolve("packages/butler-app/client/ui/src/libs/design-system");
const catalogPath = join(designSystemRoot, "skills/butler-design-system/references/catalog.md");

function folderNames(): string[] {
  return ["components", "blocks"].flatMap((kind) =>
    readdirSync(join(designSystemRoot, kind)).filter((name) => statSync(join(designSystemRoot, kind, name)).isDirectory()));
}

const problems: string[] = [];
if (readFileSync(catalogPath, "utf8") !== await renderSkillCatalog()) {
  problems.push("the committed catalog matches the generator (run bun run ds:skill-catalog)");
}

const catalog = readFileSync(catalogPath, "utf8");
const listingMessage = "the catalog lists every DS component and block with its import";
for (const name of folderNames()) {
  if (!catalog.includes(`import { ${name} } from "@/butler-ds"`)) problems.push(`${listingMessage}: missing import for ${name}`);
}
if (!catalog.includes("## Decision guide")) problems.push(`${listingMessage}: missing ## Decision guide`);
if (!catalog.includes("## Build a screen")) problems.push(`${listingMessage}: missing ## Build a screen`);

for (const problem of problems) console.error(`ds-skill-catalog-lint: ${problem}`);
if (problems.length > 0) process.exit(1);
