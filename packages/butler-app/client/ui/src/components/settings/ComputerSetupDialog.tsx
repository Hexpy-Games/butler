import { useMemo, useState } from "react";
import { appCopy } from "@/app/copy.ts";
import { notifyError, notifyStatus } from "@/app/notifications.ts";
import {
  Button, ButtonContainer, Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle,
  SettingsFieldGroup, SettingsFieldScopeProvider, Tooltip,
} from "@/butler-ds";
import { ChatGptSignInCard } from "@/components/chatgpt/ChatGptSignInCard";
import { useSignIn } from "@/components/first-run/useSignIn";
import { computerSignInTransport, listComputers, setComputerDefaultModel, type Computer } from "./computersApi";
import { ProviderMark } from "./ProviderMark";
import { SettingsSelect } from "./SettingsSelect";

export function ComputerSetupDialog({ computer, phase: initialPhase, onClose }: {
  computer: Computer | null;
  phase: "chatgpt" | "model";
  onClose(): void;
}) {
  const copy = appCopy.computers.setup;
  const working = appCopy.settings.security.working;
  const [phase, setPhase] = useState(initialPhase);
  const [current, setCurrent] = useState(computer);
  const models = current?.models ?? [];
  const [selected, setSelected] = useState<string>();
  const value = selected ?? models.find(({ model_ref }) => model_ref === current?.applied_model)?.model_ref ?? models[0]?.model_ref ?? "";
  const [saving, setSaving] = useState(false);
  const transport = useMemo(() => computerSignInTransport(computer?.id ?? ""), [computer?.id]);
  const signIn = useSignIn({ transport, onSignedIn: reload });
  const waiting = signIn.phase === "starting" || signIn.phase === "waiting";

  async function reload() {
    const result = await listComputers().catch(() => undefined);
    setCurrent(result?.computers.find(({ id }) => id === computer?.id) ?? computer);
    setPhase("model");
  }

  function close() {
    signIn.leave();
    onClose();
  }

  async function save() {
    if (!computer || !value || saving) return;
    setSaving(true);
    try {
      await setComputerDefaultModel(computer.id, value);
      notifyStatus(copy.saved, { id: "computers", tone: "ok" });
      close();
    } catch (error) {
      notifyError(error, copy.saveFailed, { id: "computers" });
      setSaving(false);
    }
  }

  return (
    <Dialog open={computer !== null} onOpenChange={(open) => { if (!open) close(); }}>
      <DialogContent closeLabel={appCopy.common.close} data-test-class="computer-setup-dialog">
        <DialogHeader>
          <DialogTitle>{phase === "chatgpt" ? copy.chatgptTitle : copy.modelTitle}</DialogTitle>
          {phase === "chatgpt" && <DialogDescription>{copy.chatgptDescription(computer?.name ?? "")}</DialogDescription>}
        </DialogHeader>
        {phase === "chatgpt" ? (
          signIn.phase !== "idle" && <ChatGptSignInCard signIn={signIn} account={null} />
        ) : (
          <SettingsFieldScopeProvider>
            <SettingsFieldGroup>
              <SettingsSelect label={copy.modelField} controlWidth="full" value={value} onChange={setSelected}
                disabledReason={models.length ? undefined : copy.noModels} options={models.map(({ model_ref, display_name }) => ({
                  value: model_ref, label: display_name, icon: <ProviderMark providerId={model_ref.split("/")[0]} besideProviderName />,
                }))} />
            </SettingsFieldGroup>
          </SettingsFieldScopeProvider>
        )}
        <DialogFooter>
          <ButtonContainer size="default" justify="end">
            {phase === "chatgpt" ? (
              waiting ? <Button type="button" variant="outline" onClick={() => void signIn.cancel()}>{appCopy.common.cancel}</Button> : <>
                <Button type="button" variant="outline" onClick={() => setPhase("model")}>{copy.skip}</Button>
                <Button type="button" onClick={() => void signIn.start()}>{copy.signIn}</Button>
              </>
            ) : <>
              <Button type="button" variant="outline" onClick={close}>{copy.none}</Button>
              <Tooltip label={saving ? working : !value ? copy.noModels : undefined}>
                <Button type="button" disabled={!value || saving} onClick={() => void save()}>{copy.save}</Button>
              </Tooltip>
            </>}
          </ButtonContainer>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
