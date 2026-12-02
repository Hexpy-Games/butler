import { appCopy } from "@/app/copy";
import { Button, ButtonContainer, Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, Globe2, ListRow, Stack, Tooltip } from "@/butler-ds";
import { pageHost } from "./publishing";
import type { SharePanelState } from "./SharePanelBody";

/** The page limit, in the panel's place: take a page down, then share. */
export function ShareLimitDialog({ state, publish }: { state: SharePanelState; publish: () => void }) {
  const { pages, busy, setStage } = state;
  const copy = appCopy.publishing;
  const full = pages !== undefined && pages.used >= pages.limit;
  const close = () => setStage("choose");
  return <Dialog open onOpenChange={(on) => { if (!on && !busy) close(); }}>
    <DialogContent closeLabel={appCopy.common.close} showCloseButton>
      <DialogHeader><DialogTitle>{copy.shareTitle}</DialogTitle><DialogDescription>{pages ? copy.shareLimit(pages.limit) : null}</DialogDescription></DialogHeader>
      <Stack gap="sm">
        {pages?.pages.filter((page) => page.status === "live").map((page) => <Stack key={page.id} align="row" cross="center" gap="sm">
          <Stack grow minWidth="0"><ListRow icon={<Globe2 size="md" />} title={page.title} description={pageHost(page.url)} /></Stack>
          <Button size="sm" variant="outline" disabled={busy} onClick={() => void state.remove(page)}>{copy.shareTakeDown}</Button>
        </Stack>)}
      </Stack>
      <DialogFooter><ButtonContainer size="sm">
        <Button size="sm" variant="ghost" disabled={busy} onClick={close}>{appCopy.butlerAccount.cancel}</Button>
        {full ? <Tooltip label={copy.shareLimitTooltip} side="bottom"><Button size="sm" disabled>{copy.createLink}</Button></Tooltip>
          : <Button size="sm" disabled={busy || !pages} onClick={publish}>{copy.createLink}</Button>}
      </ButtonContainer></DialogFooter>
    </DialogContent>
  </Dialog>;
}
