import { appCopy } from "@/app/copy";
import { stopBrowserTurn } from "./stopBrowserTurn";
import { ButlerThinkingMark, Button, ButtonContainer, Key, PageBand, Pick, Popup, Square, type PageCardHolder } from "@/butler-ds";
import { notifyError, notifyStatus } from "@/app/notifications";
import { browserCall, type BrowserTab } from "./browserBridge";
import { popupNotice } from "./browserPopupNotice";

/** Tabs Butler can hold: the tabs of a conversation, never your own. */
export function browserHoldable(tab?: BrowserTab) {
  return Boolean(tab && tab.owner !== "mine");
}

function signinStepLabel(step: string) {
  const copy = appCopy.browser;
  return ({ mfa: copy.mfa, passkey: copy.passkey, captcha: copy.captcha, secure_keypad: copy.keypad } as Record<string, string>)[step] ?? copy.signinForm;
}

async function saveSignIn(tab: BrowserTab) {
  const result = await browserCall("save-signin", { id: tab.id }) as { ok?: boolean } | undefined;
  if (result?.ok) notifyStatus(appCopy.browser.signinSaved, { tone: "ok" });
  else notifyError(result, appCopy.browser.signinSaveFailed);
}

/** "로그인 저장" after the user signed in during a takeover. */
function SaveSignInBand({ tab }: { tab: BrowserTab }) {
  const copy = appCopy.browser;
  return <PageBand data-test-class="browser-save-signin" tone="info" icon={<Key size="sm" />} label={copy.saveSignIn}
    detail={`${tab.saveOffer!.username} · ${tab.saveOffer!.host}`}
    actions={<ButtonContainer size="xs">
      <Button size="xs" variant="outline" onClick={() => void browserCall("dismiss-signin", { id: tab.id })}>{copy.later}</Button>
      <Button size="xs" onClick={() => void saveSignIn(tab)}>{copy.saveSignIn}</Button>
      {browserHoldable(tab) && tab.holder === "user" && <Button size="xs" variant="outline"
        onClick={() => void browserCall("control", { id: tab.id, holder: "agent", sticky: false })}>{copy.giveBack}</Button>}
    </ButtonContainer>} />;
}

export function browserHolder(tab?: BrowserTab): PageCardHolder {
  if (!tab || !browserHoldable(tab) || !tab.url) return "none";
  if (tab.waiting) return "waiting";
  // You hold the tab: a band only while a Butler turn is paused on it, not for your own browsing.
  if (tab.holder === "user") return tab.paused ? "user" : "none";
  return tab.inUse || tab.busy ? "butler" : "none";
}

/** The save offer sits above the tab's pick, holder or pop-up band. */
export function AgentControl({ tab }: { tab?: BrowserTab }) {
  const copy = appCopy.browser;
  const save = tab?.saveOffer ? <SaveSignInBand key="save" tab={tab} /> : null;
  const popup = tab ? popupNotice(tab) : null;
  const popupText = popup && (popup.detail ? `${popup.label} · ${popup.detail}` : popup.label);
  const holder = browserHolder(tab);
  let main = null;
  if (tab?.picking) {
    main = <PageBand tone="pick" icon={<Pick size="sm" />} label={copy.pickMode}
      detail={popupText ?? copy.dragToChat} hint={popupText ? copy.dragToChat : copy.pickKeys((window.butlerApp as { platform?: string } | undefined)?.platform === "darwin")}
      actions={<ButtonContainer size="xs">{popup?.action}<Button size="xs" variant="outline"
        onClick={() => void browserCall("pick", { id: tab.id, value: false })}>{copy.finish}</Button></ButtonContainer>} />;
  } else if (tab && holder !== "none") {
    const human = tab.holder === "user";
    main = <PageBand data-test-class="browser-agent-control" tone={tab.waiting ? "waiting" : human ? "user" : "agent"}
      icon={<ButlerThinkingMark size="sm" state={!human && !tab.waiting ? "working" : "idle"} />}
      label={tab.signinStep ? copy.signinRequired : tab.payStep ? copy.paymentRequired : tab.waiting && human && !tab.dialog ? copy.butlerWaits : tab.waiting ? copy.waiting : human ? copy.userControl : copy.agentUsing}
      detail={popupText ?? (tab.signinStep ? signinStepLabel(tab.signinStep) : tab.payStep ? appCopy.interfaceTemplates.approvalRequest.payStep(tab.payStep) : undefined)}
      hint={human && !tab.sticky ? copy.autoGiveBack : undefined}
      actions={<ButtonContainer size="xs">
        {popup?.action}
        <Button size="xs" variant={tab.inUse || tab.busy || tab.waiting ? "default" : "outline"}
          onClick={() => void browserCall("control", { id: tab.id, holder: human ? "agent" : "user", sticky: !human })}>
          {human ? copy.giveBack : copy.takeOver}
        </Button>
        <Button size="xs" variant="outline" onClick={() => void stopBrowserTurn(tab.owner)} iconStart={<Square size="sm" />}>{copy.stopTask}</Button>
      </ButtonContainer>} />;
  } else if (popup) {
    main = <PageBand tone="info" icon={<Popup />} label={popup.label} detail={popup.detail}
      actions={popup.action && <ButtonContainer size="xs">{popup.action}</ButtonContainer>} />;
  }
  return save || main ? <>{save}{main}</> : null;
}
