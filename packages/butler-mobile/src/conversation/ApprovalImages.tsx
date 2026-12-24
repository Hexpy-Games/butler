import { useEffect, useState } from "react";
import { Image, StyleSheet, View } from "react-native";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { useTokens } from "@/design/useTokens";
import { Text } from "@/ds";
import { TILE_RADIUS } from "@/ds/AttachmentTiles";
import { ImageFrame } from "@/ds/ImageFrame";
import { useAppLocale } from "@/i18n";
import { assetImage, imageAspect, type ImageAsset } from "./imageOutputs";
import { useConversation } from "./live";

export function ApprovalImages({ images, mask }: { images: string[]; mask?: string | null }) {
  const t = useTokens();
  return <View style={{ flexDirection: "row", flexWrap: "wrap", gap: t.length("--space-2") }}>
    {images.map((id, index) => <ApprovalImage key={`${id}-${index}`} id={id} mask={index === 0 ? mask : undefined} />)}
  </View>;
}

function ApprovalImage({ id, mask }: { id: string; mask?: string | null }) {
  const { asset, failed } = useAsset(id), { asset: maskAsset, failed: maskFailed } = useAsset(mask);
  const [frameBroken, setFrameBroken] = useState(false);
  const [maskBroken, setMaskBroken] = useState(false);
  useEffect(() => setFrameBroken(false), [asset]);
  useEffect(() => setMaskBroken(false), [maskAsset]);
  const { access } = useConversation();
  const copy = getAppCopy(useAppLocale());
  const t = useTokens();
  return <View style={{ flexGrow: 1, flexBasis: "30%", maxWidth: t.length("--layout-basis-xs") }}>
    <View accessible accessibilityRole="image" accessibilityLabel={copy.conversation.imageTools.original}>
      <ImageFrame source={asset && access ? assetImage(asset, access, 320) : undefined}
        aspect={asset ? imageAspect(asset.width, asset.height) : "1:1"} fit="fill" onError={() => setFrameBroken(true)} />
      {/* The mask is opaque where the picture stays, so that part fades. */}
      {maskAsset && asset && access ? <Image source={assetImage(maskAsset, access, 320)} resizeMode="contain" onError={() => setMaskBroken(true)}
        style={[StyleSheet.absoluteFill, { tintColor: t.color("--color-surface-base"), opacity: 0.7, borderRadius: TILE_RADIUS }]} /> : null}
    </View>
    {failed || maskFailed || frameBroken || maskBroken
      ? <Text variant="caption" tone="secondary">{copy.conversation.imageTools.unavailable}</Text> : null}
  </View>;
}

function useAsset(id?: string | null): { asset?: ImageAsset; failed: boolean } {
  const { client } = useConversation();
  const [asset, setAsset] = useState<ImageAsset>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setAsset(undefined); setFailed(false);
    if (!client || !id) return;
    const controller = new AbortController();
    void client.request<ImageAsset>(`/message-assets/${encodeURIComponent(id)}/meta`, { signal: controller.signal })
      .then(result => { if (!controller.signal.aborted) setAsset(result); })
      .catch(() => { if (!controller.signal.aborted) setFailed(true); });
    return () => controller.abort();
  }, [client, id]);
  return { asset, failed };
}
