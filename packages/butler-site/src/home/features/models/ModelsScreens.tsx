// The app's own UI on /features/models/, outside the app. Each screen is built from the
// app's design-system blocks the way the app's component builds it, with the app's Korean strings (butler-i18n
// ko.ts); nothing here is drawn by the site.
//   picker 첫 실행의 "어떤 모델을 쓸까요?" (FirstRunModelPicker: ChoiceCardList of radio ChoiceCards, one per model
//          found on this computer: the server's logo, the model id, its size; firstRun.otherTitle / otherBody /
//          localNote; the wizard's card frame and step row are left out)
//   menu   입력창의 모델 메뉴 (ModelMenu → ModelOptions: FilteredSelectPopover in the popover's glass, "fit" width;
//          models grouped by provider with their context size, 추론 in the footer (a model without reasoning
//          levels offers "없음" only); composer.model / modelSearch / allProviders / reasoning). Cloud names and sizes are the app catalog's; local models are
//          listed under "Custom", as the app registers them.
//   fallback 설정 → 모델의 "예비 모델" with its editor open (origin/main BackupModelsSummary → BackupModelsSettings →
//          BackupModelCards: the summary line in take-over order with 완료, 예비 모델 사용, then the list field with
//          예비 모델 추가 and one SortableCardList card per model: provider logo, display name,
//          "<provider label> · <model ref>", context size; settings.backupModels.* and pageSections.backupModels).
//          The add button's picker popover is left out. Models are the ones this page's menu registers.
import "@/butler-ds/tokens.css";
import { Button, ChoiceCard, ChoiceCardList, Collapsible, FilteredSelectPopover, Plus, ProviderLogo, SettingsField, SettingsFieldGroup, SettingsSection, SortableCardList, Stack, Switch, TintedGlass, Typo } from "@/butler-ds";
import { useState } from "react";
import { useSiteTheme } from "../../../ds/web/hooks/useSiteTheme";
import { Guard } from "../../round22/Guard";
import "./models.css";
import { L } from "../../lang";
import { dsClass } from "@/butler-ds/lib/internal";

const PICKER = {
  title: L("어떤 모델을 쓸까요?", "Which model should Butler use?"), body: L("이 컴퓨터의 모델이나 OpenAI 호환 서버를 연결합니다.", "A model on this computer or an OpenAI-compatible server."), note: L("첫 응답은 조금 느릴 수 있습니다.", "The first reply may take a moment."),
  models: [
    { id: "qwen3.8:27b", size: "18 GB", logo: "ollama" },
    { id: "gemma4:12b", size: "8.0 GB", logo: "ollama" },
    { id: "qwen3.5:9b", size: "6.6 GB", logo: "ollama" },
  ],
} as const;

const MENU = {
  title: L("모델", "Model"), search: L("모델 검색...", "Search models..."), clear: L("검색 지우기", "Clear search"), all: L("전체", "All"), none: L("모델을 찾을 수 없습니다", "No models found"), reasoning: L("추론", "Reasoning"), noReasoning: L("없음", "None"),
  groups: [
    { id: "local", title: "Custom", items: [{ id: "local/qwen3.8:27b", label: "qwen3.8:27b", description: "16k API context" }, { id: "local/gemma4:12b", label: "gemma4:12b", description: "16k API context" }] },
    { id: "openai", title: "OpenAI", items: [{ id: "openai/gpt-6-sol", label: "GPT-6 Sol", description: "1.05M API context" }] },
  ],
  selected: "local/qwen3.8:27b",
} as const;

// settings.pageSections.backupModels, settings.backupModels.* (ko.ts); names, refs and context sizes as the catalog
// gives them (static-catalog.json openai/gpt-6-sol; a local model is "Custom", local/<id>; tokenWindowLabel).
const FALLBACK = {
  title: L("예비 모델", "Backup models"), summaryNote: L("현재 모델이 실패하면 이어받습니다.", "Take over when the current model fails."), done: L("완료", "Done"),
  enabled: L("예비 모델 사용", "Use backup models"), enabledNote: L("켜면 새 작업부터 등록한 순서대로 예비 모델을 사용할 수 있습니다.", "When enabled, new tasks can advance through the registered models in order."),
  list: L("예비 모델", "Backup models"), listNote: L("현재 모델이 일시적으로 응답하지 않을 때 같은 작업을 이어갈 모델을 순서대로 선택합니다.", "Choose ordered models that can continue the same task when the current model is temporarily unavailable."),
  add: L("예비 모델 추가", "Add backup model"), empty: L("등록된 예비 모델이 없습니다.", "No backup models are registered."),
  models: [
    { ref: "openai/gpt-6-sol", name: "GPT-6 Sol", provider: "OpenAI", context: "1.05M API context", logo: "openai" },
    { ref: "local/gemma4:12b", name: "gemma4:12b", provider: "Custom", context: "16k API context", logo: "ollama" },
  ],
} as const;

