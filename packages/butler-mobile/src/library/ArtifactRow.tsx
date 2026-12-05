import { useState } from "react";
import { Pressable, View } from "react-native";
import { getAppCopy, type AppLocale } from "../../../butler-i18n/src/index.ts";
import type { LibraryItem } from "../../../butler-protocol/src/index.ts";
import { fileSource, type Access } from "@/connection/access";
import { Badge, Icon, icons, ImageFrame, Text, useTokens } from "@/ds";
import { GroupDivider, GROUP_INNER_GAP } from "@/ds/internal/listGroup";
import { usePress } from "@/ds/internal/press";
import { artifactMeta } from "./artifactMeta";

const kindIcons = { document: icons.FileText, image: icons.Image, video: icons.Video, page: icons.Browser, other: icons.File };

export function ArtifactRow({ item, access, locale, now, onPress, onLongPress }: {
  item: LibraryItem; access: Access | null; locale: AppLocale; now: Date; onPress?: () => void; onLongPress: () => void;
}) {
  const t = useTokens();
  const press = usePress({ scale: false });
  const [failed, setFailed] = useState<{ preview?: string; file?: string }>({});
  const preview = access && item.previewKey ? fileSource(access, "/library/previews/" + item.previewKey) : undefined;
  const file = access && item.type === "image" && item.file?.url ? fileSource(access, item.file.url) : undefined;
  const showPreview = preview && preview.uri !== failed.preview;
  const source = showPreview ? preview : file && file.uri !== failed.file ? file : undefined;
  const meta = artifactMeta(item, locale, now);
  const version = item.revisions?.length ?? 0;
  const revisionLabel = version > 1 ? `${getAppCopy(locale).artifacts.revision} ${version}` : undefined;
  const shared = item.published && item.published.access !== "owner";
  const pad = t.length("--space-5");
  return <Pressable
    accessibilityRole="button"
    accessibilityLabel={[item.title, meta, revisionLabel].filter(Boolean).join(", ")}
    accessibilityActions={[{ name: "longpress" }]}
    onAccessibilityAction={event => { if (event.nativeEvent.actionName === "longpress") onLongPress(); }}
    onPress={onPress}
    onLongPress={onLongPress}
    {...press.handlers}
    style={{ flexDirection: "row", alignItems: "flex-start", paddingHorizontal: pad,
      paddingVertical: t.length("--space-4"), gap: GROUP_INNER_GAP,
      backgroundColor: press.pressed ? t.color("--selection-strong") : undefined,
      boxShadow: press.focused ? t.shadow("--focus-ring").map(shadow => ({ ...shadow, inset: true })) : undefined }}>
    <GroupDivider inset={pad + 88 + GROUP_INNER_GAP} />
    <View style={{ width: 88, height: 66 }}>
      <ImageFrame source={source} aspect="4:3" fit="cover" placeholderIcon={kindIcons[item.type ?? "other"]}
        onError={() => setFailed(old => ({ ...old, [showPreview ? "preview" : "file"]: source?.uri }))} />
    </View>
    <View style={{ flex: 1, gap: t.length("--space-xs") }}>
      <Text lines={2}>{item.title}</Text>
      <Text variant="caption" tone="secondary" lines={1}>{meta}</Text>
    </View>
    {version > 1 || shared ? <View style={{ flexDirection: "row", alignItems: "center", gap: t.length("--space-2") }}>
      {revisionLabel ? <View accessible accessibilityRole="text" accessibilityLabel={revisionLabel}>
        <Badge label={`v${version}`} />
      </View> : null}
      {shared ? <Icon glyph={icons.Globe2} tone="secondary" /> : null}
    </View> : null}
  </Pressable>;
}
