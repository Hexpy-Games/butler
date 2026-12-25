import { View } from "react-native";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { Button, Icon, IconButton, icons, ListGroup, ListRow, Text, useTokens } from "@/ds";
import { useAppLocale } from "@/i18n";
import { usePicked } from "@/settings/rows";

export function PlanModeChip({ onRemove }: { onRemove(): void }) {
  const appCopy = getAppCopy(useAppLocale());
  const composer = appCopy.composer;
  return <Button size="sm" variant="secondary" iconStart={icons.ListChecks} iconEnd={icons.X} label={composer.planMode}
    accessibilityLabel={`${composer.planMode} ${appCopy.common.cancel}`} onPress={onRemove} />;
}

export function ProposalRevision({ title, onCancel }: { title: string; onCancel(): void }) {
  const appCopy = getAppCopy(useAppLocale());
  const composer = appCopy.composer;
  const t = useTokens();
  return <View style={{ flexDirection: "row", alignItems: "center", gap: t.length("--space-2"),
    paddingStart: t.length("--space-4"), paddingEnd: t.length("--space-2"), paddingVertical: t.length("--space-1") }}>
    <Icon glyph={icons.ListChecks} size="sm" tone="secondary" />
    <Text variant="caption" weight="medium">{composer.proposalRevise}</Text>
    <View style={{ flex: 1 }}><Text variant="caption" tone="secondary" lines={1}>{title}</Text></View>
    <IconButton size="sm" icon={icons.X} label={`${composer.proposalRevise} ${appCopy.common.cancel}`} onPress={onCancel} />
  </View>;
}

export function ResponseModeGroup({ planMode, supported, onSelect }: {
  planMode: boolean; supported: boolean | null | undefined; onSelect(planMode: boolean): void;
}) {
  const appCopy = getAppCopy(useAppLocale());
  const composer = appCopy.composer;
  const picked = usePicked();
  const description = supported === false ? composer.planModeUnsupported
    : supported === null ? appCopy.interfacePanels.controlsFailed : undefined;
  return <ListGroup label={composer.responseMode}>
    <ListRow icon={icons.MessageSquare} title={composer.normal} {...picked(!planMode, [composer.normal])} onPress={() => onSelect(false)} />
    <ListRow icon={icons.ListChecks} title={composer.planMode} disabled={!supported} description={description}
      {...picked(planMode, [composer.planMode, description])} onPress={() => onSelect(true)} />
  </ListGroup>;
}
