import { useRef, useState } from "react";
import { appCopy } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { appShellTheme } from "@/app/utils";
import {
  Box, ButtonContainer, IconButton, Popover, PopoverAnchor, PopoverContent, ScrollArea, Stack, Typo, X,
} from "@/butler-ds";
import { ButlerAccountSignInStep } from "../settings/ButlerAccountSignInStep";
import { closeLibraryDialogs, type ShareTarget } from "./libraryDialogs";
import { ShareLimitDialog } from "./ShareLimitDialog";
import { sharePanelBody } from "./SharePanelBody";
import { usePublishDialog } from "./usePublishDialog";

/** Who can open the item and its link, in a popover or a sheet. */
export function SharePanel({ share }: { share: ShareTarget }) {
  const { item, anchor } = share;
  const state = usePublishDialog(share);
  const [signIn, setSignIn] = useState(false);
  const anchorRef = useRef(anchor);
  const contentRef = useRef<HTMLDivElement>(null);
  const settings = useButlerStore((store) => store.settings);
  const copy = appCopy.publishing;
  const { content, footer } = sharePanelBody(share, state, () => setSignIn(true));
  const open = !signIn && !state.confirming && state.stage !== "limit";
  return <>
    <Popover open={open} onOpenChange={(on) => { if (!on && !state.busy) closeLibraryDialogs(); }}>
      <PopoverAnchor virtualRef={anchorRef} />
      <PopoverContent ref={contentRef} align="end" presentation="auto" data-menu-size="wide" data-test-class="share-panel"
        theme={appShellTheme(settings)} aria-label={copy.shareTitle}
        // The anchored popover neither takes nor returns focus by itself.
        onOpenAutoFocus={(event) => { event.preventDefault(); contentRef.current?.focus(); }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          const active = document.activeElement;
          if (!active || active === document.body || (event.target instanceof Node && event.target.contains(active))) anchor.focus();
        }}
        // The 공유 button toggles by itself, and a closing menu still holds focus for a moment.
        onInteractOutside={(event) => {
          const target = event.target;
          if (target instanceof Element && (anchor.contains(target) || target.closest('[role="menu"][data-state="closed"]'))) event.preventDefault();
        }}>
        <Box padding="md"><Stack gap="md">
          <Stack align="row" cross="start" gap="md" wrap={false}>
            <Stack gap="none" grow basis="0" minWidth="0">
              <Typo.PanelTitle as="h2">{copy.shareTitle}</Typo.PanelTitle>
              <Typo.Caption tone="secondary" truncate>{item.title}</Typo.Caption>
            </Stack>
            <IconButton label={appCopy.common.close} disabled={state.busy} onClick={closeLibraryDialogs}><X size="md" /></IconButton>
          </Stack>
          {content ? <ScrollArea maxHeight="sm"><Stack gap="md">{content}</Stack></ScrollArea> : null}
          {footer ? <ButtonContainer size="sm" justify="end">{footer}</ButtonContainer> : null}
        </Stack></Box>
      </PopoverContent>
    </Popover>
    {state.stage === "limit" && !signIn && !state.confirming ? <ShareLimitDialog state={state} publish={state.publish} /> : null}
    {signIn ? <ButlerAccountSignInStep onCancel={() => setSignIn(false)} onSignedIn={() => { setSignIn(false); state.reload(); }} /> : null}
  </>;
}
