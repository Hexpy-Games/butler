import { getAppCopy, type AppLocale } from "../../../butler-i18n/src/index.ts";
import type { LibraryItem } from "../../../butler-protocol/src/index.ts";

export function artifactMeta(item: LibraryItem, locale: AppLocale, now: Date): string {
  const extension = item.file?.safe_name.match(/\.([a-z0-9]{1,8})$/i)?.[1];
  const type = item.type ?? "other";
  const prefix = extension?.toUpperCase()
    ?? (item.kind === "output" && type === "page" ? "HTML" : getAppCopy(locale).library.types[type]);
  const date = new Date(item.updatedAt ?? item.capturedAt);
  const options: Intl.DateTimeFormatOptions = { month: "numeric", day: "numeric" };
  if (date.getFullYear() !== now.getFullYear()) options.year = "numeric";
  return `${prefix} · ${date.toLocaleDateString(locale, options)}`;
}
