import { spawnSync } from "node:child_process";
import { constants, copyFileSync, mkdirSync, mkdtempSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// APFS needs a fixed minimum on top of the content, so small bundles also fit.
const BLANK_IMAGE_HEADROOM_KIB = 65536;

export function createMacDmg(input: { appBundle: string; artifactPath: string }): void {
  const workDir = mkdtempSync(join(tmpdir(), "butler-app-dmg-"));
  try {
    rmSync(input.artifactPath, { force: true });
    const sizeKiB = 2 * Number.parseInt(run("blank image", "du", ["-sk", input.appBundle]), 10) + BLANK_IMAGE_HEADROOM_KIB;
    const image = join(workDir, "blank.sparseimage");
    run("blank image", "hdiutil", [
      "create", "-size", `${sizeKiB}k`, "-fs", "APFS", "-volname", "Butler", "-type", "SPARSE", image,
    ]);

    const mount = join(workDir, "mount");
    mkdirSync(mount);
    run("mount", "hdiutil", ["attach", "-nobrowse", "-noautoopen", "-mountpoint", mount, image]);
    try {
      // ditto preserves role hard links and relative framework symlinks.
      run("staging", "ditto", [input.appBundle, join(mount, "Butler.app")]);
      symlinkSync("/Applications", join(mount, "Applications"));
      run("staging", "sync", []);
    } finally {
      const detach = spawnSync("hdiutil", ["detach", mount], { encoding: "utf8" });
      if (detach.status !== 0) {
        console.error(`mac app DMG detach failed, forcing: ${detach.stderr.trim()}`);
        run("detach", "hdiutil", ["detach", "-force", mount]);
      }
    }

    const created = join(workDir, "Butler.dmg");
    // LZMA: about a third smaller than UDZO; this DMG is also the update download.
    run("convert", "hdiutil", ["convert", image, "-format", "ULMO", "-o", created]);
    // hdiutil's helper can hold the created image lock indefinitely after returning.
    // Publish a fresh file so consumers never open the image the helper holds.
    copyFileSync(created, input.artifactPath, constants.COPYFILE_FICLONE);
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

function run(step: string, command: string, args: string[]): string {
  const result = spawnSync(command, args, { encoding: "utf8" });
  if (result.status !== 0) throw new Error(`mac app DMG ${step} failed: ${result.stderr.trim() || result.stdout.trim()}`);
  return result.stdout;
}