function Fallback() {
  const [order, setOrder] = useState<string[]>(FALLBACK.models.map((model) => model.ref));
  const [enabled, setEnabled] = useState(true);
  const models = order.map((ref) => FALLBACK.models.find((model) => model.ref === ref)!);
  const cards = models.map((model) => ({
    id: model.ref, label: model.name, title: model.name, description: `${model.provider} · ${model.ref}`,
    leading: <ProviderLogo name={model.logo} />, meta: model.context,
  }));
  return (
    <SettingsSection id="backup-models" kind="form" title={FALLBACK.title}>
      <SettingsField
        control={<Button aria-controls="f-fallback-editor" aria-expanded size="sm" type="button" variant="outline">{FALLBACK.done}</Button>}
        description={FALLBACK.summaryNote} label={models.length ? models.map((model) => model.name).join(" → ") : FALLBACK.empty} settingId="backup-models-summary" />
      <Collapsible id="f-fallback-editor" open>
        <SettingsFieldGroup>
          <SettingsField control={<Switch checked={enabled} id="f-fallback-enabled" onCheckedChange={setEnabled} />} description={FALLBACK.enabledNote} id="f-fallback-enabled" label={FALLBACK.enabled} settingId="backup-models-enabled" />
          {enabled ? (
            <SettingsField
              control={(
                <Stack cross="start" gap="sm">
                  <Button size="sm" type="button" variant="outline"><Plus size="md" /> {FALLBACK.add}</Button>
                  <Stack.Item alignSelf="stretch">
                    <SortableCardList emptyMessage={FALLBACK.empty} items={cards} onRemove={(ref) => setOrder(order.filter((item) => item !== ref))} onReorder={(items) => setOrder(items.map((item) => item.id))} />
                  </Stack.Item>
                </Stack>
              )}
              controlWidth="full" description={FALLBACK.listNote} label={FALLBACK.list} settingId="backup-models" />
          ) : null}
        </SettingsFieldGroup>
      </Collapsible>
    </SettingsSection>
  );
}

function Menu() {
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("all");
  const [selected, setSelected] = useState<string>(MENU.selected);
  const query = search.trim().toLowerCase();
  const groups = MENU.groups
    .filter((group) => filter === "all" || group.id === filter)
    .map((group) => ({
      id: group.id,
      title: group.title,
      items: group.items
        .filter((item) => !query || [item.label, item.id, group.title].some((field) => field.toLowerCase().includes(query)))
        .map((item) => ({ ...item, selected: item.id === selected, onSelect: () => setSelected(item.id) })),
    }));
  return (
    <TintedGlass className={dsClass("f-model-menu")} data-glass="popover" padding="none" radius="popover">
      <FilteredSelectPopover
        activeFilterId={filter} emptyLabel={MENU.none} footerOptions={[{ id: "none", label: MENU.noReasoning, selected: true }]} footerTitle={MENU.reasoning} filters={[{ id: "all", label: MENU.all }, ...MENU.groups.map((group) => ({ id: group.id, label: group.title }))]} groups={groups}
        onFilterChange={setFilter} onSearchChange={setSearch} searchClearLabel={MENU.clear} searchLabel={MENU.title} searchPlaceholder={MENU.search} searchValue={search} title={MENU.title} />
    </TintedGlass>
  );
}

function Picker() {
  const [selected, setSelected] = useState<string>(PICKER.models[0].id);
  return (
    <Stack gap="md">
      <Stack gap="xs">
        <Typo.H4 as="h3" id="f-models-picker-title">{PICKER.title}</Typo.H4>
        <Typo.Body tone="secondary">{PICKER.body}</Typo.Body>
      </Stack>
      <ChoiceCardList aria-labelledby="f-models-picker-title" role="radiogroup">
        {PICKER.models.map((model) => (
          <ChoiceCard aria-checked={model.id === selected} chevron={false} icon={<ProviderLogo name={model.logo} />} key={model.id} meta={model.size} onClick={() => setSelected(model.id)} role="radio" selected={model.id === selected} title={model.id} />
        ))}
      </ChoiceCardList>
      <Typo.Caption tone="tertiary">{PICKER.note}</Typo.Caption>
    </Stack>
  );
}

export function ModelsScreen({ kind }: { kind: "picker" | "menu" | "fallback" }) {
  const theme = useSiteTheme() ?? "light";
  return (
    <div className={`theme-${theme} f-app`} data-kind={kind}>
      <Guard>{kind === "picker" ? <Picker /> : kind === "menu" ? <Menu /> : <Fallback />}</Guard>
    </div>
  );
}
