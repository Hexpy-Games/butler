import { useAppLocale } from "@/app/copy.ts";
import { appCopy } from "@/app/copy.ts";
import type { ApprovalActionKind } from "@/app/approvalRequest.ts";
import { visibleCode, visibleText } from "@/app/visibleText.ts";
import type { ApprovalRisk } from "@/app/types.ts";
import {
  ImageIcon, Pencil, Button, ButtonContainer, Clock3, ComposerDecisionPanel, Folder, GitBranch, Globe2, ListChecks, McpServer,
  MessageSquarePlus, RefreshCcw, ShieldCheck, SplitButton, Tag, Terminal, Typo, type TagTone,
} from "@/butler-ds";
import type { ComposerAuthorityDecision } from "./useComposerAuthorityDecision";
import { ComposerBrowserHandoffSurface } from "./ComposerBrowserHandoffSurface";

/** What the request touches, at a glance: a folder for file edits (as in the README demo), a terminal for commands. */
const KIND_ICONS: Record<ApprovalActionKind, typeof ShieldCheck> = {
  generate_image: ImageIcon, edit_image: Pencil, edit_files: Folder, run_command: Terminal, network_command: Globe2, web_request: Globe2, use_connector: McpServer,
  manage_schedule: Clock3, update_project: ListChecks, start_conversation: MessageSquarePlus,
  restart_service: RefreshCcw, create_worktree: GitBranch, switch_folder: Folder, other: ShieldCheck,
};
const RISK_TONES: Record<ApprovalRisk, TagTone> = { low: "neutral", medium: "warning", high: "danger" };

/**
 * Display only. Every line, the title included, is the exact action: never shortened, only made
 * unambiguous. Hidden and reflowing characters show as escapes, and each line is its own left-to-right
 * isolate (which limits, but does not stop, bidi reordering). A short run of spaces keeps its width; a
 * long one shows as a count, so padding cannot push the rest of a line out of view.
 * A command body sits in the panel's code frame instead: its spaces, tabs and newlines stay real, and
 * padding that pushes the rest sideways shows as the frame's horizontal scroll and edge fade.
 */
function approvalText(text: string, as: "text" | "code") {
  if (as === "code") return <bdi dir="ltr">{visibleCode(text)}</bdi>;
  const escaped = visibleText(text).replace(/ {5,}/gu, (run) => `‹U+0020×${run.length}›`);
  // A run of spaces collapses under normal wrapping; a no-break space keeps each one's width (a real one is escaped above).
  const shown = escaped.replace(/ (?= )|^ | $/gu, "\u00A0");
  return <bdi dir="ltr">{shown}</bdi>;
}

export function ComposerAuthorityDecisionSurface({ decision, placement }: { placement?: "composer" | "conversation"; decision: ComposerAuthorityDecision }) {
  useAppLocale();
  const { handoff } = decision;
  if (handoff) return <ComposerBrowserHandoffSurface key={handoff.inputKey} placement={placement} decision={{ ...decision, handoff }} />;
  const Icon = KIND_ICONS[decision.actionKind];
  return <ComposerDecisionPanel
    placement={placement}
    media={decision.media}
    icon={<Icon aria-hidden="true" size="lg" />}
    eyebrow={appCopy.composer.permission}
    title={decision.title}
    details={decision.details}
    renderText={approvalText}
    literal
    // No clamp: a long card scrolls in the details area, so Allow never sits over hidden text.
    onOpen={decision.onOpenSource}
    error={decision.error}
    aside={<>
      {decision.risk ? <Tag tone={RISK_TONES[decision.risk] ?? "danger"} data-test-class="approval-risk">
        {appCopy.interfaceTemplates.approvalRequest.risk[decision.risk]}
      </Tag> : null}
      {decision.pendingCount > 1 ? <Typo.Caption>+{decision.pendingCount - 1}</Typo.Caption> : null}
    </>}
    data-test-class="composer-authority-decision"
    actions={(complete) => <ButtonContainer size="sm" justify="end">
      {decision.rulePrefixes?.length ? <SplitButton
        size="sm" variant="outline" text={appCopy.interfaceDetails.deny} disabled={decision.pending}
        onClick={() => complete(decision.onDeny)} menuLabel={appCopy.interfaceDetails.denyScope} menuSide="top"
        items={[{ key: "always", label: appCopy.interfaceDetails.denyAlways,
          description: [decision.ruleText ?? "", appCopy.interfaceDetails.denyAlwaysDescription],
          onSelect: () => complete(decision.onDenyAlways ?? decision.onDeny),
        }]} />
      : <Button type="button" size="sm" variant="secondary" disabled={decision.pending} onClick={() => complete(decision.onDeny)}>{appCopy.interfaceDetails.deny}</Button>}
      {decision.proposal ? <Button type="button" size="sm" disabled={decision.pending} onClick={() => complete(decision.onAllow)}>
        {appCopy.interfaceDetails.addRule}
      </Button> : <SplitButton size="sm" text={decision.allowSite ? appCopy.interfaceDetails.allowInChat : appCopy.interfaceDetails.allowOnce} disabled={decision.pending} onClick={() => complete(decision.onAllow)}
        menuLabel={appCopy.interfaceDetails.allowScope} menuSide="top"
        items={decision.allowSite ? [{
          key: "site", label: decision.allowSite === "payment" ? appCopy.interfaceDetails.allowPaymentSite : appCopy.interfaceDetails.allowSite,
          description: decision.allowSite === "signed_in" ? appCopy.interfaceDetails.allowSiteDescription : undefined,
          onSelect: () => complete(decision.onAllowSite ?? decision.onAllow),
        }] : [{
          key: "conversation", label: appCopy.interfaceDetails.allowConversation, disabled: !decision.scope,
          description: [decision.conversationScope, appCopy.interfaceDetails.allowDescription], onSelect: () => complete(decision.onAllowConversation),
        }, ...(decision.rulePrefixes?.length || decision.readFolders?.length || decision.writeFolders?.length || decision.commandFolders?.length ? [{
          key: "always", label: appCopy.interfaceDetails.allowAlways,
          description: [decision.ruleText ?? "", appCopy.interfaceDetails.allowAlwaysDescription],
          onSelect: () => complete(decision.onAllowAlways ?? decision.onAllow),
        }] : [])]} />}
    </ButtonContainer>}
  />;
}
