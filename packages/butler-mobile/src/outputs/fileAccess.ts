import { Image, Platform } from "react-native";
import { fetch as expoFetch } from "expo/fetch";
import { Directory, File, Paths } from "expo-file-system";
import * as Sharing from "expo-sharing";
import { openImageViewer } from "@/conversation/imageViewer";
import { fileSource, type Access } from "@/connection/access";
import { uuid } from "@/settings/format";
import { diskName, exceedsInAppView, fileMime, openedFileExpired } from "./fileTypes";

export async function readFileText(access: Access, path: string, signal?: AbortSignal): Promise<string | undefined> {
  const s = fileSource(access, path);
  const response = await expoFetch(s.uri, { headers: s.headers, signal });
  if (!response.ok) throw new Error(`http_${response.status}`);
  if (exceedsInAppView(Number.parseInt(response.headers.get("content-length") ?? "", 10))) return undefined;
  const text = await response.text();
  return exceedsInAppView(text.length) ? undefined : text;
}

export async function openImage(access: Access, path: string, title: string, share?: () => void): Promise<void> {
  const s = fileSource(access, path);
  const { width, height } = await Image.getSizeWithHeaders(s.uri, s.headers);
  openImageViewer([{ source: s, alt: title, width, height, share }], 0);
}

const opened = () => new Directory(Paths.cache, "opened-files");

/** A new directory per open, so same-named files never share a path. */
function openedDirectory(): Directory {
  const directory = new Directory(opened(), `${Date.now()}-${uuid()}`);
  directory.create({ intermediates: true });
  return directory;
}

/** Downloads under a working name and renames only when complete: a failed download never leaves an openable file. */
export async function downloadFile(access: Access, path: string, name: string, mime?: string, signal?: AbortSignal): Promise<File> {
  const source = fileSource(access, path), directory = openedDirectory();
  try {
    const file = await File.downloadFileAsync(source.uri, new File(directory, directory.name), { headers: source.headers, signal });
    file.rename(diskName(name, mime));
    return file;
  } catch (error) {
    if (directory.exists) directory.delete();
    throw error;
  }
}

export async function shareLocalFile(file: File, title: string, mime: string): Promise<void> {
  // iOS appends the MIME's own extension when it differs (photo.jpeg.jpg), so only Android gets it.
  await Sharing.shareAsync(file.uri, { dialogTitle: title, ...(Platform.OS === "android" ? { mimeType: mime } : {}) });
}

export async function shareFile(access: Access, path: string, name: string, title: string, mime?: string): Promise<void> {
  await shareLocalFile(await downloadFile(access, path, name, mime), title, fileMime(name, mime));
}

export async function shareText(name: string, text: string, title: string): Promise<void> {
  const file = new File(openedDirectory(), name);
  await file.write(text);
  await shareLocalFile(file, title, fileMime(name));
}

/** Another app may still be reading a recent file, even after Butler restarts. */
export function clearExpiredFiles(): void {
  try {
    const directory = opened();
    if (!directory.exists) return;
    for (const entry of directory.list()) if (openedFileExpired(entry.name, Date.now())) entry.delete();
  } catch {}
}

/** Unpaired: nothing from that computer stays on the phone. */
export function clearOpenedFiles(): void {
  try { const directory = opened(); if (directory.exists) directory.delete(); } catch {}
}
