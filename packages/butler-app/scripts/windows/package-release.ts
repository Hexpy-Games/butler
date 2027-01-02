/** Native unsigned Squirrel release, consuming a previously built Agent. */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { windowsExecutableArchitecture } from "../../client/electron/scripts/windows-executable-architecture.mjs";
import { windowsPackageAsset } from "../../client/electron/scripts/windows-package-version.mjs";
import { stageElectronPackageSource } from "../release/electron-package-source.ts";

if (process.platform !== "win32") throw new Error("Windows release packaging requires Windows");
const root = process.cwd();
const electron = join(root, "packages/butler-app/client/electron");
const version = process.env.GITHUB_REF_NAME?.replace(/^v/u, "");
if (!version) throw new Error("GITHUB_REF_NAME is required");
const nativeAgent = process.env.BUTLER_NATIVE_AGENT_EXECUTABLE?.trim();
if (!nativeAgent) throw new Error("BUTLER_NATIVE_AGENT_EXECUTABLE is required");
const nativeManifest = join(dirname(resolve(nativeAgent)), "native-agent-manifest.json");
if (!existsSync(nativeManifest)) throw new Error(`Native Agent manifest is missing: ${nativeManifest}`);
const arch = JSON.parse(readFileSync(nativeManifest, "utf8"))?.architecture;
if (arch !== "x64" && arch !== "arm64") throw new Error("Native Agent manifest architecture must be x64 or arm64");
const out = resolve(process.argv[2] ?? "dist/release/app-windows");
const work = mkdtempSync(join(tmpdir(), "butler-squirrel-package-"));
const baseUrl = process.env.BUTLER_RELEASE_BASE_URL ??
  `https://github.com/${process.env.GITHUB_REPOSITORY ?? "Hexpy-Games/butler"}/releases/download/v${version}`;
try {
  mkdirSync(out, { recursive: true });
  const payload = join(work, "bundled-agent");
  run("node", [join(electron, "scripts/prepare-native-agent.mjs"), "win32", arch, payload]);
  const built = spawnSync(join(payload, "bin/butler-agent.exe"), ["--version"], { encoding: "utf8", env: process.env });
  if (built.status !== 0 || !built.stdout.startsWith(`butler ${version} (`)) {
    throw new Error("Bundled Agent does not match the exact App version");
  }
  const source = stageElectronPackageSource(root, join(work, "source"));
  const pkg = JSON.parse(readFileSync(join(electron, "package.json"), "utf8"));
  const renderer = join(work, "app-client");
  cpSync(process.env.BUTLER_NATIVE_UI_DIST ?? join(root, "packages/butler-app/client/ui/dist"), renderer, { recursive: true });
  run("node", [join(electron, "node_modules/@electron/packager/bin/electron-packager.mjs"), source, "Butler",
    "--platform=win32", `--arch=${arch}`, `--electron-version=${pkg.devDependencies.electron}`,
    `--out=${work}`, `--icon=${join(electron, "assets/butler.ico")}`,
    `--extra-resource=${payload}`, `--extra-resource=${renderer}`, "--overwrite", "--quiet"]);
  const app = join(work, `Butler-win32-${arch}`);
  for (const name of ["Butler.exe", "resources/bundled-agent/bin/butler-agent.exe", "resources/bundled-agent/bin/butler-sandbox.exe"]) {
    const executable = join(app, name);
    if (windowsExecutableArchitecture(executable) !== arch) throw new Error(`Expected a Windows ${arch} executable: ${executable}`);
  }
  run("node", [join(electron, "scripts/prepare-process-links.mjs"), join(app, "resources/bundled-agent/bin/butler-agent.exe")]);
  run("node", [join(root, "deploy/licenses/package-app.mjs"), app]);
  run("node", [join(electron, "scripts/create-windows-installer.mjs"),
    "--app-directory", app, "--output-directory", out,
    "--setup-exe", `ButlerSetup-${version}-${arch}.exe`, "--setup-icon", join(electron, "assets/butler.ico"), "--version", version]);
  const packages = readdirSync(out).filter(name => name.endsWith("-full.nupkg"));
  if (packages.length !== 1) throw new Error("Expected one selected full nupkg");
  if (packages[0] !== windowsPackageAsset(version, "x64")) throw new Error("Squirrel package name differs from the published name.");
  const name = windowsPackageAsset(version, arch);
  if (arch === "arm64") {
    renameSync(join(out, packages[0]!), join(out, name));
    rmSync(join(out, "RELEASES"));
  }
  run("node", [join(electron, "scripts/create-windows-portable.mjs"), app]);
  cpSync(join(work, `Butler-win32-${arch}-portable.zip`), join(out, `butler-app-${version}-windows-${arch}-portable.zip`));
  const files = readdirSync(out).filter(name => name === "RELEASES" || /\.(exe|nupkg|zip)$/u.test(name));
  const digests = new Map<string, string>();
  for (const name of files) {
    const digest = createHash("sha256").update(readFileSync(join(out, name))).digest("hex");
    digests.set(name, digest);
    writeFileSync(join(out, `${name}.sha256`), `${digest}  ${name}\n`);
  }
  writeFileSync(join(out, "app-update-manifest.json"), JSON.stringify({
    app_version: version, bundled_agent_version: version, artifacts: [{
      component: "app", product: "butler-app", platform: `windows-${arch}`, version,
      app_version: version, bundled_agent_version: version, channel: version.includes("-") ? "preview" : "stable",
      artifact_url: `${baseUrl}/${name}`, sha256: digests.get(name), package_format: "nupkg",
      payload_format: "platform-app-package", update_policy: "app-user-action", restart_policy: "restart-app",
      updater_owner: "butler-app", staging_policy: "butler-data-updates",
      activation_policy: "user-installs-app-package", rollback_policy: "not-managed-by-butler",
    }],
  }, null, 2) + "\n");
  console.log(JSON.stringify({ version, artifacts: files, unsigned: true }));
} finally {
  rmSync(work, { recursive: true, force: true });
}

function run(command: string, args: string[]) {
  const result = spawnSync(command, args, { cwd: root, env: process.env, stdio: "inherit" });
  if (result.status !== 0) throw new Error(`${command} failed (${result.status})`);
}
