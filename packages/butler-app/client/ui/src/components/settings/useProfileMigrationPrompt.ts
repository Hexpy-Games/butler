import { useEffect } from "react";
import type { AppLocale } from "@/app/copy";
import { useImportWizardStore } from "@/stores/importWizardStore";

export function useProfileMigrationPrompt(language: AppLocale) {
  const locale = language === "ko-KR" ? "ko" : "en";
  const prompt = useImportWizardStore(state => state.prompt);
  const load = useImportWizardStore(state => state.loadPrompt);
  useEffect(() => { void load(locale); }, [load, locale]);
  return {
    prompt: prompt?.locale === locale ? prompt.text : "",
    state: prompt?.locale === locale ? prompt.state : "loading",
    retry: () => void load(locale),
  };
}
