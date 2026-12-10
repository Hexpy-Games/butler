import { useEffect, useMemo, useState } from "react";
import { setComputerConnection, useComputerChanges } from "@/app/computerEvents";
import { appCopy } from "@/app/copy";
import { computerConnection, listComputers, type Computer } from "@/components/settings/computersApi";
import { useButlerStore } from "@/app/store";
import { draftSessionTarget } from "@/app/utils";
import { modelNotice } from "@/components/settings/hooks/useComputers";
import { useComposerStore } from "../composerStore";

export function useComposerComputers() {
  const draftId = useComposerStore((store) => store.draftSessionId);
  const computerId = useComposerStore((store) => store.computerId);
  const show = useButlerStore((store) => {
    const draft = draftSessionTarget(store.navigation, draftId);
    return draft.kind === "chat" && !draft.projectId;
  });
  const revision = useComputerChanges((store) => store.revision);
  const [computers, setComputers] = useState<Computer[]>();
  useEffect(() => {
    if (!show) return;
    let current = true;
    void listComputers().then(({ computers }) => {
      if (!current) return;
      setComputers(computers);
      for (const { id } of computers) {
        void computerConnection(id).then(({ state }) => {
          if (current) setComputerConnection(id, state);
        }).catch(() => {});
      }
    }).catch(() => {
      if (current) setComputers((previous) => previous ?? []);
    });
    return () => { current = false; };
  }, [show, revision]);
  const selected = show ? computers?.find((computer) => computer.id === computerId) : undefined;
  const notice = selected && modelNotice(selected);
  const sendDisabledReason = notice ?? (show && computerId && !computers ? appCopy.interfaceDetails.loading : undefined);
  return useMemo(
    () => ({ computers: show ? computers ?? [] : [], selected, notice, sendDisabledReason }),
    [show, computers, selected, notice, sendDisabledReason],
  );
}
