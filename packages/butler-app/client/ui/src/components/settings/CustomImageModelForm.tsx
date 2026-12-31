import { useState } from "react";
import { api } from "@/app/api";
import { appCopy } from "@/app/copy";
import { notifyError, notifyStatus } from "@/app/notifications";
import { Button, ButtonContainer, Input, SettingsField } from "@/butler-ds";
import type { ImageSettings } from "../images/imageApi";

interface CustomModelInput {
  display_name: string;
  api_base_url: string;
  model_id: string;
  api_key?: string;
}

export function CustomImageModelForm({ onCancel, onSaved }: {
  onCancel: () => void; onSaved: (settings: ImageSettings) => void;
}) {
  return <CustomModelForm id="custom-image" onCancel={onCancel} onSaved={onSaved}
    submit={body => api<ImageSettings>("/settings/image-model/custom", { method: "POST", body: JSON.stringify(body) })} />;
}

export function CustomModelForm<T>({ id, onCancel, onSaved, submit }: {
  id: string; onCancel: () => void; onSaved: (settings: T) => void; submit: (body: CustomModelInput) => Promise<T>;
}) {
  const [name, setName] = useState("");
  const [endpoint, setEndpoint] = useState("");
  const [model, setModel] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const copy = appCopy.conversation.imageTools;
  const save = async () => {
    setBusy(true);
    try {
      const settings = await submit({
        display_name: name, api_base_url: endpoint, model_id: model, ...(key.trim() ? { api_key: key } : {}),
      });
      setKey("");
      notifyStatus(appCopy.settings.modelManagement.registeredStatus(name), { tone: "ok" });
      onSaved(settings);
    } catch (error) { notifyError(error, appCopy.settings.errors.saveFailed); }
    finally { setBusy(false); }
  };
  return <>
    <SettingsField id={`${id}-name`} label={copy.name}
      control={<Input id={`${id}-name`} value={name} disabled={busy} onChange={e => setName(e.target.value)} />} />
    <SettingsField id={`${id}-endpoint`} label={copy.endpointUrl}
      control={<Input id={`${id}-endpoint`} value={endpoint} disabled={busy} onChange={e => setEndpoint(e.target.value)} />} />
    <SettingsField id={`${id}-model`} label={copy.modelId}
      control={<Input id={`${id}-model`} value={model} disabled={busy} onChange={e => setModel(e.target.value)} />} />
    <SettingsField id={`${id}-key`} label={copy.optionalApiKey}
      control={<Input id={`${id}-key`} type="password" value={key} disabled={busy} onChange={e => setKey(e.target.value)} />} />
    <ButtonContainer size="default" justify="end">
      <Button type="button" variant="secondary" disabled={busy} onClick={onCancel}>{appCopy.common.cancel}</Button>
      <Button type="button" disabled={busy || !name.trim() || !endpoint.trim() || !model.trim()} onClick={() => void save()}>{appCopy.common.save}</Button>
    </ButtonContainer>
  </>;
}
