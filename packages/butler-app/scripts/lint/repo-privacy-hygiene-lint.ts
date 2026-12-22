import { spawnSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { isAbsolute, join, relative } from "node:path";

/**
 * Keeps personal and machine-specific content out of tracked files.
 *
 * Always checked: real home paths and private LAN addresses.
 * Optional: BUTLER_PRIVATE_TERMS_FILE names an absolute path outside the
 * repository with one term per line (blank lines and lines starting with # are
 * skipped, case is ignored). Findings name only the file and line, never the
 * matched text, because CI logs are public.
 */
const root = process.cwd();

function trackedFiles(): string[] {
  const result = spawnSync("git", ["ls-files", "-z"], {
    cwd: root,
    encoding: "buffer",
  });
  if (result.status !== 0) {
    throw new Error(`git ls-files failed: ${result.stderr.toString("utf8")}`);
  }
  return result.stdout.toString("utf8").split("\0").filter(Boolean);
}

async function privateTerms(): Promise<string[]> {
  const path = process.env.BUTLER_PRIVATE_TERMS_FILE;
  if (!path) return [];
  const fromRoot = relative(root, path);
  const outside = isAbsolute(fromRoot) || /^\.\.(?:[\\/]|$)/u.test(fromRoot);
  if (!isAbsolute(path) || !outside) {
    throw new Error("BUTLER_PRIVATE_TERMS_FILE must be an absolute path outside the repository");
  }
  const text = await readFile(path, "utf8").catch(() => {
    throw new Error("BUTLER_PRIVATE_TERMS_FILE cannot be read");
  });
  const terms = text.split("\n").map((line) => line.trim().toLowerCase())
    .filter((line) => line && !line.startsWith("#"));
  if (terms.length === 0) throw new Error("BUTLER_PRIVATE_TERMS_FILE has no terms");
  return terms;
}

const homePath =
  /(?:(?<![\w.$~}{\]-])|(?<=\\[nrt]))(?:[A-Za-z]:|\/(?:mnt\/)?[a-z])?(?:\\+|\/)(?:Users|home)(?:\\+|\/)([A-Za-z0-9][A-Za-z0-9_-]+)/gu;
const PLACEHOLDER_HOMES = /^(?:butler|example|fixture[\w-]*|name|person|runner|someone|test|tester|user|username|you)$/u;

const privateLanAddress =
  /\b(?:10\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])|172\.(?:1[6-9]|2[0-9]|3[0-1])\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])|192\.168\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])\.(?:25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9]))\b/u;

// Tests that verify LAN classification need real private-range literals
// (documentation ranges such as 192.0.2.x are not private). Such a line may
// opt out with this marker; it is honored only in test files, only on that line.
const ALLOW_PRIVATE_IP_MARKER = "privacy-hygiene: allow-private-ip";
const TEST_FILE_PATH = /(?:^|\/)(?:tests?|__tests__)(?:\/|\.rs$)|[._-]test\.[cm]?[jt]sx?$|_test\.rs$/u;

function inspect(file: string, text: string, terms: string[]): string[] {
  const markersHonored = TEST_FILE_PATH.test(file);
  const findings: string[] = [];
  text.split("\n").forEach((line, index) => {
    const at = `${file}:${index + 1}`;
    if ([...line.matchAll(homePath)].some((match) => !PLACEHOLDER_HOMES.test(match[1]!))) {
      findings.push(`${at}: home path`);
    }
    if (privateLanAddress.test(line) && !(markersHonored && line.includes(ALLOW_PRIVATE_IP_MARKER))) {
      findings.push(`${at}: private LAN address`);
    }
    const lower = terms.length > 0 ? line.toLowerCase() : "";
    if (terms.some((term) => lower.includes(term))) findings.push(`${at}: private term`);
  });
  return findings;
}

async function scanTrackedText(terms: string[]): Promise<string[]> {
  const files = trackedFiles();
  const results: string[][] = new Array(files.length);
  let cursor = 0;
  // Bound open files while overlapping filesystem latency. Every tracked text
  // is still read and inspected by each audit; no corpus or result cache.
  await Promise.all(Array.from({ length: 16 }, async () => {
    while (cursor < files.length) {
      const index = cursor++;
      const file = files[index]!;
      let buffer: Buffer;
      try { buffer = await readFile(join(root, file)); }
      catch (error) {
        if ((error as NodeJS.ErrnoException).code === "ENOENT") { results[index] = []; continue; }
        throw error;
      }
      results[index] = buffer.includes(0) ? [] : inspect(file, buffer.toString("utf8"), terms);
    }
  }));
  return results.flat();
}

const problems = await scanTrackedText(await privateTerms());
for (const problem of problems) console.error(`repo-privacy-hygiene-lint: ${problem}`);
if (problems.length > 0) process.exit(1);
