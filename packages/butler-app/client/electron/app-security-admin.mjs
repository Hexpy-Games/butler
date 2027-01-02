import { readFileSync } from "node:fs";
import { join } from "node:path";

// Settings → Security (#229) calls carry an admin credential next to the
// bearer token: header-less forwarders (ssh -L, socat, tailscale serve) make
// remote requests look local, so the gateway no longer trusts loopback alone.
// The names below follow #275 (`local_admin.rs`, `ADMIN_CREDENTIAL_HEADER`).

/** The admin credential file, relative to the data folder (0600, created by the Agent, never shown). */
export const APP_LOCAL_ADMIN_FILE = ["app", "runtime", "auth", "local-admin.json"];
/** The file is valid only with exactly this schema. */
export const APP_LOCAL_ADMIN_SCHEMA = "butler.app-local-admin.v1";
/** The field of that file holding the credential. */
export const APP_LOCAL_ADMIN_FIELD = "secret";
/** Shorter secrets count as missing, as in the Agent. */
export const APP_LOCAL_ADMIN_MIN_LENGTH = 32;
/** The request header that carries it (lower case, as fetch sends it). */
export const APP_ADMIN_HEADER = "x-butler-admin";

const APP_PROTOCOL_VERSION = "butler.app.v1";
const BRIDGE_ERROR_SCHEMA = "butler.app.bridge-error.v1";
const SAFE_CODE = /^[a-z][a-z0-9_]{1,63}$/u;
const HEADER_VALUE = /^[\x21-\x7e]+$/u;

