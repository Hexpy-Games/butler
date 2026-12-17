export const STORE_USER_DATA_MARKER: "store-user-data-migration.json";

export function storeUserDataPath(dataRoot: string): string;

export function copyStoreUserData(from: string, to: string):
  | { status: "already_migrated" }
  | { status: "migrated" }
  | { status: "failed"; code: string };
