import { useEffect, useId, useRef, useState } from "react";
import { Animated, Image, StyleSheet, View, type ImageStyle } from "react-native";
import Svg, { Defs, RadialGradient, Rect, Stop } from "react-native-svg";
import type { ImageFrameAspect } from "../conversation/imageOutputs";
import { useTokens } from "../design/useTokens";
import { TILE_RADIUS } from "./AttachmentTiles";
import { Icon } from "./Icon";
import { icons, type IconGlyph } from "./icons";
import { run, useReducedMotion } from "./internal/motion";

export function ImageFrame({ source, aspect, fit, onError, placeholderIcon = icons.Image }: {
  source?: { uri: string; headers: Record<string, string> }; aspect: ImageFrameAspect | "4:3"; fit: "fill" | "matte" | "cover";
  onError?: () => void; placeholderIcon?: IconGlyph;
}) {
  const t = useTokens();
  const reduced = useReducedMotion();
  const [failed, setFailed] = useState(false);
  const [ratio, setRatio] = useState<number>();
  const opacity = useRef(new Animated.Value(0)).current;
  const placeholder = !source || failed;
  const [w, h] = aspect.split(":").map(Number);
  const gradient = useId();
  useEffect(() => { setFailed(false); setRatio(undefined); opacity.setValue(0); }, [source?.uri, opacity]);
  useEffect(() => {
    if (!placeholder) return;
    if (reduced) { opacity.setValue(1); return; }
    const animation = run(t, opacity, 1, "--motion-slow", "--motion-ease-decelerate");
    animation.start();
    return () => animation.stop();
  }, [placeholder, reduced, opacity, t]);
  const loaded = () => {
    if (reduced) opacity.setValue(1);
    else run(t, opacity, 1, "--motion-slow", "--motion-ease-decelerate").start();
  };
  const inset = fit === "matte" ? t.length("--space-md") : 0;
  const cover = fit === "cover";
  let coverStyle: ImageStyle = StyleSheet.absoluteFill;
  if (ratio !== undefined) {
    coverStyle = ratio > w / h
      ? { height: "100%", aspectRatio: ratio, alignSelf: "center" }
      : { width: "100%", aspectRatio: ratio };
  }
  return <View accessibilityElementsHidden style={{ aspectRatio: w / h, borderRadius: TILE_RADIUS,
    overflow: "hidden", backgroundColor: t.color("--muted"),
    ...(cover ? { borderWidth: t.length("--border-hairline"), borderColor: t.color("--line") } : {}) }}>
    {placeholder ? <Animated.View style={[StyleSheet.absoluteFill, { opacity, alignItems: "center", justifyContent: "center" }]}>
      <Svg style={StyleSheet.absoluteFill} width="100%" height="100%">
        <Defs><RadialGradient id={gradient} cx="50%" cy="45%" r="100%">
          <Stop offset={0} stopColor={t.color("--accent")} stopOpacity={0.1} />
          <Stop offset={0.72} stopColor={t.color("--accent")} stopOpacity={0} />
        </RadialGradient></Defs>
        <Rect width="100%" height="100%" fill={`url(#${gradient})`} />
      </Svg>
      <Icon glyph={placeholderIcon} size="xl" tone="tertiary" />
    </Animated.View> : <Animated.View style={cover
      ? [StyleSheet.absoluteFill, { opacity: reduced ? 1 : opacity, overflow: "hidden", alignItems: "center" }]
      : { position: "absolute", top: inset, right: inset, bottom: inset, left: inset,
        opacity: reduced ? 1 : opacity, borderRadius: fit === "matte" ? TILE_RADIUS / 2 : 0,
        borderWidth: fit === "matte" ? t.length("--border-hairline") : 0, borderColor: t.color("--line"),
        boxShadow: fit === "matte" ? t.shadow("--browser-card-shadow") : undefined }}>
      <Image source={source} resizeMode={cover ? "cover" : "contain"}
        style={cover ? coverStyle : [StyleSheet.absoluteFill, { borderRadius: fit === "matte" ? TILE_RADIUS / 2 : 0 }]}
        onLoad={event => {
          const { width, height } = event.nativeEvent.source;
          setRatio(width / height);
          loaded();
        }} onError={() => { opacity.setValue(0); setFailed(true); onError?.(); }} />
    </Animated.View>}
  </View>;
}