/** The only calls that carry the admin credential, by bridge route. */
const SECURITY_ROUTES = Object.freeze({
  getHooks: { method: "GET", path: "/hooks" },
  saveHooks: { method: "PUT", path: "/hooks" },
  getHookRuns: { method: "GET", path: "/hooks/runs" },
  testHook: { method: "POST", path: "/hooks", hook: true },
  listOauthCredentials: { method: "GET", path: "/security/oauth" },
  removeOauthCredential: { method: "DELETE", path: "/security/oauth", credential: true },
  getSecurity: { method: "GET", path: "/security" },
  setTunnel: { method: "PUT", path: "/security/tunnel", payload: true },
  issuePairingCode: { method: "POST", path: "/security/pairing" },
  getPairingStatus: { method: "GET", path: "/security/pairing" },
  decidePairing: { method: "POST", path: "/security/pairing/decision", payload: true },
  listPairedDevices: { method: "GET", path: "/security/devices" },
  revokePairedDevice: { method: "DELETE", path: "/security/devices", device: true },
  revokeAllPairedDevices: { method: "DELETE", path: "/security/devices" },
  rotateConnectionCode: { method: "POST", path: "/security/connection-code/rotate" },
  // PATCH /settings only when it carries `security`; other settings go
  // through the preload as before.
  updateSecuritySettings: { method: "PATCH", path: "/settings" },
  getButlerAccount: { method: "GET", path: "/setup/butler-account" },
  postButlerAccount: { method: "POST", path: "/setup/butler-account", payload: true },
  getCanonOnline: { method: "GET", path: "/setup/canon-online" },
  postCanonOnline: { method: "POST", path: "/setup/canon-online", payload: true },
  signOutButlerAccount: { method: "DELETE", path: "/setup/butler-account" },
  listButlerAccountDevices: { method: "GET", path: "/setup/butler-account/devices" },
  revokeButlerAccountDevice: { method: "DELETE", path: "/setup/butler-account/devices", credential: true },
  getButlerBackup: { method: "GET", path: "/setup/butler-backup" },
  postButlerBackup: { method: "POST", path: "/setup/butler-backup", payload: true },
  // Connections: the mail password passes through main to the Agent's keychain store only.
  listPlugins: { method: "GET", path: "/plugins" },
  inspectBundledPlugin: { method: "POST", path: "/plugins/inspect", payload: true, bundled: true },
  installPlugin: { method: "POST", path: "/plugins/install", payload: true },
  checkPlugin: { method: "POST", path: "/plugins", plugin: true, suffix: "/check", payload: true },
  updatePlugin: { method: "POST", path: "/plugins", plugin: true, suffix: "/update", payload: true },
  listConnectors: { method: "GET", path: "/connectors" },
  addConnectorAccount: { method: "POST", path: "/connectors", connector: true, payload: true },
  retryConnectorAccount: { method: "POST", path: "/connectors", connector: true, account: true, suffix: "/retry", payload: true },
  removeConnectorAccount: { method: "DELETE", path: "/connectors", connector: true, account: true, revision: true },
  listConnectorRules: { method: "GET", path: "/connector-rules" },
  deleteConnectorRule: { method: "DELETE", path: "/connector-rules", rule: true },
  // Sign-ins: passwords pass through main to the Agent's keychain store only.
  listSignIns: { method: "GET", path: "/security/signins" },
  addSignIn: { method: "POST", path: "/security/signins", payload: true },
  saveSignIn: { method: "POST", path: "/security/signins", payload: true },
  signInAccounts: { method: "POST", path: "/security/signins/accounts", payload: true },
  signInFillToken: { method: "POST", path: "/security/signins/fill", payload: true },
  signInOffer: { method: "POST", path: "/security/signins/offer", payload: true },
  updateSignIn: { method: "PATCH", path: "/security/signins", entry: true, payload: true },
  deleteSignIn: { method: "DELETE", path: "/security/signins", entry: true },
  updateSignInSite: { method: "POST", path: "/security/signins/site", payload: true },
  // Other computers: the SSH registry and its remote sign-in, local admin only.
  listComputers: { method: "GET", path: "/computers" },
  checkComputerHostKey: { method: "POST", path: "/computers/host-key", payload: true },
  stashComputerPassword: { method: "POST", path: "/computers/password", payload: true },
  addComputer: { method: "POST", path: "/computers", payload: true },
  deleteComputer: { method: "DELETE", path: "/computers", entry: true },
  startComputer: { method: "POST", path: "/computers", entry: true, suffix: "/start" },
  getComputerConnection: { method: "GET", path: "/computers", entry: true, suffix: "/connection" },
  reconnectComputer: { method: "POST", path: "/computers", entry: true, suffix: "/reconnect" },
  updateComputerModel: { method: "PATCH", path: "/computers", entry: true, payload: true },
  editComputer: { method: "PUT", path: "/computers", entry: true, payload: true },
  startComputerOauth: { method: "POST", path: "/computers", entry: true, suffix: "/oauth/start", payload: true },
  getComputerOauth: { method: "GET", path: "/computers", entry: true, flow: true },
  cancelComputerOauth: { method: "POST", path: "/computers", entry: true, flow: true, suffix: "/cancel" },
  listImportSources: { method: "GET", path: "/security/browser-import/sources" },
  previewImport: { method: "POST", path: "/security/browser-import/preview", payload: true },
  runImport: { method: "POST", path: "/security/browser-import/run", payload: true },
  startBrowserImport: { method: "POST", path: "/security/browser-import/start", payload: true },
  undoBrowserImport: { method: "POST", path: "/security/browser-import/undo", payload: true },
  pickBrowserImportFolder: { method: "POST", path: "/security/browser-import/folder", payload: true },
  openBrowserImportDiskAccess: { method: "POST", path: "/security/browser-import/disk-access", payload: true },
  beginBrowserPasswordExport: { method: "POST", path: "/security/browser-import/export", payload: true },
  pollBrowserPasswordExport: { method: "POST", path: "/security/browser-import/export/poll", payload: true },
  chooseBrowserPasswordExport: { method: "POST", path: "/security/browser-import/export/file", payload: true },
  deleteBrowserPasswordExport: { method: "POST", path: "/security/browser-import/export/delete", payload: true },
  cancelBrowserPasswordExport: { method: "POST", path: "/security/browser-import/export/cancel", payload: true },
  listAgentImportSources: { method: "GET", path: "/security/agent-import/sources", query: ["include_sessions"] },
  startAgentImport: { method: "POST", path: "/security/agent-import/start", payload: true },
  undoAgentImport: { method: "POST", path: "/security/agent-import/undo", payload: true },
  listSessionImports: { method: "GET", path: "/security/agent-import/sessions", query: ["source", "days"] },
  readSessionImportRun: { method: "GET", path: "/security/agent-import/sessions/run", query: ["source"] },
  startSessionImport: { method: "POST", path: "/security/agent-import/sessions/start", payload: true },
  stopSessionImport: { method: "POST", path: "/security/agent-import/sessions/stop" },
  undoSessionImport: { method: "POST", path: "/security/agent-import/sessions/undo", payload: true },
  renewButlerVault: { method: "POST", path: "/setup/butler-vault/renew" },
  // Payment methods and autofill details: card and identity numbers pass through main to the Agent's keychain store only.
  listVault: { method: "GET", path: "/security/vault" },
  addCard: { method: "POST", path: "/security/vault/cards", payload: true },
  addProfile: { method: "POST", path: "/security/vault/profiles", payload: true },
  updateCard: { method: "PATCH", path: "/security/vault/cards", entry: true, payload: true },
  updateProfile: { method: "PATCH", path: "/security/vault/profiles", entry: true, payload: true },
  deleteCard: { method: "DELETE", path: "/security/vault/cards", entry: true },
  deleteProfile: { method: "DELETE", path: "/security/vault/profiles", entry: true },
  setCardSite: { method: "POST", path: "/security/vault/cards", entry: true, suffix: "/sites", payload: true },
  setProfileSite: { method: "POST", path: "/security/vault/profiles", entry: true, suffix: "/sites", payload: true },
  revealProfile: { method: "POST", path: "/security/vault/profiles", entry: true, suffix: "/reveal", payload: true },
  revealCard: { method: "POST", path: "/security/vault/cards", entry: true, suffix: "/reveal", payload: true },
  setPurchaseSite: { method: "POST", path: "/security/vault/purchase-sites", payload: true },
});
const ENTRY_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu;

