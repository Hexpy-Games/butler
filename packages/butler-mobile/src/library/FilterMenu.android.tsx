import { useState } from "react";
import { Pressable, StyleSheet, View } from "react-native";
import { Box, DropdownMenuGroup, DropdownMenuPopup, Host, SelectableDropdownMenuItem, Text as ComposeText } from "@expo/ui/jetpack-compose";
import { fillMaxSize } from "@expo/ui/jetpack-compose/modifiers";
import { Icon, icons, Text, useTokens } from "@/ds";
import { GlassFill, glassShadow } from "@/ds/internal/GlassFill";
import type { FilterMenuProps } from "./FilterMenu";
export type { FilterMenuProps } from "./FilterMenu";

export function FilterMenu({ value, onChange, label, display, options, maxWidth }: FilterMenuProps) {
  const t = useTokens();
  const chosen = value !== "";
  const [open, setOpen] = useState(false);
  const radius = 18;
  return <View style={{ maxWidth }}>
    <Pressable accessibilityRole="button" accessibilityLabel={label} accessibilityValue={{ text: display }}
      accessibilityState={{ selected: chosen }}
      onPress={() => setOpen(true)}
      style={{ flexDirection: "row", alignItems: "center", gap: t.length("--space-1"), height: 36,
        paddingHorizontal: t.length("--space-sm"), borderRadius: radius,
        borderWidth: t.length("--border-hairline"), borderColor: t.color("--tinted-glass-border"), boxShadow: glassShadow(t) }}>
      {({ pressed }) => <>
        <GlassFill radii={{ topLeft: radius, topRight: radius, bottomRight: radius, bottomLeft: radius }} />
        {pressed || chosen ? <View pointerEvents="none"
          style={[StyleSheet.absoluteFill, { borderRadius: radius, backgroundColor: t.color("--selection-strong") }]} /> : null}
        <View style={{ flexShrink: 1 }}><Text variant="caption" weight="medium" lines={1}>{display}</Text></View>
        <Icon glyph={icons.ChevronDown} size="sm" />
      </>}
    </Pressable>
    {open ? <Host style={StyleSheet.absoluteFill} pointerEvents="none" colorScheme={t.scheme}>
      <Box modifiers={[fillMaxSize()]}>
        <DropdownMenuPopup expanded={open} onDismissRequest={() => setOpen(false)}>
          <DropdownMenuGroup>
            {options.map((option, index) => <SelectableDropdownMenuItem key={option.value} selected={value === option.value}
              shapes={{ index, count: options.length }} onClick={() => { setOpen(false); onChange(option.value); }}>
              <SelectableDropdownMenuItem.Text><ComposeText>{option.label}</ComposeText></SelectableDropdownMenuItem.Text>
            </SelectableDropdownMenuItem>)}
          </DropdownMenuGroup>
        </DropdownMenuPopup>
      </Box>
    </Host> : null}
  </View>;
}
