import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { generate, root } from "./generate.mjs";

const first = generate();
assert.equal(generate(), first, "same locked inputs must produce identical bytes");
assert.equal(readFileSync(join(root, "deploy/licenses/THIRD_PARTY_NOTICES.txt"), "utf8"), first);
const catalog = JSON.parse(readFileSync(join(root, "deploy/licenses/catalog.json"), "utf8"));
assert.equal(first.split("\n=====\n").length - 1, catalog.components.length);
assert.ok(!catalog.texts, "no license text store");
for (const component of catalog.components) {
  assert.ok(first.includes(`${component.name} ${component.version}\n${component.license}\n`));
  for (const link of component.links) assert.ok(first.includes(`License: ${link}`));
  for (const line of component.copyright) assert.ok(first.includes(line));
}
assert.ok(!first.includes("Permission is hereby granted"), "full license bodies must not ship");
assert.ok(Buffer.byteLength(first) <= 330_000, "complete disclosure size budget");
console.log("Notices determinism and catalog coverage passed");