/**
 * Only the app's own renderer may ask main for a security call:
 * `app://butler`, plus the dev UI origin in dev.
 */
export function isSecuritySenderOrigin(origin, { appOrigin, devOrigin = null }) {
  return typeof origin === "string" && (origin === appOrigin || (devOrigin !== null && origin === devOrigin));
}

export function appLocalAdminPath(butlerData) {
  return join(butlerData, ...APP_LOCAL_ADMIN_FILE);
}

/**
 * The admin credential, or null when the file is missing or invalid (an
 * Agent older than #275). Read on every security call, so Retry picks up a
 * file the Agent created later. It does not change when the connection
 * code rotates. Main only: never log it or pass it to the renderer.
 */
export function readAppLocalAdmin({ butlerData }) {
  try {
    const stored = JSON.parse(readFileSync(appLocalAdminPath(butlerData), "utf8"));
    const value = stored?.[APP_LOCAL_ADMIN_FIELD];
    return stored?.schema === APP_LOCAL_ADMIN_SCHEMA &&
      typeof value === "string" &&
      value.length >= APP_LOCAL_ADMIN_MIN_LENGTH &&
      HEADER_VALUE.test(value)
      ? value
      : null;
  } catch {
    return null;
  }
}

/**
 * Sends one security route from main with the bearer token and, when there
 * is one, the admin credential. Answers the preload's bridge envelope: the
 * data, or a bounded error code and status (never response text or headers).
 * `authHeaders` is read after `ensureReady`, which may have re-read a token
 * rotated elsewhere. `onRotated` runs after a successful rotation (the
 * token re-read).
 */
