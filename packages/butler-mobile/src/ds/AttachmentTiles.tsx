import { useEffect, useRef } from "react";
import { Animated, Image, Pressable, ScrollView, StyleSheet, View } from "react-native";
import { HugeiconsIcon } from "@hugeicons/react-native";
import { PILL } from "../design/tokens";
import { useTokens } from "../design/useTokens";
import { Icon } from "./Icon";
import { icons } from "./icons";
import { GlassFill } from "./internal/GlassFill";
import { run, useReducedMotion } from "./internal/motion";
import { AnimatedPressable, usePress } from "./internal/press";
import { Spinner } from "./Spinner";
import { Text } from "./Text";

export interface AttachmentTile {
  key: string;
  name: string;
  kind: "image" | "file";
  /** Image source (uri + optional headers) for kind "image". */
  image?: { uri: string; headers?: Record<string, string> };
  /** Upper-case extension ("PDF") or the localized "File". */
  extension: string;
  /** Formatted size, shown only in the "wrap" layout. */
  meta?: string;
  upload?: "uploading" | "failed";
}

export interface AttachmentTilesProps {
  items: AttachmentTile[];
  layout: "row" | "wrap";
  onOpen?: (key: string) => void;
  onRemove?: (key: string) => void;
  removeLabel?: (name: string) => string;
  uploadingLabel: string;
  failedLabel: string;
}

/**
 * Tile radius 16 is concentric with the composer (28 − 12 inner padding).
 * Owner-approved exception to the single 28 container radius: tiles are content
 * thumbnails, not wrappers (owner, 2026-11-20). This is the only place to change it.
 */
export const TILE_RADIUS = 16;
// Visible remove button; hitSlop grows it to --control-hit-target.
const REMOVE_SIZE = 28;

function Tile({ item, layout, onOpen, onRemove, removeLabel, uploadingLabel, failedLabel }: Omit<AttachmentTilesProps, "items"> & { item: AttachmentTile }) {
  const t = useTokens();
  const openable = !!onOpen && !item.upload;
  const press = usePress({ scale: true, disabled: !openable });
  const reduced = useReducedMotion();
  const enter = useRef(new Animated.Value(reduced ? 1 : 0)).current;
  useEffect(() => {
    if (reduced) { enter.setValue(1); return; }
    const animation = run(t, enter, 1, "--motion-base", "--motion-ease-standard");
    animation.start();
    return () => animation.stop();
  }, [t, enter, reduced]);
  const size = layout === "row" ? 128 : 96;
  const uploading = item.upload === "uploading";
  const failed = item.upload === "failed";
  const pill = t.length(PILL);
  const radii = { topLeft: pill, topRight: pill, bottomRight: pill, bottomLeft: pill };
  const label = [item.name, item.upload ? (uploading ? uploadingLabel : failedLabel) : undefined].filter(Boolean).join(", ");
  const body = <View accessible={!openable} accessibilityLabel={label} accessibilityState={{ busy: uploading }}
      style={{ width: "100%", height: "100%", borderRadius: TILE_RADIUS, overflow: "hidden",
        borderWidth: t.length("--border-hairline"), borderColor: t.color(failed ? "--danger" : "--color-border-strong"),
        backgroundColor: t.color("--color-surface-raised-opaque") }}>
      {item.kind === "image" && item.image ? <>
        <Image source={{ uri: item.image.uri, headers: item.image.headers }} resizeMode="cover"
          style={{ ...StyleSheet.absoluteFill, opacity: uploading ? 0.45 : 1 }} />
        {uploading ? <View style={{ ...StyleSheet.absoluteFill, alignItems: "center", justifyContent: "center" }}>
          <View style={{ width: 32, height: 32, borderRadius: pill, alignItems: "center", justifyContent: "center" }}>
            <GlassFill radii={radii} /><Spinner size={14} />
          </View>
        </View> : null}
      </> : <View style={{ flex: 1, padding: t.length("--space-2"), gap: t.length("--space-1") }}>
        <View style={{ flexDirection: "row", alignItems: "center", gap: t.length("--space-1"), paddingEnd: layout === "row" && onRemove ? REMOVE_SIZE : undefined }}>
          {uploading ? <Spinner size={14} /> : <Icon glyph={failed ? icons.AlertCircle : icons.File} size="xs" tone={failed ? "danger" : "tertiary"} />}
          <View style={{ flex: 1 }}><Text variant="caption" weight="semibold" tone={failed ? "danger" : "secondary"} lines={1}>{item.extension}</Text></View>
        </View>
        <Text variant="caption" lines={layout === "row" ? 3 : 2}>{item.name}</Text>
        {layout === "wrap" && item.meta ? <View style={{ marginTop: "auto" }}>
          <Text variant="caption" tone="tertiary" numeric="tabular">{item.meta}</Text>
        </View> : null}
      </View>}
  </View>;
  return <Animated.View style={{ width: size, height: size, opacity: enter,
    transform: [{ scale: enter.interpolate({ inputRange: [0, 1], outputRange: [0.9, 1] }) }] }}>
    {openable ? <AnimatedPressable accessibilityRole="button" accessibilityLabel={label} {...press.handlers}
      onPress={() => onOpen!(item.key)} style={[press.scaleStyle, { width: "100%", height: "100%", opacity: press.opacity,
        borderRadius: TILE_RADIUS, boxShadow: press.focused ? t.shadow("--focus-ring") : undefined }]}>{body}</AnimatedPressable> : body}
    {layout === "row" && onRemove ? <Pressable onPress={() => onRemove(item.key)}
      hitSlop={(t.length("--control-hit-target") - REMOVE_SIZE) / 2} accessibilityRole="button" accessibilityLabel={removeLabel?.(item.name)}
      style={{ position: "absolute", top: t.length("--space-2"), end: t.length("--space-2"),
        width: REMOVE_SIZE, height: REMOVE_SIZE, borderRadius: pill, alignItems: "center", justifyContent: "center" }}>
      <GlassFill radii={radii} /><HugeiconsIcon icon={icons.X} size={16} color={t.color("--text-primary")} />
    </Pressable> : null}
  </Animated.View>;
}

export function AttachmentTiles({ items, layout, ...props }: AttachmentTilesProps) {
  const t = useTokens();
  const tiles = items.map(item => <Tile key={item.key} item={item} layout={layout} {...props} />);
  const gap = t.length("--space-2");
  // Mirrors the desktop track: the input's own bottom padding sits above, --space-3 below.
  return layout === "row" ? <ScrollView horizontal showsHorizontalScrollIndicator={false}
    contentContainerStyle={{ gap, paddingTop: 0, paddingHorizontal: t.length("--space-4"), paddingBottom: t.length("--space-3") }}>
    {tiles}
  </ScrollView> : <View style={{ flexDirection: "row", flexWrap: "wrap", justifyContent: "flex-end", gap }}>{tiles}</View>;
}
