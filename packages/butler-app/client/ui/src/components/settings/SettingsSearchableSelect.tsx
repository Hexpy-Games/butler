import { useId } from "react";
import { SettingsField } from "@/butler-ds";
import { SearchableSelect, type SearchableSelectOption, type SearchableSelectProps } from "./SearchableSelect";

export type SettingsSearchableSelectOption = SearchableSelectOption;

export function SettingsSearchableSelect({
  settingId,
  description,
  id,
  ...select
}: Omit<SearchableSelectProps, "id" | "describedBy" | "testClass"> & {
  settingId?: string;
  description?: string;
  id?: string;
}) {
  const generatedId = useId();
  const controlId = id ?? generatedId;
  const descriptionId = useId();
  return (
    <SettingsField
      settingId={settingId}
      data-test-class="settings-searchable-select-field"
      id={controlId}
      label={select.label}
      description={description}
      descriptionId={description ? descriptionId : undefined}
      control={<SearchableSelect {...select} id={controlId} describedBy={description ? descriptionId : undefined} testClass="settings-searchable-select-trigger" />}
    />
  );
}
