// New files under %APPDATA% go to a package copy, so a profile shared with the preview install would split.
// The preview profile is read only as files and never opened by Chromium.
import { constants, copyFileSync, cpSync, existsSync, mkdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DATA_GENERATION_FILE } from "./app-data-generation.mjs";
import { RENDERER_STORAGE_MIGRATION_MARKER } from "./app-renderer-storage-migration.mjs";

export const STORE_USER_DATA_MARKER = "store-user-data-migration.json";

export function storeUserDataPath(dataRoot) {
  return join(dataRoot, "app", "electron-user-data");
}

export function copyStoreUserData(from, to) {
  try {
    const marker = join(to, STORE_USER_DATA_MARKER);
    if (existsSync(marker)) return { status: "already_migrated" };
    mkdirSync(to, { recursive: true, mode: 0o700 });

    const localStorage = join(from, "Local Storage");
    const destination = join(to, "Local Storage");
    if (statSync(localStorage, { throwIfNoEntry: false })?.isDirectory() && !existsSync(destination)) {
      cpSync(localStorage, destination, { recursive: true, errorOnExist: false, force: false });
    }
    for (const name of ["butler-native-settings.json", DATA_GENERATION_FILE, RENDERER_STORAGE_MIGRATION_MARKER]) {
      try {
        copyFileSync(join(from, name), join(to, name), constants.COPYFILE_EXCL);
      } catch (error) {
        if (error.code !== "ENOENT" && error.code !== "EEXIST") throw error;
      }
    }
    const record = { schema: "butler.store-user-data-migration.v1", completed_at: new Date().toISOString() };
    writeFileSync(marker, `${JSON.stringify(record)}\n`, { mode: 0o600 });
    return { status: "migrated" };
  } catch (error) {
    return { status: "failed", code: error.code?.toLowerCase() ?? "migration_failed" };
  }
}
