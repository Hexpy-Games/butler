import { StyleSheet, useWindowDimensions, View } from "react-native";
import { Host, HStack, Image, Menu, Picker, Text } from "@expo/ui/swift-ui";
import {
  accessibilityLabel, accessibilityValue, buttonStyle, contentShape, dynamicTypeSize, font, foregroundStyle, frame,
  imageScale, lineLimit, menuIndicator, menuStyle, padding, pickerStyle, shapes, tag,
} from "@expo/ui/swift-ui/modifiers";
import { useTokens } from "@/ds";
import { GlassFill, glassShadow, liquidGlass } from "@/ds/internal/GlassFill";
import { textStyle, variantMaxScale } from "@/ds/internal/typography";

export interface FilterMenuProps {
  /** An empty string means no filter (the 전체 option). */
  value: string;
  onChange(value: string): void;
  label: string;
  display: string;
  options: { value: string; label: string }[];
  maxWidth: number;
}

export function FilterMenu({ value, onChange, label, display, options, maxWidth }: FilterMenuProps) {
  const t = useTokens();
  const chosen = value !== "";
  const { fontScale } = useWindowDimensions();
  const size = t.length("--typo-caption-size") * Math.min(fontScale, variantMaxScale("caption"));
  const caption = font({ family: textStyle(t, "caption", "medium").fontFamily, size, weight: "medium" });
  const radius = 18;
  const border = liquidGlass ? 0 : t.length("--border-hairline");
  const inset = t.length("--space-sm");
  const height = 36 - 2 * border;
  const trigger = <HStack spacing={t.length("--space-1")}
    modifiers={[dynamicTypeSize("large"), foregroundStyle(t.color("--text-primary")), padding({ leading: inset, trailing: inset }),
      frame({ maxWidth: maxWidth - 2 * border, minHeight: height, maxHeight: height }), contentShape(shapes.rectangle())]}>
    <Text modifiers={[caption, lineLimit(1)]}>{display}</Text>
    <Image systemName="chevron.down" modifiers={[caption, imageScale("small")]} />
  </HStack>;
  return <View style={{ borderRadius: radius, borderWidth: border, borderColor: t.color("--tinted-glass-border"), boxShadow: glassShadow(t) }}>
    <GlassFill radii={{ topLeft: radius, topRight: radius, bottomRight: radius, bottomLeft: radius }} />
    {chosen ? <View pointerEvents="none"
      style={[StyleSheet.absoluteFill, { borderRadius: radius - border, backgroundColor: t.color("--selection-strong") }]} /> : null}
    <Host matchContents colorScheme={t.scheme}>
      <Menu label={trigger} modifiers={[menuStyle("button"), buttonStyle("plain"), menuIndicator("hidden"), accessibilityLabel(label), accessibilityValue(display)]}>
        <Picker selection={value} onSelectionChange={onChange} modifiers={[pickerStyle("inline")]}>
          {options.map(option => <Text key={option.value} modifiers={[tag(option.value)]}>{option.label}</Text>)}
        </Picker>
      </Menu>
    </Host>
  </View>;
}
