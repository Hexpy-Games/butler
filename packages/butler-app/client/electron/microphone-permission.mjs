import { ipcMain, systemPreferences } from "electron";
import { isSecuritySenderOrigin } from "./app-security-admin.mjs";

export function installMicrophonePermission(session, isButlerWindow, origins) {
  const allowed = (contents, origin, details) =>
    contents != null && isButlerWindow(contents) && details.isMainFrame &&
    isSecuritySenderOrigin(typeof origin === "string" ? origin.replace(/\/$/u, "") : origin, origins);

  session.setPermissionRequestHandler((contents, permission, reply, details) => {
    reply(permission !== "media" || (
      allowed(contents, details.securityOrigin, details) &&
      details.mediaTypes?.length === 1 && details.mediaTypes[0] === "audio"
    ));
  });
  session.setPermissionCheckHandler((contents, permission, origin, details) =>
    permission !== "media" || (allowed(contents, details.securityOrigin ?? origin, details) && details.mediaType === "audio"));

  ipcMain.handle("butler:microphone-access", async (event, { prompt } = {}) => {
    if (!isSecuritySenderOrigin(event.senderFrame?.origin, origins)) return "denied";
    if (process.platform !== "darwin" && process.platform !== "win32") return "granted";
    const status = systemPreferences.getMediaAccessStatus("microphone");
    if (status === "granted") return "granted";
    if (status !== "not-determined") return "denied";
    if (process.platform === "darwin" && prompt === true) {
      return await systemPreferences.askForMediaAccess("microphone") ? "granted" : "denied";
    }
    return "prompt";
  });
}
