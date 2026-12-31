import type { ReactNode } from "react";
import { useAppLocale } from "@/app/copy.ts";
import {
  Button,
  ButtonContainer,
  IconSlot,
  Pencil,
  Stack,
  Trash2,
  Typo,
} from "@/butler-ds";
import { appCopy } from "@/app/copy.ts";
import { modelDisplayName, tokenWindowLabel } from "@/app/utils.ts";
import { ModelAuthTag } from "./ModelAuthTag";
import { ProviderMark } from "./ProviderMark";
import type { AppModelSummary } from "@/app/types.ts";

interface RegisteredModelRowProps {
  model: AppModelSummary;
  busy: boolean;
  tag?: ReactNode;
  showTokenCaption?: boolean;
  onEdit?: () => void;
  onDelete: () => void;
}

export function RegisteredModelRow({
  model,
  busy,
  tag,
  onEdit,
  onDelete,
  showTokenCaption = true,
}: RegisteredModelRowProps) {
  useAppLocale();
  const copy = appCopy.settings.modelManagement;
  const name = modelDisplayName(model);

  return (
      <Stack align="row" justify="between" cross="center" gap="md" wrap>
        <Stack align="row" cross="start" gap="md">
          <IconSlot minHeight="line" size="lg"><ProviderMark providerId={model.provider_id} platform={model.platform} /></IconSlot>
          <div>
            <Typo.PanelSectionTitle as="h3">
              {model.provider_label} / {name}
            </Typo.PanelSectionTitle>
            <Stack gap="xs">
              {showTokenCaption && <Typo.Caption>
                {tokenWindowLabel(model.context_window_tokens)}
              </Typo.Caption>}
              {tag ?? <ModelAuthTag model={model} />}
            </Stack>
          </div>
        </Stack>
        <ButtonContainer size="sm">
          {onEdit && <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={onEdit}
            aria-label={copy.editLabel(name)}
          >
            <Pencil size="sm" /> {copy.edit}
          </Button>}
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={onDelete}
            aria-label={copy.deleteLabel(name)}
          >
            <Trash2 size="sm" /> {copy.delete}
          </Button>
        </ButtonContainer>
      </Stack>
  );
}
