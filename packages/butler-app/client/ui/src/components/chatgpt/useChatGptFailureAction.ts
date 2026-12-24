import { onChatGptEvent } from "@/app/chatGptEvents";
import { useEffect, useState } from "react";
import { api } from "@/app/api";
import { appCopy } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { sessionFromNavigation } from "@/app/utils";
import type { ProviderQuotaResultView } from "@/app/types";
import { chatGptAccount, type ChatGptAccountView } from "@/app/setupSignIn";
import { manageChatGptUsage, openChatGptSignIn } from "./chatGptActions";
const LEGACY_SIGN_IN_CODES = new Set(["chatgpt_sign_in_required", "provider_plan_not_eligible", "provider_plan_not_authorized"]);
export function useChatGptFailureAction(code?: string) {
  const [limit, setLimit] = useState(false);
  const [account, setAccount] = useState<ChatGptAccountView | null>(null);
  const computerId = useButlerStore(store => sessionFromNavigation(store.navigation, store.activeChatId)?.computer_id);
  useEffect(() => {
    if (computerId || !code || !LEGACY_SIGN_IN_CODES.has(code)) return;
    let alive = true;
    void chatGptAccount().then(view => { if (alive) setAccount(view); }).catch(() => {});
    return () => { alive = false; };
  }, [code, computerId]);
  useEffect(() => {
    if (code !== "provider_quota_exhausted") return;
    let alive = true, revision = 0;
    const read = () => {
      const current = ++revision;
      void api<ProviderQuotaResultView>("/provider-quota?provider_id=openai").then(view => {
        if (alive && current === revision) setLimit(view.planUsage?.state === "limit_reached");
      }).catch(() => {});
    };
    read();
    const stop = onChatGptEvent(event => {
      if (event.type === "provider_quota_updated" || event.type === "setup.chatgpt_account_changed") read();
    });
    return () => { alive = false; stop(); };
  }, [code]);
  const legacy = { label: appCopy.chatgptSignIn.legacy, run: () => openChatGptSignIn("legacy") };
  if (code === "chatgpt_sign_in_required") return !computerId && account?.sign_in === "legacy" ? legacy : { label: appCopy.chatgptPlan.continue, run: () => openChatGptSignIn() };
  if (code === "chatgpt_plan_not_enabled") return { label: appCopy.chatgptPlan.turnOn, run: () => openChatGptSignIn("enable_plan") };
  if (code && LEGACY_SIGN_IN_CODES.has(code)) return computerId || !account || account.status === "signed_in" && account.sign_in === "legacy" ? null : legacy;
  return code === "provider_quota_exhausted" && limit ? { label: appCopy.chatgptPlan.manageUsage, run: manageChatGptUsage } : null;
}