export async function requestSecurityRoute(
  input,
  { ensureReady, fetch, serverUrl, authHeaders, adminCredential, onRotated = () => {} },
) {
  const route = typeof input?.route === "string" && Object.hasOwn(SECURITY_ROUTES, input.route)
    ? SECURITY_ROUTES[input.route]
    : null;
  const deviceId = input?.body?.deviceId;
  if (route?.device && (typeof deviceId !== "string" || !/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu.test(deviceId))) {
    return failure("invalid_request");
  }
  const hookId = input?.body?.hookId;
  if (route?.hook && (typeof hookId !== "string" || !/^[a-z0-9_-]{1,128}$/iu.test(hookId))) return failure("invalid_request");
  const entryId = input?.body?.id;
  if (route?.entry && (typeof entryId !== "string" || !ENTRY_ID.test(entryId))) return failure("invalid_request");
  const flow = input?.body?.flow;
  if (route?.flow && (typeof flow !== "string" || !/^[A-Za-z0-9_-]{1,128}$/u.test(flow))) return failure("invalid_request");
  const credentialId = input?.body?.id;
  if (route?.credential && (typeof credentialId !== "string" || !/^[a-z0-9_-]{1,128}$/iu.test(credentialId))) return failure("invalid_request");
  const payload = input?.body?.payload;
  if (route?.payload && (typeof payload !== "object" || payload === null)) return failure("invalid_request");
  const plugin = input?.body?.plugin, connector = input?.body?.connector, account = input?.body?.account, revision = input?.body?.revision, rule = input?.body?.rule;
  if (route?.bundled && (Object.keys(payload).length !== 1 || typeof payload.bundled !== "string" || !/^[a-z0-9-]{1,64}$/u.test(payload.bundled))) return failure("invalid_request");
  if (route?.plugin && (typeof plugin !== "string" || !/^[a-z0-9-]{1,64}$/u.test(plugin))) return failure("invalid_request");
  if (route?.connector && (typeof connector !== "string" || !/^[a-z0-9_-]{1,64}\/[a-z0-9_-]{1,64}$/u.test(connector))) return failure("invalid_request");
  if (route?.account && (typeof account !== "string" || !/^acct-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu.test(account))) return failure("invalid_request");
  if (route?.revision && (!Number.isSafeInteger(revision) || revision < 0)) return failure("invalid_request");
  if (route?.rule && (typeof rule !== "string" || !/^rule-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/iu.test(rule))) return failure("invalid_request");
  const path = route?.connector ? `${route.path}/${connector}/accounts${route.account ? `/${account}${route.suffix ?? ""}` : ""}${route.revision ? `?revision=${revision}` : ""}` : route?.plugin ? `${route.path}/${plugin}${route.suffix}` : route?.rule ? `${route.path}/${rule}` : route?.credential ? `${route.path}/${encodeURIComponent(credentialId)}` : route?.hook ? `${route.path}/${hookId}/test` : route?.device ? `${route.path}/${encodeURIComponent(deviceId)}` : route?.entry ? `${route.path}/${entryId}${route.flow ? `/oauth/${flow}` : ""}${route.suffix ?? ""}` : route?.path;
  const security = input?.body?.security;
  const needsBody = input?.route === "updateSecuritySettings" || input?.route === "saveHooks" || route?.hook || route?.payload;
  if (!route || (input?.route === "updateSecuritySettings" && (typeof security !== "object" || security === null))) {
    return failure("invalid_request");
  }
  try {
    await ensureReady();
    const bearer = await authHeaders();
    const url = new URL(path, serverUrl);
    for (const key of route.query ?? []) {
      const value = input.body?.[key];
      if (typeof value === "string") url.searchParams.set(key, value);
    }
    if (input?.route === "deleteComputer" && input.body.force === true) url.searchParams.set("force", "true");
    const response = await fetch(url, {
      method: route.method,
      headers: {
        ...(needsBody ? { "content-type": "application/json" } : {}),
        ...bearer,
        ...(adminCredential ? { [APP_ADMIN_HEADER]: adminCredential } : {}),
      },
      ...(needsBody ? { body: JSON.stringify(route?.payload ? payload : input?.route === "saveHooks" ? input.body : route?.hook ? {} : { security }) } : {}),
    });
    const body = await response.json().catch(() => null);
    if (!response.ok) return failure(body?.error?.code, response.status);
    if (body?.protocol_version !== APP_PROTOCOL_VERSION) return failure("invalid_protocol", response.status);
    if (input.route === "rotateConnectionCode") onRotated();
    return { ok: true, data: body.data };
  } catch (error) {
    return failure(error?.code);
  }
}

function failure(code, status) {
  const safeStatus = Number.isSafeInteger(status) && status >= 100 && status <= 599 ? status : undefined;
  return {
    ok: false,
    error: {
      schema: BRIDGE_ERROR_SCHEMA,
      code: typeof code === "string" && SAFE_CODE.test(code) ? code : "request_failed",
      ...(safeStatus === undefined ? {} : { status: safeStatus }),
    },
  };
}
