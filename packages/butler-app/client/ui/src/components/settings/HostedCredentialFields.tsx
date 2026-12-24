import { useAppLocale } from "@/app/copy.ts";
import { Input, SettingsField } from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import type { ModelCatalogView, ProviderAuthMethod } from "@/app/types.ts";
import type { ComponentProps } from "react";
import { ChatGptSignInCard } from "../chatgpt/ChatGptSignInCard";
import { ChatGptCodexSignInCard } from "../chatgpt/ChatGptCodexSignInCard";
import { SettingsSelect } from "./SettingsFormComponents";
import {
  NEW_CREDENTIAL_ID,
  providerCredentials,
} from "./modelManagementUtils";

interface HostedCredentialFieldsProps {
  modelCatalog: ModelCatalogView;
  providerId: string;
  authMethod: ProviderAuthMethod;
  credentialId: string;
  apiBaseUrl: string;
  apiKey: string;
  credentialLabel: string;
  chatgpt?: ComponentProps<typeof ChatGptSignInCard>;
  chatgptCodex?: ComponentProps<typeof ChatGptCodexSignInCard>;
  showApiBaseUrl?: boolean;
  onApiBaseUrlChange: (value: string) => void;
  onAuthMethodChange: (value: ProviderAuthMethod) => void;
  onCredentialIdChange: (value: string) => void;
  onApiKeyChange: (value: string) => void;
  onCredentialLabelChange: (value: string) => void;
  authMethods: ProviderAuthMethod[];
}

export function HostedCredentialFields({
  modelCatalog,
  providerId,
  authMethod,
  credentialId,
  apiBaseUrl,
  apiKey,
  credentialLabel,
  chatgpt,
  chatgptCodex,
  showApiBaseUrl = false,
  onApiBaseUrlChange,
  onAuthMethodChange,
  onCredentialIdChange,
  onApiKeyChange,
  onCredentialLabelChange,
  authMethods,
}: HostedCredentialFieldsProps) {
  useAppLocale();
  const copy = appCopy.settings.modelManagement;
  const credentials = providerCredentials(modelCatalog, providerId);
  const selectedCredential = credentials.find((item) => item.id === credentialId);
  const showAuthSelect = authMethods.length > 1;
  const showNewKey = authMethod === "api_key" &&
    (credentialId === NEW_CREDENTIAL_ID || credentials.length === 0);

  return (
    <>
      {showAuthSelect ? (
        <SettingsSelect
          label={copy.authMethod}
          triggerTestClass="hosted-auth-method-select"
          value={authMethod}
          onChange={(value) => onAuthMethodChange(value as ProviderAuthMethod)}
          options={authMethods.map((method) => ({
            value: method,
            label: method === "chatgpt_codex" ? appCopy.chatgptCodex.signIn
              : method === "chatgpt_oauth" ? copy.chatgptOauth : copy.apiKeyAuth,
          }))}
        />
      ) : null}
      {showApiBaseUrl ? (
        <SettingsField
          id="hosted-api-base-url"
          label={copy.apiBaseUrl}
          control={<Input id="hosted-api-base-url" value={apiBaseUrl} onChange={(event) => onApiBaseUrlChange(event.target.value)} />}
        />
      ) : null}
      {authMethod === "api_key" ? (
        <>
          <SettingsSelect
            label={copy.credential}
            triggerTestClass="hosted-credential-select"
            value={credentialId || NEW_CREDENTIAL_ID}
            onChange={onCredentialIdChange}
            options={[
              ...credentials.map((credential) => ({
                value: credential.id,
                label: `${credential.label} (${credential.masked_value})`,
              })),
              { value: NEW_CREDENTIAL_ID, label: copy.newCredential },
            ]}
          />
          {selectedCredential && !showNewKey ? (
            <SettingsField
              id="hosted-api-key-masked"
              label={copy.apiKey}
              control={<Input id="hosted-api-key-masked" value={selectedCredential.masked_value} disabled />}
            />
          ) : null}
          {showNewKey ? (
            <>
              <SettingsField
                id="hosted-credential-label"
                label={copy.credentialLabel}
                control={<Input id="hosted-credential-label" value={credentialLabel} onChange={(event) => onCredentialLabelChange(event.target.value)} />}
              />
              <SettingsField
                id="hosted-api-key"
                label={copy.apiKey}
                control={<Input id="hosted-api-key" value={apiKey} onChange={(event) => onApiKeyChange(event.target.value)} type="password" />}
              />
            </>
          ) : null}
        </>
      ) : null}
      {authMethod === "chatgpt_oauth" && chatgpt ? (
        <ChatGptSignInCard {...chatgpt} />
      ) : null}
      {authMethod === "chatgpt_codex" && chatgptCodex ? (
        <ChatGptCodexSignInCard {...chatgptCodex} />
      ) : null}
    </>
  );
}
