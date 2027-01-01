import { useEffect, useRef, useState } from "react";
import { addressFor, defaultAddress } from "../../../../../../butler-i18n/src/index.ts";
import type { FirstRunLanguage } from "@/app/firstRunSetup.ts";
import type { PersonalizationView } from "@/app/types.ts";

/** The user's name and form of address: held here until consent, prefilled from what is stored. */
export function useFirstRunNames(view: PersonalizationView | null, language: FirstRunLanguage) {
  const [name, setName] = useState("");
  const [called, setCalled] = useState("");
  const touched = useRef({ name: false, called: false });
  useEffect(() => {
    if (!view) return;
    if (!touched.current.name) setName(view.profile.principal_name);
    if (!touched.current.called) setCalled(view.profile.preferred_address);
  }, [view]);
  const profile = { principal_name: name.trim(), preferred_address: called.trim() };
  return {
    name,
    called,
    setName: (value: string) => { touched.current.name = true; setName(value); },
    setCalled: (value: string) => { touched.current.called = true; setCalled(value); },
    /** What Butler calls the user when the address field stays empty. */
    fallback: defaultAddress(name, language),
    address: addressFor(profile, language),
    /** The profile saved with consent. A stored address that was never read and never typed over is left alone. */
    profileUpdate: () => view || touched.current.called ? profile : { principal_name: profile.principal_name },
  };
}
