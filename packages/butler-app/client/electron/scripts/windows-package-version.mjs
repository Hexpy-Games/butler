/** electron-winstaller strips dots from prereleases. Keep lexical NuGet order. */
export function windowsPackageVersion(exact) {
  const match = /^(\d+\.\d+\.\d+)(?:-preview\.(0|[1-9]\d{0,9}))?$/u.exec(exact);
  if (!match) throw new Error("Windows packages require a stable or preview.N version");
  return match[2] === undefined ? match[1] : `${match[1]}-preview${match[2].padStart(10, "0")}`;
}

// Squirrel gives both architectures the x64 name, and release assets share one namespace.
export function windowsPackageAsset(exact, arch) {
  if (arch !== "x64" && arch !== "arm64") throw new Error(`Unsupported Windows package architecture: ${arch}`);
  return `butler-app-${windowsPackageVersion(exact)}${arch === "arm64" ? "-arm64" : ""}-full.nupkg`;
}
