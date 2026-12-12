import { useWindowDimensions } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useHinge } from "expo-hinge";
import { useTokens } from "@/ds";
import { splitLayout, type SplitLayout } from "./splitLayout";

export function useSplitLayout(): SplitLayout {
  const { width, height } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const t = useTokens();
  const halfOpen = useHinge()?.status === "partiallyOpen";
  return splitLayout({ width, height, halfOpen, sidebarWidth: t.length("--sidebar-width"), hairline: t.length("--border-hairline"), leadingInset: insets.left });
}
