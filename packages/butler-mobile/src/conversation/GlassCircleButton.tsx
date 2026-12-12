import type { ComponentProps } from "react";
import { Pressable } from "react-native";
import { Button as NativeButton, Host, Image } from "@expo/ui/swift-ui";
import { accessibilityLabel, buttonBorderShape, buttonStyle, disabled as disabledModifier, font, foregroundStyle, frame } from "@expo/ui/swift-ui/modifiers";
import { HugeiconsIcon } from "@hugeicons/react-native";
import { useTokens, type IconGlyph } from "@/ds";
import { GlassFill, liquidGlass, glassShadow } from "@/ds/internal/GlassFill";

export function GlassCircleButton({ systemName, icon, label, onPress, disabled }: {
  systemName: NonNullable<ComponentProps<typeof Image>["systemName"]>; icon: IconGlyph; label: string; onPress(): void; disabled?: boolean;
}) {
  const t = useTokens();
  const button = t.length("--control-hit-target");
  const pill = button / 2;
  const color = t.color(disabled ? "--color-text-disabled" : "--text-primary");
  return liquidGlass
    ? <Host matchContents colorScheme={t.scheme}>
        <NativeButton onPress={onPress} modifiers={[buttonStyle("glass"), buttonBorderShape("circle"), accessibilityLabel(label), disabledModifier(!!disabled)]}>
          <Image systemName={systemName} modifiers={[font({ size: t.length("--titlebar-action-icon-size"), weight: "medium" }), foregroundStyle(color),
            frame({ width: button - 2 * t.length("--space-sm"), height: button - 2 * t.length("--space-sm") })]} />
        </NativeButton>
      </Host>
    : <Pressable accessibilityRole="button" accessibilityLabel={label} onPress={onPress} disabled={disabled}
        style={({ pressed }) => ({ width: button, height: button, borderRadius: pill, alignItems: "center", justifyContent: "center", opacity: pressed ? 0.6 : 1,
          borderWidth: liquidGlass ? 0 : t.length("--border-hairline"), borderColor: t.color("--tinted-glass-border"), boxShadow: glassShadow(t) })}>
        <GlassFill radii={{ topLeft: pill, topRight: pill, bottomRight: pill, bottomLeft: pill }} />
        <HugeiconsIcon icon={icon} size={t.length("--titlebar-action-icon-size")} color={color} />
      </Pressable>;
}
