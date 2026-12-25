import { createContext, useContext, useState } from "react";
import { View } from "react-native";
import type { ConversationMessage } from "../../../butler-protocol/src/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { Badge, Button, ButtonGroup, Icon, icons, Surface, Text, useTokens } from "@/ds";
import { useAppLocale } from "@/i18n";
import type { usePlanProposals } from "./usePlanProposals";

export const ProposalContext = createContext<Pick<ReturnType<typeof usePlanProposals>, "actionableId" | "accept" | "revise"> | null>(null);

export function ProposalCard({ messageId, proposal, children }: {
  messageId: string; proposal: NonNullable<ConversationMessage["plan_proposal"]>; children: React.ReactNode;
}) {
  const copy = getAppCopy(useAppLocale()).composer;
  const t = useTokens();
  const context = useContext(ProposalContext);
  return <Surface variant="card" padding="lg">
    <View style={{ gap: t.length("--space-3") }}>
      <View style={{ flexDirection: "row", alignItems: "center", gap: t.length("--space-2") }}>
        <Icon glyph={icons.ListChecks} />
        <View style={{ flex: 1 }}><Text weight="semibold" literal>{proposal.title}</Text></View>
        {proposal.status === "accepted" ? <Badge label={copy.proposalAccepted} /> : null}
      </View>
      {children}
      {context?.actionableId === messageId ? <ProposalActions messageId={messageId} accept={context.accept} revise={context.revise} /> : null}
    </View>
  </Surface>;
}

function ProposalActions({ messageId, accept, revise }: {
  messageId: string; accept(messageId: string): Promise<boolean>; revise(messageId: string): void;
}) {
  const copy = getAppCopy(useAppLocale()).composer;
  const [pending, setPending] = useState(false);
  const onAccept = async () => {
    setPending(true);
    // After an accept the card loses its buttons.
    if (!(await accept(messageId))) setPending(false);
  };
  return <ButtonGroup>
    <Button variant="default" label={copy.planAccept} loading={pending} onPress={() => { void onAccept(); }} />
    <Button variant="secondary" label={copy.proposalRevise} disabled={pending} onPress={() => revise(messageId)} />
  </ButtonGroup>;
}
