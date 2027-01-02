import forms from "./address-forms.json";

type AddressForm = { form: string; complete_endings: string[] };

/**
 * What Butler calls someone who gave a name and no form of address; "" without
 * a name. `locale` is a language or a locale tag; an unknown language reads as "en".
 */
export function defaultAddress(name: string, locale: string): string {
  const trimmed = name.trim();
  if (!trimmed) return "";
  const byLanguage: Record<string, AddressForm> = forms;
  const { form, complete_endings } = byLanguage[locale.split("-")[0]!] ?? forms.en;
  return complete_endings.some((ending) => trimmed.endsWith(ending)) ? trimmed : form.replace("{name}", () => trimmed);
}

/** The form of address in effect: the one the user set, else the default, else "". */
export function addressFor(
  profile: { principal_name: string; preferred_address: string },
  locale: string,
): string {
  return profile.preferred_address.trim() || defaultAddress(profile.principal_name, locale);
}
